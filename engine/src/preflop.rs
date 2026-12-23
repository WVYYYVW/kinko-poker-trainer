//! プリフロップの近似均衡。
//!
//! 開いた人と最初に参加した 1 人だけの勝負に単純化し、フロップ以降の価値は
//! 「勝率 + ポジションやハンドの強さ・打ちやすさによる補正」で見積もる。補正の式は、本アプリの
//! ポストフロップ計算で 6 種類の局面 (各 10〜40 フロップ) を解いた結果に当てはめたもの。
//! コールの後ろに人が残る時は、その人たちが参加・レイズしてくる割合も織り込む。
//! それでも結果は厳密解ではなく近似である。
use crate::cards::*;
use crate::icm::{utility, Icm};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

pub const SEATS: [&str; 6] = ["UTG", "HJ", "CO", "BTN", "SB", "BB"];
const N: usize = 169;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PreflopConfig {
    /// 2〜6 人。少人数では前の席から減る
    pub players: usize,
    pub stack: f32,
    /// 席ごとに違う場合 (アンティ支払い前、空席は 0)
    pub stacks: Option<[f32; 6]>,
    pub ante: f32,
    /// アンティを全員ではなく BB の席だけが払う (ante はその 1 人分の額)
    pub bb_ante: bool,
    /// SB の額 (BB の何倍か)
    pub sb: f32,
    pub open: f32,
    pub open_sb: f32,
    pub rake: f32,
    pub rake_cap: f32,
    pub icm: Option<Icm>,
}

impl Default for PreflopConfig {
    fn default() -> Self {
        PreflopConfig { players: 6, stack: 100.0, stacks: None, ante: 0.0, bb_ante: false, sb: 0.5, open: 2.5, open_sb: 3.0, rake: 0.05, rake_cap: 3.0, icm: None }
    }
}

impl PreflopConfig {
    pub fn validate(&self) -> Result<(), String> {
        let within = |x: f32, a: f32, b: f32| (a..=b).contains(&x);
        if !(2..=6).contains(&self.players) {
            return Err("人数は 2〜6 人にしてください".into());
        }
        if (self.first_seat()..6).any(|s| !within(self.stack_at(s), 0.01, 5000.0)) || !within(self.stack, 1.0, 500.0) {
            return Err("スタックは 1〜500BB にしてください".into());
        }
        if !within(self.ante, 0.0, 1.0) {
            return Err("アンティは 0〜1BB にしてください".into());
        }
        if !within(self.sb, 0.1, 1.0) {
            return Err("SB は BB の 0.1〜1 倍にしてください".into());
        }
        if [self.open, self.open_sb].iter().any(|&o| o != 1.0 && !within(o, 2.0, 5.0)) {
            return Err("オープンは 1BB (リンプ) か、2〜5BB にしてください".into());
        }
        if !within(self.rake, 0.0, 0.1) || !within(self.rake_cap, 0.0, 20.0) {
            return Err("レーキは 0〜10%、上限は 0〜20BB にしてください".into());
        }
        Ok(())
    }
    pub fn first_seat(&self) -> usize {
        6 - self.players
    }
    fn stack_at(&self, s: usize) -> f32 {
        self.stacks.map_or(self.stack, |v| v[s])
    }
    /// 実際に払うアンティ (極端に短い時は半分まで)
    pub fn ante_at(&self, s: usize) -> f32 {
        if s < self.first_seat() || self.bb_ante && s != 5 { 0.0 } else { self.ante.min(self.stack_at(s) * 0.5) }
    }
    /// アンティ支払い後のスタック (ブラインドは含む)
    pub fn behind(&self, s: usize) -> f32 {
        if s < self.first_seat() { 0.0 } else { self.stack_at(s) - self.ante_at(s) }
    }
    pub fn blind(&self, seat: usize) -> f32 {
        let b: f32 = match seat {
            4 => self.sb,
            5 => 1.0,
            _ => 0.0,
        };
        b.min(self.behind(seat))
    }
    /// ブラインドとアンティの合計
    pub fn dead(&self) -> f32 {
        (0..6).map(|s| self.blind(s) + self.ante_at(s)).sum()
    }
    /// フロップ以降に後から行動するか。2 人戦では SB がボタン
    pub fn in_position(&self, a: usize, b: usize) -> bool {
        let o = |s: usize| match (s, self.players) {
            (4, 2) => 9,
            (4, _) => 0,
            (5, _) => 1,
            _ => s + 2,
        };
        o(a) > o(b)
    }
    pub fn effective(&self, a: usize, b: usize) -> f32 {
        self.behind(a).min(self.behind(b))
    }
    /// オープン, 3bet, 4bet, 5bet の合計額。最後の要素で必ずオールイン
    fn sizes(&self, x: usize, y: usize) -> Vec<f32> {
        let eff = self.effective(x, y);
        let clip = |v: f32| {
            let v = (v * 2.0).round() / 2.0;
            if v >= eff * 0.4 { eff } else { v }
        };
        let mut s = vec![self.open_size(x).min(eff)];
        let mult = if !self.limp(x) {
            [if self.in_position(y, x) { 3.0 } else { 4.0 }, if self.in_position(x, y) { 2.2 } else { 2.5 }]
        } else {
            // リンプへのレイズは、BB を基準にした額になる
            [if x == 4 { 3.5 } else if self.in_position(y, x) { 4.0 } else { 5.0 }, 3.0]
        };
        while *s.last().unwrap() < eff {
            let l = *s.last().unwrap();
            s.push(if s.len() == 3 { eff } else { clip(l * mult[s.len() - 1]) });
        }
        s
    }
    fn open_size(&self, x: usize) -> f32 {
        if x == 4 { self.open_sb } else { self.open }
    }
    /// この席の「オープン」がリンプ (BB と同額で参加) か
    pub fn limp(&self, x: usize) -> bool {
        self.open_size(x) <= 1.0
    }
    /// depth 回目のレイズに直面した時の表の名前。opener = 最初に参加した席
    pub fn kind(&self, opener: usize, jam: bool, depth: usize) -> &'static str {
        if jam {
            "vs_jam"
        } else if self.limp(opener) {
            ["vs_limp", "vs_iso", "vs_3bet", "vs_4bet"][depth]
        } else {
            ["vs_open", "vs_3bet", "vs_4bet", "vs_5bet"][depth]
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Chart {
    /// "rfi" | "vs_open" | "vs_limp" | "vs_iso" | "vs_jam" | "vs_3bet" | "vs_4bet" | "vs_5bet"
    pub kind: &'static str,
    /// 判断する席
    pub seat: usize,
    /// 相手の席 (rfi では seat と同じ)
    pub versus: usize,
    /// "fold" | "check" | "call" | "limp" | "raise" | "allin"
    pub actions: Vec<&'static str>,
    /// このラウンドの合計額
    pub amounts: Vec<f32>,
    /// [action * 169 + class]
    pub freq: Vec<f32>,
    pub ev: Vec<f32>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Preflop {
    pub config: PreflopConfig,
    pub charts: Vec<Chart>,
}

struct Tables {
    /// h から見た勝率 [h*169+j]
    eq: Vec<f32>,
    /// 相手が j を持つ確率 (h を除いた 1225 通りのうち)
    prob: Vec<f32>,
    /// ランダムな手に対する勝率
    strength: Vec<f32>,
}

fn tables() -> &'static Tables {
    static T: OnceLock<Tables> = OnceLock::new();
    T.get_or_init(|| {
        let raw = include_bytes!("../data/eq169.bin");
        let eq = raw.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
        let mut prob = vec![0.0; N * N];
        for a in 0..52u8 {
            for b in 0..a {
                let h = class_of(a, b);
                let k = 1.0 / class_combos(h) / 1225.0;
                for c in 0..52u8 {
                    for d in 0..c {
                        if a != c && a != d && b != c && b != d {
                            prob[h * N + class_of(c, d)] += k;
                        }
                    }
                }
            }
        }
        let eq: Vec<f32> = eq;
        let strength = (0..N).map(|h| (0..N).map(|j| prob[h * N + j] * eq[h * N + j]).sum()).collect();
        Tables { eq, prob, strength }
    })
}

pub fn equity(a: usize, b: usize) -> f32 {
    tables().eq[a * N + b]
}

/// ハンド h を持つ時に相手が j を持つ確率
pub fn probability(h: usize, j: usize) -> f32 {
    tables().prob[h * N + j]
}

/// ハンドの種類ごとの打ちやすさ [位置によらない分, 位置によって向きが変わる分]。係数は計測に当てはめた値
fn playability(c: usize) -> [f32; 2] {
    let (r, k) = (c / 13, c % 13);
    let (hi, lo) = (r.min(k), r.max(k));
    let s = tables().strength[c];
    let (pair, suited) = (r == k, r < k);
    let on = |b: bool| b as u8 as f32;
    let conn = if pair { 0.0 } else { (4.0 - (lo - hi) as f32).max(0.0) / 3.0 };
    let top = if pair { 0.0 } else { hi.min(8) as f32 / 8.0 };
    let kick = if pair { 0.0 } else { lo as f32 / 12.0 };
    let v = [on(suited), on(pair), on(pair && r >= 6), conn, on(suited && hi == 0), on(!suited && !pair && hi == 0), on(!pair && lo <= 4), s, s * s, top, kick];
    [v.iter().zip(HAND).map(|(a, b)| a * b).sum(), v.iter().zip(HAND_POS).map(|(a, b)| a * b).sum()]
}

// 計測した取り分への当てはめ (最小二乗)。特徴の並びは playability と同じ
const HAND: [f32; 11] = [0.0395, -0.0401, -0.0067, 0.0304, -0.0818, -0.0841, 0.0002, 0.0302, 0.2642, -0.0134, 0.0120];
const HAND_POS: [f32; 11] = [-0.0022, 0.0, 0.0, -0.0031, 0.0, 0.0, 0.0, -0.0554, 0.0, 0.0300, 0.0025];
const POS: [f32; 2] = [-0.0075, 0.1195];
const INIT: f32 = 0.0215;
/// (e - 0.5) に掛ける値: 定数、両者の強さの小さいほう、その 2 乗。最後は 8 (e - 0.5)^3 に掛ける値
const LEAD: [f32; 4] = [-0.4794, 0.2434, 3.8982, 0.7883];

/// ポットのうち h が j から取れる割合 [h*169+j]。0〜1 を外れる値は、ポットを超えて取る・失うことを表す。
/// pos, init = h の側から見たポジションと主導権 (あれば 1、なければ -1)、depth = 残りスタックの深さ (0〜1)
fn shares(pos: f32, init: f32, depth: f32) -> Vec<f32> {
    let t = tables();
    let (lo, hi) = t.strength.iter().fold((1.0f32, 0.0f32), |(a, b), &x| (a.min(x), b.max(x)));
    let play: Vec<[f32; 2]> = (0..N).map(playability).collect();
    let mut m = Vec::with_capacity(N * N);
    for h in 0..N {
        for j in 0..N {
            let e = t.eq[h * N + j];
            let (d, near) = (e - 0.5, 4.0 * e * (1.0 - e));
            // 両方が強いほど、勝っている側はポットより多く取る
            let big = (t.strength[h].min(t.strength[j]) - lo) / (hi - lo);
            let adj = pos * (POS[0] + POS[1] * near + play[h][1] + play[j][1])
                + init * INIT * near
                + d * (LEAD[0] + LEAD[1] * big + LEAD[2] * big * big)
                + LEAD[3] * 8.0 * d * d * d
                + play[h][0]
                - play[j][0];
            m.push((e + depth * adj).clamp(-1.0, 2.0));
        }
    }
    m
}

/// 行列 (h 行, j 列) と相手の重みの積
fn mul(m: &[f32], v: &[f32]) -> Vec<f32> {
    m.chunks_exact(N).map(|r| r.iter().zip(v).map(|(a, b)| a * b).sum()).collect()
}

/// CFR+ の 1 判断点
struct Info {
    na: usize,
    /// 選べないアクション (リンプに対する BB のフォールドなど)
    ban: Option<usize>,
    regret: Vec<f32>,
    sum: Vec<f32>,
    cur: Vec<f32>,
}

impl Info {
    fn new(na: usize, ban: Option<usize>) -> Self {
        let mut i = Info { na, ban, regret: vec![0.0; na * N], sum: vec![0.0; na * N], cur: vec![] };
        i.refresh();
        i
    }
    fn norm(&self, src: &[f32]) -> Vec<f32> {
        let na = self.na;
        let even = 1.0 / (na - self.ban.is_some() as usize) as f32;
        let mut o = vec![0.0; na * N];
        for h in 0..N {
            let s: f32 = (0..na).map(|a| src[a * N + h]).sum();
            for a in (0..na).filter(|a| Some(*a) != self.ban) {
                o[a * N + h] = if s > 0.0 { src[a * N + h] / s } else { even };
            }
        }
        o
    }
    /// これまでの平均で、全ハンドのうち何割がこのアクションを選ぶか
    fn rate(&self, a: usize) -> f32 {
        self.norm(&self.sum)[a * N..(a + 1) * N].iter().enumerate().map(|(c, f)| f * class_combos(c)).sum::<f32>() / 1326.0
    }
    fn a(&self, i: usize) -> &[f32] {
        &self.cur[i * N..(i + 1) * N]
    }
    /// 各アクションの価値から期待値を返し、学習時は後悔値を更新
    fn update(&mut self, v: &[Vec<f32>], t: Option<f32>) -> Vec<f32> {
        let ev: Vec<f32> = (0..N).map(|h| (0..self.na).map(|a| self.cur[a * N + h] * v[a][h]).sum()).collect();
        if let Some(t) = t {
            for a in (0..self.na).filter(|a| Some(*a) != self.ban) {
                for h in 0..N {
                    let i = a * N + h;
                    self.sum[i] += self.cur[i] * t;
                    self.regret[i] = (self.regret[i] + v[a][h] - ev[h]).max(0.0);
                }
            }
        }
        ev
    }
    fn refresh(&mut self) {
        self.cur = self.norm(&self.regret);
    }
}

fn had(a: &[f32], b: &[f32]) -> Vec<f32> {
    a.iter().zip(b).map(|(x, y)| x * y).collect()
}

fn add(a: &mut [f32], b: &[f32], k: f32) {
    a.iter_mut().zip(b).for_each(|(x, y)| *x += y * k);
}

/// k 回目のレイズに直面した局面。k が偶数なら後から参加した y、奇数ならオープンした x の番
struct Spot {
    size: f32,
    info: Info,
    /// コールした時の価値表 [x 視点, y 視点]。行は自分のハンド、相手の確率込み
    call: [Vec<f32>; 2],
    /// ここで降りた時の [x の価値, y の価値]
    fold: [f32; 2],
}

/// (局面番号, アクションごとの価値, 到達確率)
type Record = Vec<(usize, Vec<Vec<f32>>, Vec<f32>)>;

/// コールした y の後ろに人が残る時に、価値表を作り直すための値。[x, y] の順
struct Behind {
    share: Vec<f32>,
    lose: [f32; 2],
    win: [f32; 2],
    /// もう 1 人加わったポットに勝った時
    win3: [f32; 2],
    base: [f32; 2],
}

impl Behind {
    /// squeeze = 後ろの誰かがレイズする割合、over = レイズはなく誰かがコールで加わる割合
    fn table(&self, squeeze: f32, over: f32) -> [Vec<f32>; 2] {
        let p = &tables().prob;
        let (mut mx, mut my) = (vec![0.0; N * N], vec![0.0; N * N]);
        let alone = 1.0 - squeeze - over;
        let v = |me: usize, a: f32| {
            // 3 人になると取り分は減る。レイズされると、強い手のほかは払った分を失う
            let (three, kept) = (a.max(0.0).powf(1.5), (a - 0.6).max(0.0));
            self.lose[me] - self.base[me] + (alone * a + squeeze * kept) * (self.win[me] - self.lose[me]) + over * three * (self.win3[me] - self.lose[me])
        };
        for h in 0..N {
            for j in 0..N {
                let a = self.share[h * N + j];
                mx[h * N + j] = p[h * N + j] * v(0, a);
                my[j * N + h] = p[j * N + h] * v(1, 1.0 - a);
            }
        }
        [mx, my]
    }
}

struct Line {
    y: usize,
    jam: bool,
    spots: Vec<Spot>,
    behind: Option<Behind>,
}

impl Line {
    fn new(c: &PreflopConfig, x: usize, y: usize, jam: bool, base_x: f32) -> Line {
        let sizes = if jam { vec![c.effective(x, y)] } else { c.sizes(x, y) };
        let (cx, cy) = (c.blind(x), c.blind(y));
        let dead = c.dead() - cx - cy;
        let first = c.first_seat();
        // 最終スタック → 価値。ax, ay は x と y の最終スタック
        let value = |ax: f32, ay: f32| {
            let s: Vec<f32> = (first..6).map(|i| if i == x { ax } else if i == y { ay } else { c.behind(i) - c.blind(i) }).collect();
            let u = utility(c.icm.as_ref(), &s);
            [u[x - first], u[y - first]]
        };
        let (bx, by) = (c.behind(x), c.behind(y));
        // y がオープンに対して降りた時を y の基準 (0) にする
        let base = [base_x, value(bx + dead + cy, by - cy)[1]];
        let pos = if c.in_position(x, y) { 1.0 } else { -1.0 };
        let n = sizes.len();
        let mut rest = None;
        let spots = (0..n)
            .map(|k| {
                let s = sizes[k];
                let pot = dead + 2.0 * s;
                let left = sizes[n - 1] - s;
                // 残りスタックが浅いほど補正は小さい
                let depth = (left / pot / 3.0).min(1.0);
                // レーキは最終的なポットから取られるので、深いほど多めに見込む
                let rake = |pot: f32| (pot * (1.0 + depth) * c.rake).min(c.rake_cap);
                let win = |pot: f32| {
                    let pot = pot - rake(pot);
                    [value(bx - s + pot, by - s)[0], value(bx - s, by - s + pot)[1]]
                };
                let lose = [value(bx - s, by - s + pot - rake(pot))[0], value(bx - s + pot - rake(pot), by - s)[1]];
                let init = if k % 2 == 0 { 1.0 } else { -1.0 }; // 最後にレイズした側
                let m = Behind { share: shares(pos, init, depth), lose, win: win(pot), win3: win(pot + s - c.blind(5)), base };
                let call = m.table(0.0, 0.0);
                if k == 0 && left > 0.0 && y < 5 {
                    rest = Some(m);
                }
                let put = if k == 0 { cy } else { sizes[k - 1] };
                let gain = dead + put; // 降りた側の投資と死に金
                let f = if k % 2 == 0 { value(bx + gain, by - put) } else { value(bx - put, by + gain) };
                // リンプに対して BB は降りる必要がない。ほかの席は 2 人で争う前提なので、レイズか降りるかで参加する
                let ban = (k == 0 && !jam && c.limp(x) && (n > 1 || y == 5)).then_some(if y == 5 { 0 } else { 1 });
                Spot { size: s, info: Info::new(if k + 1 == n { 2 } else { 3 }, ban), call, fold: [f[0] - base[0], f[1] - base[1]] }
            })
            .collect();
        Line { y, jam, spots, behind: rest }
    }

    /// me (0=x, 1=y) の価値。opp は相手がここまで来る重み
    fn walk(&mut self, k: usize, me: usize, opp: &[f32], t: Option<f32>, rec: &mut Option<Record>) -> Vec<f32> {
        let p = &tables().prob;
        let na = self.spots[k].info.na;
        if (k + 1) % 2 == me {
            // 自分の番 (k 偶数 = y)
            let m = mul(p, opp);
            let mut v = vec![m.iter().map(|m| m * self.spots[k].fold[me]).collect::<Vec<_>>(), mul(&self.spots[k].call[me], opp)];
            if na == 3 {
                v.push(self.walk(k + 1, me, opp, t, rec));
            }
            let ev = self.spots[k].info.update(&v, t);
            if let Some(r) = rec {
                r.push((k, v, m));
            }
            return ev;
        }
        let s = &self.spots[k];
        let mut out = vec![0.0; N];
        // オープンへのフォールドは「全員降りた」として呼び出し側で数える
        if k > 0 {
            add(&mut out, &mul(p, &had(opp, s.info.a(0))), s.fold[me]);
        }
        add(&mut out, &mul(&s.call[me], &had(opp, s.info.a(1))), 1.0);
        if na == 3 {
            let r = had(opp, s.info.a(2));
            add(&mut out, &self.walk(k + 1, me, &r, t, rec), 1.0);
        }
        out
    }

    fn refresh(&mut self, me: usize) {
        self.spots.iter_mut().enumerate().filter(|(k, _)| (k + 1) % 2 == me).for_each(|(_, s)| s.info.refresh());
    }
}

struct Opener {
    x: usize,
    /// 全員降りた時の価値
    steal: f32,
    info: Info,
    /// オープンの種類ごと: (合計額, 相手ごとの展開)
    kinds: Vec<(f32, Vec<Line>)>,
}

impl Opener {
    fn new(c: &PreflopConfig, x: usize) -> Opener {
        let first = c.first_seat();
        let deep = (x + 1..6).map(|y| c.effective(x, y)).fold(0.0, f32::max);
        let all = |winner: usize| {
            let s: Vec<f32> = (first..6).map(|i| c.behind(i) - c.blind(i) + if i == winner { c.dead() } else { 0.0 }).collect();
            utility(c.icm.as_ref(), &s)[x - first]
        };
        let base = all(5); // 自分が降りればポットは後ろへ。BB が取るとみなす
        let mut kinds = vec![];
        let lines = |jam| (x + 1..6).map(|y| Line::new(c, x, y, jam, base)).collect::<Vec<_>>();
        if deep > 8.0 {
            kinds.push((c.open_size(x), lines(false)));
        }
        if deep <= 25.0 {
            kinds.push((deep, lines(true)));
        }
        Opener { x, steal: all(x) - base, info: Info::new(kinds.len() + 1, None), kinds }
    }

    fn values(&mut self, t: Option<f32>, rec: &mut Vec<Option<Record>>) -> Vec<Vec<f32>> {
        let ones = vec![1.0f32; N];
        let mut out = vec![vec![0.0; N]];
        for (_, lines) in self.kinds.iter_mut() {
            let mut v = vec![0.0; N];
            let mut none = ones.clone(); // ここまで全員フォールドの確率
            for l in lines.iter_mut() {
                let f = mul(&tables().prob, l.spots[0].info.a(0));
                let mut r = if t.is_none() { Some(vec![]) } else { None };
                let e = l.walk(0, 0, &ones, t, &mut r);
                rec.push(r);
                for h in 0..N {
                    v[h] += none[h] * e[h];
                    none[h] *= f[h];
                }
            }
            add(&mut v, &none, self.steal);
            out.push(v);
        }
        out
    }

    /// コールの後ろに残る人の動きを、これまでの平均戦略から見積もり直す
    fn update_behind(&mut self) {
        for (_, lines) in self.kinds.iter_mut() {
            let rate: Vec<(f32, f32)> = lines.iter().map(|l| (l.spots[0].info.rate(1), if l.spots[0].info.na == 3 { l.spots[0].info.rate(2) } else { 0.0 })).collect();
            for (i, l) in lines.iter_mut().enumerate() {
                let Some(b) = &l.behind else { continue };
                let quiet: f32 = rate[i + 1..].iter().map(|r| 1.0 - r.1).product();
                let none: f32 = rate[i + 1..].iter().map(|r| 1.0 - r.0 - r.1).product();
                l.spots[0].call = b.table(1.0 - quiet, quiet - none);
            }
        }
    }

    fn iterate(&mut self, t: f32) {
        if t % 20.0 == 2.0 {
            self.update_behind();
        }
        let v = self.values(Some(t), &mut vec![]);
        self.info.update(&v, Some(t));
        self.info.refresh();
        for (i, (_, lines)) in self.kinds.iter_mut().enumerate() {
            let open = self.info.a(i + 1).to_vec();
            for l in lines.iter_mut() {
                l.refresh(0);
                l.walk(0, 1, &open, Some(t), &mut None);
                l.refresh(1);
            }
        }
    }

    /// 平均戦略で EV を計算し直して表にする
    fn charts(mut self, c: &PreflopConfig) -> Vec<Chart> {
        self.update_behind();
        let avg = |i: &mut Info| i.cur = i.norm(&i.sum);
        avg(&mut self.info);
        self.kinds.iter_mut().flat_map(|k| &mut k.1).flat_map(|l| &mut l.spots).for_each(|s| avg(&mut s.info));
        let x = self.x;
        let mut rec = vec![];
        let v = self.values(None, &mut rec);
        let mut actions = vec!["fold"];
        let mut amounts = vec![c.blind(x)];
        for (a, l) in &self.kinds {
            actions.push(if l[0].jam { "allin" } else if c.limp(x) { "limp" } else { "raise" });
            amounts.push(*a);
        }
        let mut out = vec![Chart { kind: "rfi", seat: x, versus: x, actions, amounts, freq: self.info.cur.clone(), ev: v.concat() }];
        let mut rec = rec.into_iter();
        for (i, (_, lines)) in self.kinds.iter_mut().enumerate() {
            let open = self.info.a(i + 1).to_vec();
            for l in lines.iter_mut() {
                let mut all = rec.next().unwrap().unwrap();
                let mut r = Some(vec![]);
                l.walk(0, 1, &open, None, &mut r);
                all.extend(r.unwrap());
                all.sort_by_key(|x| x.0);
                for (k, v, m) in all {
                    let s = &l.spots[k];
                    let me = if k % 2 == 0 { l.y } else { x };
                    let put = if k == 0 { c.blind(l.y) } else { l.spots[k - 1].size };
                    let mut amounts = vec![put, s.size];
                    let mut actions = vec!["fold", "call"];
                    if let Some(n) = l.spots.get(k + 1) {
                        amounts.push(n.size);
                        actions.push(if k + 2 == l.spots.len() { "allin" } else { "raise" });
                    }
                    let ban = s.info.ban;
                    if ban == Some(0) {
                        actions[1] = "check";
                    }
                    let keep: Vec<usize> = (0..v.len()).filter(|a| Some(*a) != ban).collect();
                    // 降りる価値を 0 として表示する
                    let ev = keep.iter().map(|&a| &v[a]).flat_map(|a| (0..N).map(|h| if m[h] > 1e-9 { a[h] / m[h] - s.fold[1 - k % 2] } else { 0.0 }).collect::<Vec<_>>()).collect();
                    out.push(Chart {
                        kind: c.kind(x, l.jam, k),
                        seat: me,
                        versus: if me == x { l.y } else { x },
                        actions: keep.iter().map(|&a| actions[a]).collect(),
                        amounts: keep.iter().map(|&a| amounts[a]).collect(),
                        freq: keep.iter().flat_map(|&a| s.info.a(a).to_vec()).collect(),
                        ev,
                    });
                }
            }
        }
        out
    }
}

pub fn solve(c: &PreflopConfig, iterations: u32) -> Result<Preflop, String> {
    c.validate()?;
    let charts = (c.first_seat()..5)
        .into_par_iter()
        .flat_map_iter(|x| {
            let mut o = Opener::new(c, x);
            (1..=iterations).for_each(|t| o.iterate(t as f32));
            o.charts(c)
        })
        .collect();
    Ok(Preflop { config: c.clone(), charts })
}

impl Preflop {
    pub fn chart(&self, kind: &str, seat: usize, versus: usize) -> Option<&Chart> {
        self.charts.iter().find(|c| c.kind == kind && c.seat == seat && c.versus == versus)
    }
}

impl Chart {
    pub fn action(&self, a: usize) -> &[f32] {
        &self.freq[a * N..(a + 1) * N]
    }
    /// 全 1326 通りに対する割合
    pub fn total(&self, a: usize) -> f32 {
        self.action(a).iter().enumerate().map(|(c, f)| f * class_combos(c)).sum::<f32>() / 1326.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn id(s: &str) -> usize {
        (0..N).find(|&c| class_name(c) == s).unwrap()
    }

    #[test]
    fn equities_match_known_values() {
        for (a, b, e) in [("AA", "KK", 0.8195), ("AKs", "QQ", 0.4605), ("AKo", "22", 0.4735), ("AA", "72o", 0.882)] {
            let x = equity(id(a), id(b));
            assert!((x - e).abs() < 0.004, "{a} {b} {x}");
            assert!((x + equity(id(b), id(a)) - 1.0).abs() < 1e-5);
        }
    }

    /// 戦略が均衡に近い: 各判断点で最善手との差が小さい
    #[test]
    fn no_profitable_deviation() {
        let icm = Icm { payouts: vec![0.65, 0.35], others: 0, other_stack: 0.0 };
        let uneven = Some([0.0, 0.0, 0.0, 30.0, 4.0, 12.0]);
        for (players, stack, ante, stacks, icm) in [
            (6, 100.0, 0.0, None, None),
            (2, 12.0, 0.0, None, None),
            (6, 18.0, 0.12, None, None),
            (3, 15.0, 0.1, uneven, Some(icm)),
        ] {
            let r = solve(&PreflopConfig { players, stack, ante, stacks, icm, ..Default::default() }, 1500).unwrap();
            for c in &r.charts {
                // 2 回目以降の判断は、そこへ来るハンドだけで量る
                let raised = |k: &str, seat, versus| r.chart(k, seat, versus).and_then(|t| t.actions.iter().position(|a| *a == "raise").map(|i| t.action(i).to_vec()));
                let reach = match c.kind {
                    "vs_3bet" => raised("rfi", c.seat, c.seat),
                    "vs_4bet" => raised("vs_open", c.seat, c.versus),
                    _ => None,
                };
                let mut loss = 0.0;
                for h in 0..N {
                    let na = c.actions.len();
                    let best = (0..na).map(|a| c.ev[a * N + h]).fold(f32::MIN, f32::max);
                    let ev: f32 = (0..na).map(|a| c.ev[a * N + h] * c.freq[a * N + h]).sum();
                    assert!((0..na).map(|a| c.freq[a * N + h]).sum::<f32>() > 0.999);
                    loss += (best - ev) * class_combos(h) / 1326.0 * reach.as_ref().map_or(1.0, |v| v[h]);
                }
                // ほぼ使われないオープンへの応手は、相手レンジが無いに等しいので対象外
                let x = c.seat.min(c.versus);
                let i = if c.kind == "vs_jam" { "allin" } else { "raise" };
                let o = r.chart("rfi", x, x).unwrap();
                let used = o.actions.iter().position(|a| *a == i).map_or(0.0, |a| o.total(a));
                assert!(c.kind == "rfi" || used < 0.001 || loss < 0.02, "{} {} {} {loss}", c.kind, c.seat, c.versus);
            }
        }
    }

    #[test]
    fn shape_is_sensible() {
        let r = solve(&PreflopConfig::default(), 1000).unwrap();
        let f: Vec<f32> = (0..4).map(|s| r.chart("rfi", s, s).unwrap().total(1)).collect();
        assert!(f.windows(2).all(|w| w[0] < w[1]), "後ろの席ほど広い: {f:?}");
        let u = r.chart("rfi", 0, 0).unwrap();
        assert!(u.action(1)[id("AA")] > 0.99 && u.action(1)[id("72o")] < 0.01);
    }

    /// 10BB 以下の 2 人戦はプッシュ/フォールド。広く知られた均衡 (10BB で SB 約 58%, BB コール約 37%) と比べる
    #[test]
    fn heads_up_push_fold() {
        let c = PreflopConfig { players: 2, stack: 8.0, rake: 0.0, ..Default::default() };
        let r = solve(&c, 1500).unwrap();
        let (p, k) = (r.chart("rfi", 4, 4).unwrap(), r.chart("vs_jam", 5, 4).unwrap());
        assert_eq!(p.actions, ["fold", "allin"]);
        println!("push {} call {}", p.total(1), k.total(1));
        assert!((0.58..0.70).contains(&p.total(1)) && (0.38..0.48).contains(&k.total(1)), "{} {}", p.total(1), k.total(1));
    }

    /// バブルではコールが狭くなる
    #[test]
    fn icm_tightens_calls() {
        let mut c = PreflopConfig { players: 3, stack: 10.0, rake: 0.0, ..Default::default() };
        let call = |c: &PreflopConfig| solve(c, 800).unwrap().chart("vs_jam", 5, 4).unwrap().total(1);
        let chip = call(&c);
        c.icm = Some(Icm { payouts: vec![0.5, 0.5], others: 0, other_stack: 0.0 });
        let sat = call(&c);
        assert!(sat < chip * 0.7, "{sat} {chip}");
    }
}
