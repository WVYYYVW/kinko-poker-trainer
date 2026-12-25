//! ポストフロップの均衡計算 (Discounted CFR、レンジ全体を一括計算)。
//! 累積後悔値と累積戦略はノードごとの倍率つき 16bit で保持し、メモリを抑える。
use crate::cards::*;
use crate::icm::utility;
use crate::persona::{bend, feel, Lead, Move, Setting, Sight, Traits};
use crate::tree::*;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

pub mod census;
mod fast;
use fast::{Fast, Task};

const NONE: u16 = u16::MAX;

pub struct Player {
    pub cards: Vec<[Card; 2]>,
    pub weight: Vec<f32>,
    mask: Vec<u64>,
    /// 相手側の同一ハンドの番号
    same: Vec<u16>,
    /// スート入れ替え (a,b) 後のハンド番号
    swaps: Vec<Vec<u16>>,
}

/// カードを配る 1 通り。スート対称なものは代表の結果を並べ替えて使う
struct Deal {
    card: Card,
    child: usize,
    /// 対称なカード: (実際のカード, 入れ替え番号)
    iso: Vec<(Card, usize)>,
}

/// スートの入れ替えで互いに移り合うハンドの組。id は組の代表の番号、inv は 1 / 組の大きさ
struct Orbit {
    id: Vec<u16>,
    inv: Vec<f32>,
}

impl Orbit {
    fn new(p: &Player, sym: &[(u8, u8)]) -> Orbit {
        let mut id: Vec<u16> = (0..p.cards.len() as u16).collect();
        // 組の中で最も若い番号に揃うまで繰り返す
        let mut moved = true;
        while moved {
            moved = false;
            for x in sym {
                let s = &p.swaps[PAIRS.iter().position(|y| y == x).unwrap()];
                for h in 0..id.len() {
                    let k = id[h].min(id[s[h] as usize]);
                    if id[h] != k {
                        id[h] = k;
                        moved = true;
                    }
                }
            }
        }
        let mut inv = vec![0.0f32; id.len()];
        id.iter().for_each(|&i| inv[i as usize] += 1.0);
        inv.iter_mut().filter(|x| **x > 0.0).for_each(|x| *x = 1.0 / *x);
        Orbit { id, inv }
    }

    /// 組の中で平均して、ぴったり同じ値にする
    fn even(&self, v: &mut [f32]) {
        self.even_in(v, &mut vec![0.0; v.len()]);
    }

    /// even と同じ。作業領域 sum (v と同じ長さ) を借りて行う
    #[inline(always)]
    fn even_in(&self, v: &mut [f32], sum: &mut [f32]) {
        sum.fill(0.0);
        for (&i, x) in self.id.iter().zip(v.iter()) {
            sum[i as usize] += x;
        }
        for (&i, x) in self.id.iter().zip(v.iter_mut()) {
            *x = sum[i as usize] * self.inv[i as usize];
        }
    }
}

/// 強さ s のハンド。h = レンジの中の番号
#[derive(Clone, Copy)]
struct Ranked {
    s: u32,
    h: u16,
    c: [Card; 2],
}

/// 盤面 m と重ならないハンドを弱い順に並べる
fn ranked(p: &Player, m: u64) -> Vec<Ranked> {
    let it = p.mask.iter().zip(&p.cards).enumerate().filter(|(_, (h, _))| *h & m == 0);
    let mut v: Vec<Ranked> = it.map(|(i, (h, c))| Ranked { s: evaluate(h | m), h: i as u16, c: *c }).collect();
    v.sort_unstable_by_key(|x| (x.s, x.h));
    v
}

struct Board {
    mask: u64,
    deals: Vec<Deal>,
    /// この盤面で残っている対称性。無ければ None
    orbit: Option<Arc<[Orbit; 2]>>,
    /// リバーのみ: 弱い順に並べたハンド
    order: [Vec<Ranked>; 2],
    /// 両者の全ハンドの中での強さの順位 (0〜1)。使う時に計算する
    rank: OnceLock<[Vec<f32>; 2]>,
    /// 人が感じる強さ (ドローを含む)。実際のプレイヤーの癖を使う時だけ計算する
    feel: OnceLock<[Vec<f32>; 2]>,
}

struct Store {
    regret: Vec<i16>,
    strat: Vec<u16>,
    regret_scale: Vec<f32>,
    strat_scale: Vec<f32>,
}

/// 並列タスクは互いに異なる盤面 (= 重ならない領域) だけに書き込む
struct Shared(*mut Store);
unsafe impl Sync for Shared {}
unsafe impl Send for Shared {}

pub struct Game {
    pub tree: Tree,
    pub board: Vec<Card>,
    pub players: [Player; 2],
    levels: Vec<Vec<Board>>,
    store: Vec<Store>,
    pays: Vec<[Pay; 2]>,
    fast: Fast,
    pub iterations: u32,
    /// 1 反復で通るカードの割合 (ターン 1/part[0]、リバー 1/part[1])。
    /// 1 より大きくすると、同じ時間で多く反復できる代わりに、値の揺れが残る
    pub part: [usize; 2],
}

/// 終端での損益。sunk はその時点で降りた場合の損益 (表示の基準)
#[derive(Clone, Copy, Default)]
pub(crate) struct Pay {
    pub win: f32,
    pub lose: f32,
    pub(crate) tie: f32,
    pub sunk: f32,
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    BestResponse,
    Average,
    /// 相手がこの癖で打つ時の最善応答
    Exploit(Traits),
}

#[derive(Clone, Copy, PartialEq)]
struct Disc {
    pos: f32,
    neg: f32,
    strat: f32,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Step {
    Action(usize),
    Card(Card),
}

#[derive(Clone, Serialize, Debug)]
pub struct HandInfo {
    pub cards: [Card; 2],
    pub weight: f32,
    /// 両立する相手ハンドの重み合計。平均 EV は weight * matchups で重み付けする
    pub matchups: f32,
    pub ev: f32,
    pub equity: f32,
    /// 今のボードでの手の強さの順位 (0〜1)
    pub strength: f32,
    /// 手番のプレイヤーのみ
    pub strategy: Vec<f32>,
    pub action_ev: Vec<f32>,
}

#[derive(Clone, Serialize, Debug)]
pub struct NodeInfo {
    /// "action" | "chance" | "fold" | "showdown"
    pub kind: &'static str,
    pub board: Vec<Card>,
    pub pot: f32,
    pub stacks: [f32; 2],
    /// このストリートで出した額
    pub street_bets: [f32; 2],
    pub player: usize,
    pub actions: Vec<Action>,
    pub deals: Vec<Card>,
    pub hands: [Vec<HandInfo>; 2],
}

const PAIRS: [(u8, u8); 6] = [(0, 1), (0, 2), (0, 3), (1, 2), (1, 3), (2, 3)];

fn swap_suit(c: Card, p: usize) -> Card {
    let (a, b) = PAIRS[p];
    let s = c % 4;
    c - s + if s == a { b } else if s == b { a } else { s }
}

fn suit_ranks(mask: u64, s: u8) -> u64 {
    (mask >> s) & 0x1111_1111_1111_1111
}

/// 実ハンドごとの重み
pub type Hands = Vec<([Card; 2], f32)>;

/// 13x13 の重みを、盤面と重ならない実ハンドに展開する
pub fn expand(range: &[f32], board: &[Card]) -> Result<Hands, String> {
    if range.len() != 169 || range.iter().any(|w| !(0.0..=1.0).contains(w)) {
        return Err("レンジの形式が正しくありません".into());
    }
    let mut v = vec![];
    for a in 0..52u8 {
        for b in 0..a {
            let x = range[class_of(a, b)];
            if x > 0.0005 && !board.contains(&a) && !board.contains(&b) {
                v.push(([a, b], x));
            }
        }
    }
    Ok(v)
}

/// 手順をたどった先
/// 癖のある相手に対する、手 1 つの各アクションの EV
#[derive(Clone, Debug, Serialize)]
pub struct Bent {
    pub cards: [Card; 2],
    pub weight: f32,
    pub ev: Vec<f32>,
}

struct Place {
    ni: usize,
    bi: usize,
    reach: [Vec<f32>; 2],
    shown: Vec<Card>,
    /// 代表スート → 表示スート
    suit: [u8; 4],
}

struct Layout {
    players: [Player; 2],
    levels: Vec<Vec<Board>>,
}

fn layout(ranges: [Hands; 2], board: &[Card], with_order: bool) -> Result<Layout, String> {
    if !(3..=5).contains(&board.len()) || board.iter().any(|&c| c >= 52) {
        return Err("ボードは 3〜5 枚で指定してください".into());
    }
    let mask = board.iter().fold(0u64, |m, &c| m | 1 << c);
    if mask.count_ones() as usize != board.len() {
        return Err("ボードに同じカードがあります".into());
    }
    let mut ps = vec![];
    for r in ranges {
        if r.is_empty() {
            return Err("レンジが空です".into());
        }
        ps.push(r.into_iter().filter(|h| !board.contains(&h.0[0]) && !board.contains(&h.0[1])).unzip::<_, _, Vec<_>, Vec<_>>());
    }
    if ps.iter().any(|p| p.0.is_empty()) {
        return Err("このボードと両立するハンドがありません".into());
    }
    let index = |cards: &[[Card; 2]]| {
        let mut t = vec![NONE; 52 * 52];
        for (i, c) in cards.iter().enumerate() {
            t[c[0] as usize * 52 + c[1] as usize] = i as u16;
            t[c[1] as usize * 52 + c[0] as usize] = i as u16;
        }
        t
    };
    let ix = [index(&ps[0].0), index(&ps[1].0)];
    let players: Vec<Player> = (0..2)
        .map(|p| {
            let (cards, weight) = ps[p].clone();
            let at = |t: &Vec<u16>, a: Card, b: Card| t[a as usize * 52 + b as usize];
            Player {
                mask: cards.iter().map(|c| 1u64 << c[0] | 1u64 << c[1]).collect(),
                same: cards.iter().map(|c| at(&ix[1 - p], c[0], c[1])).collect(),
                swaps: (0..6)
                    .map(|s| cards.iter().map(|c| at(&ix[p], swap_suit(c[0], s), swap_suit(c[1], s))).collect())
                    .collect(),
                cards,
                weight,
            }
        })
        .collect();
    let mut players: [Player; 2] = players.try_into().ok().unwrap();
    let compatible = players[0].mask.iter().any(|a| players[1].mask.iter().any(|b| a & b == 0));
    if !compatible {
        return Err("このボードでは両者のハンドが成立しません".into());
    }
    // 対称なスートの組: ボードもレンジも、入れ替えて変わらないもの
    let same_range = |s: usize| {
        players.iter().all(|p| p.swaps[s].iter().zip(&p.weight).all(|(&k, w)| k != NONE && (p.weight[k as usize] - w).abs() < 1e-4))
    };
    let root_sym: Vec<(u8, u8)> = PAIRS
        .iter()
        .enumerate()
        .filter(|&(i, &(a, b))| suit_ranks(mask, a) == suit_ranks(mask, b) && same_range(i))
        .map(|(_, &x)| x)
        .collect();
    // 代表の結果を対称なカードに使い回せるのは、両者の戦略が完全に対称な時だけ。
    // 丸め誤差から崩れると計算誤差を実際より小さく報告するため、重みも後悔値も組の中で揃える
    if !root_sym.is_empty() {
        for p in &mut players {
            let o = Orbit::new(p, &root_sym);
            o.even(&mut p.weight);
        }
    }
    let players = players;
    let mut orbits: HashMap<Vec<(u8, u8)>, Arc<[Orbit; 2]>> = HashMap::new();
    let mut orbit = |s: &Vec<(u8, u8)>| (!s.is_empty()).then(|| orbits.entry(s.clone()).or_insert_with(|| Arc::new([0, 1].map(|p: usize| Orbit::new(&players[p], s)))).clone());
    let mut levels: Vec<Vec<Board>> = vec![vec![Board { mask, orbit: orbit(&root_sym), deals: vec![], order: Default::default(), rank: OnceLock::new(), feel: OnceLock::new() }]];
    let mut sym = vec![root_sym]; // 盤面ごとの対称性 (祖先すべてで成り立つもの)
    for _ in board.len()..5 {
        let cur = levels.last_mut().unwrap();
        let (mut next, mut next_sym) = (vec![], vec![]);
        for (b, sy) in cur.iter_mut().zip(&sym) {
            for c in 0..52u8 {
                if b.mask >> c & 1 == 1 {
                    continue;
                }
                let s = c % 4;
                // 自分より若い対称スートがあれば、それが代表
                let rep = sy.iter().filter(|x| x.1 == s).map(|x| x.0).min();
                if let Some(r) = rep {
                    let rc = c - s + r;
                    let swap = PAIRS.iter().position(|&x| x == (r, s)).unwrap();
                    b.deals.iter_mut().find(|d| d.card == rc).unwrap().iso.push((c, swap));
                } else {
                    b.deals.push(Deal { card: c, child: next.len(), iso: vec![] });
                    let left: Vec<_> = sy.iter().copied().filter(|x| x.0 != s && x.1 != s).collect();
                    next.push(Board { mask: b.mask | 1 << c, orbit: orbit(&left), deals: vec![], order: Default::default(), rank: OnceLock::new(), feel: OnceLock::new() });
                    next_sym.push(left);
                }
            }
        }
        levels.push(next);
        sym = next_sym;
    }
    if with_order {
        levels.last_mut().unwrap().par_iter_mut().for_each(|b| b.order = [0, 1].map(|p: usize| ranked(&players[p], b.mask)));
    }
    Ok(Layout { players, levels })
}

/// 必要メモリ (バイト) の見積もり
pub fn estimate_bytes(ranges: [&[f32]; 2], board: &[Card], cfg: &TreeConfig) -> Result<u64, String> {
    let l = layout([expand(ranges[0], board)?, expand(ranges[1], board)?], board, false)?;
    let n = [l.players[0].cards.len(), l.players[1].cards.len()];
    let t = Tree::build(cfg, board.len() - 3, n)?;
    Ok(l.levels.iter().enumerate().map(|(i, b)| b.len() as u64 * (t.level_size[i] as u64 * 4 + t.level_nodes[i] as u64 * 8)).sum())
}

/// 解いた局面の条件と、そこからの手順。ソルバーで同じ局面を開き直すために記録に残す
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Spot {
    /// 両者のハンドごとの重み。全 1326 通りを 12 ビットずつ、2 文字で表す
    pub hands: [String; 2],
    pub board: Vec<Card>,
    pub config: TreeConfig,
    pub path: Vec<Step>,
}

const DIGITS: &[u8; 64] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz-_";
fn pairs() -> impl Iterator<Item = [Card; 2]> {
    (0..52u8).flat_map(|a| (0..a).map(move |b| [a, b]))
}

impl Spot {
    pub fn new(g: &Game, path: &[Step]) -> Spot {
        let hands = [0, 1].map(|p| g.players[p].cards.iter().copied().zip(g.players[p].weight.iter().copied()).collect());
        Self::from(&hands, &g.board, &g.tree.cfg, path)
    }

    pub fn from(hands: &[Hands; 2], board: &[Card], cfg: &TreeConfig, path: &[Step]) -> Spot {
        let hands = [0, 1].map(|p| {
            let top = hands[p].iter().map(|x| x.1).fold(1e-9, f32::max);
            let w: std::collections::HashMap<[Card; 2], f32> = hands[p].iter().map(|(c, w)| ([c[0].max(c[1]), c[0].min(c[1])], w / top)).collect();
            // 0 に丸めて消えるハンドが出ないよう、持っているハンドは最低 1 にする
            pairs()
                .flat_map(|c| {
                    let k = w.get(&c).map_or(0, |w| ((w * 4095.0).round() as usize).clamp(1, 4095));
                    [DIGITS[k / 64] as char, DIGITS[k % 64] as char]
                })
                .collect()
        });
        Spot { hands, board: board.to_vec(), config: cfg.clone(), path: path.to_vec() }
    }

    /// 同じ局面をもう一度用意する
    pub fn open(&self) -> Result<Game, String> {
        let bad = || String::from("この局面の記録を読めません");
        let c = &self.config;
        if !(3..=5).contains(&self.board.len()) || c.start.as_ref().is_some_and(|s| !s.0.fits(self.board.len() - 3)) || !(c.pot > 0.0 && c.stack > 0.0) {
            return Err(bad());
        }
        let digit = |c: u8| DIGITS.iter().position(|d| *d == c);
        let mut hands: [Hands; 2] = Default::default();
        for (h, s) in hands.iter_mut().zip(&self.hands) {
            if s.len() != 2 * 1326 {
                return Err(bad());
            }
            for (c, k) in pairs().zip(s.as_bytes().chunks(2)) {
                let k = digit(k[0]).zip(digit(k[1])).map(|(a, b)| a * 64 + b).ok_or_else(bad)?;
                if k > 0 && !c.iter().any(|x| self.board.contains(x)) {
                    h.push((c, k as f32 / 4095.0));
                }
            }
        }
        Game::from_hands(hands, &self.board, c)
    }
}

impl Game {
    pub fn new(ranges: [&[f32]; 2], board: &[Card], cfg: &TreeConfig) -> Result<Game, String> {
        Self::from_hands([expand(ranges[0], board)?, expand(ranges[1], board)?], board, cfg)
    }

    pub fn from_hands(hands: [Hands; 2], board: &[Card], cfg: &TreeConfig) -> Result<Game, String> {
        let l = layout(hands, board, true)?;
        let n = [l.players[0].cards.len(), l.players[1].cards.len()];
        let tree = Tree::build(cfg, board.len() - 3, n)?;
        let mut store = vec![];
        for (i, b) in l.levels.iter().enumerate() {
            let (a, k) = (tree.level_size[i] * b.len(), tree.level_nodes[i] * b.len());
            store.push(Store {
                regret: try_zeroed(a)?,
                strat: try_zeroed(a)?,
                regret_scale: vec![0.0; k],
                strat_scale: vec![0.0; k],
            });
        }
        let pays = tree.nodes.par_iter().map(|n| pay_table(&tree.cfg, n)).collect();
        let most = l.levels.iter().flatten().map(|b| b.deals.len()).max().unwrap_or(0);
        let fast = Fast::new(&tree, &l.players, most);
        Ok(Game { tree, board: board.to_vec(), players: l.players, levels: l.levels, store, pays, fast, iterations: 0, part: [1; 2] })
    }

    /// 戦略の表が占めるメモリ (バイト)
    pub fn bytes(&self) -> usize {
        self.store.iter().map(|s| s.regret.len() * 4).sum()
    }

    /// 1 反復 (両プレイヤーを交互に更新)
    pub fn step(&mut self) {
        // 一部のカードだけを通る時、先のストリートは通った回数で数える
        let every = [1, self.part[0], self.part[0] * self.part[1]];
        let d = every.map(|k| {
            let n = self.iterations / k as u32;
            let a = (n as f32 - 1.0).max(0.0).powf(1.5);
            // 平均戦略は、後の回ほど重くする (初期の粗い戦略はすぐ薄まる)。
            // neg を 0.5 より小さくすると序盤は速いが、200 回を超えてから誤差が急に戻る局面がある
            let g = n as f32;
            Disc { pos: a / (a + 1.0), neg: 0.5, strat: (g / (g + 1.0)).powi(5) }
        });
        for p in 0..2 {
            let ptr = Shared(self.store.as_mut_ptr());
            self.sweep(&ptr, p, Task::Learn(d));
        }
        self.iterations += 1;
    }

    fn value(&self, p: usize, mode: Mode) -> f32 {
        let me = &self.players[p];
        let mut out = vec![0.0; me.cards.len()];
        // 検算に使うので、速い版は通さない
        self.walk(0, 0, p, &self.players[1 - p].weight, &mut out, mode);
        let all = self.compat(p, &self.players[1 - p].weight);
        let num: f64 = out.iter().zip(&me.weight).map(|(a, b)| *a as f64 * *b as f64).sum();
        let den: f64 = all.iter().zip(&me.weight).map(|(a, b)| *a as f64 * *b as f64).sum();
        (num / den) as f32
    }

    /// (可搾取量 [bb/ハンド], OOP の EV, IP の EV)。可搾取量は両者の平均
    pub fn exploitability(&self) -> (f32, f32, f32) {
        let r = [0, 1].map(|p: usize| {
            let me = &self.players[p];
            let out = self.sweep(&self.read_only(), p, Task::Check);
            let all = self.compat(p, &self.players[1 - p].weight);
            let sum = |v: &[f32]| v.iter().zip(&me.weight).map(|(a, b)| *a as f64 * *b as f64).sum::<f64>();
            let den = sum(&all);
            let (ev, br) = out.split_at(me.cards.len());
            [(sum(ev) / den) as f32, (sum(br) / den) as f32]
        });
        (((r[0][1] - r[0][0]) + (r[1][1] - r[1][0])) / 2.0, r[0][0], r[1][0])
    }

    /// exploitability と同じ値を、基準の walk で 1 つずつ求める (遅い。検算用)
    pub fn exploitability_reference(&self) -> (f32, f32, f32) {
        let ev = [self.value(0, Mode::Average), self.value(1, Mode::Average)];
        let br = [self.value(0, Mode::BestResponse), self.value(1, Mode::BestResponse)];
        (((br[0] - ev[0]) + (br[1] - ev[1])) / 2.0, ev[0], ev[1])
    }

    /// Task::Check では書き込まないので、共有の参照から作ってよい
    fn read_only(&self) -> Shared {
        Shared(self.store.as_ptr() as *mut Store)
    }

    fn eval(&self, ni: usize, bi: usize, p: usize, reach: &[f32], out: &mut [f32], mode: Mode) {
        if mode == Mode::Average && self.fast.covers(ni) {
            return self.average_from(ni, bi, p, reach, out);
        }
        self.walk(ni, bi, p, reach, out, mode);
    }

    /// 相手レンジのうち自分のハンドと両立する重みの合計
    fn compat(&self, p: usize, reach: &[f32]) -> Vec<f32> {
        let mut out = vec![0.0; self.players[p].cards.len()];
        self.fold_value(p, reach, 1.0, 0, &mut out);
        out
    }

    fn fold_value(&self, p: usize, reach: &[f32], pay: f32, board: u64, out: &mut [f32]) {
        let (me, op) = (&self.players[p], &self.players[1 - p]);
        let mut sum = 0.0f64;
        let mut by = [0.0f64; 52];
        for (c, &r) in op.cards.iter().zip(reach) {
            let r = r as f64;
            sum += r;
            by[c[0] as usize] += r;
            by[c[1] as usize] += r;
        }
        for (h, o) in out.iter_mut().enumerate() {
            if me.mask[h] & board != 0 {
                *o = 0.0;
                continue;
            }
            let c = me.cards[h];
            let same = if me.same[h] == NONE { 0.0 } else { reach[me.same[h] as usize] as f64 };
            *o = pay * (sum - by[c[0] as usize] - by[c[1] as usize] + same).max(0.0) as f32;
        }
    }

    /// 強さの順に 1 回なめて、勝ち・負け・引き分けの重みを同時に数える
    fn showdown_value(&self, p: usize, reach: &[f32], pay: Pay, order: &[Vec<Ranked>; 2], out: &mut [f32]) {
        let me = &self.players[p];
        let (mine, theirs) = (&order[p], &order[1 - p]);
        assert!(reach.len() == self.players[1 - p].cards.len() && out.len() == me.cards.len());
        out.fill(0.0);
        // 添字を 63 で切ることで、範囲の検査を省く (カードは 0〜51)
        let at = |c: u8| (c & 63) as usize;
        // 安全性: Ranked::h は作る時に、それぞれのレンジの添字から取っている (上の assert で長さも確認済み)
        let weight = |x: &Ranked| unsafe { *reach.get_unchecked(x.h as usize) as f64 };
        let mut all = [0.0f64; 64];
        let mut total = 0.0f64;
        for x in theirs {
            let r = weight(x);
            total += r;
            all[at(x.c[0])] += r;
            all[at(x.c[1])] += r;
        }
        if total <= 0.0 {
            return;
        }
        let (win, lose, tie) = (pay.win as f64, pay.lose as f64, pay.tie as f64);
        // less = 自分より弱い相手、upto = 自分以下の相手
        let (mut less, mut upto) = ([0.0f64; 64], [0.0f64; 64]);
        let (mut sl, mut su, mut i, mut j) = (0.0f64, 0.0f64, 0, 0);
        for x in mine {
            while i < theirs.len() && theirs[i].s < x.s {
                let r = weight(&theirs[i]);
                sl += r;
                less[at(theirs[i].c[0])] += r;
                less[at(theirs[i].c[1])] += r;
                i += 1;
            }
            while j < theirs.len() && theirs[j].s <= x.s {
                let r = weight(&theirs[j]);
                su += r;
                upto[at(theirs[j].c[0])] += r;
                upto[at(theirs[j].c[1])] += r;
                j += 1;
            }
            let (a, b) = (at(x.c[0]), at(x.c[1]));
            let w = sl - less[a] - less[b];
            let l = (total - su) - (all[a] - upto[a]) - (all[b] - upto[b]);
            let mut v = win * w + lose * l;
            if tie != 0.0 {
                let same = me.same[x.h as usize];
                let same = if same == NONE { 0.0 } else { reach[same as usize] as f64 };
                v += tie * ((su - sl) - (upto[a] - less[a]) - (upto[b] - less[b]) + same);
            }
            unsafe { *out.get_unchecked_mut(x.h as usize) = v as f32 };
        }
    }

    /// 平均戦略 (action * n + hand)
    fn average(st: &Store, base: usize, na: usize, n: usize, out: &mut [f32]) {
        let s = &st.strat[base..base + na * n];
        normalize(s.iter().map(|&x| x as f32), na, n, out);
    }

    fn deal_reach(op: &Player, reach: &[f32], card: Card) -> Vec<f32> {
        op.cards.iter().zip(reach).map(|(c, &r)| if c[0] == card || c[1] == card { 0.0 } else { r }).collect()
    }

    /// 平均戦略のもとでの、プレイヤー p の反実仮想値を out に書く。速い版 (fast.rs) の検算の基準でもある
    fn walk(&self, ni: usize, bi: usize, p: usize, reach: &[f32], out: &mut [f32], mode: Mode) {
        let node = &self.tree.nodes[ni];
        let lvl = node.level;
        let board = &self.levels[lvl][bi];
        match &node.kind {
            Kind::Fold { winner } => {
                let pay = if *winner == p { self.pays[ni][p].win } else { self.pays[ni][p].sunk };
                self.fold_value(p, reach, pay, board.mask, out);
            }
            Kind::Showdown => self.showdown_value(p, reach, self.pays[ni][p], &board.order, out),
            Kind::Chance { child } => {
                let me = &self.players[p];
                let op = &self.players[1 - p];
                let run = |d: &Deal| -> Vec<f32> {
                    let mut v = vec![0.0; out.len()];
                    if reach.iter().any(|&x| x > 0.0) {
                        let r = Self::deal_reach(op, reach, d.card);
                        self.walk(*child, d.child, p, &r, &mut v, mode);
                    }
                    v
                };
                let vs: Vec<Vec<f32>> = if lvl <= 1 { board.deals.par_iter().map(run).collect() } else { board.deals.iter().map(run).collect() };
                out.fill(0.0);
                for (d, v) in board.deals.iter().zip(&vs) {
                    for (o, x) in out.iter_mut().zip(v) {
                        *o += x;
                    }
                    for &(_, s) in &d.iso {
                        for (o, &k) in out.iter_mut().zip(&me.swaps[s]) {
                            // 盤面と重なるハンドはレンジに無いので k は必ず有効
                            *o += v[k as usize];
                        }
                    }
                }
                let f = 1.0 / (52 - 4 - board.mask.count_ones()) as f32;
                out.iter_mut().for_each(|x| *x *= f);
            }
            Kind::Action { player, actions, children, offset, .. } => {
                let na = actions.len();
                let n = self.players[*player].cards.len();
                let mut sigma = vec![0.0f32; na * n];
                Self::average(&self.store[lvl], bi * self.tree.level_size[lvl] + offset, na, n, &mut sigma);
                if *player != p {
                    if let Mode::Exploit(t) = &mode {
                        self.bend_all(t, ni, actions, *player, board, &mut sigma);
                    }
                    out.fill(0.0);
                    let mut r = vec![0.0; n];
                    let mut v = vec![0.0; out.len()];
                    for a in 0..na {
                        for ((x, &s), &q) in r.iter_mut().zip(&sigma[a * n..]).zip(reach) {
                            *x = s * q;
                        }
                        self.walk(children[a], bi, p, &r, &mut v, mode);
                        for (o, x) in out.iter_mut().zip(&v) {
                            *o += x;
                        }
                    }
                    return;
                }
                let mut vals = vec![0.0f32; na * n];
                for a in 0..na {
                    self.walk(children[a], bi, p, reach, &mut vals[a * n..(a + 1) * n], mode);
                }
                if matches!(mode, Mode::BestResponse | Mode::Exploit(_)) {
                    out.copy_from_slice(&vals[..n]);
                    for a in 1..na {
                        for (o, &x) in out.iter_mut().zip(&vals[a * n..]) {
                            *o = o.max(x);
                        }
                    }
                    return;
                }
                out.fill(0.0);
                for a in 0..na {
                    for ((o, &x), &s) in out.iter_mut().zip(&vals[a * n..]).zip(&sigma[a * n..]) {
                        *o += x * s;
                    }
                }
            }
        }
    }

    /// 手順 path の先の局面から始め、そこで street の合計額 to を選べるようにするための設定
    pub fn start_at(&self, path: &[Step], to: f32) -> Result<(St, f32), String> {
        let n = &self.tree.nodes[self.locate(path, None)?.ni];
        Ok((n.st.ok_or("ここでは上げられません")?, n.street_start + to))
    }

    /// ルートからの手順をたどる。habit があれば、その側は癖のある打ち方をしてきたとみなす
    fn locate(&self, path: &[Step], habit: Option<(usize, &Traits)>) -> Result<Place, String> {
        let (mut ni, mut bi) = (0, 0);
        let mut reach = [self.players[0].weight.clone(), self.players[1].weight.clone()];
        let mut shown = self.board.clone();
        // 代表スート → 表示スート
        let mut suit = [0u8, 1, 2, 3];
        for st in path {
            let node = &self.tree.nodes[ni];
            match (&node.kind, st) {
                (Kind::Action { player, actions, children, offset, .. }, Step::Action(a)) => {
                    let a = *a;
                    if a >= actions.len() {
                        return Err("存在しないアクションです".into());
                    }
                    let n = self.players[*player].cards.len();
                    let mut s = vec![0.0; n * actions.len()];
                    Self::average(&self.store[node.level], bi * self.tree.level_size[node.level] + offset, actions.len(), n, &mut s);
                    if let Some((q, t)) = habit.filter(|x| x.0 == *player) {
                        self.bend_all(t, ni, actions, q, &self.levels[node.level][bi], &mut s);
                    }
                    for (r, x) in reach[*player].iter_mut().zip(&s[a * n..]) {
                        *r *= x;
                    }
                    ni = children[a];
                }
                (Kind::Chance { child }, Step::Card(c)) => {
                    let inv = (0..4u8).find(|&s| suit[s as usize] == c % 4).unwrap();
                    let cc = c - c % 4 + inv;
                    let b = &self.levels[node.level][bi];
                    let d = b
                        .deals
                        .iter()
                        .find(|d| d.card == cc || d.iso.iter().any(|x| x.0 == cc))
                        .ok_or("そのカードは配れません")?;
                    if let Some(&(_, s)) = d.iso.iter().find(|x| x.0 == cc) {
                        let (x, y) = PAIRS[s];
                        suit.swap(x as usize, y as usize);
                    }
                    for p in 0..2 {
                        reach[p] = Self::deal_reach(&self.players[p], &reach[p], d.card);
                    }
                    shown.push(*c);
                    bi = d.child;
                    ni = *child;
                }
                _ => return Err("手順が正しくありません".into()),
            }
        }
        Ok(Place { ni, bi, reach, shown, suit })
    }

    /// 相手が癖のある打ち方をする時の、各アクションの EV (以後は自分が最善に打つ前提)
    pub fn exploit(&self, path: &[Step], traits: &Traits, cards: [Card; 2]) -> Result<Vec<f32>, String> {
        let all = self.exploit_all(path, traits)?;
        all.into_iter().find(|h| h.cards == cards || h.cards == [cards[1], cards[0]]).map(|h| h.ev).ok_or("このハンドはレンジにないか、相手のレンジがありません".into())
    }

    /// 同じ計算を、今動く側の全部の手について返す
    pub fn exploit_all(&self, path: &[Step], traits: &Traits) -> Result<Vec<Bent>, String> {
        let root = self.locate(path, None)?;
        let node = &self.tree.nodes[root.ni];
        let Kind::Action { player, children, .. } = &node.kind else { return Err("判断の場面ではありません".into()) };
        let p = *player;
        let at = self.locate(path, Some((1 - p, traits)))?;
        let board = self.levels[node.level][at.bi].mask;
        let opp = &at.reach[1 - p];
        let den = self.compat(p, opp);
        let n = self.players[p].cards.len();
        let evs: Vec<Vec<f32>> = children
            .iter()
            .map(|&c| {
                let mut v = vec![0.0; n];
                self.eval(c, at.bi, p, opp, &mut v, Mode::Exploit(*traits));
                v
            })
            .collect();
        let sunk = self.pays[at.ni][p].sunk;
        Ok((0..n)
            .filter(|&h| den[h] > 1e-9 && self.players[p].mask[h] & board == 0)
            .map(|h| Bent {
                cards: self.players[p].cards[h].map(|c| c - c % 4 + at.suit[(c % 4) as usize]),
                weight: at.reach[p][h] * den[h],
                ev: evs.iter().map(|v| v[h] / den[h] - sunk).collect(),
            })
            .collect())
    }

    /// コールする額が、それを除いたポットの何倍か
    fn price(&self, ni: usize, player: usize) -> f32 {
        let c = &self.tree.nodes[ni].commit;
        let call = c[1 - player] - c[player];
        call / (self.tree.cfg.pot + c[0] + c[1] - call)
    }

    fn feels<'a>(&self, board: &'a Board) -> &'a [Vec<f32>; 2] {
        let rank = self.ranks(board);
        board.feel.get_or_init(|| [0, 1].map(|p: usize| rank[p].iter().zip(&self.players[p].mask).map(|(r, h)| if h & board.mask == 0 { feel(*r, *h, board.mask) } else { *r }).collect()))
    }

    fn bend_all(&self, t: &Traits, ni: usize, actions: &[Action], player: usize, board: &Board, sigma: &mut [f32]) {
        let moves: Vec<Move> = actions
            .iter()
            .map(|a| match a {
                Action::Fold => Move::Fold,
                Action::Check | Action::Call => Move::Passive,
                _ => Move::Aggressive,
            })
            .collect();
        let rank = &self.ranks(board)[player];
        let seen = if t.habit.is_some() { &self.feels(board)[player] } else { rank };
        let scene = Setting::post(board.mask.count_ones() as usize - 2, self.price(ni, player), self.tree.nodes[ni].st.map_or(Lead::Open, |s| s.lead()), false);
        let n = rank.len();
        let mut p = vec![0.0; moves.len()];
        for h in 0..n {
            (0..p.len()).for_each(|a| p[a] = sigma[a * n + h]);
            bend(t, &scene, &moves, &mut p, Sight { rank: rank[h], feel: seen[h] });
            (0..p.len()).for_each(|a| sigma[a * n + h] = p[a]);
        }
    }

    fn ranks<'a>(&self, board: &'a Board) -> &'a [Vec<f32>; 2] {
        board.rank.get_or_init(|| {
            let v = [0, 1].map(|p: usize| self.players[p].mask.iter().map(|h| if h & board.mask == 0 { evaluate(h | board.mask) } else { 0 }).collect::<Vec<u32>>());
            let mut all: Vec<u32> = v.iter().flatten().copied().filter(|x| *x > 0).collect();
            all.sort_unstable();
            let n = all.len().max(1) as f32;
            v.map(|p| p.iter().map(|x| (all.partition_point(|y| y < x) + all.partition_point(|y| y <= x)) as f32 / (2.0 * n)).collect())
        })
    }

    /// ルートからの手順をたどり、そのノードの戦略・EV・エクイティを返す
    pub fn query(&self, path: &[Step]) -> Result<NodeInfo, String> {
        let Place { ni, bi, reach, shown, suit } = self.locate(path, None)?;
        let show = |c: Card| c - c % 4 + suit[(c % 4) as usize];
        let node = &self.tree.nodes[ni];
        let board = &self.levels[node.level][bi];
        let (kind, player, actions) = match &node.kind {
            Kind::Action { player, actions, .. } => ("action", *player, actions.clone()),
            Kind::Chance { .. } => ("chance", 0, vec![]),
            Kind::Fold { winner } => ("fold", *winner, vec![]),
            Kind::Showdown => ("showdown", 0, vec![]),
        };
        let eq = self.equity(board.mask, &reach);
        let rank = self.ranks(board);
        let mut hands: [Vec<HandInfo>; 2] = Default::default();
        for p in 0..2 {
            let me = &self.players[p];
            let n = me.cards.len();
            let den = self.compat(p, &reach[1 - p]);
            let mut total = vec![0.0; n];
            let (mut sigma, mut vals) = (vec![], vec![]);
            match &node.kind {
                Kind::Action { player, actions, children, offset, .. } if *player == p => {
                    let na = actions.len();
                    sigma = vec![0.0; n * na];
                    vals = vec![0.0; n * na];
                    Self::average(&self.store[node.level], bi * self.tree.level_size[node.level] + offset, na, n, &mut sigma);
                    for a in 0..na {
                        self.eval(children[a], bi, p, &reach[1 - p], &mut vals[a * n..(a + 1) * n], Mode::Average);
                    }
                    for (i, x) in vals.iter().enumerate() {
                        total[i % n] += x * sigma[i];
                    }
                }
                _ => self.eval(ni, bi, p, &reach[1 - p], &mut total, Mode::Average),
            }
            for h in 0..n {
                if me.mask[h] & board.mask != 0 {
                    continue;
                }
                // ここまでの投資は埋没費用として扱う (フォールドの EV = 0)
                let ev = |v: f32| if den[h] > 1e-9 { v / den[h] - self.pays[ni][p].sunk } else { 0.0 };
                hands[p].push(HandInfo {
                    cards: me.cards[h].map(show),
                    weight: reach[p][h],
                    matchups: den[h],
                    ev: ev(total[h]),
                    equity: eq[p][h],
                    strength: rank[p][h],
                    strategy: sigma.iter().skip(h).step_by(n).copied().collect(),
                    action_ev: vals.iter().skip(h).step_by(n).map(|&v| ev(v)).collect(),
                });
            }
        }
        let used = shown.iter().fold(0u64, |m, &c| m | 1 << c);
        Ok(NodeInfo {
            kind,
            pot: self.tree.cfg.pot + node.commit[0] + node.commit[1],
            stacks: [self.tree.cfg.stack - node.commit[0], self.tree.cfg.stack - node.commit[1]],
            street_bets: node.commit.map(|c| c - node.street_start),
            player,
            actions,
            deals: if kind == "chance" { (0..52).filter(|c| used >> c & 1 == 0).collect() } else { vec![] },
            board: shown,
            hands,
        })
    }

    /// 残りのボードを総当たりしたエクイティ
    fn equity(&self, mask: u64, reach: &[Vec<f32>; 2]) -> [Vec<f32>; 2] {
        let mut boards = vec![mask];
        for _ in mask.count_ones()..5 {
            boards = boards
                .iter()
                .flat_map(|&m| {
                    let from = if m == mask { 0 } else { 64 - (m & !mask).leading_zeros() };
                    (from..52).filter(move |c| m >> c & 1 == 0).map(move |c| m | 1 << c)
                })
                .collect();
        }
        let n = [reach[0].len(), reach[1].len()];
        let zero = || [vec![0.0f32; n[0]], vec![0.0f32; n[1]], vec![0.0; n[0]], vec![0.0; n[1]]];
        let r = boards
            .par_iter()
            .fold(zero, |mut acc, &m| {
                let order = [0, 1].map(|p: usize| ranked(&self.players[p], m));
                for p in 0..2 {
                    let op: Vec<f32> =
                        self.players[1 - p].mask.iter().zip(&reach[1 - p]).map(|(h, &r)| if h & m == 0 { r } else { 0.0 }).collect();
                    let mut v = vec![0.0; n[p]];
                    self.showdown_value(p, &op, Pay { win: 1.0, lose: 0.0, tie: 0.5, sunk: 0.0 }, &order, &mut v);
                    acc[p].iter_mut().zip(&v).for_each(|(a, b)| *a += b);
                    self.fold_value(p, &op, 1.0, m, &mut v);
                    acc[p + 2].iter_mut().zip(&v).for_each(|(a, b)| *a += b);
                }
                acc
            })
            .reduce(zero, |mut a, b| {
                for (x, y) in a.iter_mut().zip(&b) {
                    x.iter_mut().zip(y).for_each(|(p, q)| *p += q);
                }
                a
            });
        [0, 1].map(|p: usize| r[p].iter().zip(&r[p + 2]).map(|(a, b)| if *b > 1e-9 { a / b } else { 0.0 }).collect())
    }
}

pub(crate) fn pay_table(c: &TreeConfig, node: &Node) -> [Pay; 2] {
    let x = node.commit[0].min(node.commit[1]);
    let pot = c.pot + 2.0 * x;
    let rake = (pot * c.rake).min(c.rake_cap);
    [0, 1].map(|p: usize| {
        let me = node.commit[p];
        let Some(z) = &c.icm else {
            return Pay { win: pot - rake - x, lose: -me.min(x), tie: (pot - rake) / 2.0 - x, sunk: -me };
        };
        // 最終スタックを賞金価値に換算し、ルートでの価値との差を損益とする
        let u = |a: f32, b: f32| {
            let mut s = vec![a.max(0.0), b.max(0.0)];
            s.extend(&z.table);
            utility(Some(&z.icm), &s)[0]
        };
        let (s, o) = (z.stacks[p], z.stacks[1 - p]);
        // ルートの基準: ポットを半分ずつ分けた状態
        let base = u(s + c.pot / 2.0, o + c.pot / 2.0) - c.pot / 2.0;
        Pay {
            win: u(s - x + pot - rake, o - x) - base,
            lose: u(s - x, o - x + pot - rake) - base,
            tie: u(s - x + (pot - rake) / 2.0, o - x + (pot - rake) / 2.0) - base,
            sunk: u(s - me, o + pot - rake - me) - base,
        }
    })
}

fn try_zeroed<T: Clone + Default>(n: usize) -> Result<Vec<T>, String> {
    // 先に確保できるか試し、足りなければ落とさずにエラーを返す
    let mut probe: Vec<T> = Vec::new();
    probe.try_reserve_exact(n).map_err(|_| "メモリが足りません。ベットサイズやレンジを減らしてください".to_string())?;
    drop(probe);
    // 0 で埋まった領域を OS からもらう。自分で埋めると、広いレンジでは 0.1 秒ほどかかる
    Ok(vec![T::default(); n])
}

/// 列 (ハンド) ごとに合計 1 へ正規化。全部 0 なら均等
#[inline]
fn normalize(src: impl Iterator<Item = f32>, na: usize, n: usize, out: &mut [f32]) {
    for (o, x) in out.iter_mut().zip(src) {
        *o = x;
    }
    let mut sum = vec![0.0f32; n];
    for a in 0..na {
        for (s, x) in sum.iter_mut().zip(&out[a * n..]) {
            *s += x;
        }
    }
    let u = 1.0 / na as f32;
    for a in 0..na {
        for (x, &s) in out[a * n..(a + 1) * n].iter_mut().zip(&sum) {
            *x = if s > 0.0 { *x / s } else { u };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(pot: f32, stack: f32, bets: &[f32], raises: &[f32]) -> TreeConfig {
        let s = Sizes { bets: bets.to_vec(), raises: raises.to_vec(), allin: false };
        TreeConfig {
            pot,
            stack,
            streets: std::array::from_fn(|_| [s.clone(), s.clone()]),
            max_bets: 3,
            allin_threshold: 0.67,
            donk: true,
            aggressor: None,
            rake: 0.0,
            rake_cap: 0.0,
            icm: None,
            step: 0.0, start: None,
        }
    }

    fn range(f: impl Fn(&str) -> f32) -> Vec<f32> {
        (0..169).map(|c| f(&class_name(c))).collect()
    }

    fn wide() -> Vec<f32> {
        range(|s| {
            let b = s.as_bytes();
            let hi = |c: u8| b"TJQKA".contains(&c);
            if b.len() == 2 || (hi(b[0]) && hi(b[1])) || b[0] == b'A' && b[2] == b's' {
                1.0
            } else if b[2] == b's' {
                0.5
            } else {
                0.0
            }
        })
    }

    fn solve(ranges: [&[f32]; 2], board: &str, c: &TreeConfig, it: u32) -> Game {
        let mut g = Game::new(ranges, &parse_cards(board).unwrap(), c).unwrap();
        (0..it).for_each(|_| g.step());
        g
    }

    /// ストリートの途中から始めたゲームが、元のゲームの続きと同じ選択肢・同じ価値になること
    #[test]
    fn starting_midway_matches_the_full_game() {
        let r = wide();
        let c = cfg(10.0, 60.0, &[50.0], &[60.0]);
        let g = solve([&r, &r], "Ks8d4h7c2s", &c, 600);
        // OOP がベットした後の IP から始める
        let path = [Step::Action(1)];
        let full = g.query(&path).unwrap();
        let size = |i: &NodeInfo| i.actions.iter().map(|a| format!("{a:?}")).collect::<Vec<_>>();
        let Some(Action::Raise(to)) = full.actions.iter().find(|a| matches!(a, Action::Raise(_))).copied() else { panic!("{:?}", full.actions) };
        let sub = |to: f32| {
            let c = TreeConfig { start: Some(g.start_at(&path, to).unwrap()), ..c.clone() };
            let hands = [0, 1].map(|p| full.hands[p].iter().map(|h| (h.cards, h.weight)).collect::<Hands>());
            let mut s = Game::from_hands(hands, &parse_cards("Ks8d4h7c2s").unwrap(), &c).unwrap();
            (0..600).for_each(|_| s.step());
            s
        };
        let s = sub(to);
        let i = s.query(&[]).unwrap();
        assert_eq!((size(&i), i.pot, i.stacks, i.street_bets, i.player), (size(&full), full.pot, full.stacks, full.street_bets, full.player));
        let value = |i: &NodeInfo| {
            let h = &i.hands[i.player];
            h.iter().map(|h| h.weight * h.matchups * h.ev).sum::<f32>() / h.iter().map(|h| h.weight * h.matchups).sum::<f32>()
        };
        assert!((value(&i) - value(&full)).abs() < 0.1, "{} {}", value(&i), value(&full));
        assert!(s.exploitability().0 < 0.1, "{:?}", s.exploitability());
        // 別の額にすると、その額に入れ替わり、相手はその額に応じられる
        let s = sub(to + 7.0);
        let i = s.query(&[]).unwrap();
        assert_eq!(i.actions.len(), full.actions.len());
        let a = i.actions.iter().position(|a| matches!(a, Action::Raise(x) if (x - to - 7.0).abs() < 1e-3)).unwrap();
        let j = s.query(&[Step::Action(a)]).unwrap();
        assert!(j.player == 0 && j.actions.len() >= 2 && (j.street_bets[1] - to - 7.0).abs() < 1e-3);
    }

    /// 理論解のあるゲーム: ポットベット 1 回、IP は「必勝」か「必敗」だけのレンジ。
    /// OOP のコールは 1/2、IP のベットは バリュー:ブラフ = 2:1 になる。
    #[test]
    fn polarized_river_matches_theory() {
        // ボード 33322: AA は勝ち (AA > KK のフルハウス)、QQ は負け
        let oop = range(|s| (s == "KK") as u8 as f32);
        let ip = range(|s| (s == "AA" || s == "QQ") as u8 as f32);
        let mut c = cfg(10.0, 10.0, &[100.0], &[]);
        c.streets[2][0].bets.clear();
        let g = solve([&oop, &ip], "3c3d3h2c2d", &c, 2000);
        assert!(g.exploitability().0 < 0.01);
        let bet = g.query(&[Step::Action(0)]).unwrap();
        for h in &bet.hands[1] {
            let want = if h.cards[0] / 4 == 12 { 1.0 } else { 0.5 };
            assert!((h.strategy[1] - want).abs() < 0.03, "{:?}", h);
        }
        let call = g.query(&[Step::Action(0), Step::Action(1)]).unwrap();
        for h in &call.hands[0] {
            assert!((h.strategy[1] - 0.5).abs() < 0.03, "{:?}", h);
        }
        // IP の EV = バリュー半分 × (10 + 5) = 7.5
        assert!((g.exploitability().2 - 7.5).abs() < 0.05);
    }

    /// 勝者総取りの ICM はチップ期待値と同じ。賞金圧力があればコールは狭くなる
    #[test]
    fn icm_changes_calls_only_under_pressure() {
        let r = wide();
        let mut c = cfg(10.0, 20.0, &[100.0], &[]);
        let calls = |c: &TreeConfig| {
            let g = solve([&r, &r], "Kh7h2c5dTs", c, 400);
            let jam = g.query(&[Step::Action(0), Step::Action(1)]).unwrap();
            let w = |f: &dyn Fn(&HandInfo) -> f32| jam.hands[0].iter().map(|h| h.weight * f(h)).sum::<f32>();
            (w(&|h| h.strategy[1]) / w(&|_| 1.0), g.exploitability())
        };
        let (chip, _) = calls(&c);
        let prize = |payouts: Vec<f32>, table: Vec<f32>| Some(Prize { icm: crate::icm::Icm { payouts, others: 0, other_stack: 0.0 }, stacks: [20.0, 20.0], table });
        c.icm = prize(vec![1.0], vec![10.0]);
        let (wta, e) = calls(&c);
        assert!((wta - chip).abs() < 0.02, "{wta} {chip}");
        assert!((e.1 + e.2 - 10.0).abs() < 0.02);
        c.icm = prize(vec![0.5, 0.5], vec![3.0]);
        let (sat, e) = calls(&c);
        assert!(sat < chip - 0.08, "{sat} {chip}");
        assert!(e.0 < 0.05, "{}", e.0);
    }

    /// 降りない相手にはブラフが損、すぐ降りる相手にはブラフが得。癖のない相手なら均衡と同じ
    #[test]
    fn exploit_moves_in_the_right_direction() {
        let oop = range(|s| (s == "KK") as u8 as f32);
        let ip = range(|s| (s == "AA" || s == "QQ") as u8 as f32);
        let mut c = cfg(10.0, 10.0, &[100.0], &[]);
        c.streets[2][0].bets.clear();
        let g = solve([&oop, &ip], "3c3d3h2c2d", &c, 1000);
        let path = [Step::Action(0)];
        let qq = [43, 42];
        let gain = |t: Traits| {
            let v = g.exploit(&path, &t, qq).unwrap();
            v[1] - v[0]
        };
        assert!(gain(Traits::default()).abs() < 0.3);
        assert!(gain(Traits { sticky: 0.9, ..Default::default() }) < -2.0);
        assert!(gain(Traits { sticky: -0.8, ..Default::default() }) > 2.0);
        // 通常の局面でも、最善応答は均衡の値を下回らない
        let r = wide();
        let g = solve([&r, &r], "Kh7h2c5d", &cfg(10.0, 40.0, &[75.0], &[60.0]), 100);
        // 癖がなければ、表に出している EV と手ごとに一致する (最善応答なので、下回ることはない)
        let i = g.query(&[]).unwrap();
        let all = g.exploit_all(&[], &Traits::default()).unwrap();
        assert_eq!(all.len(), i.hands[i.player].iter().filter(|h| h.matchups > 1e-9).count());
        let (mut gap, mut sum) = (0.0, 0.0);
        for b in &all {
            let h = i.hands[i.player].iter().find(|h| h.cards == b.cards).unwrap();
            assert!((b.weight - h.weight * h.matchups).abs() <= 1e-4 * b.weight.max(1.0));
            for (x, y) in b.ev.iter().zip(&h.action_ev) {
                assert!(x - y > -0.02, "{x} {y}");
                gap += b.weight * (x - y).abs();
                sum += b.weight;
            }
        }
        assert!(gap / sum < 0.15, "{}", gap / sum);
        let eq = g.value(0, Mode::Average);
        for p in crate::persona::PERSONAS {
            assert!(g.value(0, Mode::Exploit(p.traits)) > eq - 0.01, "{}", p.id);
        }
    }

    #[test]
    fn showdown_matches_brute_force() {
        let (a, b) = (wide(), range(|_| 0.7));
        let g = Game::new([&a, &b], &parse_cards("Kh7h2c7dTs").unwrap(), &cfg(10.0, 50.0, &[50.0], &[])).unwrap();
        let bd = &g.levels[0][0];
        let pay = Pay { win: 7.0, lose: -3.0, tie: 1.5, sunk: 0.0 };
        for p in 0..2 {
            let (me, op) = (&g.players[p], &g.players[1 - p]);
            let mut out = vec![0.0; me.cards.len()];
            g.showdown_value(p, &op.weight, pay, &bd.order, &mut out);
            for h in 0..out.len() {
                let mut x = 0.0f64;
                for o in 0..op.mask.len() {
                    if me.mask[h] & op.mask[o] == 0 {
                        let (s, t) = (evaluate(me.mask[h] | bd.mask), evaluate(op.mask[o] | bd.mask));
                        x += op.weight[o] as f64 * if s > t { 7.0 } else if s < t { -3.0 } else { 1.5 };
                    }
                }
                assert!((x - out[h] as f64).abs() < 0.01, "{x} {}", out[h]);
            }
        }
    }

    /// カードの一部ずつを通る計算でも、全部を通る計算と同じ均衡に近づく
    #[test]
    fn partial_cards_reach_the_same_equilibrium() {
        let (a, b) = (range(|s| (s.len() == 2 || s == "AKs" || s == "QJs") as u8 as f32), range(|s| (s.len() == 2 || s == "AQo" || s == "T9s") as u8 as f32));
        for board in ["Kh7d2c", "9s8s4h"] {
            let c = cfg(10.0, 40.0, &[75.0], &[]);
            let full = solve([&a, &b], board, &c, 120);
            let mut part = Game::new([&a, &b], &parse_cards(board).unwrap(), &c).unwrap();
            part.part = [3, 3];
            (0..900).for_each(|_| part.step());
            let (x, y) = (full.exploitability(), part.exploitability());
            println!("{board} full {x:?} part {y:?}");
            assert!(x.0 < 0.1 && y.0 < 0.1 && (x.1 - y.1).abs() < 0.1, "{x:?} {y:?}");
        }
    }

    /// 速い計算が、単純な書き方の計算と同じ誤差と価値を出すこと。
    /// 全ストリート、レイズやオールインのある木、対称なボード、レーキ、カードの一部だけを通る場合を含む
    #[test]
    fn fast_path_matches_the_reference() {
        let (a, b) = (wide(), range(|s| if s.len() == 2 { 1.0 } else if s.ends_with('s') { 0.6 } else { 0.1 }));
        let narrow = range(|s| (s.len() == 2 || s == "AKs" || s == "QJs" || s == "76s") as u8 as f32);
        for (board, x, y, stack, part) in [
            ("Kh7h2c7dTs", &a, &b, 60.0, [1, 1]),
            ("3c3d3h2c2d", &b, &a, 12.0, [1, 1]),
            ("Kh7h2h5h", &a, &b, 45.0, [1, 1]),
            ("9c9d4s4h", &b, &a, 14.0, [2, 1]),
            ("Qs8d3d", &narrow, &narrow, 40.0, [1, 1]),
            ("9s8s4s", &narrow, &narrow, 9.0, [3, 3]),
        ] {
            let mut c = cfg(10.0, stack, &[40.0, 90.0], &[60.0]);
            (c.rake, c.rake_cap) = (0.05, 1.5);
            c.streets.iter_mut().flatten().for_each(|s| s.allin = stack < 20.0);
            let mut g = Game::new([x, y], &parse_cards(board).unwrap(), &c).unwrap();
            g.part = part;
            for it in [1, 7, 30] {
                while g.iterations < it {
                    g.step();
                }
                let (f, r) = (g.exploitability(), g.exploitability_reference());
                assert!((f.0 - r.0).abs() < 2e-4 && (f.1 - r.1).abs() < 2e-4 && (f.2 - r.2).abs() < 2e-4, "{board} {it} {f:?} {r:?}");
            }
            assert!(g.exploitability_reference().0 < 1.5, "{board} {:?}", g.exploitability_reference());
        }
    }

    /// AVX2 のある機械と無い機械で、累積値まで完全に同じになること
    #[test]
    fn plain_and_wide_instructions_agree() {
        let r = wide();
        let run = |plain: bool| {
            crate::simd::PLAIN.store(plain, std::sync::atomic::Ordering::Relaxed);
            let g = solve([&r, &r], "Kh7h2h5h", &cfg(10.0, 45.0, &[40.0, 90.0], &[60.0]), 25);
            let e = g.exploitability();
            crate::simd::PLAIN.store(false, std::sync::atomic::Ordering::Relaxed);
            (g, e)
        };
        let ((a, x), (b, y)) = (run(true), run(false));
        assert_eq!(x, y);
        assert!(a.store.iter().zip(&b.store).all(|(a, b)| a.regret == b.regret && a.strat == b.strat && a.regret_scale == b.regret_scale));
    }

    #[test]
    fn turn_converges_and_values_add_up() {
        let r = wide();
        let mut c = cfg(10.0, 45.0, &[33.0, 75.0], &[60.0]);
        let g = solve([&r, &r], "Kh7h2c5d", &c, 200);
        let (x, a, b) = g.exploitability();
        assert!(x < 0.03, "exploitability {x}");
        assert!((a + b - 10.0).abs() < 0.01, "{a} {b}");
        assert!(b > a, "ポジションのある側が有利なはず");
        c.rake = 0.05;
        c.rake_cap = 3.0;
        let g = solve([&r, &r], "Kh7h2c5d", &c, 200);
        let (x, a, b) = g.exploitability();
        assert!(x < 0.04 && a + b < 9.6 && a + b > 8.0, "{x} {a} {b}");
    }

    /// 反復を重ねても対称性が崩れないこと。崩れると計算誤差を小さく見誤り、EV の合計もポットからずれる
    #[test]
    fn symmetry_does_not_drift() {
        let r = wide();
        let g = solve([&r, &r], "Kh7h2h5h", &cfg(10.0, 45.0, &[75.0], &[60.0]), 1500);
        let (_, a, b) = g.exploitability();
        assert!((a + b - 10.0).abs() < 1e-3, "{a} {b}");
        let n = g.query(&[]).unwrap();
        for h in &n.hands[0] {
            let want = h.cards.map(|c| match c % 4 { 0 => c + 3, 3 => c - 3, _ => c });
            let o = n.hands[0].iter().find(|o| o.cards == want || o.cards == [want[1], want[0]]).unwrap();
            assert!(h.strategy.iter().zip(&o.strategy).all(|(x, y)| (x - y).abs() < 1e-4) && (h.ev - o.ev).abs() < 1e-3);
        }
    }

    /// スート対称の省略をしても、対称なカードの問い合わせ結果が一致すること
    #[test]
    fn suit_isomorphism_is_consistent() {
        let r = wide();
        let g = solve([&r, &r], "KhKd7h7d", &cfg(10.0, 30.0, &[75.0], &[]), 60);
        assert!(g.levels[1].len() < 48);
        let q = |c: &str| g.query(&[Step::Action(0), Step::Action(0), Step::Card(parse_card(c).unwrap())]).unwrap();
        let (x, y) = (q("2c"), q("2s"));
        assert_eq!(y.board[4], parse_card("2s").unwrap());
        let sw = |c: Card| match c % 4 { 0 => c + 3, 3 => c - 3, _ => c };
        for h in &x.hands[0] {
            let mut want = h.cards.map(sw);
            want.sort();
            let o = y.hands[0].iter().find(|o| { let mut k = o.cards; k.sort(); k == want }).unwrap();
            assert!((o.ev - h.ev).abs() < 1e-3 && (o.equity - h.equity).abs() < 1e-4);
        }
        // 対称性を使った値の合計がポットに一致 = 確率の重みが正しい
        let (_, a, b) = g.exploitability();
        assert!((a + b - 10.0).abs() < 0.01, "{a} {b}");
    }

    #[test]
    fn flop_isomorphism_counts() {
        let r = wide();
        let c = cfg(10.0, 30.0, &[75.0], &[]);
        for (b, total) in [("Kh7h2h", 49), ("Kh7h2c", 49), ("Kh7d2c", 49), ("7h7d7c", 49)] {
            let g = Game::new([&r, &r], &parse_cards(b).unwrap(), &c).unwrap();
            let count: usize = g.levels[0][0].deals.iter().map(|d| 1 + d.iso.len()).sum();
            assert_eq!(count, total);
            assert!(g.levels[1].iter().all(|t| t.deals.iter().map(|d| 1 + d.iso.len()).sum::<usize>() == 48));
        }
    }

    #[test]
    fn flop_converges() {
        let r = range(|s| if ["AA", "KK", "QQ", "JJ", "77", "AKs", "AKo", "AQs", "KQs", "QJs", "JTs", "T9s", "98s", "87s", "A5s"].contains(&s) { 1.0 } else { 0.0 });
        let g = solve([&r, &r], "KhTh4c", &cfg(6.0, 40.0, &[66.0], &[]), 150);
        let (x, a, b) = g.exploitability();
        assert!(x < 0.03, "{x}");
        assert!((a + b - 6.0).abs() < 0.01, "{a} {b}");
        let q = g.query(&[]).unwrap();
        let ev: f32 = q.hands[0].iter().map(|h| h.weight * h.matchups * h.ev).sum::<f32>() / q.hands[0].iter().map(|h| h.weight * h.matchups).sum::<f32>();
        assert!((ev - a).abs() < 0.01, "{ev} {a}");
    }

    #[test]
    fn bad_input_is_rejected() {
        let r = wide();
        let c = cfg(10.0, 30.0, &[75.0], &[]);
        assert!(Game::new([&r, &r], &[1, 1, 2], &c).is_err());
        assert!(Game::new([&vec![0.0; 169], &r], &[1, 5, 2], &c).is_err());
        assert!(Game::new([&r, &r], &[1, 5, 60], &c).is_err());
        let g = Game::new([&r, &r], &[1, 5, 9, 20], &c).unwrap();
        assert!(g.query(&[Step::Action(9)]).is_err() && g.query(&[Step::Card(3)]).is_err());
    }
}
