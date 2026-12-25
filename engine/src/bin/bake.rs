//! よくあるフロップの答えを前もって解き、engine/data/flops に収める。
//!
//!   bake solve <作業フォルダー> <組み合わせ> <同時に解く数> [制限時間 (分)] [出やすさの下限]
//!   bake pack  <作業フォルダー> <組み合わせ>...
//!
//! 組み合わせは「開いた席-受けた席」(例 BTN-BB)。3bet ポットは「BTN-SB3」のように、3bet した席の後ろに 3 を付ける。
//! 出やすさは、スートを入れ替えると同じになるフロップの数 (3 色 24、2 色とペア 12、1 色とスリーカード 4)。
//! 途中で止めても、解き終わったフロップは作業フォルダーに残り、次はその続きから解く。
use kinko_engine::{game::*, library::*, play::street_tree, preflop::*};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::time::Instant;

const SEATS: [&str; 6] = ["UTG", "HJ", "CO", "BTN", "SB", "BB"];
/// 目標の計算誤差 (ポット比 %)
const GOAL: f32 = 0.3;

/// 標準のリングゲーム (6 人、100BB、オープン 2.5BB、レーキ 5%・上限 3BB) の組み合わせ
fn head(name: &str) -> Head {
    let (open, call) = name.split_once('-').expect("開いた席-受けた席");
    let (call, three) = call.strip_suffix('3').map_or((call, false), |c| (c, true));
    let seat = |s: &str| SEATS.iter().position(|x| *x == s).expect("席の名前");
    let (o, c) = (seat(open), seat(call));
    let cfg = PreflopConfig::default();
    let pre = solve(&cfg, 400).unwrap();
    let chart = |kind: &str, s: usize, v: usize| pre.chart(kind, s, v).unwrap();
    let take = |c: &Chart, act: &str| {
        let a = c.actions.iter().position(|x| *x == act).unwrap();
        (c.action(a).to_vec(), c.amounts[a])
    };
    let (mut opener, size) = take(chart("rfi", o, o), "raise");
    let (caller, put) = if three {
        let (r, to) = take(chart("vs_open", c, o), "raise");
        let back = take(chart("vs_3bet", o, c), "call").0;
        opener.iter_mut().zip(back).for_each(|(x, y)| *x *= y);
        (r, to)
    } else {
        (take(chart("vs_open", c, o), "call").0, size)
    };
    // フロップ以降は SB, BB, UTG, HJ, CO, BTN の順に動く
    let order = |s: usize| (s + 2) % 6;
    let first = if order(o) < order(c) { 0 } else { 1 };
    let mut ranges = [caller, opener];
    if first == 0 {
        ranges.swap(0, 1);
    }
    for r in &mut ranges {
        let top = r.iter().fold(0.0f32, |a, b| a.max(*b));
        r.iter_mut().for_each(|x| *x = if *x / top > 0.003 { (*x / top * 1e4).round() / 1e4 } else { 0.0 });
    }
    let blinds = [0.0, 0.0, 0.0, 0.0, cfg.sb, 1.0];
    let dead: f32 = (0..6).filter(|s| *s != o && *s != c).map(|s| blinds[s]).sum();
    let last = if three { 1 - first } else { first };
    Head { name: name.into(), config: street_tree(0, false, 2.0 * put + dead, cfg.stack - put, Some(last), [cfg.rake, cfg.rake_cap]), ranges, accuracy: [0.0; 2], errors: vec![] }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let dir = std::path::PathBuf::from(&a[1]);
    let list = flops();
    if a[0] == "solve" {
        let h = head(&a[2]);
        let work = dir.join(&h.name);
        std::fs::create_dir_all(&work).unwrap();
        // 途中でレンジの計算が変わっていたら、混ぜないように止める
        let key = serde_json::to_vec(&h).unwrap();
        let mark = work.join("head.json");
        match std::fs::read(&mark) {
            Ok(old) => assert!(old == key, "前の続きと条件が違います"),
            _ => std::fs::write(&mark, key).unwrap(),
        }
        let jobs: usize = a[3].parse().unwrap();
        let limit = a.get(4).map_or(1e9, |x| x.parse::<f32>().unwrap() * 60.0);
        let least: u32 = a.get(5).map_or(1, |x| x.parse().unwrap());
        // 出やすいフロップから順に解く
        let mut order: Vec<usize> = (0..list.len()).filter(|&i| list[i].1 >= least && !work.join(format!("{i}.bin")).exists()).collect();
        order.sort_by_key(|&i| (std::cmp::Reverse(list[i].1), i * 7919 % 1755));
        println!("{} 残り {} レンジ {:.0} / {:.0} 組", h.name, order.len(), combos(&h.ranges[0]), combos(&h.ranges[1]));
        let (next, t) = (AtomicUsize::new(0), Instant::now());
        std::thread::scope(|s| {
            for _ in 0..jobs {
                s.spawn(|| {
                    let pool = rayon::ThreadPoolBuilder::new().num_threads(2).build().unwrap();
                    while t.elapsed().as_secs_f32() < limit {
                        let Some(&i) = order.get(next.fetch_add(1, SeqCst)) else { break };
                        pool.install(|| {
                            let hands = [0, 1].map(|p: usize| expand(&h.ranges[p], &list[i].0).unwrap());
                            let mut g = Game::from_hands(hands.clone(), &list[i].0, &h.config).unwrap();
                            let (mut e, mut goal) = (f32::MAX, 50);
                            while e > GOAL && goal <= 400 {
                                while g.iterations < goal {
                                    g.step();
                                }
                                e = g.exploitability().0 / h.config.pot * 100.0;
                                goal += 10;
                            }
                            let c = cut(&g, &hands, list[i].0).unwrap();
                            let tmp = work.join(format!("{i}.tmp"));
                            std::fs::write(&tmp, [&e.to_le_bytes()[..], &c.save()].concat()).unwrap();
                            std::fs::rename(tmp, work.join(format!("{i}.bin"))).unwrap();
                        });
                        let n = next.load(SeqCst);
                        if n % 50 == 0 {
                            println!("{n} / {} {:.0} 秒", order.len(), t.elapsed().as_secs_f32());
                        }
                    }
                });
            }
        });
        println!("終わり {:.0} 秒", t.elapsed().as_secs_f32());
    } else {
        let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("data/flops");
        let mut names = vec![];
        for name in &a[2..] {
            let mut h: Head = serde_json::from_slice(&std::fs::read(dir.join(name).join("head.json")).unwrap()).unwrap();
            let mut errors = vec![];
            h.errors = vec![0; list.len()];
            let all: Vec<Option<Cut>> = (0..list.len())
                .map(|i| {
                    let d = std::fs::read(dir.join(name).join(format!("{i}.bin"))).ok()?;
                    let e = f32::from_le_bytes(d[..4].try_into().unwrap());
                    errors.push(e);
                    h.errors[i] = (e * 1000.0).ceil() as u16;
                    Cut::load(&d[4..])
                })
                .collect();
            h.accuracy = [errors.iter().sum::<f32>() / errors.len() as f32, errors.iter().fold(0.0, |a: f32, b| a.max(*b))];
            let data = pack(&h, &all).unwrap();
            println!("{name}: {} フロップ、誤差 平均 {:.3}% 最大 {:.3}%、{:.1} MB", errors.len(), h.accuracy[0], h.accuracy[1], data.len() as f32 / 1e6);
            std::fs::write(out.join(format!("{name}.bin")), data).unwrap();
            names.push(format!("&include_bytes!(\"{name}.bin\")[..]"));
        }
        std::fs::write(out.join("list.rs"), format!("// 収めてあるファイルの一覧。bake が書き換える\n{}\n", if names.is_empty() { "&[] as &[&[u8]]".into() } else { format!("&[{}]", names.join(", ")) })).unwrap();
    }
}

fn combos(r: &[f32]) -> f32 {
    use kinko_engine::cards::class_of;
    (0..52u8).flat_map(|a| (0..a).map(move |b| (a, b))).map(|(a, b)| r[class_of(a, b)]).sum()
}
