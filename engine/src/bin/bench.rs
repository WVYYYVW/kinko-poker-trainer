//! 速度と収束の計測: cargo run --release -p kinko-engine --bin bench -- <board> <秒数> <small|std>
use kinko_engine::{cards::*, game::*, tree::*};
use std::time::Instant;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let board = parse_cards(&a[1]).unwrap();
    let limit: f32 = a[2].parse().unwrap();
    let r = |top: usize| -> Vec<f32> {
        // 大まかに上位 top 種類のハンド (計測用)
        let mut v: Vec<usize> = (0..169).collect();
        let score = |c: usize| {
            let (x, y) = (c / 13, c % 13);
            let (hi, lo) = (x.min(y) as i32, x.max(y) as i32);
            hi * 2 + lo * 2 - if x == y { 22 } else if x < y { 5 } else { 0 }
        };
        v.sort_by_key(|&c| score(c));
        let mut w = vec![0.0; 169];
        v[..top].iter().for_each(|&c| w[c] = 1.0);
        w
    };
    let (oop, ip) = (r(70), r(85));
    let z = |b: &[f32], r: &[f32]| Sizes { bets: b.to_vec(), raises: r.to_vec(), allin: false };
    let std = a[3] == "std";
    let streets = if std {
        [[z(&[], &[60.0]), z(&[33.0, 75.0], &[60.0])], [z(&[66.0], &[60.0]), z(&[66.0], &[60.0])], [z(&[75.0], &[60.0]), z(&[75.0], &[60.0])]]
    } else {
        [[z(&[], &[60.0]), z(&[50.0], &[60.0])], [z(&[75.0], &[]), z(&[75.0], &[])], [z(&[75.0], &[]), z(&[75.0], &[])]]
    };
    let cfg = TreeConfig { pot: 5.5, stack: 97.5, streets, max_bets: 2, allin_threshold: 0.67, donk: false, aggressor: Some(1), rake: 0.05, rake_cap: 3.0, icm: None, step: 0.0, start: None };
    let mb = estimate_bytes([&oop, &ip], &board, &cfg).unwrap() / 1_000_000;
    let t = Instant::now();
    let mut g = Game::new([&oop, &ip], &board, &cfg).unwrap();
    println!("hands {}/{} nodes {} mem {mb}MB build {:.2}s", g.players[0].cards.len(), g.players[1].cards.len(), g.tree.nodes.len(), t.elapsed().as_secs_f32());
    let t = Instant::now();
    while t.elapsed().as_secs_f32() < limit {
        (0..20).for_each(|_| g.step());
        let s = t.elapsed().as_secs_f32();
        println!("it {} {:.1}s exploit {:.3}% of pot", g.iterations, s, g.exploitability().0 / 5.5 * 100.0);
    }
    let q = Instant::now();
    g.query(&[]).unwrap();
    println!("root query {:.2}s", q.elapsed().as_secs_f32());
}
