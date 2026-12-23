//! 169x169 のオールイン勝率表を全ボード総当たりで作る: gen_equity <出力先>
use kinko_engine::cards::*;
use rayon::prelude::*;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    // スートの入れ替えで同じになるボードを 1 つにまとめ、全 2,598,960 通りを厳密に数える
    let mut perms = vec![];
    for i in 0..256usize {
        let p = [i & 3, i >> 2 & 3, i >> 4 & 3, i >> 6];
        if p.iter().fold(0, |m, x| m | 1 << x) == 15 {
            perms.push(p);
        }
    }
    let suit = |m: u64, s: usize| (m >> s) & 0x1111_1111_1111_1111;
    let boards: Vec<(u64, u64)> = (0..52u64)
        .into_par_iter()
        .flat_map_iter(|a| {
            let mut v = vec![];
            for b in 0..a {
                for c in 0..b {
                    for d in 0..c {
                        for e in 0..d {
                            let m = 1u64 << a | 1 << b | 1 << c | 1 << d | 1 << e;
                            let (mut same, mut rep) = (0, true);
                            for p in &perms {
                                let x = (0..4).fold(0, |x, s| x | suit(m, s) << p[s]);
                                rep &= x >= m;
                                same += (x == m) as u64;
                            }
                            if rep {
                                v.push((m, 24 / same));
                            }
                        }
                    }
                }
            }
            v
        })
        .collect();
    assert_eq!(boards.iter().map(|b| b.1).sum::<u64>(), 2_598_960);
    let mut combos = vec![];
    for x in 0..52u8 {
        for y in 0..x {
            combos.push((1u64 << x | 1 << y, class_of(x, y)));
        }
    }
    const N: usize = 169 * 169;
    let zero = || (vec![0u64; N], vec![0u64; N]);
    let (win, cnt) = boards
        .par_iter()
        .fold(zero, |mut acc, &(m, w)| {
            let v: Vec<(u64, usize, u32)> = combos.iter().filter(|c| c.0 & m == 0).map(|c| (c.0, c.1, evaluate(c.0 | m))).collect();
            for (k, x) in v.iter().enumerate() {
                for y in &v[..k] {
                    if x.0 & y.0 == 0 {
                        let r = if x.2 > y.2 { 2 } else if x.2 == y.2 { 1 } else { 0 };
                        acc.0[x.1 * 169 + y.1] += r * w;
                        acc.0[y.1 * 169 + x.1] += (2 - r) * w;
                        acc.1[x.1 * 169 + y.1] += w;
                        acc.1[y.1 * 169 + x.1] += w;
                    }
                }
            }
            acc
        })
        .reduce(zero, |mut a, b| {
            a.0.iter_mut().zip(b.0).for_each(|(x, y)| *x += y);
            a.1.iter_mut().zip(b.1).for_each(|(x, y)| *x += y);
            a
        });
    let out: Vec<u8> = win.iter().zip(&cnt).flat_map(|(w, c)| ((*w as f64 / (2 * c) as f64) as f32).to_le_bytes()).collect();
    std::fs::write(&a[1], out).unwrap();
}
