//! プリフロップの近似均衡。
//!
//! 開いた人と最初に参加した 1 人だけの勝負に単純化し、フロップ以降の価値は
//! 「勝率 + ポジションやハンドの強さ・打ちやすさによる補正」で見積もる。補正の式は、本アプリの
//! ポストフロップ計算で代表的な局面を解いた結果に当てはめたもの (`Measured`)。
//! コールやレイズの後ろに人が残る時は、その人たちが参加・レイズしてくる割合も織り込む。
//! それでも結果は厳密解ではなく近似である。
use crate::cards::*;
use crate::icm::{utility, Icm};
use crate::simd::tuned;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::OnceLock;

pub const SEATS: [&str; 6] = ["UTG", "HJ", "CO", "BTN", "SB", "BB"];
const N: usize = 169;

/// x が最初に参加し y が応じる展開で、depth 回目のレイズを size にする (0 = オープン。その時 y と limp は使わない)
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Custom {
    pub x: usize,
    pub y: usize,
    pub limp: bool,
    pub depth: usize,
    pub size: f32,
}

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
    /// リンプ (open = 1) のほかに使うオープンレイズの額。0 なら使わない
    pub raise: f32,
    /// 決まったサイズの代わりに使う額。1 ハンドで何度も選べるので、選んだ順に並べる
    #[serde(skip)]
    pub custom: Vec<Custom>,
    /// 最初の参加を 1 通りだけに絞る (true = リンプだけ、false = レイズだけ)
    #[serde(skip)]
    pub only: Option<bool>,
    pub rake: f32,
    pub rake_cap: f32,
    pub icm: Option<Icm>,
}

impl Default for PreflopConfig {
    fn default() -> Self {
        PreflopConfig { players: 6, stack: 100.0, stacks: None, ante: 0.0, bb_ante: false, sb: 0.5, open: 2.5, open_sb: 3.0, raise: 0.0, custom: vec![], only: None, rake: 0.05, rake_cap: 3.0, icm: None }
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
        if self.raise != 0.0 && !within(self.raise, 2.0, 5.0) {
            return Err("レイズの標準サイズは 2〜5BB にしてください".into());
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
    fn sizes(&self, x: usize, y: usize, open: f32) -> Vec<f32> {
        let limp = open <= 1.0;
        let eff = self.effective(x, y);
        let clip = |v: f32| {
            let v = (v * 2.0).round() / 2.0;
            if v >= eff * 0.4 { eff } else { v }
        };
        let mut s = vec![open.min(eff)];
        let mult = if !limp {
            // 位置が悪い側は、深いほど大きくする。100BB で BB は 2BB に 9.5BB、2.5BB に 13BB、3BB に 14BB。SB は 2.5BB に 12BB
            let more = if y == 5 { 0.75 + 0.9 * (open - 2.0).clamp(0.0, 0.5) - 1.2 * (open - 2.5).clamp(0.0, 0.5) } else { 0.8 };
            [if self.in_position(y, x) { 3.0 } else { 4.0 + ((eff - 50.0) / 50.0).clamp(0.0, 1.0) * more }, if self.in_position(x, y) { 2.2 } else { 2.5 }]
        } else {
            // リンプへのレイズは、BB を基準にした額になる
            [if x == 4 { 3.5 } else if self.in_position(y, x) { 4.0 } else { 5.0 }, 3.0]
        };
        while *s.last().unwrap() < eff {
            let l = *s.last().unwrap();
            let own = self.custom.iter().find(|c| (c.x, c.y, c.limp, c.depth) == (x, y, limp, s.len()));
            s.push(match own {
                Some(c) => c.size.min(eff),
                None if s.len() >= 3 => eff,
                None => clip(l * mult[s.len() - 1]),
            });
        }
        s
    }
    /// この席が最初に参加する時に選べる額 (オールインを除く)
    fn opens(&self, x: usize) -> Vec<f32> {
        let main = if x == 4 { self.open_sb } else { self.open };
        let own = self.custom.iter().find(|c| c.depth == 0 && c.x == x).map(|c| c.size);
        if main > 1.0 {
            return vec![own.unwrap_or(main)];
        }
        let raise = if x == 4 && self.players > 2 { open_from_sb(self.raise) } else { self.raise };
        let both = [Some(1.0), own.or((self.raise > 0.0).then_some(raise))];
        both.into_iter().flatten().filter(|o| self.only.is_none_or(|limp| limp == (*o <= 1.0))).collect()
    }
    /// depth 回目のレイズに直面した時の表の名前。limp = 最初の参加がリンプだった
    pub fn kind(limp: bool, jam: bool, depth: usize) -> &'static str {
        if jam {
            "vs_jam"
        } else if limp {
            ["vs_limp", "vs_iso", "vs_3bet", "vs_4bet", "vs_5bet"][depth]
        } else {
            ["vs_open", "vs_3bet", "vs_4bet", "vs_5bet", "vs_5bet"][depth]
        }
    }
}

/// SB は不利な位置から打つので、少し大きくオープンする
pub fn open_from_sb(open: f32) -> f32 {
    open.max(3.0).min(open + 0.5)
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
    /// 最初のレイズの後ろに残る人が、さらに上げてくる割合の見積もり
    #[serde(skip)]
    pub behind: Vec<Again>,
}

/// y が x の参加にレイズした時に、後ろに残る人の誰かがさらに上げてくる割合 (y の手の種類ごと) と、
/// その時に降りずに続けることで取り返せる額 (BB)
#[derive(Clone, Debug)]
pub struct Again {
    pub x: usize,
    pub y: usize,
    pub limp: bool,
    pub rate: Vec<f32>,
    pub back: Vec<f32>,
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

/// 取り分の式の係数と、測った局面ごとの補正。
/// 56 の局面 (100BB のオープンにコール、3 ベット、4 ベット、リンプ、40BB と 20BB 前後、狭いレンジと広いレンジのオープン、BB が弱い手まで守る浅いスタックの 31 と、アンティで広くなったレンジの 25) で、フロップ 24〜36 種類を最後まで解き、
/// ハンドごとにポットの何割を取れたかを測った。選んだフロップによるぶれは、全フロップで数えた勝率などとの関係を使って補正した。その値に、下の `shares` の式を最小二乗で当てはめ、残った差を表にしてある。
/// 並び: 係数 34 個、続けて局面ごとに [主導権の向き, 残りスタック÷ポット, 主導権を持つ側と受ける側のレンジの強さ (無ければ 0), OOP の 169 個, IP の 169 個]
struct Measured {
    k: [f32; 34],
    spots: Vec<([f32; 4], Vec<f32>, Vec<f32>)>,
}

/// 表の先頭にある、どの設定でも使う局面の数。その後ろは、アンティがある時だけ加える局面
const COMMON: usize = 31;

fn measured() -> &'static Measured {
    static T: OnceLock<Measured> = OnceLock::new();
    T.get_or_init(|| {
        let v: Vec<f32> = include_bytes!("../data/share.bin").chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
        let spots = v[34..].chunks_exact(4 + 2 * N).map(|c| ([c[0], c[1], c[2], c[3]], c[4..4 + N].to_vec(), c[4 + N..].to_vec())).collect();
        Measured { k: v[..34].try_into().unwrap(), spots }
    })
}

/// ハンドの特徴: スーテッド、ペア、小さいペア、つながり、A のスーテッド、A のオフスート、両方が 10 以上、勝率、勝率の 2 乗、上の札、下の札
fn traits(c: usize) -> [f32; 11] {
    let (r, k) = (c / 13, c % 13);
    let (hi, lo) = (r.min(k), r.max(k));
    let s = tables().strength[c];
    let (pair, suited) = (r == k, r < k);
    let on = |b: bool| b as u8 as f32;
    let conn = if pair { 0.0 } else { (4.0 - (lo - hi) as f32).max(0.0) / 3.0 };
    let top = if pair { 0.0 } else { hi.min(8) as f32 / 8.0 };
    let kick = if pair { 0.0 } else { lo as f32 / 12.0 };
    [on(suited), on(pair), on(pair && r >= 6), conn, on(suited && hi == 0), on(!suited && !pair && hi == 0), on(!pair && lo <= 4), s, s * s, top, kick]
}

/// ポットのうち h が j から取れる割合 [h*169+j]。0〜1 を外れる値は、ポットを超えて取る・失うことを表す。
/// pos, init = h の側から見たポジションと主導権 (あれば 1、なければ -1、主導権はリンプなら 0)、spr = 残りスタック÷ポット
/// strong = 主導権を持つ側と受ける側のレンジの強さ (ランダムな手に対する勝率の平均)。分からなければ None
/// ante = アンティがあるか。あるとレンジがずっと広くなるので、その広さで測った局面も使う
pub(crate) fn shares(pos: f32, init: f32, spr: f32, strong: Option<[f32; 2]>, ante: bool) -> Vec<f32> {
    let (t, Measured { k, spots }) = (tables(), measured());
    let (lo, hi) = t.strength.iter().fold((1.0f32, 0.0f32), |(a, b), &x| (a.min(x), b.max(x)));
    // 残りが浅いほど勝率どおりに分ける。deep は残りの深さによる変化
    let (depth, deep) = ((spr / 3.0).clamp(0.0, 1.0), (spr.clamp(1.0, 60.0) / 6.0).ln());
    // 似た局面 (主導権の向きが同じで、残りの深さと、両者のレンジの強さが近いもの) の補正を混ぜる。
    // どこまでを近いとみなすかは、測った局面を 1 つずつ抜いて予測した時に一番よく当たる幅にした
    let mut own = [vec![0.0f32; N], vec![0.0f32; N]];
    let near = |[_, d, q, c]: [f32; 4]| {
        let gap = strong.filter(|_| q > 0.0).map_or(0.0, |[s, t]| ((q - s) / 0.015).powi(2) + ((c - t) / 0.02).powi(2));
        (-0.5 * (((d / spr.max(0.1)).ln() / 0.6).powi(2) + gap)).exp()
    };
    let same: Vec<_> = spots[..if ante { spots.len() } else { COMMON.min(spots.len()) }].iter().filter(|s| (s.0[0] - pos * init).abs() < 0.5).collect();
    let total = 0.05 + same.iter().map(|s| near(s.0)).sum::<f32>();
    for s in same {
        let w = near(s.0) / total * (spr / 1.7).clamp(0.0, 1.0);
        let (a, b) = if pos > 0.0 { (&s.2, &s.1) } else { (&s.1, &s.2) };
        add(&mut own[0], a, w);
        add(&mut own[1], b, w);
    }
    let play: Vec<[f32; 2]> = (0..N)
        .map(|c| {
            let f = traits(c);
            let sum = |ks: &[f32], ix: &[usize]| ix.iter().zip(ks).map(|(&i, k)| f[i] * k).sum::<f32>();
            [sum(&k[7..18], &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10]) + deep * sum(&k[28..34], &[0, 1, 2, 3, 7, 5]), sum(&k[18..24], &[0, 1, 3, 7, 9, 10])]
        })
        .collect();
    let mut m = Vec::with_capacity(N * N);
    for h in 0..N {
        for j in 0..N {
            let e = t.eq[h * N + j];
            let (d, near) = (e - 0.5, 4.0 * e * (1.0 - e));
            // 両方が強いほど、勝っている側はポットより多く取る
            let big = (t.strength[h].min(t.strength[j]) - lo) / (hi - lo);
            let adj = pos * (k[0] + (k[1] + deep * k[24]) * near + play[h][1] + play[j][1])
                + init * (k[2] + deep * k[27]) * near
                + d * (k[3] + deep * k[25] + k[4] * big + (k[5] + deep * k[26]) * big * big)
                + k[6] * 8.0 * d * d * d
                + play[h][0]
                - play[j][0];
            m.push((e + depth * adj + own[0][h] - own[1][j]).clamp(-1.0, 2.0));
        }
    }
    m
}

/// 行列 (h 行, j 列) と相手の重みの積
fn mul(m: &[f32], v: &[f32]) -> Vec<f32> {
    let mut o = vec![0.0; N];
    mul_into(m, v, &mut o);
    o
}

tuned! {
/// 16 本に分けて足す。1 本で順に足すより速く、丸め誤差も小さい
fn mul_into(m: &[f32], v: &[f32], out: &mut [f32]) {
    let (v16, vr) = v.as_chunks::<16>();
    for (o, r) in out.iter_mut().zip(m.chunks_exact(N)) {
        let (r16, rr) = r.as_chunks::<16>();
        let mut s = [0.0f32; 16];
        for (a, b) in r16.iter().zip(v16) {
            for k in 0..16 {
                s[k] += a[k] * b[k];
            }
        }
        let rest: f32 = rr.iter().zip(vr).map(|(a, b)| a * b).sum();
        *o = s.iter().sum::<f32>() + rest;
    }
}
}

tuned! {
/// Behind::table の 1 行分。k = [定数, 1 人だけの時の傾き, レイズされた時の傾き, 3 人の時の傾き]
fn row(p: &[f32], share: &[f32], flip: bool, k: [f32; 4], out: &mut [f32]) {
    for ((o, &p), &a) in out.iter_mut().zip(p).zip(share) {
        let a = if flip { 1.0 - a } else { a };
        let up = if a > 0.0 { a } else { 0.0 };
        let kept = if a > 0.6 { a - 0.6 } else { 0.0 };
        // up * √up = up^1.5
        *o = p * (k[0] + k[1] * a + k[2] * kept + k[3] * up * up.sqrt());
    }
}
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
            // 序盤の粗い打ち方が平均に残らないよう、後の回ほど重く数える
            let w = (t / 100.0).powi(5);
            for a in (0..self.na).filter(|a| Some(*a) != self.ban) {
                for h in 0..N {
                    let i = a * N + h;
                    self.sum[i] += self.cur[i] * w;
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
    /// 取り分をレンジの強さに合わせて作り直すための値: (ポジション, 主導権, 残り÷ポット), 金額
    remake: Option<([f32; 3], Behind)>,
}

/// (局面番号, アクションごとの価値, 到達確率)
type Record = Vec<(usize, Vec<Vec<f32>>, Vec<f32>)>;

/// コールした y の後ろに人が残る時に、価値表を作り直すための値。[x, y] の順
#[derive(Clone)]
struct Behind {
    share: Vec<f32>,
    /// share の行と列を入れ替えたもの (y の側から見る時に使う)
    flip: Vec<f32>,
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
        let alone = 1.0 - squeeze - over;
        // 3 人になると取り分は減る (取り分の 1.5 乗)。レイズされると、強い手のほかは払った分を失う
        [0, 1].map(|me: usize| {
            let (gain, gain3) = (self.win[me] - self.lose[me], self.win3[me] - self.lose[me]);
            let k = [self.lose[me] - self.base[me], alone * gain, squeeze * gain, over * gain3];
            let mut m = vec![0.0; N * N];
            let share = [&self.share, &self.flip][me];
            m.chunks_exact_mut(N).enumerate().for_each(|(h, o)| row(&p[h * N..][..N], &share[h * N..][..N], me == 1, k, o));
            m
        })
    }
}

/// 3 ベットした人の後ろに残る人が、さらに上から 4 ベットしてくる時の見積もり
struct Cold {
    /// y の手ごとの、4 ベットされる確率と、その時の y の価値 (降りたと見た時との差)
    rate: Vec<f32>,
    own: Vec<f32>,
    /// x から見た確率と、その時の x の価値
    seen: f32,
    x: f32,
    /// 後ろの人が 4 ベットする手の割合
    range: Vec<f32>,
    /// 作り直すための値: [オープン, 3 ベット, 4 ベット, オールイン, 死に金], 後ろの人数
    size: [f32; 5],
    n: i32,
    /// 勝率 e でオールインした時の y の価値を出すための値
    config: Option<(PreflopConfig, usize)>,
}

struct Line {
    y: usize,
    jam: bool,
    limp: bool,
    spots: Vec<Spot>,
    cold: Cold,
    behind: Option<Behind>,
}

/// 3 ベットの後ろに残る 1 人が、さらに上から 4 ベットしてくる割合 (AA〜QQ と AK で 2.6%。少しのブラフを足す)
const COLD: f32 = 0.03;

impl Cold {
    /// 後ろの人の 4 ベットの幅から、y と x にとっての確率と価値を出す。fixed = 幅によらず決めた割合、three = y の 3 ベットの幅
    fn apply(&mut self, y: usize, fixed: Option<f32>, three: &[f32]) {
        let Some((c, x)) = &self.config else { return };
        let (x, first, t) = (*x, c.first_seat(), tables());
        let (bx, by) = (c.behind(x), c.behind(y));
        let value = |ay: f32| {
            let s: Vec<f32> = (first..6).map(|i| if i == x { bx } else if i == y { ay } else { c.behind(i) - c.blind(i) }).collect();
            utility(c.icm.as_ref(), &s)[y - first]
        };
        let [open, raise, _, all, dead] = self.size;
        // 降りた時の価値は、x にポットが渡るとみなす
        let base = {
            let s: Vec<f32> = (first..6).map(|i| if i == x { bx + c.dead() - c.blind(x) } else if i == y { by - c.blind(y) } else { c.behind(i) - c.blind(i) }).collect();
            utility(c.icm.as_ref(), &s)[y - first]
        };
        let lose = value(by - raise);
        let (mut sum, mut all_w) = (0.0, 1e-6);
        for h in 0..N {
            let (mut w, mut e) = (0.0, 0.0);
            for j in 0..N {
                let k = t.prob[h * N + j] * self.range[j];
                w += k;
                e += k * t.eq[h * N + j];
            }
            self.rate[h] = 1.0 - (1.0 - fixed.unwrap_or(w)).powi(self.n);
            self.own[h] = value(by - all + e / w.max(1e-6) * (2.0 * all + dead + open)).max(lose) - base;
            let m = three[h] * class_combos(h);
            sum += m * self.rate[h];
            all_w += m;
        }
        self.seen = fixed.map_or(sum / all_w, |_| self.rate[0]);
    }

    /// y の 3 ベットの幅と、4 ベットへの答え方に対して、得になる手だけが 4 ベットするとして幅を決め直す
    fn learn(&mut self, three: &[f32], opened: f32, fold: Option<&[f32]>, jam: Option<&[f32]>, k: f32) {
        let t = tables();
        let [open, raise, four, all, dead] = self.size;
        let up = dead + open;
        // 最初の人も、AA〜QQ と AK なら続ける。ほかに残っている人も、強い手なら割り込む
        let trap = 1.0 - (1.0 - (0.026 / opened).min(0.5)) * (1.0 - COLD).powi(self.n - 1);
        // チップが残る時は、弱い手は勝率どおりには取れない
        let soft = if all > four + 0.01 { 0.5 } else { 0.0 };
        for h in 0..N {
            let (mut w, mut v) = (1e-6, 0.0);
            for j in 0..N {
                let p = t.prob[h * N + j] * three[j];
                if p < 1e-7 {
                    continue;
                }
                let e = t.eq[h * N + j];
                let (f, g) = (fold.map_or(0.0, |f| f[j]), jam.map_or(0.0, |g| g[j]));
                w += p;
                v += p * (f * (up + raise) + (1.0 - f - g) * ((e - soft * (0.5 - e).max(0.0)) * (2.0 * four + up) - four) + g * (e * (2.0 * all + up) - all).max(-four));
            }
            let v = (1.0 - trap) * v / w - trap * 0.4 * four;
            // 損得の境目では、少しずつ混ぜる
            let want = (0.5 + v / (0.05 * four)).clamp(0.0, 1.0);
            self.range[h] += (want - self.range[h]) * k;
        }
    }
}

impl Line {
    /// open = 最初に出す額。None ならオールイン
    fn new(c: &PreflopConfig, x: usize, y: usize, open: Option<f32>, base_x: f32) -> Line {
        let sizes = open.map_or_else(|| vec![c.effective(x, y)], |o| c.sizes(x, y, o));
        let (jam, limp) = (open.is_none(), open.is_some_and(|o| o <= 1.0));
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
                // 最後にレイズした側が主導権を持つ。リンプにコール (チェック) したポットには無い
                let init = if limp && k == 0 { 0.0 } else if k % 2 == 0 { 1.0 } else { -1.0 };
                let share = shares(pos, init, left / pot, None, c.ante > 0.0);
                let flip = (0..N * N).map(|i| share[i % N * N + i / N]).collect();
                let m = Behind { share, flip, lose, win: win(pot), win3: win(pot + s - c.blind(5)), base };
                let call = m.table(0.0, 0.0);
                let remake = (left > 0.0 && init != 0.0).then(|| ([pos, init, left / pot], m.clone()));
                if k == 0 && left > 0.0 && y < 5 {
                    rest = Some(m);
                }
                let put = if k == 0 { cy } else { sizes[k - 1] };
                let gain = dead + put; // 降りた側の投資と死に金
                let f = if k % 2 == 0 { value(bx + gain, by - put) } else { value(bx - put, by + gain) };
                // リンプに対して BB は降りる必要がない
                let ban = (k == 0 && limp && y == 5).then_some(0);
                Spot { size: s, info: Info::new(if k + 1 == n { 2 } else { 3 }, ban), call, fold: [f[0] - base[0], f[1] - base[1]], remake }
            })
            .collect();
        // 3 ベットした y の後ろに残る人は数に入っていないので、4 ベットされる分を足す
        let mut after = Cold { rate: vec![0.0; N], own: vec![0.0; N], seen: 0.0, x: value(bx - sizes[0], by)[0] - base[0], range: vec![0.0; N], size: [0.0; 5], n: 0, config: None };
        if n >= 2 && y < 5 {
            // はじめは AA〜QQ と AK (2.6%) に、少しのブラフを足した割合とみなす
            [0, 1, 13, 14, 28].iter().for_each(|&j| after.range[j] = 1.0);
            after.size = [sizes[0], sizes[1], sizes[2.min(n - 1)], sizes[n - 1], dead];
            after.n = 5 - y as i32;
            after.config = Some((c.clone(), x));
            after.apply(y, Some(COLD), &[1.0; N]);
        }
        Line { y, jam, limp, spots, cold: after, behind: rest }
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
                let mut r = self.walk(k + 1, me, opp, t, rec);
                if k == 0 {
                    let c = &self.cold;
                    r.iter_mut().zip(&m).zip(c.rate.iter().zip(&c.own)).for_each(|((r, m), (q, v))| *r = *r * (1.0 - q) + q * m * v);
                }
                v.push(r);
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
            let q = if k == 0 { self.cold.seen } else { 0.0 };
            add(&mut out, &mul(p, &r), q * self.cold.x);
            add(&mut out, &self.walk(k + 1, me, &r, t, rec), 1.0 - q);
        }
        out
    }

    fn refresh(&mut self, me: usize) {
        self.spots.iter_mut().enumerate().filter(|(k, _)| (k + 1) % 2 == me).for_each(|(_, s)| s.info.refresh());
    }
}

struct Opener {
    x: usize,
    ante: bool,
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
        let lines = |open| (x + 1..6).map(|y| Line::new(c, x, y, open, base)).collect::<Vec<_>>();
        // 浅い時は入れるか降りるかだけにする。ただし、人が自分で選んだ額 (リンプも) は必ず入れる
        let own = |o: f32| c.custom.iter().any(|k| k.depth == 0 && k.x == x && (k.size - o).abs() < 0.01);
        for o in c.opens(x) {
            if deep > 8.0 || own(o) || c.only.is_some() {
                kinds.push((o, lines(Some(o))));
            }
        }
        if deep <= 25.0 && c.only.is_none() {
            kinds.push((deep, lines(None)));
        }
        Opener { x, ante: c.ante > 0.0, steal: all(x) - base, info: Info::new(kinds.len() + 1, None), kinds }
    }

    fn values(&mut self, t: Option<f32>, rec: &mut Vec<Option<Record>>) -> Vec<Vec<f32>> {
        let ones = vec![1.0f32; N];
        let mut out = vec![vec![0.0; N]];
        for (_, lines) in self.kinds.iter_mut() {
            let mut v = vec![0.0; N];
            let mut none = ones.clone(); // ここまで全員フォールドの確率
            // 相手ごとの展開は互いに独立なので、同時に進める
            let each: Vec<_> = lines
                .par_iter_mut()
                .map(|l| {
                    let f = mul(&tables().prob, l.spots[0].info.a(0));
                    let mut r = if t.is_none() { Some(vec![]) } else { None };
                    let e = l.walk(0, 0, &ones, t, &mut r);
                    (f, r, e)
                })
                .collect();
            for (f, r, e) in each {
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

    /// 取り分を、これまでの平均戦略での両者のレンジの強さに合わせて作り直す
    fn update_shares(&mut self, ante: bool) {
        let mean = |r: &[f32]| {
            let (w, e) = r.iter().enumerate().fold((1e-6, 0.0), |(w, e), (h, f)| (w + f * class_combos(h), e + f * class_combos(h) * tables().strength[h]));
            e / w
        };
        let opens = self.info.norm(&self.info.sum);
        for (i, (_, lines)) in self.kinds.iter_mut().enumerate() {
            let open = &opens[(i + 1) * N..(i + 2) * N];
            lines.par_iter_mut().for_each(|l| {
                // [x, y] の、ここまでレイズしてきたレンジ。局面 k では、k が偶数なら x、奇数なら y が主導権を持つ
                let mut raised = [open.to_vec(), vec![1.0; N]];
                for k in 0..l.spots.len() {
                    let s = &mut l.spots[k];
                    let a = s.info.norm(&s.info.sum);
                    if let Some(([pos, init, spr], b)) = &mut s.remake {
                        let caller = had(&raised[1 - k % 2], &a[N..2 * N]);
                        b.share = shares(*pos, *init, *spr, Some([mean(&raised[k % 2]), mean(&caller)]), ante);
                        b.flip = (0..N * N).map(|i| b.share[i % N * N + i / N]).collect();
                        if k == 0 && l.behind.is_some() {
                            l.behind = Some(b.clone());
                        } else {
                            s.call = b.table(0.0, 0.0);
                        }
                    }
                    if s.info.na == 3 {
                        raised[1 - k % 2] = had(&raised[1 - k % 2], &a[2 * N..]);
                    }
                }
            });
        }
    }

    /// 3 ベットの後ろに残る人の 4 ベットを、これまでの平均戦略から見積もり直す
    /// アンティのないゲームのオープンでは、決まった割合のままで公開値とよく合うので、変えない
    fn update_cold(&mut self) {
        let ante = self.ante;
        let opens = self.info.norm(&self.info.sum);
        for (i, (_, lines)) in self.kinds.iter_mut().enumerate() {
            let open = &opens[(i + 1) * N..(i + 2) * N];
            let opened = (0..N).map(|h| open[h] * class_combos(h)).sum::<f32>() / 1326.0;
            lines.par_iter_mut().filter(|l| (ante || l.limp) && l.cold.n > 0 && l.spots[0].info.na == 3).for_each(|l| {
                let a = l.spots[0].info.norm(&l.spots[0].info.sum);
                let three = &a[2 * N..];
                let b = l.spots.get(2).map(|s| (s.info.norm(&s.info.sum), s.info.na));
                let (fold, jam) = (b.as_ref().map(|b| &b.0[..N]), b.as_ref().filter(|b| b.1 == 3).map(|b| &b.0[2 * N..]));
                l.cold.learn(three, opened.max(0.01), fold, jam, 0.3);
                l.cold.apply(l.y, None, three);
            });
        }
    }

    /// コールの後ろに残る人の動きを、これまでの平均戦略から見積もり直す
    fn update_behind(&mut self) {
        self.update_shares(self.ante);
        self.update_cold();
        for (_, lines) in self.kinds.iter_mut() {
            let rate: Vec<(f32, f32)> = lines.iter().map(|l| (l.spots[0].info.rate(1), if l.spots[0].info.na == 3 { l.spots[0].info.rate(2) } else { 0.0 })).collect();
            lines.par_iter_mut().enumerate().for_each(|(i, l)| {
                let Some(b) = &l.behind else { return };
                let quiet: f32 = rate[i + 1..].iter().map(|r| 1.0 - r.1).product();
                let none: f32 = rate[i + 1..].iter().map(|r| 1.0 - r.0 - r.1).product();
                l.spots[0].call = b.table(1.0 - quiet, quiet - none);
            });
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
            let open = self.info.a(i + 1);
            lines.par_iter_mut().for_each(|l| {
                l.refresh(0);
                l.walk(0, 1, open, Some(t), &mut None);
                l.refresh(1);
            });
        }
    }

    /// 平均戦略で EV を計算し直して表にする
    fn charts(mut self, c: &PreflopConfig) -> (Vec<Chart>, Vec<Again>) {
        self.update_behind();
        let again = self.kinds.iter().flat_map(|k| &k.1).filter(|l| l.cold.n > 0).map(|l| {
            let least = l.cold.own.iter().copied().fold(f32::MAX, f32::min);
            Again { x: self.x, y: l.y, limp: l.limp, rate: l.cold.rate.clone(), back: l.cold.own.iter().map(|v| v - least).collect() }
        }).collect();
        let avg = |i: &mut Info| i.cur = i.norm(&i.sum);
        avg(&mut self.info);
        self.kinds.iter_mut().flat_map(|k| &mut k.1).flat_map(|l| &mut l.spots).for_each(|s| avg(&mut s.info));
        let x = self.x;
        let mut rec = vec![];
        let v = self.values(None, &mut rec);
        let mut actions = vec!["fold"];
        let mut amounts = vec![c.blind(x)];
        for (a, l) in &self.kinds {
            actions.push(if l[0].jam { "allin" } else if l[0].limp { "limp" } else { "raise" });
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
                    let ev: Vec<f32> = keep.iter().map(|&a| &v[a]).flat_map(|a| (0..N).map(|h| if m[h] > 1e-9 { a[h] / m[h] - s.fold[1 - k % 2] } else { 0.0 }).collect::<Vec<_>>()).collect();
                    out.push(Chart {
                        kind: PreflopConfig::kind(l.limp, l.jam, k),
                        seat: me,
                        versus: if me == x { l.y } else { x },
                        actions: keep.iter().map(|&a| actions[a]).collect(),
                        amounts: keep.iter().map(|&a| amounts[a]).collect(),
                        freq: settle(keep.iter().flat_map(|&a| s.info.a(a).to_vec()).collect(), &ev),
                        ev,
                    });
                }
            }
        }
        (out, again)
    }
}

/// ほとんど起こらない場面 (5 ベットなど) では、学習が進まず、EV がはっきり低い行動の割合が残ることがある。
/// 一番良い行動より 0.25BB 以上低い行動の割合を、一番良い行動へ移す
fn settle(mut freq: Vec<f32>, ev: &[f32]) -> Vec<f32> {
    let na = freq.len() / N;
    for h in 0..N {
        let best = (0..na).max_by(|&a, &b| ev[a * N + h].total_cmp(&ev[b * N + h])).unwrap();
        for a in 0..na {
            if ev[a * N + h] < ev[best * N + h] - 0.25 {
                freq[best * N + h] += std::mem::take(&mut freq[a * N + h]);
            }
        }
    }
    freq
}

pub fn solve(c: &PreflopConfig, iterations: u32) -> Result<Preflop, String> {
    solve_with(c, None, iterations, &|_| true)
}

/// 席 x が最初に参加する展開だけを解く
pub fn solve_seat(c: &PreflopConfig, x: usize, iterations: u32) -> Result<Preflop, String> {
    solve_with(c, Some(x), iterations, &|_| true)
}

/// seat = 解く席 (無ければ全席)。tick には進んだ割合 (0〜1) を渡し、false が返れば途中でやめる
pub fn solve_with(c: &PreflopConfig, seat: Option<usize>, iterations: u32, tick: &(dyn Fn(f32) -> bool + Sync)) -> Result<Preflop, String> {
    c.validate()?;
    if seat.is_some_and(|x| !(c.first_seat()..5).contains(&x)) {
        return Err("席が正しくありません".into());
    }
    let seats = seat.map_or(c.first_seat()..5, |x| x..x + 1);
    // 後ろに残る人が多い席ほど重いので、その人数で重みを付ける
    let all: usize = seats.clone().map(|x| 5 - x).sum::<usize>() * iterations as usize;
    let (count, stopped) = (AtomicUsize::new(0), AtomicBool::new(false));
    let parts: Vec<_> = seats
        .into_par_iter()
        .map(|x| {
            let mut o = Opener::new(c, x);
            for t in 1..=iterations {
                o.iterate(t as f32);
                if !tick((count.fetch_add(5 - x, Relaxed) + 5 - x) as f32 / all as f32) {
                    stopped.store(true, Relaxed);
                    return (vec![], vec![]);
                }
            }
            o.charts(c)
        })
        .collect();
    if stopped.into_inner() {
        return Err("取り消しました".into());
    }
    let (charts, behind): (Vec<_>, Vec<_>) = parts.into_iter().unzip();
    Ok(Preflop { config: c.clone(), charts: charts.concat(), behind: behind.concat() })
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

    /// 好きな額を入れた時、その額と、それに対する応手が表に入る。決まったサイズと同じ額なら結果も変わらない
    #[test]
    fn chosen_sizes_enter_the_model() {
        let base = PreflopConfig { open: 1.0, open_sb: 1.0, raise: 2.5, stack: 60.0, ..Default::default() };
        let own = |y, limp, depth, size| Custom { x: 3, y, limp, depth, size };
        let o = |p: &Preflop, k: &str, s, v| p.chart(k, s, v).unwrap().amounts.clone();
        // リンプの代わりに 4.2BB へ。相手の 3bet への対応でも、もう一度好きな額で上げる
        let c = PreflopConfig { custom: vec![own(0, false, 0, 4.2)], ..base.clone() };
        let p = solve_seat(&c, 3, 300).unwrap();
        assert_eq!(o(&p, "rfi", 3, 3), [0.0, 1.0, 4.2]);
        let three = o(&p, "vs_open", 5, 3)[2];
        assert!(three > 2.0 * 4.2, "{three}");
        let c = PreflopConfig { custom: vec![own(0, false, 0, 4.2), own(5, false, 2, 30.0)], ..base.clone() };
        let p = solve_seat(&c, 3, 300).unwrap();
        assert_eq!((o(&p, "vs_open", 5, 3)[2], o(&p, "vs_3bet", 3, 5)[2], o(&p, "vs_4bet", 5, 3)[2]), (three, 30.0, 60.0));
        // 大きく開くほど、相手はよく降りる
        let folds = |size| {
            let c = PreflopConfig { custom: vec![own(0, false, 0, size)], ..base.clone() };
            solve_seat(&c, 3, 300).unwrap().chart("vs_open", 5, 3).unwrap().total(0)
        };
        let f = [folds(2.0), folds(4.0), folds(10.0)];
        assert!(f[0] < f[1] && f[1] < f[2], "{f:?}");
        // 決まったサイズと同じ額
        let a = solve_seat(&base, 3, 300).unwrap();
        let b = solve_seat(&PreflopConfig { custom: vec![own(0, false, 0, 2.5)], ..base.clone() }, 3, 300).unwrap();
        assert!(a.charts.iter().zip(&b.charts).all(|(a, b)| a.kind == b.kind && a.amounts == b.amounts && a.ev == b.ev));
        // 1 席だけ解いても、全席を解いた時と同じ
        let all = solve(&base, 300).unwrap();
        assert!(a.charts.iter().all(|c| all.chart(c.kind, c.seat, c.versus).unwrap().freq == c.freq));
    }

    /// 主な場面のレンジを 13×13 で並べる (大文字はほぼいつも、小文字は時々)
    #[test]
    #[ignore]
    fn print_ranges() {
        let c = PreflopConfig { players: 6, stack: 100.0, open: 2.5, open_sb: 3.0, sb: 0.5, rake: 0.05, rake_cap: 3.0, ..Default::default() };
        let p = solve(&c, 400).unwrap();
        for (kind, seat, versus) in [("rfi", 0, 0), ("rfi", 2, 2), ("rfi", 3, 3), ("rfi", 4, 4), ("vs_open", 5, 0), ("vs_open", 5, 2), ("vs_open", 5, 3), ("vs_open", 5, 4), ("vs_open", 3, 2), ("vs_open", 4, 0), ("vs_3bet", 3, 5), ("vs_3bet", 0, 5)] {
            let ch = p.charts.iter().find(|x| (x.kind, x.seat, x.versus) == (kind, seat, versus)).unwrap();
            let all = |a: usize| (0..N).map(|h| ch.freq[a * N + h] * class_combos(h)).sum::<f32>() / 13.26;
            println!("## {kind} {seat} vs {versus} {:?} {:?}", ch.actions, (0..ch.actions.len()).map(|a| (all(a) * 10.0).round() / 10.0).collect::<Vec<_>>());
            for r in 0..13 {
                println!("{}", (0..13).map(|k| {
                    let h = r * 13 + k;
                    let f: Vec<f32> = (0..ch.actions.len()).map(|a| ch.freq[a * N + h]).collect();
                    let (a, x) = f.iter().enumerate().fold((0, 0.0), |b, (i, x)| if *x > b.1 { (i, *x) } else { b });
                    let s = ["fold", "check"].contains(&ch.actions[a]).then_some('.').unwrap_or(ch.actions[a].chars().next().unwrap());
                    if x > 0.8 { s.to_ascii_uppercase() } else { s }
                }).collect::<String>());
            }
        }
    }

    #[test]
    #[ignore]
    fn print_residuals() {
        let d = PreflopConfig::default();
        for (name, c) in [("普通", d.clone()), ("リンプ", PreflopConfig { open: 1.0, open_sb: 1.0, raise: 2.5, ante: 0.12, stack: 60.0, ..d })] {
            for n in [200, 400, 1000] {
                let r = solve(&c, n).unwrap();
                let (mut cells, mut odd, mut sum, mut worst) = (0, 0, 0.0, 0.0f32);
                for c in &r.charts {
                    for h in 0..N {
                        let best = (0..c.actions.len()).map(|a| c.ev[a * N + h]).fold(f32::MIN, f32::max);
                        for a in 0..c.actions.len() {
                            let gap = best - c.ev[a * N + h];
                            cells += 1;
                            sum += gap * c.freq[a * N + h];
                            if c.freq[a * N + h] >= 0.1 && gap > 0.08 {
                                odd += 1;
                                worst = worst.max(gap);
                            }
                        }
                    }
                }
                println!("{name} {n} 回: 平均のずれ {:.5}、割合 1 割以上で差 0.08BB 超 {odd} / {cells}、最悪 {worst:.2}", sum / cells as f32);
            }
        }
    }

    /// 戦略が均衡に近い: 各判断点で最善手との差が小さい
    /// 公開されている数値 (降りる割合) と比べる場面
    #[test]
    #[ignore]
    fn print_published() {
        for (name, stack, open, seat, versus, known) in [("40BB BTN 2.3 SB", 40.0, 2.3, 4, 3, 71), ("40BB CO 2.3 SB", 40.0, 2.3, 4, 2, 73), ("100BB UTG 2.1 BB", 100.0, 2.1, 5, 0, 37), ("100BB UTG 3 BB", 100.0, 3.0, 5, 0, 73), ("100BB UTG 2.1 BTN", 100.0, 2.1, 3, 0, 75), ("100BB CO 3 BB", 100.0, 3.0, 5, 2, 47)] {
            for (ante, rake) in [(1.0 / 6.0, 0.0), (0.0, 0.05)] {
                let c = PreflopConfig { players: 6, stack, open, open_sb: open_from_sb(open), sb: 0.5, ante, rake, rake_cap: 3.0, ..Default::default() };
                let p = solve(&c, 400).unwrap();
                let ch = p.charts.iter().find(|x| (x.kind, x.seat, x.versus) == ("vs_open", seat, versus)).unwrap();
                println!("PUB {name} ante {ante} rake {rake}: {:.1} (公開 {known})", (0..N).map(|h| ch.freq[h] * class_combos(h)).sum::<f32>() / 13.26);
            }
        }
    }

    #[test]
    fn no_profitable_deviation() {
        let icm = Icm { payouts: vec![0.65, 0.35], others: 0, other_stack: 0.0 };
        let uneven = Some([0.0, 0.0, 0.0, 30.0, 4.0, 12.0]);
        let d = PreflopConfig::default();
        let limp = PreflopConfig { open: 1.0, open_sb: 1.0, raise: 2.5, ..d.clone() };
        for c in [
            d.clone(),
            PreflopConfig { players: 2, stack: 12.0, ..d.clone() },
            PreflopConfig { stack: 18.0, ante: 0.12, ..d.clone() },
            PreflopConfig { players: 3, stack: 15.0, ante: 0.1, stacks: uneven, icm: Some(icm), ..d.clone() },
            PreflopConfig { stack: 40.0, ante: 0.12, ..limp.clone() },
            PreflopConfig { stack: 40.0, only: Some(true), ..limp.clone() },
            PreflopConfig { custom: vec![Custom { x: 2, y: 0, limp: false, depth: 0, size: 5.5 }], ..limp },
        ] {
            let r = solve(&c, 1500).unwrap();
            for c in &r.charts {
                // 2 回目以降の判断は、そこへ来るハンドだけで量る
                let raised = |k: &str, seat, versus| r.chart(k, seat, versus).and_then(|t| t.actions.iter().position(|a| *a == "raise").map(|i| t.action(i).to_vec()));
                let reach = match c.kind {
                    "vs_3bet" if c.seat < c.versus => raised("rfi", c.seat, c.seat),
                    "vs_4bet" if c.seat > c.versus => raised("vs_open", c.seat, c.versus),
                    // リンプ側の枝: リンプ → レイズ → 3bet → 4bet
                    "vs_iso" => r.chart("rfi", c.seat, c.seat).and_then(|t| t.actions.iter().position(|a| *a == "limp").map(|i| t.action(i).to_vec())),
                    "vs_3bet" => raised("vs_limp", c.seat, c.versus),
                    "vs_4bet" => raised("vs_iso", c.seat, c.versus),
                    "vs_5bet" if c.seat < c.versus => raised("vs_3bet", c.seat, c.versus),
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
                let limped = ["vs_limp", "vs_iso"].contains(&c.kind) || c.kind == "vs_3bet" && c.seat > c.versus || c.kind == "vs_4bet" && c.seat < c.versus;
                let i = if c.kind == "vs_jam" { "allin" } else if limped { "limp" } else { "raise" };
                let o = r.chart("rfi", x, x).unwrap();
                let used = o.actions.iter().position(|a| *a == i).map_or(0.0, |a| o.total(a));
                // 相手がその展開を選ぶ割合。ほぼ起こらない展開は計算がほとんど進まないので、起こる割合を掛けた損で量る
                let share = |k: &str| r.chart(k, c.versus, c.seat).and_then(|t| t.actions.iter().position(|a| *a == "raise").map(|i| t.total(i))).unwrap_or(1.0);
                let often = used * match (c.kind, limped) {
                    ("vs_3bet", false) => share("vs_open"),
                    ("vs_4bet", false) => share("vs_3bet"),
                    ("vs_5bet", _) => share("vs_open") * share("vs_4bet"),
                    ("vs_iso", true) => share("vs_limp"),
                    ("vs_3bet", true) => share("vs_iso"),
                    ("vs_4bet", true) => share("vs_3bet"),
                    _ => 1.0,
                };
                if c.kind != "rfi" && loss > 0.02 {
                    println!("{} {} {} 損 {loss:.4} 相手が選ぶ割合 {often:.5}", c.kind, c.seat, c.versus);
                }
                assert!(c.kind == "rfi" || loss * often < 0.005 && (often < 0.03 || loss < 0.02), "{} {} {} {loss} {often}", c.kind, c.seat, c.versus);
            }
        }
    }

    /// 測り直しで直した所が、元に戻っていないか。100BB の 6 人戦で、どのソフトでも答えが揃う手だけを見る
    #[test]
    fn well_known_hands_are_right() {
        let c = PreflopConfig { players: 6, stack: 100.0, open: 2.5, open_sb: 3.0, sb: 0.5, rake: 0.05, rake_cap: 3.0, ..Default::default() };
        let p = solve(&c, 400).unwrap();
        let hand = |s: &str| {
            let at = |c: char| "AKQJT98765432".find(c).unwrap();
            let v: Vec<char> = s.chars().collect();
            let (a, b) = (at(v[0]), at(v[1]));
            if v.get(2) == Some(&'s') || a == b { a * 13 + b } else { b * 13 + a }
        };
        // その手で降りる割合と、降りないほうがどれだけ得か
        let fold = |kind: &str, seat, versus, s: &str| {
            let (c, h) = (p.chart(kind, seat, versus).unwrap(), hand(s));
            (c.freq[h], (1..c.actions.len()).map(|a| c.ev[a * N + h]).fold(f32::MIN, f32::max) - c.ev[h])
        };
        let mut bad = vec![];
        let mut check = |kind: &str, seat, versus, list: &str, stay: bool| {
            for s in list.split(' ') {
                let (f, gain) = fold(kind, seat, versus, s);
                // 差がポットの 2% (約 0.08BB) に届かない手は、どちらを選んでも採点が「良い」になる境目なので見ない
                if (f < 0.5) != stay && gain.abs() > 0.08 {
                    bad.push(format!("{kind} {seat} {versus} {s} 降りる {f:.2} 差 {gain:+.3}"));
                }
            }
        };
        check("rfi", 0, 0, "AA KK QQ JJ TT 99 AKs AQs AJs ATs KQs KJs QJs JTs AKo AQo", true);
        check("rfi", 0, 0, "72o K2s K5o Q7s J7o T8o 95s 43s 32o A7o Q9o", false);
        check("rfi", 3, 3, "22 33 44 55 66 A2s K5s Q8s J8s T8s 98s 87s 76s 65s 54s A8o KTo QTo JTo", true);
        check("rfi", 3, 3, "72o 82o 93o T4o J4o 83o 42o Q3o K3o 73s", false);
        check("vs_open", 5, 3, "22 55 77 A2s K9s Q9s T9s 87s 76s 65s 54s AJo KQo QJo KTo", true);
        check("vs_open", 5, 3, "72o 83o J3o T2o 94o Q4o", false);
        check("vs_open", 4, 0, "K2s K9o 43s 76o Q9s 22 J8s A8o", false);
        check("vs_3bet", 3, 5, "AA KK QQ JJ TT AKs AQs AKo KQs", true);
        assert!(bad.is_empty(), "{}", bad.join("\n"));
    }

    /// アンティがあってレンジが広くても、オープンした人は 3 ベットに一部を降り、後ろに人がいる席の 3 ベットは広くなりすぎない。
    /// 先頭からの参加は、リンプよりレイズが多い
    #[test]
    fn wide_ranges_stay_sensible() {
        for stack in [100.0, 50.0] {
            let base = PreflopConfig { stack, ante: 1.0, bb_ante: true, rake: 0.0, ..Default::default() };
            let r = solve(&PreflopConfig { open: 2.2, open_sb: open_from_sb(2.2), ..base.clone() }, 400).unwrap();
            for x in 0..4 {
                for y in x + 1..5 {
                    let (open, t) = (r.chart("rfi", x, x).unwrap().action(1), r.chart("vs_3bet", x, y).unwrap());
                    let (a, b) = (0..N).fold((0.0, 0.0), |(a, b), h| (a + open[h] * t.action(0)[h] * class_combos(h), b + open[h] * class_combos(h)));
                    let three = r.chart("vs_open", y, x).unwrap().total(2);
                    assert!((0.12..0.8).contains(&(a / b)) && three < 0.23, "{stack} {}-{} 降りる {:.2} 3 ベット {three:.2}", SEATS[x], SEATS[y], a / b);
                }
            }
            let r = solve(&PreflopConfig { open: 1.0, open_sb: 1.0, raise: 2.5, ..base }, 400).unwrap();
            for x in 0..4 {
                let c = r.chart("rfi", x, x).unwrap();
                assert!(c.total(2) > c.total(1), "{stack} {} リンプ {:.2} レイズ {:.2}", SEATS[x], c.total(1), c.total(2));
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
