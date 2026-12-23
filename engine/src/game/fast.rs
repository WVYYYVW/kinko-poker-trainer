//! 学習 1 回分と、平均戦略の値や誤差の計算。値は game.rs の walk (単純な書き方の基準) と同じで、テストで見比べる。
//!
//! 速さの元: (1) 作業領域を使い回し、途中で確保しない (2) リバーでは、先に全部の到達確率を求め、
//! 4 つの終端をまとめて 1 回で数える (3) 誤差の計算では、均衡の値と最善応答の値を 1 回で求める
//! (4) フロップやターンの枝分かれも並列に進める (5) AVX2 があれば使う (無くても結果は同じ)
use super::*;
use crate::simd::tuned;
use std::cell::RefCell;

/// 並べて数える本数
const K: usize = 4;
type Lane = [f32; K];

/// 何をするか。誤差の計算では、値を [平均戦略, 最善応答] の 2 面で持つ
#[derive(Clone, Copy)]
pub(super) enum Task {
    Learn([Disc; 3]),
    Check,
}

impl Task {
    fn planes(self) -> usize {
        matches!(self, Task::Check) as usize + 1
    }
}

/// リバーの部分木を p の側から見た手順。節の番号は根からの差
struct Side {
    /// 節ごとの、相手の到達確率の置き場所
    slot: Vec<usize>,
    slots: usize,
    /// 終端のある置き場所を K 個ずつ。(置き場所, ショーダウンの節, フォールドの節)
    batch: Vec<[(usize, Option<usize>, Option<usize>); K]>,
}

pub(super) struct Plan {
    len: usize,
    side: [Side; 2],
}

/// 速い版に要る、盤面によらない表
pub(super) struct Fast {
    /// 最後のストリートの始まりの節だけにある
    plan: Vec<Option<Plan>>,
    /// 節ごとの作業領域の大きさ
    need: Vec<usize>,
    /// 相手側の同一ハンドの番号。無ければ相手のハンド数 (そこには 0 が入る)
    twin: [Vec<u16>; 2],
    /// カードごとの、それを含むハンド
    with: [Vec<Vec<u16>>; 2],
}

thread_local!(static POOL: RefCell<Vec<Vec<f32>>> = const { RefCell::new(vec![]) });

/// 使い回しの作業領域を借りる。並列処理の途中で別の仕事が割り込んでも、別の領域になる
fn with_room<R>(n: usize, f: impl FnOnce(&mut [f32]) -> R) -> R {
    let mut v = POOL.with(|p| p.borrow_mut().pop()).unwrap_or_default();
    if v.len() < n {
        v.resize(n, 0.0);
    }
    let r = f(&mut v[..n]);
    POOL.with(|p| p.borrow_mut().push(v));
    r
}

tuned! {
/// 後悔値から決まる戦略を到達確率に掛け、アクションごとに out へ書く。room はハンド数ぶん
fn split_regret(reg: &[i16], n: usize, reach: &[f32], out: &mut [f32], room: &mut [f32]) {
    for (o, &x) in out.iter_mut().zip(reg) {
        *o = x.max(0) as f32;
    }
    share_out(n, reach, out, room);
}
}

tuned! {
/// 平均戦略を到達確率に掛ける
fn split_average(strat: &[u16], n: usize, reach: &[f32], out: &mut [f32], room: &mut [f32]) {
    for (o, &x) in out.iter_mut().zip(strat) {
        *o = x as f32;
    }
    share_out(n, reach, out, room);
}
}

#[inline(always)]
fn share_out(n: usize, reach: &[f32], out: &mut [f32], room: &mut [f32]) {
    let sum = &mut room[..n];
    sum.fill(0.0);
    for v in out.chunks_exact(n) {
        for (s, x) in sum.iter_mut().zip(v) {
            *s += x;
        }
    }
    let u = 1.0 / (out.len() / n) as f32;
    for v in out.chunks_exact_mut(n) {
        for ((x, &s), &r) in v.iter_mut().zip(sum.iter()).zip(reach) {
            *x = r * if s > 0.0 { *x / s } else { u };
        }
    }
}

tuned! {
/// 自分の番: vals (アクションごとの価値) から期待値を out に書き、累積値を更新する。vals と sigma は壊れる
fn learn(d: Disc, n: usize, reg: &mut [i16], strat: &mut [u16], rs: &mut f32, ss: &mut f32, even: Option<&Orbit>, vals: &mut [f32], sigma: &mut [f32], out: &mut [f32], room: &mut [f32]) {
    for (o, &x) in sigma.iter_mut().zip(reg.iter()) {
        *o = x.max(0) as f32;
    }
    let one = &mut out[..n];
    one.fill(1.0);
    share_out(n, one, sigma, room);
    one.fill(0.0);
    for (v, s) in vals.chunks_exact(n).zip(sigma.chunks_exact(n)) {
        for ((o, &x), &s) in one.iter_mut().zip(v).zip(s) {
            *o += x * s;
        }
    }
    let (kp, kn) = (*rs * d.pos, *rs * d.neg);
    for (v, r) in vals.chunks_exact_mut(n).zip(reg.chunks_exact(n)) {
        for ((x, &o), &r) in v.iter_mut().zip(one.iter()).zip(r) {
            let r = r as f32;
            *x = *x - o + if r > 0.0 { r * kp } else { r * kn };
        }
    }
    if let Some(o) = even {
        vals.chunks_exact_mut(n).for_each(|v| o.even_in(v, &mut room[..n]));
    }
    let max = peak(vals);
    let k = if max > 0.0 { 32767.0 / max } else { 0.0 };
    *rs = max / 32767.0;
    for (r, &x) in reg.iter_mut().zip(vals.iter()) {
        *r = (x * k + ROUND).to_bits() as i16;
    }
    let ks = *ss * d.strat;
    for (x, &s) in sigma.iter_mut().zip(strat.iter()) {
        *x += s as f32 * ks;
    }
    let max = peak(sigma);
    let k = 65535.0 / max;
    *ss = max / 65535.0;
    for (s, &x) in strat.iter_mut().zip(sigma.iter()) {
        *s = (x * k + ROUND).to_bits() as u16;
    }
}
}

/// 足すと、最も近い整数が f32 の下の桁にそのまま並ぶ値 (±2^22 まで)。型変換と違って並列の命令になる
const ROUND: f32 = 12582912.0;

/// 絶対値の最大。並べて比べられるように 8 本に分ける
#[inline(always)]
fn peak(v: &[f32]) -> f32 {
    let mut m = [0.0f32; 8];
    let (a, b) = v.as_chunks::<8>();
    for x in a {
        for k in 0..8 {
            let y = x[k].abs();
            m[k] = if y > m[k] { y } else { m[k] };
        }
    }
    b.iter().chain(&m).fold(0.0, |m, x| m.max(x.abs()))
}

tuned! {
/// 誤差の計算での自分の番。out = [平均戦略での値, 最善応答の値]
fn pick_best(strat: &[u16], n: usize, vals: &[f32], sigma: &mut [f32], out: &mut [f32], room: &mut [f32]) {
    for (o, &x) in sigma.iter_mut().zip(strat) {
        *o = x as f32;
    }
    let (ev, br) = out.split_at_mut(n);
    ev.fill(1.0);
    share_out(n, ev, sigma, room);
    ev.fill(0.0);
    br.fill(f32::MIN);
    for (v, s) in vals.chunks_exact(2 * n).zip(sigma.chunks_exact(n)) {
        for ((o, &x), &s) in ev.iter_mut().zip(&v[..n]).zip(s) {
            *o += x * s;
        }
        for (o, &x) in br.iter_mut().zip(&v[n..]) {
            *o = if x > *o { x } else { *o };
        }
    }
}
}

tuned! {
fn add_to(out: &mut [f32], v: &[f32]) {
    for (o, x) in out.iter_mut().zip(v) {
        *o += x;
    }
}
}

#[inline(always)]
fn zip4(f: impl Fn(usize) -> f32) -> Lane {
    [f(0), f(1), f(2), f(3)]
}

/// 終端 K 個ぶんの損益
struct Pays {
    win: Lane,
    lose: Lane,
    tie: Lane,
    fold: Lane,
}

tuned! {
/// 終端 K 個をまとめて数える。reach と out はハンドごとに K 個並べたもの。
/// 弱い順になめる点は showdown_value と同じだが、同じ強さの組ごとに「足す前」と「足した後」を読むので表が 1 つで済む
fn leaves(mine: &[Ranked], theirs: &[Ranked], twin: &[u16], reach: &[Lane], pay: &Pays, show: &mut [Lane], fold: &mut [Lane]) {
    let at = |c: u8| (c & 63) as usize;
    // カードごと・全体の、ここまでの重み。最後まで足すと、全部の重みになる
    let mut seen = [[0.0f32; K]; 64];
    let mut sum = [0.0f32; K];
    let (mut i, mut from) = (0, 0);
    while from < mine.len() {
        let s = mine[from].s;
        while i < theirs.len() && theirs[i].s < s {
            let r = &reach[theirs[i].h as usize];
            let (a, b) = (at(theirs[i].c[0]), at(theirs[i].c[1]));
            sum = zip4(|k| sum[k] + r[k]);
            seen[a] = zip4(|k| seen[a][k] + r[k]);
            seen[b] = zip4(|k| seen[b][k] + r[k]);
            i += 1;
        }
        let mut to = from;
        while to < mine.len() && mine[to].s == s {
            let x = &mine[to];
            let (a, b) = (&seen[at(x.c[0])], &seen[at(x.c[1])]);
            show[x.h as usize] = zip4(|k| sum[k] - a[k] - b[k]);
            to += 1;
        }
        while i < theirs.len() && theirs[i].s == s {
            let r = &reach[theirs[i].h as usize];
            let (a, b) = (at(theirs[i].c[0]), at(theirs[i].c[1]));
            sum = zip4(|k| sum[k] + r[k]);
            seen[a] = zip4(|k| seen[a][k] + r[k]);
            seen[b] = zip4(|k| seen[b][k] + r[k]);
            i += 1;
        }
        for x in &mine[from..to] {
            let (a, b) = (&seen[at(x.c[0])], &seen[at(x.c[1])]);
            fold[x.h as usize] = zip4(|k| sum[k] - a[k] - b[k]);
        }
        from = to;
    }
    for x in &theirs[i..] {
        let r = &reach[x.h as usize];
        let (a, b) = (at(x.c[0]), at(x.c[1]));
        sum = zip4(|k| sum[k] + r[k]);
        seen[a] = zip4(|k| seen[a][k] + r[k]);
        seen[b] = zip4(|k| seen[b][k] + r[k]);
    }
    for x in mine {
        let h = x.h as usize;
        let (a, b, same) = (&seen[at(x.c[0])], &seen[at(x.c[1])], &reach[twin[h] as usize]);
        let (w, upto) = (show[h], fold[h]);
        let every = zip4(|k| sum[k] - a[k] - b[k]);
        show[h] = zip4(|k| pay.win[k] * w[k] + pay.lose[k] * (every[k] - upto[k]) + pay.tie[k] * (upto[k] - w[k] + same[k]));
        fold[h] = zip4(|k| {
            let c = every[k] + same[k];
            pay.fold[k] * if c > 0.0 { c } else { 0.0 }
        });
    }
}
}

tuned! {
/// 4 本の列を、ハンドごとに 4 個並べ直す
fn weave(a: &[f32], b: &[f32], c: &[f32], d: &[f32], out: &mut [Lane]) {
    for ((((o, &a), &b), &c), &d) in out.iter_mut().zip(a).zip(b).zip(c).zip(d) {
        *o = [a, b, c, d];
    }
}
}

tuned! {
fn unweave(v: &[Lane], k: usize, out: &mut [f32]) {
    for (o, x) in out.iter_mut().zip(v) {
        *o = x[k & (K - 1)];
    }
}
}

impl Fast {
    pub(super) fn new(tree: &Tree, players: &[Player; 2], deals: usize) -> Fast {
        let n = [players[0].cards.len(), players[1].cards.len()];
        let last = 2 - (0..3).rev().position(|l| tree.level_nodes[l] > 0 || tree.nodes.iter().any(|x| x.level == l)).unwrap_or(0);
        let mut plan: Vec<Option<Plan>> = tree.nodes.iter().map(|_| None).collect();
        let mut starts: Vec<usize> = tree.nodes.iter().filter_map(|x| if let Kind::Chance { child } = x.kind { Some(child) } else { None }).collect();
        starts.push(0);
        for s in starts.into_iter().filter(|&s| tree.nodes[s].level == last) {
            plan[s] = Some(Plan::new(tree, s));
        }
        let mut f = Fast {
            need: vec![0; tree.nodes.len()],
            twin: [0, 1].map(|p: usize| players[p].same.iter().map(|&s| if s == NONE { n[1 - p] as u16 } else { s }).collect()),
            with: [0, 1].map(|p: usize| (0..52u8).map(|c| (0..n[p] as u16).filter(|&h| players[p].cards[h as usize].contains(&c)).collect()).collect()),
            plan,
        };
        let top = n[0].max(n[1]) + 1;
        // 節は親が先に並ぶので、後ろから決める。0 = ここからは始められない (最後のストリートの途中)
        for i in (0..tree.nodes.len()).rev() {
            let x = &tree.nodes[i];
            if x.level == last && f.plan[i].is_none() {
                continue;
            }
            f.need[i] = if let Some(p) = &f.plan[i] {
                let slots = p.side.iter().map(|s| s.slots).max().unwrap();
                let acts = tree.nodes[i..i + p.len].iter().map(|x| if let Kind::Action { actions, .. } = &x.kind { actions.len() } else { 0 }).max().unwrap();
                (slots + p.len * 2 + acts + 1 + 3 * K) * top
            } else {
                match &x.kind {
                    Kind::Action { children, .. } => (children.len() * 3 + 1) * top + children.iter().map(|&c| f.need[c]).max().unwrap(),
                    Kind::Chance { .. } => deals * 2 * top,
                    _ => 1,
                }
            };
        }
        f
    }
}

impl Plan {
    fn new(tree: &Tree, root: usize) -> Plan {
        // 部分木の節は、根から続けて並んでいる
        let mut len = 1;
        for i in 0.. {
            if i >= len {
                break;
            }
            if let Kind::Action { children, .. } = &tree.nodes[root + i].kind {
                len = len.max(children.iter().max().unwrap() - root + 1);
            }
        }
        let side = [0, 1].map(|p: usize| {
            let (mut slot, mut slots) = (vec![0; len], 1);
            for i in 0..len {
                if let Kind::Action { player, children, .. } = &tree.nodes[root + i].kind {
                    for &c in children {
                        slot[c - root] = if *player == p { slot[i] } else { slots };
                        slots += (*player != p) as usize;
                    }
                }
            }
            let mut ends = vec![(None, None); slots];
            for i in 0..len {
                let e: &mut (Option<usize>, Option<usize>) = &mut ends[slot[i]];
                // 相手が動くたびに置き場所は変わるので、1 か所にはショーダウンもフォールドも 1 つまで
                match tree.nodes[root + i].kind {
                    Kind::Showdown => assert!(e.0.replace(i).is_none()),
                    Kind::Fold { .. } => assert!(e.1.replace(i).is_none()),
                    _ => {}
                }
            }
            let used: Vec<_> = ends.iter().enumerate().filter(|(_, e)| e.0.is_some() || e.1.is_some()).map(|(s, e)| (s, e.0, e.1)).collect();
            let batch = used.chunks(K).map(|c| std::array::from_fn(|k| c.get(k).copied().unwrap_or((c[0].0, None, None)))).collect();
            Side { slot, slots, batch }
        });
        Plan { len, side }
    }
}

impl Fast {
    /// この節から pass で計算できるか。最後のストリートの途中からは始められない
    pub(super) fn covers(&self, ni: usize) -> bool {
        self.need[ni] > 0
    }
}

impl Game {
    /// 節 ni から先の、平均戦略での値
    pub(super) fn average_from(&self, ni: usize, bi: usize, p: usize, reach: &[f32], out: &mut [f32]) {
        let n = out.len();
        with_room(self.fast.need[ni] + 2 * n, |room| {
            let (v, room) = room.split_at_mut(2 * n);
            self.pass(&self.read_only(), ni, bi, p, reach, v, Task::Check, room);
            out.copy_from_slice(&v[..n]);
        });
    }

    /// 節の累積値 (後悔値, 戦略, それぞれの倍率)
    #[allow(clippy::type_complexity, clippy::mut_from_ref)]
    fn cell<'a>(&self, sh: &'a Shared, lvl: usize, bi: usize, offset: usize, id: usize, len: usize) -> (&'a mut [i16], &'a mut [u16], &'a mut f32, &'a mut f32) {
        let base = bi * self.tree.level_size[lvl] + offset;
        let nid = bi * self.tree.level_nodes[lvl] + id;
        // 安全性: (盤面, ノード) ごとに領域が分かれ、同じ領域を 2 スレッドが同時に扱うことはない
        unsafe {
            let s = sh.0.add(lvl);
            (
                std::slice::from_raw_parts_mut((*s).regret.as_ptr().add(base) as *mut i16, len),
                std::slice::from_raw_parts_mut((*s).strat.as_ptr().add(base) as *mut u16, len),
                &mut *((*s).regret_scale.as_ptr().add(nid) as *mut f32),
                &mut *((*s).strat_scale.as_ptr().add(nid) as *mut f32),
            )
        }
    }

    /// ルートから 1 回通る。out は (面の数 × p のハンド数)
    pub(super) fn sweep(&self, sh: &Shared, p: usize, task: Task) -> Vec<f32> {
        let mut out = vec![0.0; task.planes() * self.players[p].cards.len()];
        with_room(self.fast.need[0], |room| self.pass(sh, 0, 0, p, &self.players[1 - p].weight, &mut out, task, room));
        out
    }

    /// walk と同じ値を out に書く。Learn では、今の戦略での値を書きながら累積値を更新する
    #[allow(clippy::too_many_arguments)]
    fn pass(&self, sh: &Shared, ni: usize, bi: usize, p: usize, reach: &[f32], out: &mut [f32], task: Task, room: &mut [f32]) {
        if let Some(plan) = &self.fast.plan[ni] {
            return self.river(sh, plan, ni, bi, p, reach, out, task, room);
        }
        let node = &self.tree.nodes[ni];
        let lvl = node.level;
        let board = &self.levels[lvl][bi];
        let n = self.players[p].cards.len();
        let w = task.planes();
        match &node.kind {
            Kind::Fold { winner } => {
                let pay = if *winner == p { self.pays[ni][p].win } else { self.pays[ni][p].sunk };
                self.fold_value(p, reach, pay, board.mask, &mut out[..n]);
                if w == 2 {
                    out.copy_within(..n, n);
                }
            }
            Kind::Showdown => unreachable!("ショーダウンは最後のストリートにしかない"),
            Kind::Chance { child } => {
                // 学習では、カードの一部だけを順番に回せる (Game::part)。1 周すれば全部のカードを同じ回数ずつ通る
                let (part, turn) = match task {
                    Task::Learn(_) if lvl == 0 => (self.part[0], self.iterations as usize),
                    Task::Learn(_) => (self.part[1], self.iterations as usize / self.part[0]),
                    _ => (1, 0),
                };
                out.fill(0.0);
                if reach.iter().all(|&x| x <= 0.0) {
                    return;
                }
                let deals: Vec<&Deal> = board.deals.iter().skip(turn % part).step_by(part).collect();
                let size = n * w;
                let vs = &mut room[..deals.len() * size];
                let m = reach.len();
                vs.par_chunks_mut(size).zip(&deals).for_each(|(v, d)| {
                    with_room(m + self.fast.need[*child], |room| {
                        let (r, room) = room.split_at_mut(m);
                        r.copy_from_slice(reach);
                        for &h in &self.fast.with[1 - p][d.card as usize] {
                            r[h as usize] = 0.0;
                        }
                        self.pass(sh, *child, d.child, p, r, v, task, room);
                    })
                });
                let count = |d: &Deal| 1 + d.iso.len();
                let all: usize = board.deals.iter().map(count).sum();
                let seen: usize = deals.iter().map(|d| count(d)).sum();
                for (d, v) in deals.iter().zip(vs.chunks_exact(size)) {
                    add_to(out, v);
                    for &(_, s) in &d.iso {
                        for (o, v) in out.chunks_exact_mut(n).zip(v.chunks_exact(n)) {
                            for (o, &k) in o.iter_mut().zip(&self.players[p].swaps[s]) {
                                *o += v[k as usize];
                            }
                        }
                    }
                }
                let f = all as f32 / seen as f32 / (52 - 4 - board.mask.count_ones()) as f32;
                out.iter_mut().for_each(|x| *x *= f);
            }
            Kind::Action { player, actions, children, offset, id } => {
                let (na, m) = (actions.len(), self.players[*player].cards.len());
                let (reg, strat, rs, ss) = self.cell(sh, lvl, bi, *offset, *id, na * m);
                let (vals, room) = room.split_at_mut(na * n * w);
                let (sigma, room) = room.split_at_mut(na * m);
                let mine = *player == p;
                if !mine {
                    match task {
                        Task::Learn(_) => split_regret(reg, m, reach, sigma, room),
                        Task::Check => split_average(strat, m, reach, sigma, room),
                    }
                }
                {
                    let sigma = &*sigma;
                    let from = |a: usize| if mine { reach } else { &sigma[a * m..(a + 1) * m] };
                    // 最初のストリートでは、枝分かれも並列に進める。カードを配る所だけだと、待ち合わせが多い
                    if lvl == 0 {
                        vals.par_chunks_mut(n * w).enumerate().for_each(|(a, v)| with_room(self.fast.need[children[a]], |room| self.pass(sh, children[a], bi, p, from(a), v, task, room)));
                    } else {
                        for (a, v) in vals.chunks_exact_mut(n * w).enumerate() {
                            self.pass(sh, children[a], bi, p, from(a), v, task, room);
                        }
                    }
                }
                match task {
                    _ if !mine => {
                        out.fill(0.0);
                        vals.chunks_exact(n * w).for_each(|v| add_to(out, v));
                    }
                    Task::Learn(d) => learn(d[lvl], n, reg, strat, rs, ss, board.orbit.as_ref().map(|o| &o[p]), vals, sigma, out, room),
                    Task::Check => pick_best(strat, n, vals, sigma, out, room),
                }
            }
        }
    }

    /// 最後のストリートの部分木を、再帰せずに計算する
    #[allow(clippy::too_many_arguments)]
    fn river(&self, sh: &Shared, plan: &Plan, root: usize, bi: usize, p: usize, reach: &[f32], out: &mut [f32], task: Task, room: &mut [f32]) {
        let nodes = &self.tree.nodes[root..root + plan.len];
        let lvl = nodes[0].level;
        let board = &self.levels[lvl][bi];
        let side = &plan.side[p];
        let (n, m) = (self.players[p].cards.len(), reach.len());
        let w = task.planes();
        let (slots, room) = room.split_at_mut(side.slots * m);
        slots[..m].copy_from_slice(reach);
        // 1. 相手の到達確率を上から順に求める
        for (i, x) in nodes.iter().enumerate() {
            let Kind::Action { player, actions, children, offset, id } = &x.kind else { continue };
            if *player == p {
                continue;
            }
            let na = actions.len();
            let (reg, strat, ..) = self.cell(sh, lvl, bi, *offset, *id, na * m);
            let first = side.slot[children[0] - root];
            let (a, b) = slots.split_at_mut(first * m);
            let (from, to) = (&a[side.slot[i] * m..][..m], &mut b[..na * m]);
            match task {
                Task::Learn(_) => split_regret(reg, m, from, to, room),
                Task::Check => split_average(strat, m, from, to, room),
            }
        }
        // 2. 終端をまとめて数える
        let (vals, room) = room.split_at_mut(plan.len * n * w);
        {
            let (r4, rest) = room.as_chunks_mut::<K>().0.split_at_mut(m + 1);
            let (show, rest) = rest.split_at_mut(n);
            let fold = &mut rest[..n];
            r4[m] = [0.0; K];
            for b in &side.batch {
                let at = |k: usize| &slots[b[k].0 * m..][..m];
                weave(at(0), at(1), at(2), at(3), r4);
                let sd = |k: usize| b[k].1.map_or(Pay::default(), |i| self.pays[root + i][p]);
                let fd = |k: usize| {
                    b[k].2.map_or(0.0, |i| {
                        let pay = self.pays[root + i][p];
                        if matches!(nodes[i].kind, Kind::Fold { winner } if winner == p) { pay.win } else { pay.sunk }
                    })
                };
                let pay = Pays { win: zip4(|k| sd(k).win), lose: zip4(|k| sd(k).lose), tie: zip4(|k| sd(k).tie), fold: zip4(fd) };
                show.fill([0.0; K]);
                fold.fill([0.0; K]);
                leaves(&board.order[p], &board.order[1 - p], &self.fast.twin[p], r4, &pay, show, fold);
                for (k, x) in b.iter().enumerate() {
                    for (i, from) in [(x.1, &*show), (x.2, &*fold)] {
                        let Some(i) = i else { continue };
                        let v = &mut vals[i * n * w..][..n * w];
                        unweave(from, k, &mut v[..n]);
                        if w == 2 {
                            v.copy_within(..n, n);
                        }
                    }
                }
            }
        }
        // 3. 価値を下から順にまとめる。子は続けて並んでいないので、アクションの順に集める
        for (i, x) in nodes.iter().enumerate().rev() {
            let Kind::Action { player, actions, children, offset, id } = &x.kind else { continue };
            let na = actions.len();
            let size = n * w;
            let (head, tail) = vals.split_at_mut((i + 1) * size);
            let to = &mut head[i * size..];
            let child = |a: usize| (children[a] - root - i - 1) * size;
            if *player != p {
                to.fill(0.0);
                (0..na).for_each(|a| add_to(to, &tail[child(a)..][..size]));
                continue;
            }
            let (reg, strat, rs, ss) = self.cell(sh, lvl, bi, *offset, *id, na * n);
            let (sigma, room) = room.split_at_mut(na * n);
            // 子の価値を前へ詰める。子は番号順なので、上書きする前に読み終わっている
            (1..na).for_each(|a| tail.copy_within(child(a)..child(a) + size, a * size));
            let v = &mut tail[..na * size];
            match task {
                Task::Learn(d) => learn(d[lvl], n, reg, strat, rs, ss, board.orbit.as_ref().map(|o| &o[p]), v, sigma, to, room),
                Task::Check => pick_best(strat, n, v, sigma, to, room),
            }
        }
        out.copy_from_slice(&vals[..n * w]);
    }
}
