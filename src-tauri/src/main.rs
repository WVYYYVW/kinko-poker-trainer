#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod update;

use kinko_engine::{
    cards::Card,
    explain::{self, BoardRow, Context, Explain, Group, Runout},
    game::{estimate_bytes, Bent, Game, NodeInfo, Spot, Step},
    levels,
    persona::{Persona, Traits, PERSONAS},
    play::{summarize, Past, Rules, Save, Session, View},
    preflop::{self, Preflop, PreflopConfig},
    progress::{self, Progress},
    quiz::{self, Quiz},
    table::{Hint, Table},
    tree::TreeConfig,
};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tauri::{Manager, State};
use tauri_plugin_opener::OpenerExt;

type Res<T> = Result<T, String>;

#[derive(Default)]
struct App {
    play: Mutex<Option<Table>>,
    /// 対戦の計算の進み具合。play を待たずに読めるように別に持つ
    progress: Arc<Progress>,
    solver: Arc<Solver>,
    report: Arc<Report>,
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

/// いろいろなフロップをまとめて解く仕事
#[derive(Default)]
struct Report {
    state: Mutex<ReportState>,
    run: AtomicUsize,
}

#[derive(Clone, Default, Serialize)]
struct ReportState {
    running: bool,
    total: usize,
    rows: Vec<BoardRow>,
    error: Option<String>,
}

/// 計算を始める局面。画面で組んだ条件か、対戦の記録から渡された局面
#[derive(Deserialize)]
#[serde(untagged)]
enum Begin {
    Spot { spot: Spot, target: f32 },
    Request(SolveRequest),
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
    /// 手の種類ごとと、勝率帯ごとのまとめ
    kinds: Vec<Group>,
    bands: Vec<Group>,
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
    let mut s = Session::new(rules, seed())?;
    s.progress = app.progress.clone();
    let (t, v) = Table::new(s)?;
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

/// 好きな額で上げる。to = このストリートの合計額 (BB)
#[tauri::command(async)]
fn play_raise(app: State<App>, to: f32) -> Res<View> {
    lock(&app.play).as_ref().ok_or("対戦が始まっていません")?.raise_to(to)
}

/// 今のハンドを巻き戻す。seen = その時点で見えていたボードの枚数、redraw = まだ見えていないカードを引き直す
#[tauri::command(async)]
fn play_rewind(app: State<App>, upto: usize, seen: usize, redraw: bool) -> Res<View> {
    lock(&app.play).as_ref().ok_or("対戦が始まっていません")?.rewind(upto, redraw.then(|| (seen, seed() ^ 1)), seed())
}

/// 相手の行動を待つ間の、計算の進み具合
#[tauri::command(async)]
fn play_progress(app: State<App>) -> Option<progress::Status> {
    app.progress.status()
}

#[tauri::command(async)]
fn play_save(app: State<App>) -> Option<Save> {
    lock(&app.play).as_ref().and_then(|t| t.save())
}

/// 記録したハンドの途中 (done なら終わった後) から再開する
#[tauri::command(async)]
fn play_resume(app: State<App>, save: Save, past: Vec<Past>, seen: usize, redraw: bool, done: bool) -> Res<View> {
    *lock(&app.play) = None;
    let (t, v) = Table::resume(&save, past, redraw.then(|| (seen, seed() ^ 1)), done, seed(), app.progress.clone())?;
    *lock(&app.play) = Some(t);
    Ok(v)
}

#[tauri::command(async)]
fn play_explain(app: State<App>) -> Res<Hint> {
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
fn solver_start(app: State<App>, req: Begin) -> Res<()> {
    let s = app.solver.clone();
    let id = s.run.fetch_add(1, SeqCst) + 1;
    // 前の結果のメモリを先に解放する
    *lock(&s.game) = None;
    *lock(&s.status) = Status { running: true, ..Default::default() };
    s.stop.store(false, SeqCst);
    let (made, target) = match &req {
        Begin::Spot { spot, target } => (spot.open(), *target),
        Begin::Request(r) => (Game::new([&r.oop, &r.ip], &r.board, &r.config), r.target),
    };
    let (game, pot) = match made {
        Ok(g) => {
            let pot = g.tree.cfg.pot;
            (g, pot)
        }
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
                let e = (e / pot * 100.0).max(0.0);
                st.exploitability = Some(e);
                st.ev = [a, b];
                if e < target || g.iterations >= 5000 {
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
        let act = info.kind == "action";
        let (grid, range) = if act { summarize(&info) } else { Default::default() };
        let [kinds, bands] = if act { explain::overview(&info, None) } else { Default::default() };
        Ok(SolverView { info, grid, range, kinds, bands })
    })
}

/// 代表的なフロップを順に解いて、まとめを作る。boards = ボードと、それが代表する割合
#[tauri::command(async)]
fn report_start(app: State<App>, req: SolveRequest, boards: Vec<(Vec<Card>, f32)>) -> Res<()> {
    let first = boards.first().ok_or("フロップがありません")?;
    // 条件の間違いは、始める前に知らせる
    estimate_bytes([&req.oop, &req.ip], &first.0, &req.config)?;
    let s = app.report.clone();
    let id = s.run.fetch_add(1, SeqCst) + 1;
    *lock(&s.state) = ReportState { running: true, total: boards.len(), ..Default::default() };
    std::thread::spawn(move || {
        let live = || s.run.load(SeqCst) == id;
        for (board, weight) in &boards {
            let row = Game::new([&req.oop, &req.ip], board, &req.config).and_then(|mut g| {
                let mut e = f32::MAX;
                while live() && e > req.target && g.iterations < 600 {
                    g.step();
                    if g.iterations % 20 == 0 {
                        e = (g.exploitability().0 / req.config.pot * 100.0).max(0.0);
                    }
                }
                explain::board_row(&g, *weight, e)
            });
            let mut st = lock(&s.state);
            if !live() {
                return;
            }
            match row {
                Ok(r) => st.rows.push(r),
                Err(e) => {
                    st.error = Some(e);
                    break;
                }
            }
        }
        if live() {
            lock(&s.state).running = false;
        }
    });
    Ok(())
}

#[tauri::command(async)]
fn report_status(app: State<App>) -> ReportState {
    lock(&app.report.state).clone()
}

#[tauri::command(async)]
fn report_stop(app: State<App>) {
    app.report.run.fetch_add(1, SeqCst);
    lock(&app.report.state).running = false;
}

/// 相手に癖がある時の、今動く側の全部の手の EV
#[tauri::command(async)]
fn solver_exploit(app: State<App>, path: Vec<Step>, traits: Traits) -> Res<Vec<Bent>> {
    with_game(&app.solver, |g| g.exploit_all(&path, &traits.clamp()))
}

/// 次に開くカードごとの様子
#[tauri::command(async)]
fn solver_runouts(app: State<App>, path: Vec<Step>) -> Res<Vec<Runout>> {
    with_game(&app.solver, |g| explain::runouts(g, &path))
}

/// バックアップを「ダウンロード」フォルダに書き出し、ファイル名を返す。同じ名前があれば番号を付け、上書きしない
#[tauri::command(async)]
fn save_backup(app: tauri::AppHandle, text: String, day: String) -> Res<String> {
    use std::io::Write;
    if day.len() != 8 || !day.bytes().all(|c| c.is_ascii_digit()) {
        return Err("日付が正しくありません".into());
    }
    let dir = app.path().download_dir().map_err(|_| "「ダウンロード」フォルダが見つかりません")?;
    for k in 1..1000 {
        let name = if k == 1 { format!("kinko-backup-{day}.json") } else { format!("kinko-backup-{day}-{k}.json") };
        match std::fs::File::create_new(dir.join(&name)) {
            Ok(mut f) => return f.write_all(text.as_bytes()).map(|_| name).map_err(|e| format!("書き出せませんでした: {e}")),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("書き出せませんでした: {e}")),
        }
    }
    Err("同じ日のバックアップが多すぎます".into())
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

#[tauri::command]
fn tiers() -> &'static [levels::Tier] {
    levels::tiers()
}

/// 行き先は固定。局面データは URL に載せず、クリップボードで渡す
#[tauri::command]
fn open_claude(app: tauri::AppHandle) -> Res<()> {
    app.opener().open_url("https://claude.ai/new", None::<&str>).map_err(|e| e.to_string())
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(App::default())
        .manage(update::Updates::default())
        .invoke_handler(tauri::generate_handler![
            play_new, play_next, play_act, play_raise, play_progress, play_explain, play_rewind, play_save, play_resume, preflop_solve, solver_estimate, solver_start, solver_stop, solver_status, solver_query,
            solver_explain, solver_runouts, solver_exploit, report_start, report_status, report_stop, save_backup, open_claude, personas, tiers, lesson_quiz,
            update::update_check, update::update_progress, update::update_install, update::open_releases
        ])
        .run(tauri::generate_context!())
        .expect("アプリを起動できませんでした");
}
