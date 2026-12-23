#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use kinko_engine::{
    cards::Card,
    explain::{self, Context, Explain},
    game::{estimate_bytes, Game, NodeInfo, Step},
    persona::{Persona, PERSONAS},
    play::{summarize, Past, Rules, Save, Session, View},
    preflop::{self, Preflop, PreflopConfig},
    quiz::{self, Quiz},
    table::Table,
    tree::TreeConfig,
};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tauri::State;
use tauri_plugin_opener::OpenerExt;

type Res<T> = Result<T, String>;

#[derive(Default)]
struct App {
    play: Mutex<Option<Table>>,
    solver: Arc<Solver>,
}

#[derive(Default)]
struct Solver {
    game: Mutex<Option<Game>>,
    status: Mutex<Status>,
    /// 問い合わせ待ちの数。計算側が譲るために使う
    waiting: AtomicUsize,
    /// 実行中の計算の番号。変わったら古い計算は止まる
    run: AtomicUsize,
    stop: AtomicBool,
}

#[derive(Clone, Default, Serialize)]
struct Status {
    running: bool,
    ready: bool,
    iterations: u32,
    /// ポット比 %
    exploitability: Option<f32>,
    ev: [f32; 2],
    seconds: f32,
    error: Option<String>,
}

#[derive(Deserialize)]
struct SolveRequest {
    oop: Vec<f32>,
    ip: Vec<f32>,
    board: Vec<Card>,
    config: TreeConfig,
    /// 目標精度 (ポット比 %)
    target: f32,
}

#[derive(Serialize)]
struct SolverView {
    info: NodeInfo,
    grid: Vec<f32>,
    range: Vec<f32>,
}

/// 計算中のパニックでロックが壊れても、アプリ全体は使い続けられるようにする
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn seed() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64)
}

#[tauri::command(async)]
fn lesson_quiz(kind: String) -> Res<Quiz> {
    quiz::make(&kind, seed())
}

#[tauri::command(async)]
fn play_new(app: State<App>, rules: Rules) -> Res<View> {
    // 前の対戦の先読みを先に止める
    *lock(&app.play) = None;
    let (t, v) = Table::new(Session::new(rules, seed())?)?;
    *lock(&app.play) = Some(t);
    Ok(v)
}

#[tauri::command(async)]
fn play_next(app: State<App>) -> Res<View> {
    lock(&app.play).as_ref().ok_or("対戦が始まっていません")?.next_hand()
}

#[tauri::command(async)]
fn play_act(app: State<App>, action: usize) -> Res<View> {
    lock(&app.play).as_ref().ok_or("対戦が始まっていません")?.act(action)
}

/// 今のハンドを巻き戻す。seen = その時点で見えていたボードの枚数、redraw = まだ見えていないカードを引き直す
#[tauri::command(async)]
fn play_rewind(app: State<App>, upto: usize, seen: usize, redraw: bool) -> Res<View> {
    lock(&app.play).as_ref().ok_or("対戦が始まっていません")?.rewind(upto, redraw.then(|| (seen, seed() ^ 1)), seed())
}

#[tauri::command(async)]
fn play_save(app: State<App>) -> Option<Save> {
    lock(&app.play).as_ref().and_then(|t| t.save())
}

/// 記録したハンドの途中 (done なら終わった後) から再開する
#[tauri::command(async)]
fn play_resume(app: State<App>, save: Save, past: Vec<Past>, seen: usize, redraw: bool, done: bool) -> Res<View> {
    *lock(&app.play) = None;
    let (t, v) = Table::resume(&save, past, redraw.then(|| (seen, seed() ^ 1)), done, seed())?;
    *lock(&app.play) = Some(t);
    Ok(v)
}

#[tauri::command(async)]
fn play_explain(app: State<App>) -> Res<Explain> {
    lock(&app.play).as_ref().ok_or("対戦が始まっていません")?.explain()
}

#[tauri::command(async)]
fn preflop_solve(config: PreflopConfig) -> Res<Preflop> {
    preflop::solve(&config, 1000)
}

#[tauri::command(async)]
fn solver_estimate(req: SolveRequest) -> Res<u64> {
    estimate_bytes([&req.oop, &req.ip], &req.board, &req.config)
}

#[tauri::command(async)]
fn solver_start(app: State<App>, req: SolveRequest) -> Res<()> {
    let s = app.solver.clone();
    let id = s.run.fetch_add(1, SeqCst) + 1;
    // 前の結果のメモリを先に解放する
    *lock(&s.game) = None;
    *lock(&s.status) = Status { running: true, ..Default::default() };
    s.stop.store(false, SeqCst);
    let game = match Game::new([&req.oop, &req.ip], &req.board, &req.config) {
        Ok(g) => g,
        Err(e) => {
            *lock(&s.status) = Status::default();
            return Err(e);
        }
    };
    *lock(&s.game) = Some(game);
    lock(&s.status).ready = true;
    std::thread::spawn(move || {
        let t = Instant::now();
        while !s.stop.load(SeqCst) && s.run.load(SeqCst) == id {
            while s.waiting.load(SeqCst) > 0 {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            let mut g = lock(&s.game);
            if s.run.load(SeqCst) != id {
                return;
            }
            let Some(g) = g.as_mut() else { return };
            g.step();
            let mut st = lock(&s.status);
            st.iterations = g.iterations;
            st.seconds = t.elapsed().as_secs_f32();
            if g.iterations % 20 == 0 {
                let (e, a, b) = g.exploitability();
                let e = (e / req.config.pot * 100.0).max(0.0);
                st.exploitability = Some(e);
                st.ev = [a, b];
                if e < req.target || g.iterations >= 5000 {
                    break;
                }
            }
        }
        if s.run.load(SeqCst) == id {
            lock(&s.status).running = false;
        }
    });
    Ok(())
}

#[tauri::command(async)]
fn solver_stop(app: State<App>) {
    app.solver.stop.store(true, SeqCst);
}

#[tauri::command(async)]
fn solver_status(app: State<App>) -> Status {
    lock(&app.solver.status).clone()
}

fn with_game<T>(s: &Solver, f: impl FnOnce(&Game) -> Res<T>) -> Res<T> {
    s.waiting.fetch_add(1, SeqCst);
    let g = lock(&s.game);
    s.waiting.fetch_sub(1, SeqCst);
    f(g.as_ref().ok_or("まだ計算していません")?)
}

#[tauri::command(async)]
fn solver_query(app: State<App>, path: Vec<Step>) -> Res<SolverView> {
    with_game(&app.solver, |g| {
        let info = g.query(&path)?;
        let (grid, range) = if info.kind == "action" { summarize(&info) } else { Default::default() };
        Ok(SolverView { info, grid, range })
    })
}

#[tauri::command(async)]
fn solver_explain(app: State<App>, path: Vec<Step>, cards: [Card; 2], history: Vec<String>) -> Res<Explain> {
    let accuracy = lock(&app.solver.status).exploitability.unwrap_or(5.0);
    with_game(&app.solver, |g| {
        let c = &g.tree.cfg;
        let cx = Context {
            setup: vec![format!("ソルバーで指定した局面、レーキ {:.1}% (上限 {:.1}BB)", c.rake * 100.0, c.rake_cap)],
            history,
            accuracy,
            icm: c.icm.is_some(),
            rake: c.rake,
            rake_cap: c.rake_cap,
            chosen: None,
        };
        explain::postflop(g, &path, &g.query(&path)?, cards, &cx)
    })
}

#[tauri::command]
fn personas() -> Vec<Persona> {
    PERSONAS.to_vec()
}

/// 行き先は固定。局面データは URL に載せず、クリップボードで渡す
#[tauri::command]
fn open_claude(app: tauri::AppHandle) -> Res<()> {
    app.opener().open_url("https://claude.ai/new", None::<&str>).map_err(|e| e.to_string())
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(App::default())
        .invoke_handler(tauri::generate_handler![
            play_new, play_next, play_act, play_explain, play_rewind, play_save, play_resume, preflop_solve, solver_estimate, solver_start, solver_stop, solver_status, solver_query,
            solver_explain, open_claude, personas, lesson_quiz
        ])
        .run(tauri::generate_context!())
        .expect("アプリを起動できませんでした");
}
