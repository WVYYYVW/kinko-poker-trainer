//! 3 人以上が残ったポットの打ち方。均衡の計算は 2 人の勝負だけが対象なので、ここでは決まった方針で進める。
//! 方針は「相手全員に勝つ割合」と「コールに必要な勝率」だけで決まり、採点には使わない。
use crate::cards::*;
use rayon::prelude::*;

pub type Combo = ([Card; 2], f32);

fn mask(c: &[Card]) -> u64 {
    c.iter().fold(0, |m, &x| m | 1 << x)
}

/// 残りのボードの候補。フロップでは多すぎるので、偏らないように一部だけを使う
fn runouts(board: &[Card]) -> Vec<u64> {
    let bd = mask(board);
    let left: Vec<Card> = (0..52).filter(|c| bd >> c & 1 == 0).collect();
    match 5 - board.len() {
        0 => vec![bd],
        1 => left.iter().map(|&c| bd | 1 << c).collect(),
        _ => {
            // 差が一定の組を並べると、どの札もほぼ同じ回数ずつ現れる
            let n = left.len();
            [1usize, 7, 17, 22].iter().flat_map(|d| (0..n).map(move |i| (i, (i + d) % n))).map(|(i, j)| bd | 1 << left[i] | 1 << left[j]).collect()
        }
    }
}

/// 各席の各ハンドが、相手全員に勝つ割合 (引き分けは分け合う)。相手どうしの札の重なりは無視した概算
pub fn equities(ranges: &[&[Combo]], board: &[Card]) -> Vec<Vec<f32>> {
    let all = runouts(board);
    let zero = || ranges.iter().map(|r| vec![(0.0f32, 0u32); r.len()]).collect::<Vec<_>>();
    let sum = all
        .par_iter()
        .fold(zero, |mut acc, &bd| {
            let rank: Vec<Vec<u32>> = ranges.iter().map(|r| r.iter().map(|(c, _)| if bd & mask(c) == 0 { evaluate(bd | mask(c)) } else { 0 }).collect()).collect();
            // 役の強さの順に重みを積み上げておくと、「自分より弱い手の割合」がすぐ引ける
            let table: Vec<(Vec<u32>, Vec<f32>)> = ranges
                .iter()
                .zip(&rank)
                .map(|(r, k)| {
                    let mut v: Vec<(u32, f32)> = k.iter().zip(r.iter()).filter(|x| *x.0 > 0).map(|(k, x)| (*k, x.1)).collect();
                    v.sort_unstable_by_key(|x| x.0);
                    let mut up = vec![0.0];
                    v.iter().for_each(|x| up.push(up.last().unwrap() + x.1));
                    (v.into_iter().map(|x| x.0).collect(), up)
                })
                .collect();
            for (p, k) in rank.iter().enumerate() {
                for (i, &me) in k.iter().enumerate().filter(|x| *x.1 > 0) {
                    let mut win = 1.0;
                    for (q, (ks, up)) in table.iter().enumerate() {
                        let total = *up.last().unwrap();
                        if q != p && total > 0.0 {
                            let (a, b) = (ks.partition_point(|x| *x < me), ks.partition_point(|x| *x <= me));
                            win *= (up[a] + 0.5 * (up[b] - up[a])) / total;
                        }
                    }
                    acc[p][i].0 += win;
                    acc[p][i].1 += 1;
                }
            }
            acc
        })
        .reduce(zero, |mut a, b| {
            a.iter_mut().flatten().zip(b.into_iter().flatten()).for_each(|(x, y)| *x = (x.0 + y.0, x.1 + y.1));
            a
        });
    sum.into_iter().map(|v| v.into_iter().map(|(s, n)| if n > 0 { s / n as f32 } else { 0.0 }).collect()).collect()
}

/// 方針: [降りる, 受ける (チェックかコール), 攻める] の割合。
/// eq = 全員に勝つ割合、players = 残り人数、need = コールに必要な勝率 (ベットが無ければ 0)
pub fn policy(eq: f32, players: usize, need: f32, can_raise: bool) -> [f32; 3] {
    let ramp = |x: f32, at: f32, wide: f32| 1.0 / (1.0 + (-(x - at) / wide).exp());
    let fair = 1.0 / players as f32;
    if need <= 0.0 {
        // 平均の 1.5 倍以上勝てる手で打ち、伸びる余地のある手を時々混ぜる
        let bluff = if eq > 0.6 * fair && eq < 1.1 * fair { 0.12 } else { 0.03 };
        let up = if can_raise { (0.85 * ramp(eq, 1.6 * fair, 0.04)).max(bluff) } else { 0.0 };
        return [0.0, 1.0 - up, up];
    }
    // 後ろの人の動きや、先のストリートで降ろされる分だけ、必要な勝率に余裕を持たせる
    let stay = ramp(eq, need * 1.1 + 0.02, 0.025);
    let up = if can_raise { 0.7 * ramp(eq, (0.5 + need / 2.0).max(2.0 * fair), 0.04) } else { 0.0 };
    [1.0 - stay.max(up), (stay - up).max(0.0), up]
}

/// 払った額が違う人どうしの精算。put = 各席が払った額、dead = アンティなど、alive = 降りていない席の役の強さ。
/// 戻り値は席ごとの受け取り (同じ強さなら分け合う)
pub fn divide(put: &[f32], dead: f32, alive: &[Option<u32>]) -> Vec<f32> {
    let mut got = vec![0.0; put.len()];
    let mut steps: Vec<f32> = (0..put.len()).filter(|&s| alive[s].is_some()).map(|s| put[s]).collect();
    steps.sort_by(f32::total_cmp);
    steps.dedup_by(|a, b| (*a - *b).abs() < 1e-4);
    let (mut from, mut extra) = (0.0, dead);
    let last = steps.len().saturating_sub(1);
    for (k, &to) in steps.iter().enumerate() {
        // 一番上の段には、降りた人がそれより多く払っていた分も入る
        let top = if k == last { f32::MAX } else { to };
        let part: f32 = put.iter().map(|p| p.min(top) - p.min(from)).sum::<f32>() + extra;
        extra = 0.0;
        let able: Vec<usize> = (0..put.len()).filter(|&s| alive[s].is_some() && put[s] >= to - 1e-4).collect();
        let best = able.iter().filter_map(|&s| alive[s]).max();
        let win: Vec<usize> = able.into_iter().filter(|&s| alive[s] == best).collect();
        win.iter().for_each(|&s| got[s] += part / win.len() as f32);
        from = to;
    }
    got
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn side_pots_go_to_those_who_paid() {
        // A は 10 でオールイン、B と C は 30。D は 5 払って降りた。アンティなど 1
        let put = [10.0, 30.0, 30.0, 5.0];
        let sum = |v: &[f32]| v.iter().sum::<f32>();
        let got = divide(&put, 1.0, &[Some(9), Some(5), Some(3), None]);
        assert_eq!(got, vec![36.0, 40.0, 0.0, 0.0]);
        // 一番強い手が 2 人なら半分ずつ
        let got = divide(&put, 1.0, &[Some(9), Some(9), Some(3), None]);
        assert_eq!(got, vec![18.0, 58.0, 0.0, 0.0]);
        // 降りた人がオールインの額より多く払っていても、残った人のものになる
        let got = divide(&[10.0, 10.0, 20.0], 0.0, &[Some(1), Some(2), None]);
        assert!((sum(&got) - 40.0).abs() < 1e-4 && got[1] == 40.0);
    }

    #[test]
    fn three_way_equities_add_up() {
        let cards = |s: &str| parse_cards(s).unwrap();
        let two = |s: &str| { let c = cards(s); [c[0], c[1]] };
        for board in ["Kh7d2c", "Kh7d2c9s", "Kh7d2c9sJs"] {
            let (a, b, c) = ([(two("KsQs"), 1.0)], [(two("7s6s"), 1.0)], [(two("AhQh"), 1.0)]);
            let e = equities(&[&a, &b, &c], &cards(board));
            let total: f32 = e.iter().map(|x| x[0]).sum();
            // 相手の札が場に出る分を除いていないので、手が 1 つずつだと合計が少しずれる
            assert!((total - 1.0).abs() < 0.12, "{board} {e:?}");
            assert!(e[0][0] > 0.6);
        }
    }

    #[test]
    fn policy_never_folds_for_free() {
        for i in 0..=20 {
            let e = i as f32 / 20.0;
            for n in [3, 4, 5] {
                let p = policy(e, n, 0.0, true);
                assert!(p[0] == 0.0 && (p.iter().sum::<f32>() - 1.0).abs() < 1e-5);
                let p = policy(e, n, 0.25, true);
                assert!((p.iter().sum::<f32>() - 1.0).abs() < 1e-5 && p.iter().all(|x| *x >= 0.0));
            }
        }
        assert!(policy(0.05, 3, 0.25, true)[0] > 0.9 && policy(0.6, 3, 0.25, true)[0] < 0.01);
    }
}
