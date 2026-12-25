//! 払った額が違う人どうしの精算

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
}
