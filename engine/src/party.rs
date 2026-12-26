//! 先にコールした人がいる時の、プリフロップの見積もり。
//!
//! 2 人用の表は、コールした人の手もチップも数えていない。ここでは、残っている全員の手の幅から手札とボードを引き、
//! 降りる・コール・レイズ・オールインの価値を直接見積もる。
//! - 相手の答え方は、最初の参加者は 2 人用の表のとおり、先にコールした人は同じ表の「降りる割合」のとおりとする。
//! - フロップ以降の取り分は、勝率に補正を加えて見積もる。補正は、3〜6 人のポットを無作為に作って代表的なフロップで実際に解き、
//!   手ごとに取れた割合へ当てはめたもの (data/crowd.bin)。
//! 当てはめの外れ方も測ってあり、行動ごとの誤差として返す。誤差より小さい差は、良し悪しを決めない。
use crate::cards::*;
use crate::icm::utility;
use crate::multi::divide;
use crate::play::Rng;
use crate::preflop::*;
use rayon::prelude::*;
use std::sync::OnceLock;

const N: usize = 169;
/// フロップ以降に動く順
const ORDER: [usize; 6] = [4, 5, 0, 1, 2, 3];
/// 1 種類の手につき引く回数
const DRAWS: usize = 6000;

pub struct Party<'a> {
    pub pre: &'a Preflop,
    pub chart: &'a Chart,
    /// 選択肢 (名前, このラウンドの合計額)
    pub options: Vec<(&'static str, f32)>,
    /// アンティを払った後の、始めのチップと、これまでに出した額
    pub start: [f32; 6],
    pub put: [f32; 6],
    pub folded: [bool; 6],
    /// もう行動した席
    pub acted: [bool; 6],
    pub ranges: &'a [Vec<f32>; 6],
    /// 最初の参加がリンプだったか、これまでのレイズの回数
    pub limp: bool,
    pub depth: usize,
}

/// 席ごとの、レイズへの答え方
pub struct Answer {
    pub action: usize,
    pub seat: usize,
    pub mix: Vec<(&'static str, f32, f32)>,
    /// この人だけが受けた時の勝率
    pub called: Option<f32>,
}

pub struct Guess {
    /// 降りた時を 0 とした価値 [行動 * 169 + 手の種類] と、その誤差 (標準偏差, BB)
    pub ev: Vec<f32>,
    pub err: Vec<f32>,
    /// 手の種類ごとの、`rivals` の全員に勝つ割合
    pub equity: Vec<f32>,
    /// 行動ごとの、全員が降りる割合と、降ろすだけで得になる境目 (攻める行動だけ)
    pub quiet: Vec<Option<[f32; 2]>>,
    pub answers: Vec<Answer>,
    /// コールに必要な勝率と、そのうちレーキの分
    pub need: Option<[f32; 2]>,
    /// もう参加した席と、降りる必要のない席 (リンプのポットの BB)
    pub rivals: Vec<usize>,
}

/// 1 種類の手について集めた数字
#[derive(Clone, Default)]
struct Tally {
    /// 残る人の組み合わせごとの (割合, 割合 × 取り分)
    join: Vec<[f32; 2]>,
    stay: Vec<[f32; 2]>,
    /// 1 人だけが残る時の、2 人用の取り分の合計 [相手]
    pair: Vec<f32>,
    call_pair: f32,
    /// 後ろの人がレイズする割合、最初の参加者が上げ返す割合
    squeeze: f32,
    again: f32,
    n: f32,
    /// rivals の全員に勝った回数
    win: f32,
    /// 相手ごとの、前の人が全員降りた時の [降りる, 受ける, 上げ返す, 受けた時の勝ち, 全体]
    each: Vec<[f32; 5]>,
}

fn table() -> &'static [f32] {
    static T: OnceLock<Vec<f32>> = OnceLock::new();
    T.get_or_init(|| include_bytes!("../data/crowd.bin").chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect())
}

/// 3 人以上でフロップを見る時に、ポットの何割を取れるか。
/// e = 全員に勝つ割合、n = 人数、pos = 動く順 (-1 = 最初、1 = 最後)、init = 主導権 (自分 1、相手 -1、なし 0)、spr = 残り÷ポット
pub fn realized(c: usize, e: f32, n: usize, pos: f32, init: f32, spr: f32) -> f32 {
    let (r, k) = (c / 13, c % 13);
    let (hi, lo) = (r.min(k), r.max(k));
    let (pair, suited, on) = (r == k, r < k, |b: bool| b as u8 as f32);
    let (d, sh) = ((spr.clamp(0.3, 60.0) / 3.0).ln(), (spr / 3.0).clamp(0.0, 1.0));
    let (m, x) = (n as f32, e - 1.0 / n as f32);
    let (me, foe) = (on(init > 0.0), on(init < 0.0));
    let kind = [on(suited), on(pair), on(pair && hi >= 6), if pair { 0.0 } else { (4.0 - (lo - hi) as f32).max(0.0) / 3.0 }, on(suited && hi == 0), on(!suited && !pair && hi == 0), on(!pair && lo <= 4), if pair { 0.0 } else { hi.min(8) as f32 / 8.0 }, if pair { 0.0 } else { lo as f32 / 12.0 }];
    let more = m - 3.0;
    let mut f = vec![1.0, x, x * x * m, x * x * x * m * m, d, d * x, d * x * x * m, pos, pos * e, pos * d, pos * d * e, me, me * e, foe, foe * e, more * x, more, more * x * x * m];
    kind.iter().for_each(|t| f.extend([*t, d * t]));
    f.extend([0, 1, 3, 5, 7].map(|i| pos * kind[i]));
    f.extend([0, 1, 2, 3].map(|i| more * kind[i]));
    // 小さいペアはセットになる分だけ、大きいカードの付いた A はトップペアになる分だけ、上の式より多く取れる
    [on(pair && hi >= 9), on(!suited && !pair && hi == 0 && lo <= 4)].iter().for_each(|t| f.extend([*t, d * t]));
    let k = table();
    debug_assert_eq!(f.len(), k.len());
    (e + sh * f.iter().zip(k).map(|(a, b)| a * b).sum::<f32>()).clamp(-0.5, 2.0)
}

/// `realized` の外れ方の標準偏差 (ポット比)。当てはめに使わなかった局面で測った
fn spread(n: usize, spr: f32) -> f32 {
    if n == 2 {
        0.015
    } else if spr < 1.0 {
        0.05
    } else {
        0.04
    }
}

impl Guess {
    /// 行動 a と b の差が、誤差と区別できる目安 (BB)。10 回に 9 回は、ずれがこれより小さい
    pub fn margin(&self, class: usize, a: usize, b: usize) -> f32 {
        let e = |a: usize| self.err[a * N + class];
        (1.28 * (e(a).powi(2) + e(b).powi(2)).sqrt()).max(0.05)
    }
    /// この手で一番良い行動
    pub fn best(&self, class: usize) -> usize {
        (0..self.quiet.len()).max_by(|&a, &b| self.ev[a * N + class].total_cmp(&self.ev[b * N + class])).unwrap()
    }
    /// 表と同じ形にする。割合は、一番良い行動を 1 とし、ほとんど差がなければ分け合う
    pub fn chart(&self, c: &Chart, options: &[(&'static str, f32)], pot: f32) -> Chart {
        let na = options.len();
        let mut freq = vec![0.0; na * N];
        for h in 0..N {
            let b = self.best(h);
            let near: Vec<usize> = (0..na).filter(|&a| self.ev[b * N + h] - self.ev[a * N + h] < if a == b { 1.0 } else { self.margin(h, a, b).min((0.02 * pot).max(0.05)) }).collect();
            near.iter().for_each(|a| freq[a * N + h] = 1.0 / near.len() as f32);
        }
        Chart { actions: options.iter().map(|o| o.0).collect(), amounts: options.iter().map(|o| o.1).collect(), freq, ev: self.ev.clone(), ..c.clone() }
    }
}

impl Party<'_> {
    fn seats(&self, f: impl Fn(usize) -> bool) -> Vec<usize> {
        let me = self.chart.seat;
        (self.pre.config.first_seat()..6).filter(|&s| s != me && !self.folded[s] && f(s)).collect()
    }

    /// 全部の手について、行動ごとの価値を見積もる。hand = 答え方の内訳も出す手の種類
    pub fn guess(&self, hand: usize) -> Option<Guess> {
        let (c, cfg) = (self.chart, &self.pre.config);
        let (me, x) = (c.seat, c.versus);
        let live = self.seats(|s| self.acted[s]);
        let behind = self.seats(|s| !self.acted[s]);
        if live.is_empty() || live.len() + behind.len() > 5 {
            return None;
        }
        let find = |k: &str, s: usize, v: usize| self.pre.charts.iter().find(|c| c.kind == k && c.seat == s && c.versus == v);
        let kind = |d: usize| if d < 5 { PreflopConfig::kind(self.limp, false, d) } else { "" };
        // 後ろの人の [降りる, 受ける, 上げる] 割合
        let after: Vec<[Vec<f32>; 3]> = behind.iter().map(|&s| find(c.kind, s, x).map(|c| split(c))).collect::<Option<_>>()?;
        let rivals: Vec<usize> = live.iter().copied().chain(behind.iter().zip(&after).filter(|(_, a)| a[0].iter().all(|f| *f < 1e-6)).map(|(s, _)| *s)).collect();
        let hits = |a: &str| ["raise", "allin"].contains(&a);
        let push = self.options.iter().position(|o| hits(o.0));
        let answer = push.and_then(|_| find(kind(self.depth + 1), x, me));
        let replies = answer.map(split);
        let fourth = find(kind(self.depth + 2), me, x);
        let left = |s: usize| self.start[s] - self.put[s];
        let after_raise = if self.depth == 0 && !behind.is_empty() { self.pre.behind.iter().find(|b| (b.x, b.y, b.limp) == (x, me, self.limp)) } else { None };
        let stuck: Vec<bool> = live.iter().map(|&s| left(s) < 0.02).collect();
        let antes: f32 = (0..6).map(|s| cfg.ante_at(s)).sum();

        let pools: Vec<Pool> = live.iter().map(|&s| Pool::new(&self.ranges[s])).collect::<Option<_>>()?;
        let blank = Pool::new(&[1.0; N])?;
        let all: Vec<usize> = live.iter().chain(&behind).copied().collect();

        // ---- 残る人の組み合わせごとの、払った額・ポット・2 人用の取り分
        let first = cfg.first_seat();
        let worth = |stacks: [f32; 6]| utility(cfg.icm.as_ref(), &stacks[first..])[me - first];
        let held = |paid: &[f32; 6]| -> [f32; 6] { std::array::from_fn(|s| self.start[s] - paid[s]) };
        let base = {
            let mut v = held(&self.put);
            v[x] += self.put.iter().sum::<f32>() + antes;
            worth(v)
        };
        let to = |a: usize| self.options[a].1;
        let pay = |s: usize, to: f32| self.put[s].max(to.min(self.start[s]));
        // 自分が to まで出し、who が受けた時の [負けた時の価値, 勝って増える分, ポット, 残り÷ポット]
        let pot = |to: f32, who: &[usize]| -> [f32; 4] {
            let mut paid = self.put;
            who.iter().chain([&me]).for_each(|&s| paid[s] = pay(s, to));
            let mine = paid[me];
            let most = who.iter().map(|&s| paid[s]).fold(0.0, f32::max);
            // 誰も受けていない分は戻る
            paid[me] = mine.min(most.max((0..6).filter(|&s| s != me).map(|s| self.put[s]).fold(0.0, f32::max)));
            let sum = paid.iter().sum::<f32>() + antes;
            let left = who.iter().map(|&s| self.start[s] - paid[s]).fold(0.0, f32::max).min(self.start[me] - paid[me]).max(0.0);
            let spr = left / sum;
            let rake = (sum * (1.0 + (spr / 3.0).min(1.0)) * cfg.rake).min(cfg.rake_cap);
            let top = if who.contains(&x) { x } else { who[0] };
            let (mut lose, mut win) = (held(&paid), held(&paid));
            lose[top] += sum - rake;
            win[me] += sum - rake;
            let l = worth(lose);
            [l, worth(win) - l, sum, spr]
        };
        let subsets = |of: &[usize], add: &[usize]| -> Vec<Vec<usize>> { (0..1usize << of.len()).map(|m| add.iter().copied().chain((0..of.len()).filter(|i| m >> i & 1 == 1).map(|i| of[i])).collect()).collect() };
        let place = |who: &[usize]| {
            let line: Vec<usize> = ORDER.into_iter().filter(|s| *s == me || who.contains(s)).collect();
            2.0 * line.iter().position(|s| *s == me).unwrap() as f32 / (line.len() - 1) as f32 - 1.0
        };
        let duel = |s: usize, init: f32, spr: f32| shares(if cfg.in_position(me, s) { 1.0 } else { -1.0 }, init, spr, None, cfg.ante > 0.0);
        let quiet_call = self.options.iter().position(|o| ["call", "check"].contains(&o.0));
        let call = quiet_call.map(|a| (a, subsets(&behind, &live).into_iter().map(|w| { let p = pot(to(a), &w); (place(&w), w, p) }).collect::<Vec<_>>()));
        let raise = push.filter(|_| replies.is_some()).map(|a| (a, subsets(&live, &[]).into_iter().map(|w| if w.is_empty() { (0.0, w, [0.0; 4]) } else { let p = pot(to(a), &w); (place(&w), w, p) }).collect::<Vec<_>>()));
        // 主導権は最後に上げた人。リンプだけのポットには無い
        let lead = if self.limp && self.depth == 0 { 0.0 } else { -1.0 };
        let call_duel = call.as_ref().filter(|_| live.len() == 1).map(|(_, v)| duel(live[0], lead, v[0].2[3]));
        let raise_duel: Vec<Vec<f32>> = raise.as_ref().map_or(vec![], |(_, v)| (0..live.len()).map(|i| duel(live[i], 1.0, v[1 << i].2[3])).collect());

        // ---- 手札とボードを引く
        let tally: Vec<Tally> = (0..N)
            .into_par_iter()
            .map(|cl| {
                let own: Vec<[Card; 2]> = (0..52u8).flat_map(|a| (0..a).map(move |b| [a, b])).filter(|h| class_of(h[0], h[1]) == cl).collect();
                let mut rng = Rng::new(7);
                let mut t = Tally { join: vec![[0.0; 2]; 1 << behind.len()], stay: vec![[0.0; 2]; 1 << live.len()], pair: vec![0.0; live.len()], each: vec![[0.0; 5]; live.len()], ..Default::default() };
                for _ in 0..DRAWS * 2 {
                    if t.n >= DRAWS as f32 {
                        break;
                    }
                    let mine = own[rng.below(own.len())];
                    let mut used = 1u64 << mine[0] | 1 << mine[1];
                    let h0 = used;
                    let mut hands = [(0u64, 0usize); 5];
                    let mut clash = false;
                    for (i, h) in hands.iter_mut().enumerate().take(all.len()) {
                        let c = pools.get(i).unwrap_or(&blank).draw(rng.f());
                        let b = 1u64 << c[0] | 1 << c[1];
                        clash |= used & b != 0;
                        used |= b;
                        *h = (b, class_of(c[0], c[1]));
                    }
                    if clash {
                        continue;
                    }
                    let mut bd = 0u64;
                    while bd.count_ones() < 5 {
                        let c = 1u64 << rng.below(52);
                        if used & c == 0 {
                            bd |= c;
                        }
                    }
                    t.n += 1.0;
                    let mine = evaluate(bd | h0);
                    let v: [u32; 5] = std::array::from_fn(|i| if i < all.len() { evaluate(bd | hands[i].0) } else { 0 });
                    // 残った人どうしで見せ合った時の取り分。額がそろっていなければ、分けて精算する
                    let share = |who: &[usize], to: f32| -> f32 {
                        let at = |s: usize| all.iter().position(|q| *q == s).unwrap();
                        if who.iter().all(|&s| pay(s, to) >= to - 1e-3) {
                            let best = who.iter().map(|&s| v[at(s)]).max().unwrap();
                            return if best > mine { 0.0 } else if best < mine { 1.0 } else { 1.0 / (1 + who.iter().filter(|&&s| v[at(s)] == mine).count()) as f32 };
                        }
                        let mut paid = self.put;
                        who.iter().chain([&me]).for_each(|&s| paid[s] = pay(s, to));
                        paid[me] = paid[me].min((0..6).filter(|&s| s != me).map(|s| paid[s]).fold(0.0, f32::max));
                        let value: [Option<u32>; 6] = std::array::from_fn(|s| if s == me { Some(mine) } else { who.contains(&s).then(|| v[at(s)]) });
                        divide(&paid, antes, &value)[me] / (paid.iter().sum::<f32>() + antes)
                    };
                    t.win += share(&rivals, 0.0);
                    if let Some((a, sets)) = &call {
                        let of = |i: usize, k: usize| after[i][k][hands[live.len() + i].1];
                        let calm: f32 = (0..behind.len()).map(|i| 1.0 - of(i, 2)).product();
                        t.squeeze += 1.0 - calm;
                        for (m, (_, who, _)) in sets.iter().enumerate() {
                            let w: f32 = (0..behind.len()).map(|i| of(i, if m >> i & 1 == 1 { 1 } else { 0 })).product();
                            if w > 1e-4 {
                                t.join[m][0] += w;
                                t.join[m][1] += w * share(who, to(*a));
                            }
                        }
                        if let Some(d) = &call_duel {
                            t.call_pair += d[cl * N + hands[0].1];
                        }
                    }
                    if let (Some((a, sets)), Some(r)) = (&raise, &replies) {
                        let of = |i: usize, k: usize| if stuck[i] { [0.0, 1.0, 0.0][k] } else { r[k][hands[i].1] };
                        let first = live.iter().position(|s| *s == x);
                        let up = first.map_or(0.0, |i| of(i, 2));
                        t.again += up;
                        let mut g = 1.0;
                        for i in 0..live.len() {
                            // 先にコールした人は上げ返さない。上げ返す手も、受けるほうに数える
                            let two = [of(i, 0), if Some(i) == first { of(i, 1) } else { 1.0 - of(i, 0) }];
                            let e = &mut t.each[i];
                            (e[0], e[1], e[2], e[4]) = (e[0] + g * two[0], e[1] + g * two[1], e[2] + g * (1.0 - two[0] - two[1]), e[4] + g);
                            if g * two[1] > 1e-4 {
                                e[3] += g * two[1] * share(&[live[i]], to(*a));
                            }
                            g *= two[0];
                        }
                        for (m, (_, who, _)) in sets.iter().enumerate() {
                            let w: f32 = (0..live.len()).map(|i| if m >> i & 1 == 0 { of(i, 0) } else if Some(i) == first { of(i, 1) } else { 1.0 - of(i, 0) }).product();
                            if w > 1e-4 {
                                t.stay[m][0] += w;
                                if m > 0 {
                                    t.stay[m][1] += w * share(who, to(*a));
                                }
                                if m.count_ones() == 1 {
                                    let i = m.trailing_zeros() as usize;
                                    t.pair[i] += w * raise_duel[i][cl * N + hands[i].1];
                                }
                            }
                        }
                    }
                }
                t
            })
            .collect();

        // ---- 価値と誤差
        let na = self.options.len();
        let (mut ev, mut err) = (vec![0.0f32; na * N], vec![0.0f32; na * N]);
        let bigger = |e: f32, k: f32| (e * k / 2.0 - 0.6).max(0.0);
        for (cl, t) in tally.iter().enumerate() {
            let n = t.n.max(1.0);
            if let Some((a, sets)) = &call {
                let (mut sum, mut bad) = (0.0, 0.0);
                for (m, (pos, who, [lose, gain, _, spr])) in sets.iter().enumerate() {
                    let [w, s] = t.join[m];
                    if w <= 0.0 {
                        continue;
                    }
                    let (k, e) = (who.len() + 1, s / w);
                    let v = if k == 2 { t.call_pair / n } else { realized(cl, e, k, *pos, lead, *spr) };
                    sum += w / n * (lose + v * gain);
                    bad += w / n * gain * spread(k, *spr);
                }
                // 後ろの人に上げられると、強い手のほかは払った分を失う
                let [lose, gain, _, _] = sets[0].2;
                let e = t.win / n;
                let q = t.squeeze / n;
                sum += q * (lose + bigger(e, rivals.len() as f32 + 1.0) * gain);
                bad += q * gain * 0.1;
                ev[a * N + cl] = sum - base;
                err[a * N + cl] = bad;
            }
            if let Some((a, sets)) = &raise {
                let q = t.again / n;
                let quiet = t.stay[0][0] / n;
                let won = {
                    let mut v = held(&self.put);
                    v[me] += self.put.iter().sum::<f32>() + antes;
                    worth(v)
                };
                let mut sum = quiet * won;
                let mut bad = 0.0;
                for (m, (pos, who, [lose, gain, _, spr])) in sets.iter().enumerate().skip(1) {
                    let [w, s] = t.stay[m];
                    if w <= 0.0 {
                        continue;
                    }
                    let (k, e) = (who.len() + 1, s / w);
                    let v = if *spr < 0.01 { e } else if k == 2 { t.pair[m.trailing_zeros() as usize] / w } else { realized(cl, e, k, *pos, 1.0, *spr) };
                    sum += w / n * (lose + v * gain);
                    bad += w / n * gain * if *spr < 0.01 { 0.01 } else { spread(k, *spr) };
                }
                // 上げ返された時は、2 人用の表の続きの価値を使う
                let i = live.iter().position(|s| *s == x);
                if let (true, Some(i)) = (q > 0.0, i) {
                    let [lose, gain, ..] = sets[1 << i].2;
                    let more = fourth.map_or(0.0, |f| (0..f.actions.len()).map(|b| f.freq[b * N + cl] * f.ev[b * N + cl]).sum::<f32>().max(0.0));
                    sum += q * (lose + more);
                    bad += q * gain * 0.1;
                }
                // 後ろに残る人がさらに上げてくる分。割合は 2 人用の表と同じとみなす
                if let Some(b) = after_raise {
                    let q = b.rate[cl];
                    let mut v = held(&self.put);
                    let paid = pay(me, to(*a));
                    v[me] = self.start[me] - paid;
                    v[x] += self.put.iter().sum::<f32>() + antes + paid - self.put[me];
                    sum = (1.0 - q) * sum + q * (worth(v) + b.back[cl]);
                    bad += q * paid * 0.2;
                }
                ev[a * N + cl] = sum - base;
                // 相手が降りる割合は、表の計算の粗さの分だけ (3 ポイントほど) ずれうる
                let [lose, _, ..] = sets[sets.len() - 1].2;
                // 最初の人の全額を超えて出すと、ほかの人の答え方は表に無い。超えた分の 1 割を誤差に足す
                let past = (to(*a).min(self.start[me]) - self.start[x]).max(0.0) * if live.len() > 1 { 0.1 } else { 0.0 };
                err[a * N + cl] = (bad * bad + (0.03 * (won - lose)).powi(2) + past * past).sqrt();
            }
        }

        let t = &tally[hand];
        let n = t.n.max(1.0);
        let equity = tally.iter().map(|t| t.win / t.n.max(1.0)).collect();
        let need = call.as_ref().filter(|(a, _)| self.options[*a].0 == "call").map(|(a, sets)| {
            let [_, _, sum, _] = sets[0].2;
            let rake = (sum * cfg.rake).min(cfg.rake_cap);
            [(pay(me, to(*a)) - self.put[me]) / (sum - rake), rake / sum]
        });
        let quiet = (0..na).map(|a| raise.as_ref().filter(|r| r.0 == a).map(|_| { let risk = pay(me, to(a)) - self.put[me]; [t.stay[0][0] / n, risk / (risk + self.put.iter().sum::<f32>() + antes)] })).collect();
        let answers = raise.as_ref().map_or(vec![], |(a, _)| {
            let more = answer.and_then(|c| c.actions.iter().zip(&c.amounts).nth(2)).map_or(("raise", 0.0), |(a, x)| (*a, *x));
            // 前の人が必ず続けるので番が回らない人は、応じ方を出しようがない
            live.iter().enumerate().filter(|(i, _)| t.each[*i][4] > 0.0).map(|(i, &s)| { let (e, n) = (t.each[i], t.each[i][4]); Answer { action: *a, seat: s, mix: vec![("fold", 0.0, e[0] / n), ("call", 0.0, e[1] / n), (more.0, more.1, e[2] / n)], called: (e[1] / n > 0.005).then(|| e[3] / e[1]) } }).collect()
        });
        Some(Guess { ev, err, equity, quiet, answers, need, rivals })
    }
}

/// 表の [降りる (またはチェック), 受ける, 上げる] 割合。降りる必要のない席は、チェックを「受ける」に数える
fn split(c: &Chart) -> [Vec<f32>; 3] {
    let zero = || vec![0.0f32; N];
    let mut v = [zero(), zero(), zero()];
    for (a, name) in c.actions.iter().enumerate() {
        let k = match *name {
            "fold" => 0,
            "raise" | "allin" => 2,
            _ => 1,
        };
        v[k].iter_mut().zip(c.action(a)).for_each(|(x, f)| *x += f);
    }
    v
}

/// 手の幅から 1 つ引くための表
struct Pool {
    hands: Vec<[Card; 2]>,
    upto: Vec<f32>,
}

impl Pool {
    fn new(range: &[f32]) -> Option<Pool> {
        let (mut hands, mut upto, mut t) = (vec![], vec![], 0.0);
        for a in 0..52u8 {
            for b in 0..a {
                let w = range[class_of(a, b)];
                if w > 1e-6 {
                    t += w;
                    hands.push([a, b]);
                    upto.push(t);
                }
            }
        }
        (!hands.is_empty()).then_some(Pool { hands, upto })
    }
    fn draw(&self, u: f32) -> [Card; 2] {
        let x = u * self.upto[self.upto.len() - 1];
        self.hands[self.upto.partition_point(|y| *y <= x).min(self.hands.len() - 1)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spot<'a>(pre: &'a Preflop, chart: &'a Chart, ranges: &'a [Vec<f32>; 6], put: [f32; 6], acted: &[usize]) -> Party<'a> {
        let c = &pre.config;
        let options = c_options(chart);
        let used = |s: usize| s >= c.first_seat() && (acted.contains(&s) || s >= chart.seat);
        Party { pre, chart, options, start: std::array::from_fn(|s| c.behind(s)), put, folded: std::array::from_fn(|s| !used(s)), acted: std::array::from_fn(|s| acted.contains(&s)), ranges, limp: chart.kind == "vs_limp", depth: 0 }
    }
    fn c_options(c: &Chart) -> Vec<(&'static str, f32)> {
        c.actions.iter().copied().zip(c.amounts.iter().copied()).collect()
    }
    fn id(s: &str) -> usize {
        (0..N).find(|&c| class_name(c) == s).unwrap()
    }

    /// コールした人がいなければ、2 人用の表とほぼ同じ価値になる
    #[test]
    fn agrees_with_the_two_player_chart() {
        for (cfg, x, y, act) in [
            (PreflopConfig::default(), 3, 5, "raise"),
            (PreflopConfig::default(), 1, 3, "raise"),
            (PreflopConfig { rake: 0.0, ante: 1.0, bb_ante: true, open: 2.2, open_sb: 2.7, ..Default::default() }, 2, 3, "raise"),
            (PreflopConfig { rake: 0.0, ante: 1.0, bb_ante: true, stack: 25.0, open: 2.2, open_sb: 3.0, ..Default::default() }, 2, 5, "raise"),
            // 均衡でほとんど使わない参加の仕方は、対戦と同じく、それだけができるゲームとして解く
            (PreflopConfig { open: 1.0, open_sb: 1.0, raise: 2.5, stack: 40.0, ante: 1.0, bb_ante: true, rake: 0.0, only: Some(true), ..Default::default() }, 2, 5, "limp"),
        ] {
            let pre = solve_seat(&cfg, x, 300).unwrap();
            let open = pre.chart("rfi", x, x).unwrap();
            let a = open.actions.iter().position(|b| *b == act).unwrap();
            let mut ranges: [Vec<f32>; 6] = std::array::from_fn(|_| vec![1.0; N]);
            ranges[x] = open.action(a).to_vec();
            let mut put: [f32; 6] = std::array::from_fn(|s| cfg.blind(s));
            put[x] = open.amounts[a];
            let c = pre.chart(if act == "limp" { "vs_limp" } else { "vs_open" }, y, x).unwrap();
            let t = std::time::Instant::now();
            let g = spot(&pre, c, &ranges, put, &[x]).guess(0).unwrap();
            let ms = t.elapsed().as_millis();
            for (b, name) in c.actions.iter().enumerate() {
                let (mut d, mut m, mut w) = (0.0, 0.0, 0.0);
                for h in 0..N {
                    let k = class_combos(h);
                    let x = g.ev[b * N + h] - c.ev[b * N + h];
                    (d, m, w) = (d + k * x * x, m + k * x, w + k);
                }
                let (rms, mean) = ((d / w).sqrt(), m / w);
                println!("{} 対 {} {act} {name}: ずれの平均 {mean:+.3} 散らばり {rms:.3} BB  誤差の目安 {:.3}  {ms}ms", SEATS[x], SEATS[y], g.err[b * N..(b + 1) * N].iter().sum::<f32>() / 169.0);
                // 後ろに人が残るコールは、数え方が違う分だけ、ずれが大きい
                let slack = if y < 5 && name == &"call" { 2.0 } else { 1.0 };
                assert!(rms < 0.25 * slack && mean.abs() < 0.15 * slack, "{act} {name} {rms} {mean}");
            }
        }
    }

    /// オープンにコールが入った後: 強い手は上げ、弱い手は降りる。コールの得は、誤差の範囲で勝率の高い手ほど大きい
    #[test]
    fn strong_hands_raise_and_weak_hands_fold() {
        let cfg = PreflopConfig::default();
        let pre = solve_seat(&cfg, 1, 300).unwrap();
        let open = pre.chart("rfi", 1, 1).unwrap();
        let mut ranges: [Vec<f32>; 6] = std::array::from_fn(|_| vec![1.0; N]);
        ranges[1] = open.action(1).to_vec();
        ranges[2] = pre.chart("vs_open", 2, 1).unwrap().action(0).iter().map(|f| 1.0 - f).collect();
        let mut put: [f32; 6] = std::array::from_fn(|s| cfg.blind(s));
        (put[1], put[2]) = (2.5, 2.5);
        let c = pre.chart("vs_open", 3, 1).unwrap();
        let g = spot(&pre, c, &ranges, put, &[1, 2]).guess(id("AA")).unwrap();
        for h in ["AA", "KK", "QQ", "AKs"] {
            assert_eq!(c.actions[g.best(id(h))], "raise", "{h}");
        }
        for h in ["72o", "J4o", "T3o", "K5o", "A2o"] {
            assert_eq!(c.actions[g.best(id(h))], "fold", "{h}");
            assert!(g.ev[N + id(h)] < -g.margin(id(h), 0, 1), "{h} のコールは、はっきり損");
        }
        assert_eq!(g.rivals, vec![1, 2]);
        assert!(g.equity[id("AA")] > 0.65 && g.equity[id("72o")] < 0.2);
        // 必要な勝率 = 2.5 / (2.5 × 3 + 1.5 − レーキ)
        let [need, rake] = g.need.unwrap();
        assert!((need - 2.5 / (9.0 * (1.0 - rake))).abs() < 1e-3 && rake > 0.0);
    }

    /// 先にコールした人がいる場面の見積もりを、目で確かめるために並べる
    #[test]
    #[ignore]
    fn print_party() {
        let cfg = PreflopConfig { open: 1.0, open_sb: 1.0, raise: 2.5, stack: 40.0, ante: 1.0, bb_ante: true, rake: 0.0, ..Default::default() };
        for (cfg, x, act, callers, me) in [
            (cfg.clone(), 0, "limp", vec![2usize], 3usize),
            (cfg.clone(), 1, "limp", vec![2, 3], 4),
            (cfg.clone(), 1, "limp", vec![2, 3, 4], 5),
            (PreflopConfig::default(), 1, "raise", vec![2], 3),
            (PreflopConfig::default(), 1, "raise", vec![2, 3], 5),
        ] {
            let pre = solve_seat(&cfg, x, 300).unwrap();
            let open = pre.chart("rfi", x, x).unwrap();
            let a = open.actions.iter().position(|b| *b == act).unwrap();
            let mut ranges: [Vec<f32>; 6] = std::array::from_fn(|_| vec![1.0; N]);
            let mut put: [f32; 6] = std::array::from_fn(|s| cfg.blind(s));
            ranges[x] = open.action(a).to_vec();
            put[x] = open.amounts[a];
            let kind = if act == "limp" { "vs_limp" } else { "vs_open" };
            for &s in &callers {
                let c = pre.chart(kind, s, x).unwrap();
                ranges[s] = c.action(0).iter().map(|f| 1.0 - f).collect();
                put[s] = open.amounts[a];
            }
            let c = pre.chart(kind, me, x).unwrap();
            let acted: Vec<usize> = callers.iter().copied().chain([x]).collect();
            let g = spot(&pre, c, &ranges, put, &acted).guess(id("A5s")).unwrap();
            println!("\n{act} {x} コール {callers:?} 自分 {me} 選択肢 {:?} 全員が降りる/境目 {:?} 必要勝率 {:?} 応じ方 {:?}", c_options(c), g.quiet, g.need, g.answers.iter().map(|a| (a.seat, a.mix.iter().map(|m| (m.2 * 100.0) as i32).collect::<Vec<_>>(), a.called)).collect::<Vec<_>>());
            for h in ["AA", "QQ", "99", "55", "22", "AKs", "AKo", "AQo", "AJs", "ATo", "A5s", "A2o", "KQs", "KTo", "QJs", "T9s", "J8o", "76s", "54s", "95o", "72o"] {
                let k = id(h);
                println!("{h:>4} 勝率 {:.2} {}", g.equity[k], (0..c.actions.len()).map(|b| format!("{} {:+.2}±{:.2} (2 人の表 {:+.2})", c.actions[b], g.ev[b * N + k], g.err[b * N + k], c.ev[b * N + k])).collect::<Vec<_>>().join("  "));
            }
        }
    }
}
