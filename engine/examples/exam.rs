//! 実力テストの問題を作る: cargo run --release -p kinko-engine --example exam -- <番号> <分> <出力先> [場面ごとの数をコンマ区切りで]
//! 均衡どおりに打つ相手と対戦を進め、迷う余地があって答えのはっきりした判断だけを、場面ごとに決めた数まで集める。
//! 1 行に 1 問の JSON を書き出す。組への振り分けは scripts/exam.py で行う
use kinko_engine::play::{Rng, Rules, Session, View};
use serde_json::{json, Value};
use std::io::Write;
use std::time::Instant;

/// 場面と、集める数
const WANT: [(&str, usize); 9] =
    [("rfi", 24), ("vs_open", 30), ("vs_3bet", 18), ("flop:first", 30), ("flop:facing", 30), ("turn:first", 24), ("turn:facing", 30), ("river:first", 24), ("river:facing", 30)];

fn rules(focus: &str) -> Rules {
    let post = focus.contains(':');
    serde_json::from_value(json!({
        "format": "ring", "players": 6, "stack": 100.0, "open": 2.5, "ante": 0.0, "chip": 100.0, "rake": 0.05, "rake_cap": 3.0, "entrants": 100,
        "level_hands": 10, "stage": "start", "opponent": "theory", "custom": {"loose": 0.0, "aggressive": 0.0, "bluff": 0.0, "sticky": 0.0},
        "target": if post { 0.25 } else { 5.0 }, "limit": if post { 15.0 } else { 0.5 }, "two_sizes": false, "skip_easy": false,
        "focus": if post { "postflop" } else { focus }
    }))
    .unwrap()
}

/// 問題にしてよい判断か。どれを選んでも同じ場面と、誰でも分かる場面は除く
fn good(r: &Value, post: bool) -> bool {
    // フロップで先に打つかどうかは差が小さいのが普通なので、下限を下げる
    let least = if r["street"] == "flop" && r["situation"] == "first" { 0.03 } else { 0.06 };
    let ev: Vec<f64> = r["choices"].as_array().unwrap().iter().map(|c| c["ev"].as_f64().unwrap()).collect();
    let (best, worst) = (ev.iter().copied().fold(f64::MIN, f64::max), ev.iter().copied().fold(f64::MAX, f64::min));
    let mut s = ev.clone();
    s.sort_by(|a, b| b.total_cmp(a));
    let (pot, gap) = (r["pot"].as_f64().unwrap().max(1.0), s[0] - s[1]);
    let noise = r["accuracy"].as_f64().map_or(0.05, |a| a / 100.0 * pot);
    if ev.len() < 2 || best - worst < 4.0 * noise {
        return false;
    }
    if post { r["accuracy"].as_f64().unwrap() <= 0.6 && best - worst >= least * pot && gap <= 0.5 * pot } else { gap <= 1.0 && best - worst >= 0.2 }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (seed, minutes): (u64, f32) = (a[1].parse().unwrap(), a[2].parse().unwrap());
    let mut want = WANT;
    if let Some(list) = a.get(4) {
        want.iter_mut().zip(list.split(',')).for_each(|(w, n)| w.1 = n.parse().unwrap());
    }
    let mut out = std::fs::File::create(&a[3]).unwrap();
    let mut kept: Option<(&str, Session)> = None; // プリフロップだけを出す間は、計算済みのレンジ表を使い回す
    let (mut got, t, mut rng) = ([0usize; 9], Instant::now(), Rng::new(seed));
    let mut k = 0u64;
    while t.elapsed().as_secs_f32() < minutes * 60.0 && (0..9).any(|i| got[i] < want[i].1) {
        // まだ足りない場面を順に回す。フロップ以降は 1 つのハンドから何問か取れる
        let need: Vec<usize> = (0..9).filter(|&i| got[i] < want[i].1).collect();
        let focus = want[need[(k as usize / 40) % need.len()]].0;
        k += 1;
        let mut s = match kept.take() {
            Some((f, s)) if f == focus => s,
            _ => match Session::new(rules(focus), seed * 1_000_003 + k) {
                Ok(s) => s,
                Err(_) => continue,
            },
        };
        let Ok(mut v): Result<View, _> = s.next_hand() else { continue };
        let mut used = 0;
        while v.decision.is_some() && v.result.is_none() {
            let before = serde_json::to_value(&v).unwrap();
            let order = s.likely_actions();
            let pick = if order.len() > 1 && rng.f() < 0.25 { order[1] } else { order[0] };
            let n = v.records.len();
            v = match s.act(pick) {
                Ok(v) => v,
                Err(_) => break,
            };
            let Some(r) = v.records.get(n) else { continue };
            let r = serde_json::to_value(r).unwrap();
            let street = r["street"].as_str().unwrap();
            let key = if street == "preflop" { r["situation"].as_str().unwrap().to_string() } else { format!("{street}:{}", r["situation"].as_str().unwrap()) };
            if let Some(i) = want.iter().position(|w| w.0 == key).filter(|&i| got[i] < want[i].1) {
                // 同じハンドばかりにならないよう、1 ハンドからは 2 問まで
                if used < 2 && good(&r, street != "preflop") {
                    writeln!(out, "{}", json!({"k": key, "view": before, "r": r})).unwrap();
                    got[i] += 1;
                    used += 1;
                }
            }
            // プリフロップの問題を探している時は、その先を解かずに次のハンドへ移る
            if key == focus {
                break;
            }
            // 均衡でほとんど使わない手を選んだ後は、レンジが不自然になるので打ち切る
            if r["choices"][r["chosen"].as_u64().unwrap() as usize]["freq"].as_f64().unwrap() < 0.12 {
                break;
            }
        }
        if !focus.contains(':') {
            kept = Some((focus, s));
        }
        if k % 10 == 0 {
            println!("{k} ハンド {:.0} 秒 {got:?}", t.elapsed().as_secs_f32());
        }
    }
    println!("終わり {k} ハンド {:.0} 秒 {got:?}", t.elapsed().as_secs_f32());
}
