//! プリフロップ結果の一覧 (調整用)
use kinko_engine::{cards::*, preflop::*};
fn main() {
    let t = std::time::Instant::now();
    let r = solve(&PreflopConfig::default(), 1000).unwrap();
    println!("{:.1}s", t.elapsed().as_secs_f32());
    for c in &r.charts {
        if c.kind == "rfi" || c.kind == "vs_open" || c.versus == 3 || c.seat == 3 {
            let s: Vec<String> = (0..c.actions.len()).map(|a| format!("{} {} {:.1}%", c.actions[a], c.amounts[a], c.total(a) * 100.0)).collect();
            println!("{:8} {:3} v {:3} {}", c.kind, SEATS[c.seat], SEATS[c.versus], s.join(" | "));
        }
    }
    for (k, s, v, a) in [("rfi", 0, 0, 1), ("rfi", 3, 3, 1), ("vs_open", 5, 3, 1), ("vs_open", 5, 3, 2)] {
        println!("{k} {} {a}", SEATS[s]);
        let c = r.chart(k, s, v).unwrap();
        for i in 0..13 {
            println!("{}", (0..13).map(|j| { let f = c.action(a)[i * 13 + j]; format!("{:>4}", if f > 0.95 { class_name(i * 13 + j) } else if f < 0.05 { ".".into() } else { format!("{:.0}", f * 100.0) }) }).collect::<String>());
        }
    }
}
