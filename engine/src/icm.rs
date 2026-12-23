//! ICM (Malmuth-Harville)。同卓者は個別に、他卓の人は平均スタックの集団として厳密に扱う。
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Icm {
    /// 1 位からの賞金割合 (合計 1)
    pub payouts: Vec<f32>,
    /// 他のテーブルに残っている人数と平均スタック
    pub others: usize,
    pub other_stack: f32,
}

impl Icm {
    /// 同卓者それぞれの賞金期待値 (賞金総額に対する割合)
    pub fn equity(&self, stacks: &[f32]) -> Vec<f32> {
        let n = stacks.len();
        let mut out = vec![0.0f32; n];
        let pay = |place: usize| self.payouts.get(place).copied().unwrap_or(0.0) as f64;
        let alive: Vec<usize> = (0..n).filter(|&i| stacks[i] > 1e-4).collect();
        // 今回飛んだ人は残り人数の次の順位を分け合う
        let dead = n - alive.len();
        if dead > 0 {
            let first = alive.len() + self.others;
            let p = (0..dead).map(|k| pay(first + k)).sum::<f64>() / dead as f64;
            (0..n).filter(|i| stacks[*i] <= 1e-4).for_each(|i| out[i] = p as f32);
        }
        let m = alive.len();
        let s: Vec<f64> = alive.iter().map(|&i| stacks[i] as f64).collect();
        let os = self.other_stack as f64;
        // 状態 = (上位で抜けた同卓者の集合, 抜けた他卓の人数)
        let mut cur = vec![vec![0.0f64; self.others + 1]; 1 << m];
        cur[0][0] = 1.0;
        let mut acc = vec![0.0f64; m];
        for place in 0..(m + self.others).min(self.payouts.len()) {
            let mut next = vec![vec![0.0f64; self.others + 1]; 1 << m];
            for set in 0..1usize << m {
                let k = set.count_ones() as usize;
                if k > place || place - k > self.others {
                    continue;
                }
                let o = place - k;
                let p = cur[set][o];
                if p == 0.0 {
                    continue;
                }
                let table: f64 = (0..m).filter(|i| set >> i & 1 == 0).map(|i| s[i]).sum();
                let rest = (self.others - o) as f64 * os;
                let total = table + rest;
                for i in (0..m).filter(|i| set >> i & 1 == 0) {
                    let q = p * s[i] / total;
                    acc[i] += q * pay(place);
                    next[set | 1 << i][o] += q;
                }
                if rest > 0.0 {
                    next[set][o + 1] += p * rest / total;
                }
            }
            cur = next;
        }
        for (k, &i) in alive.iter().enumerate() {
            out[i] = acc[k] as f32;
        }
        out
    }
}

/// 最終スタックを「チップ換算の価値」に直す。ICM なしならチップそのもの
pub fn utility(icm: Option<&Icm>, stacks: &[f32]) -> Vec<f32> {
    match icm {
        None => stacks.to_vec(),
        Some(i) => {
            let total = stacks.iter().sum::<f32>() + i.others as f32 * i.other_stack;
            i.equity(stacks).into_iter().map(|e| e * total).collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_three_player_case() {
        // 手計算: スタック 50/30/20、賞金 50/30/20
        let i = Icm { payouts: vec![0.5, 0.3, 0.2], others: 0, other_stack: 0.0 };
        let e = i.equity(&[50.0, 30.0, 20.0]);
        let second = 0.3 * 50.0 / 70.0 + 0.2 * 50.0 / 80.0;
        let want = 0.5 * 0.5 + second * 0.3 + (1.0 - 0.5 - second) * 0.2;
        assert!((e[0] - want as f32).abs() < 1e-5);
        assert!((e.iter().sum::<f32>() - 1.0).abs() < 1e-5);
    }

    #[test]
    fn grouped_players_match_individual_ones() {
        let p = vec![0.4, 0.3, 0.2, 0.1];
        let a = Icm { payouts: p.clone(), others: 3, other_stack: 12.0 }.equity(&[30.0, 5.0, 0.0]);
        let b = Icm { payouts: p, others: 0, other_stack: 0.0 }.equity(&[30.0, 5.0, 0.0, 12.0, 12.0, 12.0]);
        a.iter().zip(&b).for_each(|(x, y)| assert!((x - y).abs() < 1e-5));
        assert_eq!(a[2], 0.0);
    }

    #[test]
    fn winner_takes_all_is_chip_ev() {
        let i = Icm { payouts: vec![1.0], others: 0, other_stack: 0.0 };
        let u = utility(Some(&i), &[10.0, 25.0, 0.0]);
        assert!((u[0] - 10.0).abs() < 1e-3 && (u[1] - 25.0).abs() < 1e-3 && u[2] == 0.0);
    }
}
