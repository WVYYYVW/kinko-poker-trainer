//! 3 人以上のポットの計算。今のストリートは手札を 1 組ずつ区別し、先のストリートは強さの近い手をまとめて解く。
//!
//! 1 回の学習では、まだ開いていないカードを偏らないように何通りか選び、その全部で全員の戦略を同時に直す。
//! 相手が 2 人以上いる時の勝率は、相手ごとの「自分より弱い割合」を掛け合わせて求める (相手どうしの札の重なりは無視する)。
//! 3 人以上のゲームでは、釣り合った打ち方が 1 つに決まるとは限らない。ここで求めるのは、そのうちの 1 つに近いもの。
use crate::cards::*;
use crate::explain::label;
use crate::game::{self, pay_table, Hands};
use crate::icm::{utility, Icm};
use crate::persona::{bend, feel, kind_of, Lead, Move as Habit, Setting, Sight, Traits};
use crate::simd::tuned;
use crate::tree::{self, TreeConfig};
use rayon::prelude::*;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

/// 卓の人数の上限
pub const MAX: usize = 6;
/// 先のストリートで手をまとめる組の数 (ターン = 平均の強さ × 伸びしろ、リバー = 強さ)
const TURN: (usize, usize) = (24, 5);
const RIVER: usize = 64;
const WIDE: &[f32] = &[0.08, 0.15, 0.22, 0.3];
/// まとめて数える本数
const K: usize = 8;
type Lane = [f32; K];
const NONE: u16 = u16::MAX;

/// ストリートの始まりに残っていた人
#[derive(Clone, Debug)]
pub struct Side {
    pub hands: Hands,
    /// これまでに出した額 (アンティを除く) と、残りの額
    pub put: f32,
    pub left: f32,
}

/// ストリートの途中から始める時の状態
#[derive(Clone, Copy, Debug)]
pub struct Mid {
    pub bet: [f32; MAX],
    pub acted: [bool; MAX],
    pub raises: u8,
    pub step: f32,
    pub next: usize,
    /// 最初に動く人が、決まった額の代わりに使う額
    pub own: Option<f32>,
}

#[derive(Clone, Debug)]
pub struct Table {
    /// 動く順
    pub sides: Vec<Side>,
    /// 降りた人が出した額と、アンティなど
    pub gone: Vec<f32>,
    pub dead: f32,
    pub rake: f32,
    pub rake_cap: f32,
    /// 賞金で計算する時の、降りた人の残りスタック
    pub icm: Option<(Icm, Vec<f32>)>,
    pub board: Vec<Card>,
    pub mid: Option<Mid>,
    /// 前のストリートで最後に攻めた人
    pub aggressor: Option<usize>,
}

/// どこまで細かく読むか
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    /// 今のストリートのベットとレイズの合計回数。多人数では重くなりすぎるので減らす
    pub raises: u8,
    /// 先のストリートでベットが起こる人数の上限 (次、その次)
    pub bets: [usize; 2],
    /// 先のストリートで、2 人の時のレイズを読むか
    pub later: bool,
}

/// 細かさの決め方。Within は、1 回の学習にかけてよい時間 (ミリ秒)
#[derive(Clone, Copy, Debug)]
pub enum Detail {
    Fixed(Shape),
    Within(f32),
}

#[derive(Clone, Copy, Debug)]
struct St {
    level: usize,
    base: [f32; MAX],
    bet: [f32; MAX],
    out: [bool; MAX],
    acted: [bool; MAX],
    raises: u8,
    step: f32,
    next: usize,
    /// 前のストリートと今のストリートで、最後に攻めた人
    prev: Option<usize>,
    aggr: Option<usize>,
}

pub type Act = (&'static str, f32);

enum Kind {
    Act { who: usize, acts: Vec<Act>, kids: Vec<usize>, at: usize },
    Deal { kid: usize },
    /// 番号は pays の位置
    End { pay: usize },
}

struct Node {
    kind: Kind,
    st: St,
    /// 降りた時の損益 (動く人だけ)
    sunk: f32,
    /// コールする額が、それを除いたポットの何倍か
    price: f32,
    lead: Lead,
}

/// 終わり方ごとの損益。席ごとに (全部負けた時, [(勝った時の上乗せ, 争う相手)])。
/// 2 つ目は、2 人の勝負で引き分けた時の価値から、勝ちと負けの真ん中を引いたもの (賞金で計算する時だけ 0 でない)
struct Pay(Vec<Option<(f32, Vec<(f32, [bool; MAX])>)>>, [f32; MAX]);

struct Tree {
    nodes: Vec<Node>,
    pays: Vec<Pay>,
    /// ストリートごとの、保存する値の数
    size: [usize; 3],
}

struct Build<'a> {
    t: &'a Table,
    shape: Shape,
    first: usize,
    n: Vec<usize>,
    tree: Tree,
    refs: Vec<f32>,
}

const LIMIT: usize = 60_000;

impl Build<'_> {
    fn pot(&self, st: &St) -> f32 {
        self.t.dead + self.t.gone.iter().sum::<f32>() + st.base.iter().sum::<f32>() + st.bet.iter().sum::<f32>()
    }

    /// 選べる行動と、選んだ後のこのストリートの合計額。今のストリートの額の決め方は、対戦の画面と同じ
    fn menu(&self, st: &St, i: usize) -> Vec<Act> {
        let n = self.t.sides.len();
        let top = st.bet.iter().copied().fold(0.0, f32::max);
        let most = |s: usize| self.t.sides[s].put + self.t.sides[s].left - st.base[s];
        let high = most(i).min((0..n).filter(|&o| o != i && !st.out[o]).map(most).fold(0.0, f32::max));
        let round = |x: f32| (x * 10.0).round() / 10.0;
        let facing = top > st.bet[i] + 1e-3;
        let mut v = if facing { vec![("fold", 0.0), ("call", top.min(most(i)))] } else { vec![("check", st.bet[i])] };
        let alive = (0..n).filter(|&s| !st.out[s]).count();
        // 上げ幅に足りないオールインだけでは、もう動いた人は上げ直せない
        let shut = st.acted[i] && top - st.bet[i] < st.step - 1e-3;
        let more = if st.level == 0 { st.raises < self.shape.raises } else { alive <= self.shape.bets[st.level - 1] && (st.raises == 0 || st.raises == 1 && alive == 2 && self.shape.later) };
        let own = self.t.mid.and_then(|m| m.own).filter(|_| st.level == 0 && self.tree.nodes.is_empty());
        if let Some(x) = own {
            v.push((if x >= most(i) - 1e-3 { "allin" } else if top > 0.0 { "raise" } else { "bet" }, x));
        } else if high > top + 0.05 && more && !shut {
            let part = if st.level == 0 { 0.5 } else { 0.66 };
            let to = if top > 0.0 { top + 0.6 * (self.pot(st) + top - st.bet[i]) } else { part * self.pot(st) };
            let to = round(to).max(top + st.step.max(1.0));
            v.push(if to >= 0.67 * high { ("allin", high) } else if top > 0.0 { ("raise", to) } else { ("bet", to) });
        }
        v
    }

    fn push(&mut self, kind: Kind, st: St) -> usize {
        self.tree.nodes.push(Node { kind, st, sunk: 0.0, price: 0.0, lead: Lead::Open });
        self.tree.nodes.len() - 1
    }

    /// 席 i の最後のスタックが s、ほかの人が rest の時の価値
    fn worth(&self, i: usize, all: &[f32]) -> f32 {
        match &self.t.icm {
            None => all[i],
            Some((icm, table)) => utility(Some(icm), &[all, table].concat())[i],
        }
    }

    /// 席 i が降りて、残っている人の誰かがポットを取る時の価値。賞金で計算する時は、取った人が違えば価値も違うので、その平均にする。
    /// put = このハンドで払った額。残りの少ない人は、自分が払える額に見合う分しか取れず、余りは他の人で分ける
    fn quit(&self, i: usize, now: &[f32], put: &[f32], alive: &[usize]) -> f32 {
        let foes: Vec<usize> = alive.iter().copied().filter(|&s| s != i).collect();
        if self.t.icm.is_none() {
            return now[i];
        }
        let sum: f32 = foes
            .iter()
            .map(|&s| {
                let mut fin = now.to_vec();
                let paid = || put.iter().chain(&self.t.gone);
                let most = put[s] + now[s];
                let mine = self.t.dead + paid().map(|p| p.min(most)).sum::<f32>();
                let rest = paid().map(|p| (p - most).max(0.0)).sum::<f32>();
                fin[s] += mine;
                let others: Vec<usize> = foes.iter().copied().filter(|&o| o != s).collect();
                others.iter().for_each(|&o| fin[o] += rest / others.len() as f32);
                self.worth(i, &fin)
            })
            .sum();
        sum / foes.len() as f32
    }

    fn end(&mut self, st: &St) -> Pay {
        let n = self.t.sides.len();
        let mut put: Vec<f32> = (0..n).map(|s| st.base[s] + st.bet[s]).collect();
        let left: Vec<f32> = (0..n).map(|s| self.t.sides[s].put + self.t.sides[s].left - put[s]).collect();
        // 誰も受けていない分は戻る
        let mut left = left;
        let most = (0..n).max_by(|&a, &b| put[a].total_cmp(&put[b])).unwrap();
        let second = (0..n).filter(|&s| s != most).map(|s| put[s]).chain(self.t.gone.iter().copied()).fold(0.0, f32::max);
        if put[most] > second {
            left[most] += put[most] - second;
            put[most] = second;
        }
        let all: Vec<f32> = put.iter().chain(&self.t.gone).copied().collect();
        let pot = all.iter().sum::<f32>() + self.t.dead;
        let keep = 1.0 - (pot * self.t.rake).min(self.t.rake_cap) / pot.max(1e-6);
        // 段ごとのポットと、そこで争う人。一番上の段には、降りた人がそれより多く払っていた分も入る
        let mut steps: Vec<f32> = (0..n).filter(|&s| !st.out[s]).map(|s| put[s]).collect();
        steps.sort_by(f32::total_cmp);
        steps.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
        let layers: Vec<(f32, [bool; MAX])> = (0..steps.len())
            .map(|k| {
                let from = if k == 0 { 0.0 } else { steps[k - 1] };
                let to = if k + 1 == steps.len() { f32::MAX } else { steps[k] };
                let part = all.iter().map(|p| p.min(to) - p.min(from)).sum::<f32>() + if k == 0 { self.t.dead } else { 0.0 };
                (part * keep, std::array::from_fn(|s| s < n && !st.out[s] && put[s] >= steps[k] - 1e-4))
            })
            .collect();
        // 賞金で計算する時、2 人で分けた価値は、勝ちと負けの真ん中にならない
        let mut tie = [0.0; MAX];
        let pair: Vec<usize> = (0..n).filter(|&s| !st.out[s]).collect();
        if let (Some(_), &[a, b]) = (&self.t.icm, &pair[..]) {
            let after = |to: [f32; 2]| {
                let mut fin = left.clone();
                for l in &layers {
                    match (l.1[a], l.1[b]) {
                        (true, true) => (fin[a], fin[b]) = (fin[a] + l.0 * to[0], fin[b] + l.0 * to[1]),
                        (x, _) => fin[if x { a } else { b }] += l.0,
                    }
                }
                fin
            };
            let all = [after([0.5, 0.5]), after([1.0, 0.0]), after([0.0, 1.0])];
            pair.iter().for_each(|&s| tie[s] = self.worth(s, &all[0]) - (self.worth(s, &all[1]) + self.worth(s, &all[2])) / 2.0);
        }
        Pay((0..n)
            .map(|i| {
                if st.out[i] {
                    return None;
                }
                let mine: Vec<&(f32, [bool; MAX])> = layers.iter().filter(|l| l.1[i]).collect();
                // 自分が k 段目から上を取る時の価値。残りは相手の 1 人が、取れる段をすべて取るとして平均する
                let with = |k: usize, best: usize| {
                    let mut fin = left.clone();
                    let mut seen = 0;
                    for l in &layers {
                        let own = l.1[i] && {
                            seen += 1;
                            seen > k
                        };
                        let to: Vec<usize> = if own { vec![i] } else if l.1[best] { vec![best] } else { (0..n).filter(|&s| l.1[s] && s != i).collect() };
                        to.iter().for_each(|&s| fin[s] += l.0 / to.len() as f32);
                    }
                    self.worth(i, &fin) - self.refs[i]
                };
                let foes: Vec<usize> = (0..n).filter(|&s| s != i && !st.out[s]).collect();
                // チップで数える時は、誰が取っても自分の価値は同じ
                let foes = if self.t.icm.is_none() { &foes[..1.min(foes.len())] } else { &foes[..] };
                let value = |k: usize| if foes.is_empty() { with(k, i) } else { foes.iter().map(|&b| with(k, b)).sum::<f32>() / foes.len() as f32 };
                let lose = value(mine.len());
                let gains = (0..mine.len()).map(|k| (value(k) - value(k + 1), mine[k].1)).collect();
                Some((lose, gains))
            })
            .collect(), tie)
    }

    fn grow(&mut self, st: St) -> usize {
        if self.tree.nodes.len() >= LIMIT {
            return 0;
        }
        let n = self.t.sides.len();
        let top = st.bet.iter().copied().fold(0.0, f32::max);
        let room = |s: usize| self.t.sides[s].put + self.t.sides[s].left - st.base[s] - st.bet[s] > 0.02;
        let alive: Vec<usize> = (0..n).filter(|&s| !st.out[s]).collect();
        let able = alive.iter().filter(|&&s| room(s)).count();
        let due = |s: usize| !st.out[s] && room(s) && (st.bet[s] < top - 1e-3 || !st.acted[s] && able > 1);
        let who = if alive.len() < 2 { None } else { (0..n).map(|k| (st.next + k) % n).find(|&s| due(s)) };
        if let Some(who) = who {
            let acts = self.menu(&st, who);
            let slots = if st.level == 0 { self.n[who] } else if self.first + st.level == 2 { RIVER } else { TURN.0 * TURN.1 };
            let at = self.tree.size[st.level];
            self.tree.size[st.level] += slots * acts.len();
            let id = self.push(Kind::Deal { kid: 0 }, st);
            // 降りた時の価値
            let put: Vec<f32> = (0..n).map(|s| st.base[s] + st.bet[s]).collect();
            let fin: Vec<f32> = (0..n).map(|s| self.t.sides[s].put + self.t.sides[s].left - st.base[s] - st.bet[s]).collect();
            let call = top - st.bet[who];
            let x = Node {
                kind: Kind::Deal { kid: 0 },
                st,
                sunk: self.quit(who, &fin, &put, &alive) - self.refs[who],
                price: call / (self.pot(&st) - call).max(1e-3),
                lead: match st.prev {
                    Some(p) if p == who => Lead::Own,
                    Some(p) if !st.out[p] && !st.acted[p] => Lead::Ahead,
                    _ => Lead::Open,
                },
            };
            self.tree.nodes[id] = x;
            let mut kids = vec![];
            for (name, to) in &acts {
                let mut x = st;
                x.acted[who] = true;
                x.next = (who + 1) % n;
                match *name {
                    "fold" => x.out[who] = true,
                    "check" => {}
                    "call" => x.bet[who] = *to,
                    _ => {
                        x.step = (to - top).max(st.step);
                        x.raises += 1;
                        x.bet[who] = *to;
                        x.aggr = Some(who);
                    }
                }
                kids.push(self.grow(x));
            }
            self.tree.nodes[id].kind = Kind::Act { who, acts, kids, at };
            return id;
        }
        if alive.len() < 2 || self.first + st.level == 2 || able <= 1 {
            let pay = self.end(&st);
            self.tree.pays.push(pay);
            return self.push(Kind::End { pay: self.tree.pays.len() - 1 }, st);
        }
        let id = self.push(Kind::Deal { kid: 0 }, st);
        let next = St { level: st.level + 1, base: std::array::from_fn(|s| st.base[s] + st.bet[s]), bet: [0.0; MAX], acted: [false; MAX], raises: 0, step: 1.0, next: 0, prev: st.aggr, aggr: None, ..st };
        let kid = self.grow(next);
        self.tree.nodes[id].kind = Kind::Deal { kid };
        id
    }
}

fn build(t: &Table, shape: Shape) -> Option<Tree> {
    let n = t.sides.len();
    let first = t.board.len() - 3;
    let mut b = Build { t, shape, first, n: t.sides.iter().map(|s| s.hands.len()).collect(), tree: Tree { nodes: vec![], pays: vec![], size: [0; 3] }, refs: vec![0.0; n] };
    // 損益の基準は、この時点で降りた時
    let mut st = St { level: 0, base: [0.0; MAX], bet: [0.0; MAX], out: std::array::from_fn(|s| s >= n), acted: [false; MAX], raises: 0, step: 1.0, next: 0, prev: t.aggressor, aggr: None };
    (0..n).for_each(|s| st.base[s] = t.sides[s].put);
    if let Some(m) = t.mid {
        (st.bet, st.acted, st.raises, st.step, st.next) = (m.bet, m.acted, m.raises, m.step, m.next);
        st.aggr = (0..n).filter(|_| m.raises > 0).max_by(|&a, &b| m.bet[a].total_cmp(&m.bet[b]));
    }
    let put: Vec<f32> = (0..n).map(|s| st.base[s] + st.bet[s]).collect();
    let now: Vec<f32> = (0..n).map(|s| t.sides[s].left - st.bet[s]).collect();
    let all: Vec<usize> = (0..n).collect();
    b.refs = all.iter().map(|&i| b.quit(i, &now, &put, &all)).collect();
    b.grow(st);
    (b.tree.nodes.len() < LIMIT).then_some(b.tree)
}

/// 1 人ぶんの手札
struct Player {
    cards: Vec<[Card; 2]>,
    weight: Vec<f32>,
    /// 相手ごとの、同じ手札の番号
    twin: Vec<Vec<u16>>,
}

/// 開ききったボードでの、1 人ぶんの並び
struct Order {
    /// 弱い順のハンド番号 (ボードと重なる手は除く) と、その強さ・札
    hand: Vec<u16>,
    key: Vec<u32>,
    card: Vec<[u8; 2]>,
    /// ハンド番号 → 並びの中の位置
    at: Vec<u16>,
    /// 強さの組の境目
    cut: Vec<u16>,
    /// 相手全体の中での強さの順位 (0〜255)
    rank: Vec<u8>,
}

struct Final {
    seat: Vec<Order>,
}

/// リバーの部分木を、置き場所の番号に直した手順
enum Move {
    /// 行動: (行動の番号, 行き先, 選んだ後の置き場所)
    Act { id: usize, who: usize, slot: usize, to: Vec<(usize, usize)>, fold: bool },
    End { pay: usize, slots: [usize; MAX] },
}

struct Plan {
    moves: Vec<Move>,
    /// (人, 勝ち負けまで行くか)
    slots: Vec<(usize, bool)>,
    first: [usize; MAX],
}

#[derive(Default)]
struct Region {
    regret: Vec<f32>,
    sum: Vec<f32>,
    seen: [u32; MAX],
}

/// 学習の間に変わらないもの
pub struct Frame {
    tree: Tree,
    pub board: Vec<Card>,
    players: Vec<Player>,
    finals: Vec<Option<Final>>,
    /// ターンの札 → 席 → 手の組
    turn: Vec<Vec<Vec<u8>>>,
    /// 節 → リバーの手順
    plans: Vec<Option<Plan>>,
    pub shape: Shape,
}

pub struct Many {
    frame: Arc<Frame>,
    /// 決まった打ち方の席がある時に、直す席
    only: Option<usize>,
    now: Region,
    turns: Vec<Region>,
    rivers: Vec<Region>,
    pub iterations: u32,
    pub tune: Tune,
    done: Option<Table1>,
}

/// 平均戦略での、行動ごとの値 [節の位置 + 行動 * 人数 + 手]。2 組のカードで別々に求める
struct Table1 {
    sum: [Vec<f32>; 2],
    mass: [Vec<f32>; 2],
}

fn pair(a: Card, b: Card) -> usize {
    let (a, b) = (a.min(b) as usize, a.max(b) as usize);
    b * (b - 1) / 2 + a
}

fn bit(c: &[Card]) -> u64 {
    c.iter().fold(0, |m, &x| m | 1 << x)
}

tuned! {
/// 相手 8 通りぶんの重みを同時になめ、自分の手ごとに [弱い相手, 弱いか同じ相手, 全部の相手] の重みを求める
fn sweep(key: &[u32], card: &[[u8; 2]], their_key: &[u32], their_card: &[[u8; 2]], twin: &[u16], reach: &[Lane], win: &mut [Lane], upto: &mut [Lane], every: &mut [Lane]) {
    let mut seen = [[0.0f32; K]; 64];
    let mut sum = [0.0f32; K];
    let (mut i, mut from) = (0, 0);
    let put = |seen: &mut [Lane; 64], sum: &mut Lane, i: usize| {
        let (r, c) = (&reach[i], their_card[i]);
        let (a, b) = ((c[0] & 63) as usize, (c[1] & 63) as usize);
        for k in 0..K {
            sum[k] += r[k];
        }
        for k in 0..K {
            seen[a][k] += r[k];
        }
        for k in 0..K {
            seen[b][k] += r[k];
        }
    };
    while from < key.len() {
        let s = key[from];
        while i < their_key.len() && their_key[i] < s {
            put(&mut seen, &mut sum, i);
            i += 1;
        }
        let mut to = from;
        while to < key.len() && key[to] == s {
            let (a, b) = (&seen[(card[to][0] & 63) as usize], &seen[(card[to][1] & 63) as usize]);
            for k in 0..K {
                win[to][k] = sum[k] - a[k] - b[k];
            }
            to += 1;
        }
        while i < their_key.len() && their_key[i] == s {
            put(&mut seen, &mut sum, i);
            i += 1;
        }
        for h in from..to {
            let (a, b) = (&seen[(card[h][0] & 63) as usize], &seen[(card[h][1] & 63) as usize]);
            let same = &reach[twin[h] as usize];
            for k in 0..K {
                upto[h][k] = sum[k] - a[k] - b[k] + same[k];
            }
        }
        from = to;
    }
    while i < their_key.len() {
        put(&mut seen, &mut sum, i);
        i += 1;
    }
    for h in 0..key.len() {
        let (a, b) = (&seen[(card[h][0] & 63) as usize], &seen[(card[h][1] & 63) as usize]);
        let same = &reach[twin[h] as usize];
        for k in 0..K {
            let x = sum[k] - a[k] - b[k] + same[k];
            every[h][k] = if x > 0.0 { x } else { 0.0 };
        }
    }
}
}

/// 自分の手と重ならない相手の重みの合計。twin は、無ければ reach の長さ以上の番号
fn meets(card: &[[u8; 2]], their_card: &[[u8; 2]], twin: &[u16], reach: &[f32], out: &mut [f32]) {
    let mut seen = [0.0f32; 64];
    let mut sum = 0.0;
    for (c, &r) in their_card.iter().zip(reach) {
        sum += r;
        seen[(c[0] & 63) as usize] += r;
        seen[(c[1] & 63) as usize] += r;
    }
    for ((o, c), &t) in out.iter_mut().zip(card).zip(twin) {
        let same = reach.get(t as usize).copied().unwrap_or(0.0);
        *o = (sum - seen[(c[0] & 63) as usize] - seen[(c[1] & 63) as usize] + same).max(0.0);
    }
}

tuned! {
fn weave(from: &[&[f32]], out: &mut [Lane]) {
    for (k, v) in from.iter().enumerate() {
        for (o, x) in out.iter_mut().zip(v.iter()) {
            o[k & (K - 1)] = *x;
        }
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

tuned! {
fn times(out: &mut [f32], v: &[f32]) {
    for (o, x) in out.iter_mut().zip(v) {
        *o *= x;
    }
}
}

tuned! {
/// out += v * w
fn blend(out: &mut [f32], v: &[f32], w: &[f32]) {
    for ((o, x), y) in out.iter_mut().zip(v).zip(w) {
        *o += x * y;
    }
}
}

tuned! {
fn scaled(out: &mut [f32], v: &[f32], k: f32) {
    for (o, x) in out.iter_mut().zip(v) {
        *o += x * k;
    }
}
}

tuned! {
/// out *= 弱い相手 + x * 同じ強さの相手
fn beat(out: &mut [f32], win: &[f32], upto: &[f32], x: f32) {
    for ((o, w), u) in out.iter_mut().zip(win).zip(upto) {
        *o *= w + x * (u - w);
    }
}
}

/// 引き分けを人数で分ける時の、平均の取り方 (位置, 重み)。相手の数までの多項式を正確に積分する点
fn points(foes: usize) -> &'static [(f32, f32)] {
    match foes {
        0 | 1 => &[(0.5, 1.0)],
        2 | 3 => &[(0.211_324_87, 0.5), (0.788_675_1, 0.5)],
        _ => &[(0.112_701_67, 5.0 / 18.0), (0.5, 8.0 / 18.0), (0.887_298_3, 5.0 / 18.0)],
    }
}

/// 学習で使う割引
struct Fade {
    up: f32,
    down: f32,
    add: f32,
}

/// 学習の進め方
#[derive(Clone, Copy, Debug)]
pub struct Tune {
    /// 1 回の学習で開くターンの札の数と、その 1 枚ごとのリバーの数
    pub turns: usize,
    pub rivers: usize,
    /// 後悔値と平均の割引
    pub up: f32,
    pub down: f32,
    pub add: f32,
    /// 先のストリートの戦略を、似た札どうしで共有する
    pub share: bool,
    /// 1 回に 1 人ずつ、順番に直す
    pub turnwise: bool,
}

impl Tune {
    fn at(&self, t: u32) -> Fade {
        let t = t as f32;
        let p = t.powf(self.up);
        Fade { up: p / (p + 1.0), down: self.down, add: (t / (t + 1.0)).powf(self.add) }
    }
}

/// 後悔値 (またはこれまでの合計) を割合に直す。並びは [手 * 行動 + 行動]
fn normal(v: &[f32], na: usize, out: &mut [f32]) {
    for (o, x) in out.chunks_exact_mut(na).zip(v.chunks_exact(na)) {
        let s: f32 = x.iter().map(|x| x.max(0.0)).sum();
        o.iter_mut().zip(x).for_each(|(o, x)| *o = if s > 0.0 { x.max(0.0) / s } else { 1.0 / na as f32 });
    }
}

/// 1 通りのカードの開き方について、全員の値を求める間に使うもの
struct Walk<'a> {
    g: &'a Many,
    now: &'a [f32],
    fin: &'a Final,
    /// 開くカードと重ならない手 (1 か 0)
    live: Vec<Vec<f32>>,
    turn: Option<&'a [Vec<u8>]>,
    /// 先のストリートの割合と、値の合計 (手の重みつき)、手の重みの合計
    sig: [&'a [f32]; 3],
    acc: [Vec<f32>; 3],
    own: [Vec<f32>; 3],
    /// 今のストリートの、相手の重みの合計
    mass: Vec<f32>,
    learn: bool,
    /// 1 人ぶんの値だけを求める (none で渡した人)
    only: bool,
    pool: Vec<Vec<f32>>,
    lanes: Vec<Lane>,
    room: Vec<f32>,
}

/// 組の中で、自分がまず来ない手にも少しだけ重みを付ける
const FAINT: f32 = 0.02;
/// 平均の戦略を作る時、自分がここまで来ない手にも付けておく重み。付けないと、そういう手の「この先の打ち方」が
/// 学習の初めの頃のまま残り、普段しない行動を選んだ時の値が大きく外れる
const TRACE: f32 = 1e-4;

impl Walk<'_> {
    fn take(&mut self, n: usize) -> Vec<f32> {
        let mut v = self.pool.pop().unwrap_or_default();
        v.clear();
        v.resize(n, 0.0);
        v
    }

    fn foes(&self, st: &St, me: usize) -> Vec<usize> {
        (0..self.g.players.len()).filter(|&s| s != me && !st.out[s]).collect()
    }

    /// 節 id から先の、残っている人それぞれの値を out に足す。none = ここまで来る手が 1 つも無い人。
    /// 値には相手全員の重みが掛かるので、none の人がいれば、値が 0 でないのはその人だけになる。2 人いれば全部 0
    fn go(&mut self, id: usize, reach: &[&[f32]; MAX], none: Option<usize>, out: &mut [Vec<f32>; MAX]) {
        let g = self.g;
        let node = &g.tree.nodes[id];
        if g.plans[id].is_some() {
            return self.river(id, reach, none, out);
        }
        match &node.kind {
            Kind::Deal { kid } => self.go(*kid, reach, none, out),
            Kind::End { pay } => {
                // 1 人だけが残った (勝負になる終わりは river が扱う)
                for (i, p) in g.tree.pays[*pay].0.iter().enumerate() {
                    if let Some((lose, gains)) = p {
                        let v = lose + gains.iter().map(|x| x.0).sum::<f32>();
                        scaled(&mut out[i], &self.live[i], v);
                    }
                }
            }
            Kind::Act { who, acts, kids, at } => {
                let (who, na, st) = (*who, acts.len(), &node.st);
                let n = g.players[who].cards.len();
                let mut share: Vec<Vec<f32>> = vec![];
                for a in 0..na {
                    let mut s = self.take(n);
                    if st.level == 0 {
                        s.copy_from_slice(&self.now[at + a * n..][..n]);
                    } else {
                        let b = &self.turn.unwrap()[who];
                        s.iter_mut().zip(b).for_each(|(s, &b)| *s = self.sig[st.level][at + b as usize * na + a]);
                    }
                    share.push(s);
                }
                let mut vals: Vec<Vec<f32>> = vec![];
                let fold = acts[0].0 == "fold";
                let mine = none.is_none_or(|x| x == who);
                if fold && !mine {
                    vals.push(self.take(n));
                } else if fold || !self.learn && st.level == 0 && mine {
                    let mut m = self.live[who].clone();
                    let mut one = self.take(n);
                    for j in self.foes(st, who) {
                        meets(&g.players[who].cards, &g.players[j].cards, &g.players[who].twin[j], reach[j], &mut one);
                        times(&mut m, &one);
                    }
                    self.pool.push(one);
                    if !self.learn && st.level == 0 {
                        scaled(&mut self.mass[*at..][..n], &m, 1.0);
                    }
                    if fold {
                        let mut v = self.take(n);
                        scaled(&mut v, &m, node.sunk);
                        vals.push(v);
                    }
                    self.pool.push(m);
                }
                for a in 0..na {
                    let mut r = self.take(n);
                    blend(&mut r, reach[who], &share[a]);
                    let mut next = *reach;
                    let empty = r.iter().all(|x| *x <= 0.0);
                    if a == 0 && fold && self.only && mine {
                        self.pool.push(r);
                        continue;
                    }
                    // この行動を誰も選ばないなら、この先で値を持つのは選ぶ本人だけ
                    if empty && (a == 0 && fold || !mine) {
                        if !(a == 0 && fold) {
                            vals.push(self.take(n));
                        }
                        self.pool.push(r);
                        continue;
                    }
                    let gone = if empty { Some(who) } else { none.filter(|x| !(a == 0 && fold && *x == who)) };
                    if a == 0 && fold {
                        next[who] = &[];
                        let foes = self.foes(st, who);
                        let mut sub: [Vec<f32>; MAX] = Default::default();
                        for &i in &foes {
                            sub[i] = self.take(g.players[i].cards.len());
                        }
                        self.go(kids[a], &next, gone, &mut sub);
                        for &i in &foes {
                            let mut m = self.take(g.players[i].cards.len());
                            meets(&g.players[i].cards, &g.players[who].cards, &g.players[i].twin[who], &r, &mut m);
                            blend(&mut out[i], &sub[i], &m);
                            self.pool.push(m);
                        }
                        self.pool.extend(sub.into_iter().filter(|v| v.capacity() > 0));
                    } else {
                        let mut v = self.take(n);
                        next[who] = &r;
                        std::mem::swap(&mut out[who], &mut v);
                        self.go(kids[a], &next, gone, out);
                        std::mem::swap(&mut out[who], &mut v);
                        vals.push(v);
                    }
                    self.pool.push(r);
                }
                // 1 人ぶんだけを求める時、ほかの人の値はすべて 0
                for a in 0..if self.only && !mine { 0 } else { na } {
                    blend(&mut out[who], &share[a], &vals[a]);
                    if st.level == 0 {
                        blend(&mut self.acc[0][at + a * n..][..n], &vals[a], &self.live[who]);
                    } else if self.learn {
                        let b = &self.turn.unwrap()[who];
                        let w = &g.players[who].weight;
                        let acc = &mut self.acc[st.level][*at..];
                        for h in 0..n {
                            acc[b[h] as usize * na + a] += vals[a][h] * (reach[who][h] + FAINT * w[h] * self.live[who][h]);
                        }
                        if a == 0 {
                            let own = &mut self.own[st.level][*at..];
                            for h in 0..n {
                                own[b[h] as usize * na] += reach[who][h] + TRACE * w[h] * self.live[who][h];
                            }
                        }
                    }
                }
                self.pool.extend(share);
                self.pool.extend(vals);
            }
        }
    }

    /// リバーの部分木をまとめて解く。値は強い順に並べた手で計算し、最後に元の番号へ戻す
    fn river(&mut self, id: usize, reach: &[&[f32]; MAX], none: Option<usize>, out: &mut [Vec<f32>; MAX]) {
        let g = self.g;
        let plan = g.plans[id].as_ref().unwrap();
        let level = g.tree.nodes[id].st.level;
        let top = g.players.iter().map(|p| p.cards.len()).max().unwrap();
        let ns = plan.slots.len();
        let here: Vec<usize> = (0..g.players.len()).filter(|&s| plan.first[s] != usize::MAX).collect();
        let len = |s: usize| self.fin.seat[s].hand.len();
        let sizes = [0, 1, 2, 3, 4, 5].map(|s| if s < g.players.len() { len(s) } else { 0 });
        // 置き場所ごとの重みと、[見る人][置き場所][弱い, 以下, 全部]
        let need = ns * top + here.len() * ns * 3 * top;
        let mut room = std::mem::take(&mut self.room);
        if room.len() < need {
            room.resize(need, 0.0);
        }
        let (slots, seen) = room.split_at_mut(ns * top);
        for &s in &here {
            let o = &self.fin.seat[s];
            slots[plan.first[s] * top..].iter_mut().zip(&o.hand).for_each(|(x, &h)| *x = reach[s][h as usize]);
        }
        let exact = level == 0;
        // 手順ごとの (たどるか, 手が 1 つも来ない人)
        let mut open: Vec<(bool, Option<usize>)> = vec![(false, None); plan.moves.len()];
        open[0] = (true, none);
        // 置き場所ごとの、それを見る人の集まり
        let mut eyes = vec![0u8; ns];
        let mut place = vec![[usize::MAX; MAX]; plan.moves.len()];
        place[0] = plan.first;
        for (mi, m) in plan.moves.iter().enumerate() {
            let (true, none) = open[mi] else { continue };
            let wants = |i: usize| none.is_none_or(|x| x == i);
            let here = place[mi];
            let foes = |i: usize| here.into_iter().enumerate().filter(move |&(j, s)| j != i && s != usize::MAX).map(|x| x.1);
            let Move::Act { id, who, slot, to, fold } = m else {
                (0..MAX).filter(|&i| here[i] != usize::MAX && wants(i)).for_each(|i| foes(i).for_each(|s| eyes[s] |= 1 << i));
                continue;
            };
            if wants(*who) && (*fold || exact && !self.learn) {
                foes(*who).for_each(|s| eyes[s] |= 1 << who);
            }
            let Kind::Act { acts, at, .. } = &g.tree.nodes[*id].kind else { unreachable!() };
            let (na, n) = (acts.len(), sizes[*who]);
            for (a, &(kid, s)) in to.iter().enumerate() {
                // 新しい置き場所は、必ず元より後ろにある
                let (x, y) = slots.split_at_mut(s * top);
                let (from, to) = (&x[slot * top..][..n], &mut y[..n]);
                if exact {
                    to.fill(0.0);
                    blend(to, from, &self.now[at + a * n..][..n]);
                } else {
                    let cut = &self.fin.seat[*who].cut;
                    for b in 0..RIVER {
                        let (i, j) = (cut[b] as usize, cut[b + 1] as usize);
                        let k = self.sig[level][at + b * na + a];
                        to[i..j].iter_mut().zip(&from[i..j]).for_each(|(o, x)| *o = x * k);
                    }
                }
                let empty = to.iter().all(|x| *x <= 0.0);
                let out = a == 0 && *fold;
                if empty && (out || !wants(*who)) || out && self.only && wants(*who) {
                    continue;
                }
                open[kid] = (true, if empty { Some(*who) } else { none.filter(|x| !(out && x == who)) });
                place[kid] = here;
                place[kid][*who] = if out { usize::MAX } else { s };
                if out {
                    // 降りた後に none の人が残っていれば、その人だけが値を持つ
                    (0..MAX).filter(|&i| i != *who && here[i] != usize::MAX && wants(i)).for_each(|i| eyes[s] |= 1 << i);
                }
            }
        }
        // 相手の重みを、見る人ごとに数える
        let lanes = &mut self.lanes;
        lanes.resize(4 * (top + 1), [0.0; K]);
        let (w4, rest) = lanes.split_at_mut(top + 1);
        let (win, rest) = rest.split_at_mut(top + 1);
        let (upto, every) = rest.split_at_mut(top + 1);
        let mut twin = vec![0u16; top];
        for (vi, &i) in here.iter().enumerate() {
            let me = &self.fin.seat[i];
            let n = sizes[i];
            for &j in here.iter().filter(|&&j| j != i) {
                let you = &self.fin.seat[j];
                let m = sizes[j];
                for (t, &h) in twin.iter_mut().zip(&me.hand) {
                    let x = g.players[i].twin[j][h as usize];
                    let y = if x == NONE { NONE } else { you.at[x as usize] };
                    *t = if y == NONE { m as u16 } else { y };
                }
                let show: Vec<usize> = (0..ns).filter(|&s| plan.slots[s] == (j, true) && eyes[s] >> i & 1 == 1).collect();
                for part in show.chunks(K) {
                    let from: Vec<&[f32]> = part.iter().map(|&s| &slots[s * top..][..m]).collect();
                    weave(&from, &mut w4[..m]);
                    w4[m] = [0.0; K];
                    sweep(&me.key, &me.card, &you.key, &you.card, &twin[..n], &w4[..m + 1], &mut win[..n], &mut upto[..n], &mut every[..n]);
                    for (k, &s) in part.iter().enumerate() {
                        let to = &mut seen[(vi * ns + s) * 3 * top..][..3 * top];
                        unweave(&win[..n], k, &mut to[..n]);
                        unweave(&upto[..n], k, &mut to[top..][..n]);
                        unweave(&every[..n], k, &mut to[2 * top..][..n]);
                    }
                }
                for s in (0..ns).filter(|&s| plan.slots[s] == (j, false) && eyes[s] >> i & 1 == 1) {
                    meets(&me.card, &you.card, &twin[..n], &slots[s * top..][..m], &mut seen[(vi * ns + s) * 3 * top + 2 * top..][..n]);
                }
            }
        }
        let mut view: [usize; MAX] = [0; MAX];
        here.iter().enumerate().for_each(|(k, &s)| view[s] = k);
        let sig = self.sig[level];
        let up = Up { g, plan, fin: self.fin, level, top, ns, view, sizes, slots, seen, now: self.now, sig, learn: self.learn, only: self.only, open: &open };
        let mut res: [Vec<f32>; MAX] = Default::default();
        for &s in &here {
            res[s] = self.take(sizes[s]);
        }
        let (mut acc, mut own, mut mass) = (std::mem::take(&mut self.acc[level]), std::mem::take(&mut self.own[level]), std::mem::take(&mut self.mass));
        up.go(0, &plan.first, &mut res, &mut acc, &mut own, &mut mass, &mut self.pool);
        (self.acc[level], self.own[level], self.mass) = (acc, own, mass);
        for &s in &here {
            for (&h, x) in self.fin.seat[s].hand.iter().zip(&res[s]) {
                out[s][h as usize] += x;
            }
            self.pool.push(std::mem::take(&mut res[s]));
        }
        self.room = room;
    }
}

/// リバーの部分木を、後ろから前へたどって値をまとめる
struct Up<'a> {
    g: &'a Many,
    plan: &'a Plan,
    fin: &'a Final,
    level: usize,
    top: usize,
    ns: usize,
    view: [usize; MAX],
    sizes: [usize; MAX],
    slots: &'a [f32],
    seen: &'a [f32],
    now: &'a [f32],
    sig: &'a [f32],
    learn: bool,
    only: bool,
    open: &'a [(bool, Option<usize>)],
}

fn borrow(pool: &mut Vec<Vec<f32>>, n: usize) -> Vec<f32> {
    let mut v = pool.pop().unwrap_or_default();
    v.clear();
    v.resize(n, 0.0);
    v
}

impl Up<'_> {
    /// i から見た、置き場所 s の [弱い, 以下, 全部]
    fn see(&self, i: usize, s: usize, k: usize) -> &[f32] {
        &self.seen[(self.view[i] * self.ns + s) * 3 * self.top + k * self.top..][..self.sizes[i]]
    }

    #[allow(clippy::too_many_arguments)]
    fn go(&self, m: usize, at_slot: &[usize; MAX], out: &mut [Vec<f32>; MAX], acc: &mut [f32], own: &mut [f32], mass: &mut [f32], pool: &mut Vec<Vec<f32>>) {
        let np = self.g.players.len();
        let (true, none) = self.open[m] else { return };
        let wants = |i: usize| none.is_none_or(|x| x == i);
        match &self.plan.moves[m] {
            Move::End { pay, slots } => {
                for (i, p) in self.g.tree.pays[*pay].0.iter().enumerate() {
                    let Some((lose, gains)) = p else { continue };
                    if !wants(i) {
                        continue;
                    }
                    let foes: Vec<usize> = (0..np).filter(|&j| j != i && slots[j] != usize::MAX).collect();
                    if foes.is_empty() {
                        let v = lose + gains.iter().map(|x| x.0).sum::<f32>();
                        out[i].iter_mut().for_each(|o| *o += v);
                        continue;
                    }
                    let mut t = borrow(pool, self.sizes[i]);
                    t.fill(*lose);
                    foes.iter().for_each(|&j| times(&mut t, self.see(i, slots[j], 2)));
                    scaled(&mut out[i], &t, 1.0);
                    for (gain, able) in gains {
                        let rivals = foes.iter().filter(|&&j| able[j]).count();
                        for (x, w) in points(rivals) {
                            t.fill(gain * w);
                            for &j in &foes {
                                if able[j] {
                                    beat(&mut t, self.see(i, slots[j], 0), self.see(i, slots[j], 1), *x);
                                } else {
                                    times(&mut t, self.see(i, slots[j], 2));
                                }
                            }
                            scaled(&mut out[i], &t, 1.0);
                        }
                    }
                    let tie = self.g.tree.pays[*pay].1[i];
                    if tie.abs() > 1e-6 {
                        let (weak, upto) = (self.see(i, slots[foes[0]], 0), self.see(i, slots[foes[0]], 1));
                        out[i].iter_mut().zip(upto).zip(weak).for_each(|((o, u), w)| *o += tie * (u - w));
                    }
                    pool.push(t);
                }
            }
            Move::Act { id, who, slot, to, fold } => {
                let node = &self.g.tree.nodes[*id];
                let Kind::Act { acts, at, .. } = &node.kind else { unreachable!() };
                let (who, na, n) = (*who, acts.len(), self.sizes[*who]);
                let foes: Vec<usize> = (0..np).filter(|&j| j != who && at_slot[j] != usize::MAX).collect();
                let exact = self.level == 0;
                let mut vals: Vec<Vec<f32>> = vec![];
                let mine = wants(who);
                if *fold && !mine {
                    vals.push(borrow(pool, n));
                } else if *fold || exact && !self.learn && mine {
                    let mut t = borrow(pool, n);
                    t.fill(1.0);
                    foes.iter().for_each(|&j| times(&mut t, self.see(who, at_slot[j], 2)));
                    if exact && !self.learn {
                        scaled(&mut mass[*at..][..n], &t, 1.0);
                    }
                    if *fold {
                        t.iter_mut().for_each(|x| *x *= node.sunk);
                        vals.push(t);
                    } else {
                        pool.push(t);
                    }
                }
                for (a, &(kid, s)) in to.iter().enumerate() {
                    let mut next = *at_slot;
                    if a == 0 && *fold {
                        if !self.open[kid].0 {
                            continue;
                        }
                        next[who] = usize::MAX;
                        let mut sub: [Vec<f32>; MAX] = Default::default();
                        foes.iter().for_each(|&i| sub[i] = borrow(pool, self.sizes[i]));
                        self.go(kid, &next, &mut sub, acc, own, mass, pool);
                        for &i in &foes {
                            if wants(i) {
                                blend(&mut out[i], &sub[i], self.see(i, s, 2));
                            }
                            pool.push(std::mem::take(&mut sub[i]));
                        }
                    } else {
                        next[who] = s;
                        let mut v = borrow(pool, n);
                        std::mem::swap(&mut out[who], &mut v);
                        self.go(kid, &next, out, acc, own, mass, pool);
                        std::mem::swap(&mut out[who], &mut v);
                        vals.push(v);
                    }
                }
                if self.only && !mine {
                } else if exact {
                    for a in 0..na {
                        blend(&mut out[who], &self.now[at + a * n..][..n], &vals[a]);
                        scaled(&mut acc[at + a * n..][..n], &vals[a], 1.0);
                    }
                } else {
                    let o = &self.fin.seat[who];
                    let r = &self.slots[slot * self.top..][..n];
                    let w = &self.g.players[who].weight;
                    for b in 0..RIVER {
                        let (i, j) = (o.cut[b] as usize, o.cut[b + 1] as usize);
                        if i == j {
                            continue;
                        }
                        let at = at + b * na;
                        for a in 0..na {
                            let k = self.sig[at + a];
                            out[who][i..j].iter_mut().zip(&vals[a][i..j]).for_each(|(o, x)| *o += x * k);
                            if self.learn {
                                acc[at + a] += (i..j).map(|h| vals[a][h] * (r[h] + FAINT * w[o.hand[h] as usize])).sum::<f32>();
                            }
                        }
                        if self.learn {
                            own[at] += (i..j).map(|h| r[h] + TRACE * w[o.hand[h] as usize]).sum::<f32>();
                        }
                    }
                }
                pool.extend(vals);
            }
        }
    }
}

/// 自分の手と重ならない相手の重みの合計
pub fn compat(me: &Hands, foe: &Hands, reach: &[f32]) -> Vec<f32> {
    let (mut sum, mut by) = (0.0f64, [0.0f64; 52]);
    let mut same = HashMap::new();
    for ((c, _), &r) in foe.iter().zip(reach) {
        sum += r as f64;
        by[c[0] as usize] += r as f64;
        by[c[1] as usize] += r as f64;
        same.insert(pair(c[0], c[1]), r as f64);
    }
    me.iter().map(|(c, _)| (sum - by[c[0] as usize] - by[c[1] as usize] + same.get(&pair(c[0], c[1])).unwrap_or(&0.0)).max(0.0) as f32).collect()
}

/// 2 人の、最後まで残った時の勝率 (残りのボードは総当たり) と、今のボードでの強さの順位
pub fn odds(hands: &[Hands; 2], reach: &[Vec<f32>; 2], board: &[Card]) -> ([Vec<f32>; 2], [Vec<f32>; 2]) {
    let bd = bit(board);
    let left: Vec<Card> = (0..52).filter(|c| bd >> c & 1 == 0).collect();
    let boards: Vec<u64> = match board.len() {
        5 => vec![bd],
        4 => left.iter().map(|c| bd | 1 << c).collect(),
        _ => left.iter().enumerate().flat_map(|(i, a)| left[..i].iter().map(move |b| bd | 1 << a | 1 << b)).collect(),
    };
    let zero = || [0, 1].map(|p: usize| vec![[0.0f64; 2]; hands[p].len()]);
    // 相手の候補にもある同じ手札の重み。自分とは両立しないが、2 枚ぶん 2 回引かれるので 1 回足し戻す
    let twin = [0, 1].map(|p: usize| {
        let m: HashMap<usize, f64> = hands[1 - p].iter().zip(&reach[1 - p]).map(|((c, _), r)| (pair(c[0], c[1]), *r as f64)).collect();
        hands[p].iter().map(|(c, _)| m.get(&pair(c[0], c[1])).copied().unwrap_or(0.0)).collect::<Vec<f64>>()
    });
    let sum = boards
        .par_iter()
        .fold(zero, |mut acc, &bd| {
            let rows = [0, 1].map(|p: usize| {
                let mut v: Vec<(u32, u16)> = hands[p].iter().enumerate().filter(|x| bd & bit(&x.1 .0) == 0).map(|(i, x)| (evaluate(bd | bit(&x.0)), i as u16)).collect();
                v.sort_unstable();
                v
            });
            for p in 0..2 {
                let (me, foe) = (&rows[p], &rows[1 - p]);
                // [すべて, 自分より弱い, 同じ強さまで]
                let (mut sum, mut by) = ([0.0f64; 3], [[0.0f64; 3]; 52]);
                let add = |k: usize, i: u16, sum: &mut [f64; 3], by: &mut [[f64; 3]; 52]| {
                    let (c, r) = (hands[1 - p][i as usize].0, reach[1 - p][i as usize] as f64);
                    sum[k] += r;
                    by[c[0] as usize][k] += r;
                    by[c[1] as usize][k] += r;
                };
                foe.iter().for_each(|x| add(0, x.1, &mut sum, &mut by));
                let (mut a, mut b) = (0, 0);
                for &(k, i) in me {
                    while a < foe.len() && foe[a].0 < k {
                        add(1, foe[a].1, &mut sum, &mut by);
                        a += 1;
                    }
                    while b < foe.len() && foe[b].0 <= k {
                        add(2, foe[b].1, &mut sum, &mut by);
                        b += 1;
                    }
                    let (c, t) = (hands[p][i as usize].0, twin[p][i as usize]);
                    let less = |k: usize| sum[k] - by[c[0] as usize][k] - by[c[1] as usize][k];
                    acc[p][i as usize][0] += 0.5 * (less(1) + less(2) + t);
                    acc[p][i as usize][1] += less(0) + t;
                }
            }
            acc
        })
        .reduce(zero, |mut a, b| {
            a.iter_mut().flatten().zip(b.iter().flatten()).for_each(|(x, y)| *x = [x[0] + y[0], x[1] + y[1]]);
            a
        });
    let equity = sum.map(|v| v.iter().map(|x| if x[1] > 1e-7 { (x[0] / x[1]) as f32 } else { 0.0 }).collect());
    let keys = [0, 1].map(|p: usize| hands[p].iter().map(|x| evaluate(bd | bit(&x.0))).collect::<Vec<u32>>());
    (equity, order(&keys).try_into().unwrap())
}

/// 全員の候補を合わせた中での、強さの順位 (0〜1)
fn order(keys: &[Vec<u32>]) -> Vec<Vec<f32>> {
    let mut all: Vec<u32> = keys.iter().flatten().copied().collect();
    all.sort_unstable();
    let n = all.len().max(1) as f32;
    keys.iter().map(|p| p.iter().map(|x| (all.partition_point(|y| y < x) + all.partition_point(|y| y <= x)) as f32 / (2.0 * n)).collect()).collect()
}

/// 開いた札を大まかに分ける: 同じスートが 3 枚以上そろう、ボードがペアになる、一番上の数字になる、その他
fn texture(board: &[Card], card: Card) -> usize {
    if board.iter().filter(|c| **c % 4 == card % 4).count() >= 2 {
        0
    } else if board.iter().any(|c| c / 4 == card / 4) {
        1
    } else if board.iter().all(|c| c / 4 < card / 4) {
        2
    } else {
        3
    }
}
const KINDS: usize = 4;

impl Order {
    /// field = 相手全員の重みの合計 (札の組ごと)
    fn new(p: &Player, board: u64, all: &[u32], field: &[f32]) -> Order {
        let mut v: Vec<(u32, u16)> = p.cards.iter().enumerate().filter(|(_, c)| bit(&c[..]) & board == 0).map(|(h, c)| (all[pair(c[0], c[1])], h as u16)).collect();
        v.sort_unstable();
        let mut foe: Vec<(u32, f32)> = (0..1326).filter(|&i| field[i] > 0.0 && all[i] > 0).map(|i| (all[i], field[i])).collect();
        foe.sort_unstable_by_key(|x| x.0);
        let total = foe.iter().map(|x| x.1).sum::<f32>().max(1e-9);
        let (mut i, mut below) = (0, 0.0);
        let mut rank = Vec::with_capacity(v.len());
        let mut last = (0, 0.0);
        for (k, _) in &v {
            if *k != last.0 {
                while i < foe.len() && foe[i].0 < *k {
                    below += foe[i].1;
                    i += 1;
                }
                let same: f32 = foe[i..].iter().take_while(|x| x.0 == *k).map(|x| x.1).sum();
                last = (*k, (below + 0.5 * same) / total);
            }
            rank.push(last.1);
        }
        // 上のほうほど細かく分ける
        let group = |x: f32| ((x.powf(1.4) * RIVER as f32) as usize).min(RIVER - 1);
        let mut cut = vec![0u16; RIVER + 1];
        rank.iter().for_each(|x| cut[group(*x) + 1] += 1);
        (0..RIVER).for_each(|b| cut[b + 1] += cut[b]);
        let mut at = vec![NONE; p.cards.len()];
        v.iter().enumerate().for_each(|(i, x)| at[x.1 as usize] = i as u16);
        Order {
            key: v.iter().map(|x| x.0).collect(),
            card: v.iter().map(|x| p.cards[x.1 as usize]).collect(),
            hand: v.into_iter().map(|x| x.1).collect(),
            at,
            cut,
            rank: rank.into_iter().map(|x| (x * 255.0) as u8).collect(),
        }
    }
}

impl Plan {
    fn new(tree: &Tree, root: usize, n: usize) -> Plan {
        let mut p = Plan { moves: vec![], slots: vec![], first: [usize::MAX; MAX] };
        for s in (0..n).filter(|&s| !tree.nodes[root].st.out[s]) {
            p.first[s] = p.slots.len();
            p.slots.push((s, false));
        }
        let first = p.first;
        p.add(tree, root, first);
        p
    }
    fn add(&mut self, tree: &Tree, id: usize, at: [usize; MAX]) -> usize {
        let m = self.moves.len();
        match &tree.nodes[id].kind {
            Kind::Act { who, acts, kids, .. } => {
                let fold = acts[0].0 == "fold";
                self.moves.push(Move::Act { id, who: *who, slot: at[*who], to: vec![], fold });
                let mut list = vec![];
                for (a, &k) in kids.iter().enumerate() {
                    let s = self.slots.len();
                    self.slots.push((*who, false));
                    let mut next = at;
                    next[*who] = if fold && a == 0 { usize::MAX } else { s };
                    list.push((self.add(tree, k, next), s));
                }
                let Move::Act { to, .. } = &mut self.moves[m] else { unreachable!() };
                *to = list;
            }
            Kind::End { pay } => {
                // 勝ち負けを比べるのは、2 人以上が残った時だけ
                if at.iter().filter(|s| **s != usize::MAX).count() > 1 {
                    at.iter().filter(|s| **s != usize::MAX).for_each(|&s| self.slots[s].1 = true);
                }
                self.moves.push(Move::End { pay: *pay, slots: at });
            }
            Kind::Deal { .. } => unreachable!(),
        }
        m
    }
}

type Part = (usize, usize, Vec<f32>, Vec<f32>);

/// 開くカードの組 1 つぶんの仕事: (次の札, その次の札たち)
type Job = (Card, Vec<Card>);

struct Out {
    acc: Vec<f32>,
    mass: Vec<f32>,
    /// 先のストリートの (段, 置き場所, 値の合計, 重み)
    later: Vec<Part>,
    /// 席ごとの (値の合計, 重みの合計)
    total: Vec<(f64, f64)>,
}

/// 結果を読む側に渡す、判断の場面
#[derive(Clone, Debug)]
pub struct Scene {
    pub who: usize,
    pub acts: Vec<Act>,
    /// (手札, ここまで来る重み, 行動の割合, 行動の EV。降りた時を 0 とする)
    pub hands: Vec<([Card; 2], f32, Vec<f32>, Vec<f32>)>,
    /// 席ごとの、ここまで来た手と重み (降りた人は空)
    pub ranges: Vec<Hands>,
    /// 次に続く場面が今のストリートの判断か
    pub next: Vec<bool>,
}

impl std::ops::Deref for Many {
    type Target = Frame;
    fn deref(&self) -> &Frame {
        &self.frame
    }
}

impl Many {
    /// budget = 1 秒あたりの学習の回数が保てる、木の大きさの目安
    pub fn new(mut t: Table, detail: Detail) -> Result<Many, String> {
        let n = t.sides.len();
        if !(2..=MAX).contains(&n) || !(3..=5).contains(&t.board.len()) {
            return Err("人数かボードが正しくありません".into());
        }
        let bd = bit(&t.board);
        for s in &mut t.sides {
            s.hands.retain(|h| bit(&h.0) & bd == 0 && h.1 > 0.0);
            if s.hands.is_empty() {
                return Err("このボードと両立するハンドがありません".into());
            }
        }
        let street = t.board.len() - 3;
        if street == 2 {
            // 置き場所の並びと番号を一致させるため、はじめから弱い順にしておく
            t.sides.iter_mut().for_each(|s| s.hands.sort_by_key(|h| evaluate(bd | bit(&h.0))));
        }
        let (shape, tree) = match detail {
            Detail::Fixed(s) => (s, build(&t, s).ok_or("ベットの組み合わせが多すぎます")?),
            Detail::Within(ms) => pick(&t, ms)?,
        };
        Ok(Self::make(t.sides.into_iter().map(|s| s.hands).collect(), t.board, tree, shape))
    }

    /// 2 人の時に、正確なソルバーと同じ設定で解く。節の番号は base と同じ
    pub fn two(mut hands: [Hands; 2], board: &[Card], cfg: &TreeConfig) -> Result<(Many, tree::Tree), String> {
        if !(3..=5).contains(&board.len()) {
            return Err("ボードは 3〜5 枚で指定してください".into());
        }
        let bd = bit(board);
        for h in &mut hands {
            h.retain(|h| bit(&h.0) & bd == 0 && h.1 > 0.0);
            if h.is_empty() {
                return Err("このボードと両立するハンドがありません".into());
            }
            if board.len() == 5 {
                h.sort_by_key(|h| evaluate(bd | bit(&h.0)));
            }
        }
        let first = board.len() - 3;
        let base = tree::Tree::build(cfg, first, [hands[0].len(), hands[1].len()])?;
        let mut t = Tree { nodes: vec![], pays: vec![], size: [0; 3] };
        let blank = St { level: 0, base: [0.0; MAX], bet: [0.0; MAX], out: std::array::from_fn(|s| s >= 2), acted: [false; MAX], raises: 0, step: 1.0, next: 0, prev: None, aggr: None };
        for x in &base.nodes {
            let pay = pay_table(cfg, x);
            let mut st = St { level: x.level, ..blank };
            let mut sunk = 0.0;
            let mut end = |v: Vec<Option<(f32, Vec<(f32, [bool; MAX])>)>>| {
                t.pays.push(Pay(v, std::array::from_fn(|p| pay.get(p).map_or(0.0, |x| x.tie - (x.win + x.lose) / 2.0))));
                Kind::End { pay: t.pays.len() - 1 }
            };
            let show = |p: &[game::Pay; 2]| p.iter().map(|p| Some((p.lose, vec![(p.win - p.lose, std::array::from_fn(|s| s < 2))]))).collect::<Vec<_>>();
            let kind = match &x.kind {
                tree::Kind::Action { player, actions, children, .. } => {
                    let slots = if x.level == 0 { hands[*player].len() } else if first + x.level == 2 { RIVER } else { TURN.0 * TURN.1 };
                    let at = t.size[x.level];
                    t.size[x.level] += slots * actions.len();
                    sunk = pay[*player].sunk;
                    Kind::Act { who: *player, acts: actions.iter().map(label).collect(), kids: children.clone(), at }
                }
                tree::Kind::Chance { child } => {
                    // カードを配るだけで勝負になるなら、ここで終わりとみなす
                    let mut c = *child;
                    while let tree::Kind::Chance { child } = base.nodes[c].kind {
                        c = child;
                    }
                    if matches!(base.nodes[c].kind, tree::Kind::Showdown) { end(show(&pay)) } else { Kind::Deal { kid: *child } }
                }
                tree::Kind::Showdown => end(show(&pay)),
                tree::Kind::Fold { winner } => {
                    st.out[1 - winner] = true;
                    end((0..2).map(|s| (s == *winner).then(|| (pay[s].win, vec![]))).collect())
                }
            };
            let price = match &x.kind {
                tree::Kind::Action { player, .. } => {
                    let call = x.commit[1 - player] - x.commit[*player];
                    call / (cfg.pot + x.commit[0] + x.commit[1] - call)
                }
                _ => 0.0,
            };
            t.nodes.push(Node { kind, st, sunk, price, lead: x.st.map_or(Lead::Open, |s| s.lead()) });
        }
        let shape = Shape { raises: cfg.max_bets, bets: [2, 2], later: true };
        Ok((Self::make(hands.into(), board.to_vec(), t, shape), base))
    }

    fn make(hands: Vec<Hands>, board: Vec<Card>, tree: Tree, shape: Shape) -> Many {
        let (n, bd, street) = (hands.len(), bit(&board), board.len() - 3);
        let players: Vec<Player> = (0..n)
            .map(|i| {
                let twin = (0..n)
                    .map(|j| {
                        let mut at = vec![NONE; 1326];
                        hands[j].iter().enumerate().for_each(|(k, h)| at[pair(h.0[0], h.0[1])] = k as u16);
                        hands[i].iter().map(|h| at[pair(h.0[0], h.0[1])]).collect()
                    })
                    .collect();
                let max = hands[i].iter().map(|h| h.1).fold(0.0, f32::max);
                Player { cards: hands[i].iter().map(|h| h.0).collect(), weight: hands[i].iter().map(|h| h.1 / max).collect(), twin }
            })
            .collect();
        // 相手全員の重みを足し合わせたもの
        let field: Vec<Vec<f32>> = (0..n)
            .map(|i| {
                let mut v = vec![0.0; 1326];
                for p in players.iter().enumerate().filter(|x| x.0 != i).map(|x| x.1) {
                    let s: f32 = p.weight.iter().sum();
                    p.cards.iter().zip(&p.weight).for_each(|(c, w)| v[pair(c[0], c[1])] += w / s);
                }
                v
            })
            .collect();
        let left: Vec<Card> = (0..52).filter(|c| bd >> c & 1 == 0).collect();
        let pairs: Vec<[Card; 2]> = match street {
            0 => left.iter().flat_map(|&b| left.iter().filter(move |&&a| a < b).map(move |&a| [a, b])).collect(),
            1 => left.iter().map(|&c| [board[3], c]).collect(),
            _ => vec![[board[3], board[4]]],
        };
        let made: Vec<(usize, Final)> = pairs
            .par_iter()
            .map(|c| {
                let full = bd | bit(c);
                let mut all = vec![0u32; 1326];
                for b in 0..52u8 {
                    for a in 0..b {
                        let m = 1u64 << a | 1 << b;
                        if full & m == 0 {
                            all[pair(a, b)] = evaluate(full | m);
                        }
                    }
                }
                (pair(c[0], c[1]), Final { seat: (0..n).map(|i| Order::new(&players[i], full, &all, &field[i])).collect() })
            })
            .collect();
        let mut finals: Vec<Option<Final>> = (0..1326).map(|_| None).collect();
        made.into_iter().for_each(|(i, f)| finals[i] = Some(f));
        let turn: Vec<Vec<Vec<u8>>> = if street > 0 {
            vec![]
        } else {
            (0..52u8)
                .into_par_iter()
                .map(|c| {
                    if bd >> c & 1 == 1 {
                        return vec![];
                    }
                    (0..n)
                        .map(|i| {
                            let m = players[i].cards.len();
                            let (mut s, mut q, mut k) = (vec![0.0f32; m], vec![0.0f32; m], vec![0.0f32; m]);
                            for &r in left.iter().filter(|&&r| r != c) {
                                let o = &finals[pair(c, r)].as_ref().unwrap().seat[i];
                                for (&h, &x) in o.hand.iter().zip(&o.rank) {
                                    let x = x as f32 / 255.0;
                                    s[h as usize] += x;
                                    q[h as usize] += x * x;
                                    k[h as usize] += 1.0;
                                }
                            }
                            (0..m)
                                .map(|h| {
                                    let k = k[h].max(1.0);
                                    let mean = s[h] / k;
                                    let wide = (q[h] / k - mean * mean).max(0.0).sqrt();
                                    let a = ((mean.powf(1.3) * TURN.0 as f32) as usize).min(TURN.0 - 1);
                                    let b = WIDE.iter().filter(|x| wide >= **x).count();
                                    (a * TURN.1 + b) as u8
                                })
                                .collect()
                        })
                        .collect()
                })
                .collect()
        };
        let dealt: std::collections::HashSet<usize> = tree.nodes.iter().filter_map(|x| if let Kind::Deal { kid } = x.kind { Some(kid) } else { None }).collect();
        let plans = tree.nodes.iter().enumerate().map(|(i, x)| {
            let last = street + x.st.level == 2;
            let start = i == 0 && last || matches!(&x.kind, Kind::End { .. }) && !last && x.st.out.iter().filter(|o| !**o).count() > 1 || last && dealt.contains(&i);
            start.then(|| Plan::new(&tree, i, n))
        });
        let plans = plans.collect();
        let size = tree.size[0];
        let regions = |k: usize| (0..k).map(|_| Default::default()).collect();
        let pair_only = players.len() == 2;
        Many {
            now: Region { regret: vec![0.0; size], sum: vec![0.0; size], seen: [0; MAX] },
            turns: regions(if street < 2 { 52 } else { 0 }),
            rivers: regions(if street == 0 { 52 * KINDS } else { 0 }),
            frame: Arc::new(Frame { tree, board, players, finals, turn, plans, shape }),
            only: None,
            iterations: 0,
            // 2 人なら 1 人ずつ直すほうが速く近づく。3 人以上では、全員を同時に直すほうがよかった
            tune: Tune { turns: if !pair_only && street == 0 { 8 } else { 16 }, rivers: 1, up: 2.5, down: 0.0, add: 4.0, share: true, turnwise: pair_only },
            done: None,
        }
    }

    fn street(&self) -> usize {
        self.board.len() - 3
    }

    /// 席ごとの手札と重み。結果の並びはこの順
    pub fn hands(&self) -> Vec<Hands> {
        self.players.iter().map(|p| p.cards.iter().copied().zip(p.weight.iter().copied()).collect()).collect()
    }

    /// 今回の学習で直す人。None なら全員
    fn learner(&self) -> Option<usize> {
        self.only.or_else(|| self.tune.turnwise.then(|| self.iterations as usize % self.players.len()))
    }

    /// 席 me 以外が、平均の戦略を癖に沿って崩した打ち方で固定された時の、me の打ち方を学ぶための写し
    pub fn against(&self, me: usize, habits: &[Traits]) -> Many {
        let moves = |acts: &[Act]| acts.iter().map(|a| kind_of(a.0)).collect::<Vec<Habit>>();
        // 今のストリートは、手ごとの強さの順位で崩す
        let mut now = self.shares(&self.now.sum);
        let rank = self.ranks();
        let crowd = |x: &Node| x.st.out.iter().filter(|o| !**o).count() > 2;
        let bd = bit(&self.board);
        let mut p = vec![];
        for x in &self.tree.nodes {
            let Kind::Act { who, acts, at, .. } = &x.kind else { continue };
            if x.st.level > 0 || *who == me {
                continue;
            }
            let (n, na, m) = (self.players[*who].cards.len(), acts.len(), moves(acts));
            for h in 0..n {
                p.clear();
                p.extend((0..na).map(|a| now[at + a * n + h]));
                let c = &self.players[*who].cards[h];
                let seen = if habits[*who].habit.is_some() { feel(rank[*who][h], bit(c), bd) } else { rank[*who][h] };
                bend(&habits[*who], &Setting::post(self.board.len() - 2, x.price, x.lead, crowd(x)), &m, &mut p, Sight { rank: rank[*who][h], feel: seen });
                (0..na).for_each(|a| now[at + a * n + h] = p[a]);
            }
        }
        // 先のストリートは、組の強さで崩す
        let part = |level: usize, r: &Region| {
            let mut v = self.groups(level, &r.sum);
            let river = self.street() + level == 2;
            let slots = if river { RIVER } else { TURN.0 * TURN.1 };
            let mut p = vec![];
            for x in self.tree.nodes.iter().filter(|x| x.st.level == level) {
                let Kind::Act { who, acts, at, .. } = &x.kind else { continue };
                if *who == me {
                    continue;
                }
                let (na, m) = (acts.len(), moves(acts));
                for b in 0..slots {
                    let s = if river { ((b as f32 + 0.5) / RIVER as f32).powf(1.0 / 1.4) } else { (((b / TURN.1) as f32 + 0.5) / TURN.0 as f32).powf(1.0 / 1.3) };
                    let v = &mut v[at + b * na..][..na];
                    p.clear();
                    p.extend_from_slice(v);
                    bend(&habits[*who], &Setting::post(self.board.len() - 2 + level, x.price, x.lead, crowd(x)), &m, &mut p, Sight { rank: s, feel: s });
                    v.copy_from_slice(&p);
                }
            }
            Region { regret: v.clone(), sum: v, seen: [0; MAX] }
        };
        Many {
            frame: self.frame.clone(),
            only: Some(me),
            now: Region { regret: now.clone(), sum: now, seen: [0; MAX] },
            turns: self.turns.iter().map(|r| if r.sum.is_empty() { Region::default() } else { part(1, r) }).collect(),
            rivers: self.rivers.iter().map(|r| if r.sum.is_empty() { Region::default() } else { part(2, r) }).collect(),
            iterations: 0,
            tune: self.tune,
            done: None,
        }
    }

    /// 今のボードでの手の強さの順位 (0〜1)。全員の候補を合わせた中で数える
    pub fn ranks(&self) -> Vec<Vec<f32>> {
        let bd = bit(&self.board);
        order(&self.players.iter().map(|p| p.cards.iter().map(|c| evaluate(bd | bit(c))).collect()).collect::<Vec<_>>())
    }

    fn left(&self) -> Vec<Card> {
        let m = bit(&self.board);
        (0..52).filter(|c| m >> c & 1 == 0).collect()
    }

    /// 今のストリートの割合。並びは [節 + 行動 * 手の数 + 手]
    fn shares(&self, from: &[f32]) -> Vec<f32> {
        let mut out = vec![0.0; from.len()];
        for x in &self.tree.nodes {
            let Kind::Act { who, acts, at, .. } = &x.kind else { continue };
            if x.st.level > 0 {
                continue;
            }
            let (n, na) = (self.players[*who].cards.len(), acts.len());
            for h in 0..n {
                let s: f32 = (0..na).map(|a| from[at + a * n + h].max(0.0)).sum();
                for a in 0..na {
                    out[at + a * n + h] = if s > 0.0 { from[at + a * n + h].max(0.0) / s } else { 1.0 / na as f32 };
                }
            }
        }
        out
    }

    /// 先のストリートの割合。並びは [節 + 組 * 行動の数 + 行動]
    fn groups(&self, level: usize, from: &[f32]) -> Vec<f32> {
        let mut out = vec![0.0; self.tree.size[level]];
        let slots = if self.street() + level == 2 { RIVER } else { TURN.0 * TURN.1 };
        for x in self.tree.nodes.iter().filter(|x| x.st.level == level) {
            let Kind::Act { acts, at, .. } = &x.kind else { continue };
            let (na, end) = (acts.len(), at + slots * acts.len());
            if from.is_empty() {
                out[*at..end].fill(1.0 / na as f32);
            } else {
                normal(&from[*at..end], na, &mut out[*at..end]);
            }
        }
        out
    }

    /// 組ごとの合計から、先のストリートの後悔値と平均を直す
    fn teach(&self, level: usize, r: &mut Region, acc: &[f32], own: &[f32], sig: &[f32], only: Option<usize>) {
        if r.regret.is_empty() {
            r.regret = vec![0.0; self.tree.size[level]];
            r.sum = vec![0.0; self.tree.size[level]];
        }
        r.seen.iter_mut().enumerate().filter(|x| only.is_none_or(|o| o == x.0)).for_each(|x| *x.1 += 1);
        let f = r.seen.map(|k| self.tune.at(k.max(1)));
        let slots = if self.street() + level == 2 { RIVER } else { TURN.0 * TURN.1 };
        for x in self.tree.nodes.iter().filter(|x| x.st.level == level) {
            let Kind::Act { who, acts, at, .. } = &x.kind else { continue };
            if only.is_some_and(|o| o != *who) {
                continue;
            }
            let (na, f) = (acts.len(), &f[*who]);
            for i in (*at..at + slots * na).step_by(na) {
                let v: f32 = (i..i + na).map(|k| acc[k] * sig[k]).sum();
                for k in i..i + na {
                    let x = r.regret[k];
                    r.regret[k] = x * if x > 0.0 { f.up } else { f.down } + acc[k] - v;
                    r.sum[k] = r.sum[k] * f.add + own[i] * sig[k];
                }
            }
        }
    }

    /// 1 組のカードの開き方をたどる
    fn run(&self, job: &Job, now: &[f32], plan: &HashMap<(usize, usize), Vec<f32>>, learn: bool) -> Out {
        let street = self.street();
        let np = self.players.len();
        let near = self.near(job.0);
        let first: &[f32] = if street < 2 { &plan[&(1, near)] } else { &[] };
        let mut later = vec![];
        let zero = |l: usize| vec![0.0f32; if l == 0 || learn { self.tree.size[l] } else { 0 }];
        let mut w = Walk {
            g: self,
            now,
            fin: self.finals.iter().flatten().next().unwrap(),
            live: vec![],
            turn: self.turn.get(job.0 as usize).map(|v| &v[..]),
            sig: [&[], first, &[]],
            acc: [zero(0), zero(1), vec![]],
            own: [vec![], zero(1), vec![]],
            mass: vec![0.0; if learn { 0 } else { self.tree.size[0] }],
            learn,
            only: learn && self.learner().is_some(),
            pool: vec![],
            lanes: vec![],
            room: ROOM.with(|r| std::mem::take(&mut *r.borrow_mut())),
        };
        let mut total = vec![(0.0, 0.0); np];
        let turn = self.learner().filter(|_| w.only);
        for &r in &job.1 {
            let cards = [job.0, r];
            w.fin = self.finals[match street {
                0 => pair(job.0, r),
                1 => pair(self.board[3], job.0),
                _ => pair(self.board[3], self.board[4]),
            }]
            .as_ref()
            .unwrap();
            let open = if street == 0 { bit(&cards) } else if street == 1 { bit(&cards[..1]) } else { 0 };
            w.live = self.players.iter().map(|p| p.cards.iter().map(|c| (bit(c) & open == 0) as u8 as f32).collect()).collect();
            let start: Vec<Vec<f32>> = self.players.iter().zip(&w.live).map(|(p, l)| p.weight.iter().zip(l).map(|(a, b)| a * b).collect()).collect();
            let reach: [&[f32]; MAX] = std::array::from_fn(|s| start.get(s).map_or(&[][..], |v| &v[..]));
            let mut out: [Vec<f32>; MAX] = std::array::from_fn(|s| start.get(s).map_or(vec![], |v| vec![0.0; v.len()]));
            if street > 0 {
                w.go(0, &reach, turn, &mut out);
            } else {
                let k = self.far(job.0, r);
                w.sig[2] = &plan[&(2, k)];
                (w.acc[2], w.own[2]) = (zero(2), zero(2));
                w.go(0, &reach, turn, &mut out);
                if learn {
                    later.push((2, k, std::mem::take(&mut w.acc[2]), std::mem::take(&mut w.own[2])));
                }
            }
            if !learn {
                for i in 0..np {
                    let mut m = start[i].clone();
                    let mut one = vec![0.0; m.len()];
                    for j in (0..np).filter(|&j| j != i) {
                        meets(&self.players[i].cards, &self.players[j].cards, &self.players[i].twin[j], &start[j], &mut one);
                        times(&mut m, &one);
                    }
                    total[i].1 += m.iter().map(|x| *x as f64).sum::<f64>();
                    total[i].0 += out[i].iter().zip(&start[i]).map(|(a, b)| (a * b) as f64).sum::<f64>();
                }
            }
        }
        if learn && street < 2 {
            later.push((1, near, std::mem::take(&mut w.acc[1]), std::mem::take(&mut w.own[1])));
        }
        ROOM.with(|r| *r.borrow_mut() = std::mem::take(&mut w.room));
        Out { acc: std::mem::take(&mut w.acc[0]), mass: w.mass, later, total }
    }

    /// 次の札の戦略の置き場所
    fn near(&self, c: Card) -> usize {
        if self.tune.share { texture(&self.board, c) } else { c as usize }
    }
    /// その次の札の戦略の置き場所
    fn far(&self, t: Card, r: Card) -> usize {
        let all: Vec<Card> = self.board.iter().copied().chain([t]).collect();
        self.near(t) * KINDS + texture(&all, r)
    }

    /// 仕事の中で使う、先のストリートの割合を先に求めておく
    fn plan(&self, jobs: &[Job], learn: bool) -> HashMap<(usize, usize), Vec<f32>> {
        let mut keys: Vec<(usize, usize)> = vec![];
        for (t, rs) in jobs.iter().filter(|_| self.street() < 2) {
            keys.push((1, self.near(*t)));
            if self.street() == 0 {
                keys.extend(rs.iter().map(|&r| (2, self.far(*t, r))));
            }
        }
        keys.sort_unstable();
        keys.dedup();
        keys.into_par_iter()
            .map(|(l, k)| {
                let r = if l == 1 { &self.turns[k] } else { &self.rivers[k] };
                ((l, k), self.groups(l, if learn { &r.regret } else { &r.sum }))
            })
            .collect()
    }

    /// k 回目の学習で開くカード。どの札も同じ回数ずつ出るように、決まった順に回す
    fn jobs(&self, k: usize) -> Vec<Job> {
        let left = self.left();
        let n = left.len();
        match self.street() {
            0 => (0..self.tune.turns.min(n))
                .map(|i| {
                    let t = (k * self.tune.turns + i) * 17 % n;
                    // 同じターンの札には、来るたびに別のリバーを組み合わせる
                    let (lap, m) = ((k * self.tune.turns + i) / n, self.tune.rivers);
                    (left[t], (0..m).map(|j| left[(t + 1 + (lap * m + j) * 13 % (n - 1)) % n]).collect())
                })
                .collect(),
            1 => (0..self.tune.turns.min(n)).map(|i| left[(k * self.tune.turns + i) * 17 % n]).map(|c| (c, vec![c])).collect(),
            _ => vec![(0, vec![0])],
        }
    }

    fn add_up(parts: &[Vec<f32>]) -> Vec<f32> {
        let mut sum = vec![0.0f32; parts[0].len()];
        sum.par_chunks_mut(8192).enumerate().for_each(|(i, s)| parts.iter().for_each(|p| scaled(s, &p[i * 8192..][..s.len()], 1.0)));
        sum
    }

    pub fn step(&mut self) {
        let now = self.shares(&self.now.regret);
        let jobs = self.jobs(self.iterations as usize);
        let plan = self.plan(&jobs, true);
        let (mut parts, mut later) = (vec![], BTreeMap::<(usize, usize), Vec<(Vec<f32>, Vec<f32>)>>::new());
        for o in jobs.par_iter().map(|j| self.run(j, &now, &plan, true)).collect::<Vec<Out>>() {
            parts.push(o.acc);
            o.later.into_iter().for_each(|(l, k, a, m)| later.entry((l, k)).or_default().push((a, m)));
        }
        let acc = Self::add_up(&parts);
        let only = self.learner();
        let mut put: Vec<((usize, usize), Region)> = later.keys().map(|&(l, k)| ((l, k), std::mem::take(if l == 1 { &mut self.turns[k] } else { &mut self.rivers[k] }))).collect();
        put.par_iter_mut().for_each(|(key, r)| {
            let v = &later[key];
            let (mut a, mut m) = (v[0].0.clone(), v[0].1.clone());
            for x in &v[1..] {
                scaled(&mut a, &x.0, 1.0);
                scaled(&mut m, &x.1, 1.0);
            }
            self.teach(key.0, r, &a, &m, &plan[key], only);
        });
        put.into_iter().for_each(|((l, k), r)| *(if l == 1 { &mut self.turns[k] } else { &mut self.rivers[k] }) = r);
        self.iterations += 1;
        self.done = None;
        let f = self.tune.at(if only.is_some() && self.only.is_none() { self.iterations.div_ceil(self.players.len() as u32) } else { self.iterations });
        let reach = self.reaches(&now);
        let g = self.frame.clone();
        for (id, x) in g.tree.nodes.iter().enumerate().filter(|x| x.1.st.level == 0) {
            let Kind::Act { who, acts, at, .. } = &x.kind else { continue };
            if only.is_some_and(|o| o != *who) {
                continue;
            }
            let (n, na) = (g.players[*who].cards.len(), acts.len());
            for h in 0..n {
                let v: f32 = (0..na).map(|a| acc[at + a * n + h] * now[at + a * n + h]).sum();
                for a in 0..na {
                    let k = at + a * n + h;
                    let r = self.now.regret[k];
                    self.now.regret[k] = r * if r > 0.0 { f.up } else { f.down } + acc[k] - v;
                    self.now.sum[k] = self.now.sum[k] * f.add + (reach[id][h] + TRACE * g.players[*who].weight[h]) * now[k];
                }
            }
        }
    }

    /// 今のストリートの節ごとの、動く人がここまで来る重み
    fn reaches(&self, now: &[f32]) -> Vec<Vec<f32>> {
        let mut all: Vec<Vec<f32>> = vec![vec![]; self.tree.nodes.len()];
        self.spread(0, now, self.players.iter().map(|p| p.weight.clone()).collect(), &mut all);
        all
    }
    fn spread(&self, id: usize, now: &[f32], reach: Vec<Vec<f32>>, all: &mut [Vec<f32>]) {
        let x = &self.tree.nodes[id];
        let Kind::Act { who, kids, at, .. } = &x.kind else { return };
        if x.st.level > 0 {
            return;
        }
        let n = reach[*who].len();
        for (a, &k) in kids.iter().enumerate() {
            let mut r = reach.clone();
            times(&mut r[*who], &now[at + a * n..][..n]);
            self.spread(k, now, r, all);
        }
        all[id] = reach[*who].clone();
    }

    /// 平均戦略での値を求める。rivers = フロップで、ターンの札 1 枚ごとに開くリバーの数。戻り値は席ごとの EV
    pub fn finish(&mut self, rivers: usize) -> Vec<f32> {
        let now = self.shares(&self.now.sum);
        let left = self.left();
        let n = left.len();
        let jobs: Vec<Job> = match self.street() {
            0 => (0..n).map(|t| (left[t], (0..rivers.min(n - 1)).map(|j| left[(t + 1 + (j * (n - 1) / rivers.min(n - 1) + t * 5) % (n - 1)) % n]).collect())).collect(),
            1 => left.iter().map(|&c| (c, vec![c])).collect(),
            _ => vec![(0, vec![0])],
        };
        let plan = self.plan(&jobs, false);
        let mut parts: Vec<Out> = jobs.par_iter().map(|j| self.run(j, &now, &plan, false)).collect();
        let total: Vec<f32> = (0..self.players.len())
            .map(|i| {
                let (a, b) = parts.iter().fold((0.0, 0.0), |(a, b), p| (a + p.total[i].0, b + p.total[i].1));
                (a / b) as f32
            })
            .collect();
        let half = |k: usize, parts: &mut Vec<Out>, f: &dyn Fn(&mut Out) -> Vec<f32>| {
            let v: Vec<Vec<f32>> = parts.iter_mut().enumerate().filter(|(i, _)| parts_half(*i, k, n)).map(|x| f(x.1)).collect();
            Self::add_up(&v)
        };
        let one = self.street() == 2;
        let sum = [0, 1].map(|k| if one && k == 1 { vec![] } else { half(k, &mut parts, &|p| std::mem::take(&mut p.acc)) });
        let mass = [0, 1].map(|k| if one && k == 1 { vec![] } else { half(k, &mut parts, &|p| std::mem::take(&mut p.mass)) });
        self.done = Some(Table1 { sum, mass });
        total
    }

    /// 誤差の目安 (BB): 今のストリートで 1 人だけが打ち方を最善に変えた時の得を、全員で平均したもの。
    /// カードの開き方を 2 組に分け、片方で選んだ最善をもう片方で確かめるので、偶然の当たりは数えない
    pub fn gap(&self) -> f32 {
        let d = self.done.as_ref().unwrap();
        let now = self.shares(&self.now.sum);
        let reach = self.reaches(&now);
        let folded = self.folded(&now);
        let np = self.players.len();
        let mut gain = 0.0f64;
        let turns = if d.sum[1].is_empty() { vec![(0, 0)] } else { vec![(0, 1), (1, 0)] };
        // 出発点での重みの合計
        let base: Vec<f64> = (0..np)
            .map(|i| {
                let mut m = self.players[i].weight.clone();
                let mut one = vec![0.0; m.len()];
                for j in (0..np).filter(|&j| j != i) {
                    meets(&self.players[i].cards, &self.players[j].cards, &self.players[i].twin[j], &self.players[j].weight, &mut one);
                    times(&mut m, &one);
                }
                m.iter().map(|x| *x as f64).sum()
            })
            .collect();
        for (id, x) in self.tree.nodes.iter().enumerate().filter(|x| x.1.st.level == 0) {
            let Kind::Act { who, acts, at, .. } = &x.kind else { continue };
            let (n, na) = (self.players[*who].cards.len(), acts.len());
            for &(p, q) in &turns {
                // 1 組の合計を、カードの開き方 1 通りあたりに直す
                let runs = self.runs(d, q);
                for h in 0..n {
                    let v = |s: usize, a: usize| d.sum[s][at + a * n + h];
                    let best = (0..na).max_by(|&a, &b| v(p, a).total_cmp(&v(p, b))).unwrap();
                    let mean: f32 = (0..na).map(|a| v(q, a) * now[at + a * n + h]).sum();
                    gain += ((v(q, best) - mean) * reach[id][h] * folded[id]) as f64 / runs / base[*who] / turns.len() as f64;
                }
            }
        }
        (gain / np as f64).max(0.0) as f32
    }

    /// 1 組に入っているカードの開き方の数 (重なる手を除いた後の割合も含む)
    fn runs(&self, d: &Table1, k: usize) -> f64 {
        let Kind::Act { who, at, .. } = &self.tree.nodes[0].kind else { return 1.0 };
        let p = &self.players[*who];
        let mut m = vec![1.0f32; p.cards.len()];
        let mut one = vec![0.0; m.len()];
        for j in (0..self.players.len()).filter(|&j| j != *who && !self.tree.nodes[0].st.out[j]) {
            meets(&p.cards, &self.players[j].cards, &p.twin[j], &self.players[j].weight, &mut one);
            times(&mut m, &one);
        }
        let (a, b) = (0..m.len()).fold((0.0, 0.0), |(a, b), h| (a + (d.mass[k][at + h] * p.weight[h]) as f64, b + (m[h] * p.weight[h]) as f64));
        (a / b).max(1e-9)
    }

    /// 節ごとの、途中で降りた人がその降り方をする割合の積
    fn folded(&self, now: &[f32]) -> Vec<f32> {
        let mut out = vec![1.0; self.tree.nodes.len()];
        let mut stack = vec![(0usize, self.players.iter().map(|p| p.weight.clone()).collect::<Vec<_>>(), 1.0f32)];
        while let Some((id, reach, f)) = stack.pop() {
            out[id] = f;
            let x = &self.tree.nodes[id];
            let Kind::Act { who, acts, kids, at } = &x.kind else { continue };
            if x.st.level > 0 {
                continue;
            }
            let n = reach[*who].len();
            for (a, &k) in kids.iter().enumerate() {
                let mut r = reach.clone();
                times(&mut r[*who], &now[at + a * n..][..n]);
                let g = if acts[a].0 == "fold" { r[*who].iter().sum::<f32>() / self.players[*who].weight.iter().sum::<f32>() } else { 1.0 };
                stack.push((k, r, f * g));
            }
        }
        out
    }

    /// 今のストリートの判断ごとの (節の番号, 平均戦略, 行動の EV)。並びは [行動 * 手の数 + 手]。先に finish を呼んでおく
    pub fn sheet(&self) -> Vec<(usize, Vec<f32>, Vec<f32>)> {
        let now = self.shares(&self.now.sum);
        let d = self.done.as_ref().unwrap();
        let get = |v: &[Vec<f32>; 2], i: usize| v.iter().filter(|v| !v.is_empty()).map(|v| v[i]).sum::<f32>();
        let mut out = vec![];
        for (id, x) in self.tree.nodes.iter().enumerate().filter(|x| x.1.st.level == 0) {
            let Kind::Act { who, acts, at, .. } = &x.kind else { continue };
            let (n, na) = (self.players[*who].cards.len(), acts.len());
            let ev = (0..n * na).map(|i| (get(&d.sum, at + i), get(&d.mass, at + i % n))).map(|(s, m)| if m > 1e-9 { s / m - x.sunk } else { 0.0 }).collect();
            out.push((id, now[*at..at + n * na].to_vec(), ev));
        }
        out
    }

    /// 残っている人の、最後まで全員が残った時に勝つ割合 (引き分けは人数で分ける)。reach = 席ごとの手の重み (降りた人は空)
    pub fn equity(&self, reach: &[Vec<f32>]) -> Vec<Vec<f32>> {
        let here: Vec<usize> = (0..reach.len()).filter(|&s| !reach[s].is_empty()).collect();
        let list: Vec<&Final> = self.finals.iter().flatten().collect();
        let zero = || reach.iter().map(|r| (vec![0.0f32; r.len()], vec![0.0f32; r.len()])).collect::<Vec<_>>();
        let sum = list
            .par_chunks(16)
            .map(|part| {
                let mut acc = zero();
                let (mut win, mut upto, mut every) = (vec![], vec![], vec![]);
                for f in part {
                    let row: Vec<Vec<Lane>> = (0..reach.len())
                        .map(|s| if reach[s].is_empty() { vec![] } else { f.seat[s].hand.iter().map(|&h| [reach[s][h as usize], 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]).chain([[0.0; K]]).collect() })
                        .collect();
                    for &i in &here {
                        let me = &f.seat[i];
                        let n = me.hand.len();
                        let pts = points(here.len() - 1);
                        let mut share = vec![vec![1.0f32; n]; pts.len()];
                        let mut all = vec![1.0f32; n];
                        for &j in here.iter().filter(|&&j| j != i) {
                            let you = &f.seat[j];
                            let m = you.hand.len();
                            let twin: Vec<u16> = me.hand.iter().map(|&h| self.players[i].twin[j][h as usize]).map(|x| if x == NONE { NONE } else { you.at[x as usize] }).map(|x| if x == NONE { m as u16 } else { x }).collect();
                            [&mut win, &mut upto, &mut every].into_iter().for_each(|v| v.resize(n, [0.0; K]));
                            sweep(&me.key, &me.card, &you.key, &you.card, &twin, &row[j], &mut win, &mut upto, &mut every);
                            for h in 0..n {
                                for (s, (x, _)) in share.iter_mut().zip(pts) {
                                    s[h] *= win[h][0] + x * (upto[h][0] - win[h][0]);
                                }
                                all[h] *= every[h][0];
                            }
                        }
                        for (p, &h) in me.hand.iter().enumerate() {
                            acc[i].0[h as usize] += share.iter().zip(pts).map(|(s, (_, w))| s[p] * w).sum::<f32>();
                            acc[i].1[h as usize] += all[p];
                        }
                    }
                }
                acc
            })
            .collect::<Vec<_>>();
        let mut all = zero();
        for x in &sum {
            for (a, b) in all.iter_mut().zip(x) {
                scaled(&mut a.0, &b.0, 1.0);
                scaled(&mut a.1, &b.1, 1.0);
            }
        }
        all.into_iter().map(|(a, b)| a.iter().zip(&b).map(|(a, b)| if *b > 1e-9 { a / b } else { 0.0 }).collect()).collect()
    }

    /// 行動をたどった後の、席ごとの手と重み (降りた人は空)
    pub fn reach(&self, path: &[usize]) -> Option<Vec<Hands>> {
        Some(self.follow(path, &self.shares(&self.now.sum))?.1.iter().zip(&self.players).map(|(r, p)| p.cards.iter().copied().zip(r.iter().copied()).collect()).collect())
    }

    fn follow(&self, path: &[usize], now: &[f32]) -> Option<(usize, Vec<Vec<f32>>)> {
        let mut reach: Vec<Vec<f32>> = self.players.iter().map(|p| p.weight.clone()).collect();
        let mut id = 0;
        for &a in path {
            let Kind::Act { who, acts, kids, at } = &self.tree.nodes[id].kind else { return None };
            id = *kids.get(a)?;
            let n = reach[*who].len();
            times(&mut reach[*who], &now[at + a * n..][..n]);
            if acts[a].0 == "fold" {
                reach[*who].clear();
            }
        }
        Some((id, reach))
    }

    /// 今のストリートの行動をたどった先の場面。判断の場面でなければ None
    pub fn scene(&self, path: &[usize]) -> Option<Scene> {
        let now = self.shares(&self.now.sum);
        let (id, reach) = self.follow(path, &now)?;
        let node = &self.tree.nodes[id];
        let ranges = reach.iter().zip(&self.players).map(|(r, p)| p.cards.iter().copied().zip(r.iter().copied()).collect()).collect();
        let Kind::Act { who, acts, kids, at } = &node.kind else { return None };
        if node.st.level > 0 {
            return None;
        }
        let (n, na) = (self.players[*who].cards.len(), acts.len());
        let d = self.done.as_ref();
        let hands = (0..n)
            .map(|h| {
                let ev = (0..na)
                    .map(|a| {
                        let Some(d) = d else { return 0.0 };
                        let get = |v: &[Vec<f32>; 2], i: usize| v.iter().filter(|v| !v.is_empty()).map(|v| v[i]).sum::<f32>();
                        let m = get(&d.mass, at + h);
                        if m > 0.0 { get(&d.sum, at + a * n + h) / m - node.sunk } else { 0.0 }
                    })
                    .collect();
                (self.players[*who].cards[h], reach[*who][h], (0..na).map(|a| now[at + a * n + h]).collect(), ev)
            })
            .collect();
        Some(Scene { who: *who, acts: acts.clone(), hands, ranges, next: kids.iter().map(|&k| matches!(self.tree.nodes[k].kind, Kind::Act { .. }) && self.tree.nodes[k].st.level == 0).collect() })
    }

    /// 大きさの目安: (節の数, リバーの部分木の数, 今のストリートの判断の数)
    pub fn scale(&self) -> (usize, usize, usize) {
        (self.tree.nodes.len(), self.plans.iter().flatten().count(), self.tree.nodes.iter().filter(|x| x.st.level == 0 && matches!(x.kind, Kind::Act { .. })).count())
    }
}

/// 2 組に分ける時の分け方。隣り合う札 (同じ数字でスート違い) が片方に寄らないようにする
fn parts_half(i: usize, k: usize, n: usize) -> bool {
    n < 2 || (i / 2 + i) % 2 == k
}

thread_local!(static ROOM: RefCell<Vec<f32>> = const { RefCell::new(vec![]) });

/// 1 回の学習にかかる時間の目安 (ミリ秒)。8 コア 16 スレッドの PC で測った値に合わせてある
fn cost(t: &Table, tree: &Tree) -> f32 {
    let n = t.sides.len() as f32;
    let wide = 0.35 + 0.65 * t.sides.iter().map(|s| s.hands.len()).sum::<usize>() as f32 / n / 416.0;
    let runs = tree.nodes.iter().filter(|x| matches!(x.kind, Kind::Deal { .. })).count() as f32;
    let nodes = tree.nodes.len() as f32;
    let one = [0.65 * (0.006 * nodes + 0.085 * runs), 0.006 * nodes + 0.085 * runs, 0.0075 * nodes][t.board.len() - 3];
    one * (n / 4.0).powf(0.7) * wide
}

/// 1 回の学習が ms ミリ秒で済む範囲で、一番細かい読み方を選ぶ。
/// (これから先のベットとレイズの回数, 先のストリートでベットが起こる人数の上限, 2 人の時のレイズ)
fn pick(t: &Table, ms: f32) -> Result<(Shape, Tree), String> {
    const STEPS: [(u8, [usize; 2], bool); 6] = [(4, [2, 2], true), (3, [2, 2], true), (2, [2, 2], true), (1, [2, 2], true), (1, [2, 0], false), (1, [0, 0], false)];
    let begun = t.mid.map_or(0, |m| m.raises);
    let mut last = None;
    for (raises, bets, later) in &STEPS[if t.board.len() == 5 { 0 } else { 2 }..] {
        let shape = Shape { raises: begun + raises, bets: *bets, later: *later };
        if let Some(tree) = build(t, shape) {
            let fits = cost(t, &tree) <= ms;
            last = Some((shape, tree));
            if fits {
                break;
            }
        }
    }
    last.ok_or("ベットの組み合わせが多すぎます".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hands(s: &str) -> Hands {
        s.split(' ').map(|h| parse_cards(h).unwrap()).map(|c| ([c[0], c[1]], 1.0)).collect()
    }

    /// 札の重ならない 3 人のリバー。残りの額がそれぞれ違うので、別ポットもできる
    fn river() -> Table {
        let side = |h: &str, put: f32, left: f32| Side { hands: hands(h), put, left };
        Table {
            sides: vec![side("KsKc 9s8s Ad4d 6h6s", 4.0, 7.0), side("7s7h QhJh Ah2h Tc3c", 4.0, 30.0), side("KdQd 5s5c JsTs 8c2s", 4.0, 60.0)],
            gone: vec![1.0],
            dead: 1.5,
            rake: 0.05,
            rake_cap: 3.0,
            icm: None,
            board: parse_cards("Kh7d2c9cJd").unwrap(),
            mid: None,
            aggressor: None,
        }
    }

    /// 平均の戦略どおりに打った時の損益を、配り方ごとに最後までたどって足す
    fn walk(t: &Table, m: &Many, path: &mut Vec<usize>, pick: [usize; 3], bet: [f32; 3], out: [bool; 3], p: f64, sum: &mut [f64; 3]) {
        if p == 0.0 {
            return;
        }
        if let Some(sc) = m.scene(path) {
            let cards = t.sides[sc.who].hands[pick[sc.who]].0;
            let h = sc.hands.iter().find(|h| h.0 == cards).unwrap();
            for (a, (name, to)) in sc.acts.iter().enumerate() {
                let (mut bet, mut out) = (bet, out);
                match *name {
                    "fold" => out[sc.who] = true,
                    "check" => {}
                    _ => bet[sc.who] = *to,
                }
                path.push(a);
                walk(t, m, path, pick, bet, out, p * h.2[a] as f64, sum);
                path.pop();
            }
            return;
        }
        let bd = bit(&t.board);
        let mut put: Vec<f32> = (0..3).map(|s| t.sides[s].put + bet[s]).collect();
        let mut left: Vec<f32> = (0..3).map(|s| t.sides[s].left - bet[s]).collect();
        // 誰も受けていない分は戻る
        let top = (0..3).max_by(|&a, &b| put[a].total_cmp(&put[b])).unwrap();
        let second = (0..3).filter(|&s| s != top).map(|s| put[s]).fold(0.0, f32::max);
        left[top] += put[top] - second;
        put[top] = second;
        let alive: Vec<Option<u32>> = (0..3).map(|s| (!out[s]).then(|| evaluate(bd | bit(&t.sides[s].hands[pick[s]].0)))).chain([None]).collect();
        let all: Vec<f32> = put.iter().chain(&t.gone).copied().collect();
        let pot = all.iter().sum::<f32>() + t.dead;
        let keep = 1.0 - (pot * t.rake).min(t.rake_cap) / pot;
        let got = crate::multi::divide(&all, t.dead, &alive);
        (0..3).for_each(|s| sum[s] += p * (left[s] + got[s] * keep - t.sides[s].left) as f64);
    }

    #[test]
    fn three_way_river_matches_a_full_walk() {
        let t = river();
        let mut m = Many::new(t.clone(), Detail::Fixed(Shape { raises: 3, bets: [3, 3], later: true })).unwrap();
        (0..500).for_each(|_| m.step());
        let total = m.finish(1);
        let mut sum = [0.0; 3];
        for i in 0..64 {
            walk(&t, &m, &mut vec![], [i % 4, i / 4 % 4, i / 16], [0.0; 3], [false; 3], 1.0 / 64.0, &mut sum);
        }
        println!("{total:?} {sum:?}");
        for s in 0..3 {
            assert!((total[s] as f64 - sum[s]).abs() < 2e-3, "{total:?} {sum:?}");
        }
        // 誰か 1 人だけが打ち方を変えても、ほとんど得をしない
        assert!(m.gap() < 0.05, "{}", m.gap());
        // 降りる行動の値は 0、最初の場面の値の平均は、全体の値と同じ
        let sc = m.scene(&[]).unwrap();
        let ev: f32 = sc.hands.iter().map(|h| h.2.iter().zip(&h.3).map(|(p, e)| p * e).sum::<f32>()).sum::<f32>() / 4.0;
        assert!((ev - total[0]).abs() < 2e-3, "{ev} {total:?}");
        let facing = m.scene(&[sc.acts.len() - 1]).unwrap();
        assert!(facing.acts[0].0 == "fold" && facing.hands.iter().all(|h| h.3[0].abs() < 1e-3));
    }

    #[test]
    fn three_way_equity_matches_counting() {
        for board in ["Kh7d2c", "Kh7d2c9c", "Kh7d2c9cJd"] {
            let mut t = river();
            t.board = parse_cards(board).unwrap();
            let m = Many::new(t.clone(), Detail::Within(20.0)).unwrap();
            let eq = m.equity(&t.sides.iter().map(|s| vec![1.0; s.hands.len()]).collect::<Vec<_>>());
            // 残りのボードと相手の手をすべて数える。相手どうしの札は重ならない
            let bd = bit(&t.board);
            let left: Vec<Card> = (0..52).filter(|c| bd >> c & 1 == 0).collect();
            let runs: Vec<u64> = match t.board.len() {
                3 => (0..left.len()).flat_map(|i| (0..i).map(move |j| (i, j))).map(|(i, j)| 1 << left[i] | 1 << left[j]).collect(),
                4 => left.iter().map(|c| 1 << c).collect(),
                _ => vec![0],
            };
            let order = m.hands();
            for (k, (c, _)) in order[0].iter().enumerate() {
                let (mut win, mut all) = ([0.0f64; 2], [0.0f64; 2]);
                for r in runs.iter().filter(|r| *r & bit(c) == 0) {
                    let me = evaluate(bd | r | bit(c));
                    let mut product = 1.0;
                    // 開いた札と重なる手は、相手ごとに除く
                    for j in 1..3 {
                        let v: Vec<f64> = order[j].iter().filter(|x| bit(&x.0) & r == 0).map(|x| evaluate(bd | r | bit(&x.0))).map(|v| if me > v { 1.0 } else if me == v { 0.5 } else { 0.0 }).collect();
                        product *= v.iter().sum::<f64>();
                        all[1] = v.len() as f64 * if j == 1 { 1.0 } else { all[1] };
                    }
                    win[0] += product;
                    all[0] += all[1];
                }
                win[1] = win[0] / all[0];
                assert!((win[1] - eq[0][k] as f64).abs() < 0.01, "{board} {c:?} {} {}", win[1], eq[0][k]);
            }
        }
    }

    /// 払った後はいつでも降りられるので、コールの損はコールの額をほとんど超えない。普段コールしない手でも同じ
    #[test]
    fn calling_never_loses_much_more_than_the_call() {
        let r: Vec<f32> = (0..169).map(|c| if c % 4 != 1 { 1.0 } else { 0.3 }).collect();
        let board = parse_cards("Jc2cQd").unwrap();
        let h = crate::game::expand(&r, &board).unwrap();
        let side = |left: f32| Side { hands: h.clone(), put: 1.0, left };
        // 2 人がチェックし、2.5 のベットに 8.5 のレイズが入ったところから解く
        let mid = Mid { bet: [0.0, 0.0, 2.5, 8.5, 0.0, 0.0], acted: [true, true, true, true, false, false], raises: 2, step: 6.0, next: 0, own: None };
        let t = Table { sides: vec![side(39.0), side(38.0), side(39.0), side(46.5)], gone: vec![], dead: 1.0, rake: 0.0, rake_cap: 0.0, icm: None, board, mid: Some(mid), aggressor: None };
        let mut m = Many::new(t, Detail::Within(26.0)).unwrap();
        (0..40).for_each(|_| m.step());
        m.finish(6);
        for path in [&[][..], &[0]] {
            let s = m.scene(path).unwrap();
            assert_eq!(s.acts[1], ("call", 8.5));
            let low = s.hands.iter().map(|x| x.3[1]).fold(0.0, f32::min);
            println!("8.5BB のコールで失う量の最大 {:.2}BB", -low);
            assert!(low > -8.5 * 1.15, "{low}");
        }
    }

    #[test]
    fn learning_is_repeatable() {
        let run = || {
            let r: Vec<f32> = (0..169).map(|c| if c % 3 == 0 { 1.0 } else { 0.0 }).collect();
            let board = parse_cards("Qs8h3d").unwrap();
            let h = crate::game::expand(&r, &board).unwrap();
            let t = Table { sides: vec![Side { hands: h.clone(), put: 1.0, left: 30.0 }; 3], gone: vec![], dead: 0.0, rake: 0.0, rake_cap: 0.0, icm: None, board, mid: None, aggressor: None };
            let mut m = Many::new(t, Detail::Within(20.0)).unwrap();
            (0..6).for_each(|_| m.step());
            m.finish(2);
            m.sheet()
        };
        assert!(run() == run());
    }
}
