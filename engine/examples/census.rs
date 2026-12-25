//! 癖の数値を、実際の統計に合わせて決める。
//! 使い方: census <目標の JSON> <出力の JSON> [フロップごとの抜き出し数]
use kinko_engine::{cards::*, game::{census::*, *}, persona::*, play::{class_rank, street_tree, Rng}, preflop::*};
use rayon::prelude::*;
use serde_json::Value;
use std::time::Instant;

const FLOPS: [&str; 8] = ["Ks7h2c", "Ts8h5c", "QhJh6d", "9s7h3h", "AsKh3d", "6d5h4s", "As9d9c", "Jh8d2h"];

struct Spot { sample: Sample, pre: Preflop }

fn spot(n: usize) -> Spot {
    let cfg = PreflopConfig::default();
    let pre = solve(&cfg, 400).unwrap();
    // 参加の広さは人によって違うので、どの手にも戦略が要る。広めの重みで解く
    let take = |kind: &str, s: usize, v: usize, act: &str| {
        let c = pre.chart(kind, s, v).unwrap();
        c.action(c.actions.iter().position(|x| *x == act).unwrap()).iter().map(|x| x.max(0.03)).collect::<Vec<f32>>()
    };
    let wide = [take("vs_open", 5, 3, "call"), take("rfi", 3, 3, "raise")];
    let tree = street_tree(0, false, 5.5, 97.5, Some(1), [cfg.rake, cfg.rake_cap]);
    let mut sample = Sample::default();
    let mut rng = Rng::new(7);
    for f in FLOPS {
        let b = parse_cards(f).unwrap();
        let mut g = Game::new([&wide[0], &wide[1]], &b, &tree).unwrap();
        while g.iterations < 60 { g.step(); }
        sample.draw(&g, n, &mut |k| rng.below(k));
    }
    Spot { sample, pre }
}

fn nums(v: &Value) -> Vec<f64> { v.as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).collect() }
/// 割合の差を、打った割合の対数の比で測る (カルバック・ライブラー)
fn gap(data: &[f64], model: &[f64]) -> f64 {
    let (a, b): (f64, f64) = (data.iter().sum(), model.iter().sum());
    if a <= 0.0 || b <= 0.0 { return 0.0; }
    data.iter().zip(model).map(|(d, m)| { let (p, q) = (d / a, (m / b).max(1e-4)); if p > 0.0 { p * (p / q).ln() } else { 0.0 } }).sum()
}

/// プリフロップの場面ごとの割合。前の行動でその手が来る重みも、同じ癖で計算する
struct Pre<'a> { pre: &'a Preflop }
impl Pre<'_> {
    fn play(&self, c: &Chart, h: &'static Habit, row: Setting, k: usize) -> [f32; 3] {
        let moves: Vec<Move> = c.actions.iter().map(|a| kind_of(a)).collect();
        let mut p: Vec<f32> = (0..moves.len()).map(|a| c.freq[a * 169 + k]).collect();
        let sight = Sight { rank: class_rank(k), feel: pre_feel(k) };
        // 表にリンプが無ければ、リンプする割合を別に求める (対戦と同じ計算)
        let limp = if c.kind == "rfi" && !moves.contains(&Move::Passive) {
            h.opens(&row, &moves, &mut p, sight)
        } else {
            bend(&Traits { habit: Some(h), ..Default::default() }, &row, &moves, &mut p, sight);
            0.0
        };
        let mut out = [0.0, limp, 0.0];
        moves.iter().zip(&p).for_each(|(m, x)| out[*m as usize] += x * (1.0 - limp));
        out
    }
    /// その場面の (降りる, コール, 上げる) の割合。row は場面の番号
    fn rate(&self, h: &'static Habit, row: usize) -> [f64; 3] {
        let of = |kind: &str, seats: &[usize]| -> Vec<&Chart> { self.pre.charts.iter().filter(|c| c.kind == kind && seats.contains(&c.seat)).collect() };
        let (list, before): (Vec<&Chart>, Option<usize>) = match row {
            0 => (of("rfi", &[0, 1]), None), 1 => (of("rfi", &[2, 3]), None), 2 => (of("rfi", &[4]), None),
            5 => (of("vs_open", &[1, 2, 3]), None), 6 => (of("vs_open", &[4]), None), 7 => (of("vs_open", &[5]), None),
            9 => (of("vs_3bet", &[0, 1, 2, 3, 4]), Some(2)), 10 => (of("vs_4bet", &[1, 2, 3, 4, 5]), Some(2)),
            _ => panic!(),
        };
        let mut sum = [0.0f64; 3];
        for c in list {
            let sc = Setting { street: 0, row, price: 0.0, lead: Lead::Open, crowd: false };
            for k in 0..169 {
                let mut w = class_combos(k);
                if let Some(a) = before {
                    let first = if row == 9 { self.pre.chart("rfi", c.seat, c.seat).unwrap() } else { self.pre.chart("vs_open", c.seat, c.versus).unwrap() };
                    let r = Setting::pre(first.kind, c.seat, 6, false, 0.0);
                    w *= self.play(first, h, r, k)[a];
                }
                let p = self.play(c, h, sc, k);
                (0..3).for_each(|j| sum[j] += (w * p[j]) as f64);
            }
        }
        let s: f64 = sum.iter().sum();
        sum.map(|x| x / s)
    }
}

fn leak(h: Habit) -> &'static Habit { Box::leak(Box::new(h)) }

/// 2 つ目は、席に合わせて広さを変えていない度合い
fn fit_pre(p: &Pre, t: &Value) -> (Habit, f32) {
    let share = |n: &str| { let v = nums(&t[n]); let s: f64 = v.iter().sum::<f64>().max(1.0); v.iter().map(|x| x / s).collect::<Vec<f64>>() };
    let base = Habit { own: 0.0, pre: [[0.0; 3]; ROWS], lead: [[0.0; 3]; 3], form: [[0.0; 2]; 3], face: [[0.0; 5]; 3], crowd: [0.0; 2] };
    let eq = |r: usize| p.rate(leak(base), r);
    let (all, late) = (nums(&t["first"]), nums(&t["first_btn"]));
    let early: Vec<f64> = all.iter().zip(&late).map(|(a, b)| a - b).collect();
    let part = |v: &[f64]| 1.0 - v[0] / v.iter().sum::<f64>();
    // 席による広さの変わり方が均衡の何割か。残りが、自分の手札だけで決めている割合
    let slope = (part(&late) - part(&early)) / (eq(0)[0] - eq(1)[0]);
    let own = (1.0 - slope).clamp(0.1, 1.0);
    let norm = |v: &[f64]| { let s: f64 = v.iter().sum(); v.iter().map(|x| x / s).collect::<Vec<f64>>() };
    let goals = [(0, norm(&early)), (1, norm(&late)), (2, share("first_sb")), (5, share("vs_open")), (6, share("vs_open_sb")), (7, share("vs_open_bb"))];
    let mut h = base;
    let goals: Vec<(usize, Vec<f64>)> = goals.into_iter().chain([(9, share("vs_3bet")), (10, share("vs_4bet"))]).collect();
    for (r, g) in &goals {
        // 均衡の分だけで統計の割合を超えないようにする。3 ベットなどが均衡より少ない人は、弱い手でのレイズを省いているとみて、均衡から来る分を半分までにする
        let e = eq(*r);
        let part = if *r < 3 { 1.0 } else { 0.5 };
        h.pre[*r][0] = own.max(1.0 - (part * g[2] / e[2]).min((1.0 - g[0]) / (1.0 - e[0]))) as f32;
        for i in [2, 1] {
            let (mut lo, mut hi) = (0.0f32, 1.0f32);
            for _ in 0..14 {
                let m = (lo + hi) / 2.0;
                h.pre[*r][i] = m;
                let x = p.rate(leak(h), *r);
                if (if i == 2 { x[2] } else { 1.0 - x[0] }) > (if i == 2 { g[2] } else { 1.0 - g[0] }) { hi = m } else { lo = m }
            }
        }
    }
    // 計算の表に無い場面は、均衡の代わりが無いので割合をそのまま使う
    let l = share("vs_limp"); h.pre[3] = [1.0, 1.0 - l[0] as f32, l[2] as f32];
    let l = share("vs_limp_bb"); h.pre[4] = [1.0, 1.0, l[1] as f32];
    let open = share("first");
    let l = share("limp_raised"); let who = (open[1] + open[2]) as f32; h.pre[8] = [1.0, who * (1.0 - l[0] as f32), who * l[2] as f32];
    let j = nums(&t["vs_jam"]); let q = |v: &[f64]| (1.0 - v[0] / v.iter().sum::<f64>()) as f32; h.pre[11] = [1.0, q(&j[3..]), 0.0]; h.pre[12] = [1.0, q(&j[..3]), 0.0];
    let l = share("hu_first"); h.pre[13] = [1.0, 1.0 - l[0] as f32, l[2] as f32];
    let l = share("hu_vs_open"); h.pre[14] = [1.0, 1.0 - l[0] as f32, l[2] as f32];
    // 記録が少ない場面は、均衡どおりに打つことにする
    let (some, all) = (|v: &[f64]| v.iter().sum::<f64>() >= 40.0, |n: &str| nums(&t[n]));
    for (r, ok) in [(3, some(&all("vs_limp"))), (4, some(&all("vs_limp_bb"))), (8, some(&all("limp_raised"))), (10, some(&all("vs_4bet"))), (11, some(&j[3..])), (12, some(&j[..3])), (13, some(&all("hu_first"))), (14, some(&all("hu_vs_open")))] {
        if !ok { h.pre[r] = [0.0; 3]; }
    }
    (h, own as f32)
}

/// フロップに来る重み。BTN のオープンと BB のコール
fn ranges(p: &Pre, h: &'static Habit) -> [Vec<f32>; 2] {
    let get = |kind: &str, s: usize, v: usize, a: usize| { let c = p.pre.chart(kind, s, v).unwrap(); let r = Setting::pre(kind_static(kind), s, 6, false, 0.0); (0..169).map(|k| p.play(c, h, r, k)[a]).collect::<Vec<f32>>() };
    [get("vs_open", 5, 3, 1), get("rfi", 3, 3, 2)]
}
fn kind_static(k: &str) -> &'static str { if k == "rfi" { "rfi" } else { "vs_open" } }

const NAMES: [&str; 3] = ["cbet", "donk", "stab"];
/// 統計との差。小さいほどよい
/// base = 自分の手札だけで決めている割合の目安 (プリフロップで、席に合わせていない度合い)
fn score(m: &Tally, t: &Value, h: &Habit, base: f32) -> f64 {
    let mut s = 0.0;
    for (i, n) in NAMES.iter().enumerate() { let d = nums(&t[*n]); for k in 0..3 { if m.bet[i][k].iter().sum::<f64>() > 0.0 { s += 4.0 * gap(&d[k * 2..k * 2 + 2], &m.bet[i][k]); } } }
    let d = nums(&t["face"]);
    for k in 0..3 { for b in 0..4 { s += [1.0, 2.0, 2.0, 0.5][b] * gap(&d[k * 12 + b * 3..k * 12 + b * 3 + 3], &m.size[k][b]); } }
    for (i, n) in ["river_bet", "river_call", "river_check"].iter().enumerate() { s += 1.0 * gap(&nums(&t[*n]), &m.river[i]); }
    // 決め手の無い数値が極端にならないように、ごく弱く引き戻す
    let pull = |x: f32, k: f64| k * (x as f64).powi(2);
    // 統計を同じくらい説明できるなら、目安に近いほうを選ぶ
    s + pull(h.own - base, 0.1) + h.form.iter().flatten().map(|x| pull(*x, 2e-4)).sum::<f64>() + h.face.iter().map(|f| pull(f[1], 1e-3)).sum::<f64>()
}

/// 1 つずつ動かして、差が減る向きへ進む
fn fit_post(s: &Sample, start: Habit, r: [&[f32]; 2], foe: Option<(&'static Habit, &[Vec<f32>; 2])>, t: &Value, base: f32) -> (Habit, f64, Tally) {
    let run = |h: Habit| -> Tally {
        let me = leak(h);
        match foe {
            None => s.run([Some(me); 2], r, None),
            Some((f, o)) => { let mut a = s.run([Some(me), Some(f)], [r[0], &o[1]], Some(0)); a.add(&s.run([Some(f), Some(me)], [&o[0], r[1]], Some(1))); a }
        }
    };
    let at = |h: &mut Habit, i: usize| -> (*mut f32, f32, f32, f32) {
        match i { 0 => (&mut h.own, 0.05, 1.0, 0.15), 1..=9 => (&mut h.lead[(i - 1) / 3][(i - 1) % 3], -6.0, 5.0, 0.5), 10..=15 => (&mut h.form[(i - 10) / 2][(i - 10) % 2], -3.0, 5.0, 0.6),
            _ => { let k = (i - 16) % 5; (&mut h.face[(i - 16) / 5][k], [-0.2, 0.0, 0.0, 0.0, -0.5][k], [1.1, 0.5, 0.95, 0.5, 2.0][k], [0.08, 0.05, 0.1, 0.03, 0.2][k]) } }
    };
    let mut h = start;
    let mut best = score(&run(h), t, &h, base);
    let mut step = [1.0f32; 31];
    for _ in 0..60 {
        let was = best;
        for i in 0..31 {
            let mut won = false;
            for dir in [1.0, -1.0] {
                let mut x = h;
                let (p, lo, hi, d) = at(&mut x, i);
                // x の中の 1 つの数値
                unsafe { *p = (*p + dir * d * step[i]).clamp(lo, hi) };
                let v = score(&run(x), t, &x, base);
                if v < best - 1e-7 { (h, best, won) = (x, v, true); break; }
            }
            step[i] *= if won { 1.4 } else { 0.5 };
            step[i] = step[i].max(0.01);
        }
        if was - best < 3e-5 { break; }
    }
    // 計算に使った場面には無い「攻めた側がフロップで打たなかった後」は、ターンとの差を統計から写す
    let d = nums(&t["stab"]);
    let odds = |k: usize| (d[k * 2 + 1].max(0.5) / d[k * 2].max(0.5)).ln();
    h.lead[2][0] = h.lead[2][1] + (odds(0) - odds(1)) as f32;
    (h, best, run(h))
}

fn show(m: &Tally, t: &Value) {
    let r = |v: &[f64], k: usize| { let s: f64 = v.iter().sum::<f64>().max(1e-9); v[k] / s * 100.0 };
    for (i, n) in NAMES.iter().enumerate() { let d = nums(&t[*n]); println!("  {n}: {}", (0..3).map(|k| format!("{:5.1} → {:5.1}", r(&d[k * 2..k * 2 + 2], 1), r(&m.bet[i][k], 1))).collect::<Vec<_>>().join(" | ")); }
    let d = nums(&t["face"]);
    for k in 0..3 { println!("  降りる・レイズ {}: {}", k, (0..4).map(|b| { let v = &d[k * 12 + b * 3..k * 12 + b * 3 + 3]; format!("{:4.1} {:4.1} → {:4.1} {:4.1}", r(v, 0), r(v, 2), r(&m.size[k][b], 0), r(&m.size[k][b], 2)) }).collect::<Vec<_>>().join(" | ")); }
    for (i, n) in ["river_bet", "river_call", "river_check"].iter().enumerate() { let d = nums(&t[*n]); println!("  {n}: {}\n      → {}", (0..10).map(|k| format!("{:4.1}", r(&d, k))).collect::<Vec<_>>().join(" "), (0..10).map(|k| format!("{:4.1}", r(&m.river[i], k))).collect::<Vec<_>>().join(" ")); }
    println!("  ショーダウン {:.1} → {:.1}", nums(&t["showdowns"])[0] / nums(&t["flops"])[0] * 100.0, m.shows / m.flops * 100.0);
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let goal: Value = serde_json::from_str(&std::fs::read_to_string(&a[1]).unwrap()).unwrap();
    let s = spot(a.get(3).map_or(600, |x| x.parse().unwrap()));
    let p = Pre { pre: &s.pre };
    let t0 = Instant::now();
    // はじめに全員の平均を、平均どうしの対戦で決める。それを相手にして、型ごとの癖を決める
    let start = |h: Habit| Habit { own: 0.7, lead: [[0.8, 0.4, 0.3], [-2.0; 3], [-0.7; 3]], form: [[0.0, 0.8]; 3], face: [[0.45, 0.12, 0.3, 0.06, 0.5]; 3], ..h };
    let pool = &goal["pool"];
    let (h, base) = fit_pre(&p, pool);
    let (pr, pw) = { let l = leak(h); (ranges(&p, l), h) };
    let (all, v, m) = fit_post(&s.sample, start(pw), [&pr[0], &pr[1]], None, pool, base);
    println!("全体 差 {v:.4}  {:.0} 秒\n{all:?}", t0.elapsed().as_secs_f32());
    show(&m, pool);
    let foe = leak(all);
    let list = goal["types"].as_array().unwrap();
    let out: Vec<(Habit, f64, Tally)> = list.par_iter().map(|t| {
        let (h, base) = fit_pre(&p, t);
        let r = ranges(&p, leak(h));
        fit_post(&s.sample, Habit { own: all.own, lead: all.lead, form: all.form, face: all.face, ..h }, [&r[0], &r[1]], if t["same"] == true { None } else { Some((foe, &pr)) }, t, base)
    }).collect();
    let mut res = vec![];
    for (t, (mut h, v, m)) in list.iter().zip(out) {
        // 3 人以上の時の動きは、2 人の時との差をそのまま足す
        let d = |n: &str, k: usize, w: usize| { let v = nums(&t[n]); v[k * w..k * w + w].to_vec() };
        let logit = |x: f64| (x / (1.0 - x)).ln();
        let two: Vec<f64> = (0..3).map(|k| { let (mut b, mut n) = (0.0, 0.0); for s in NAMES { let v = d(s, k, 2); b += v[1]; n += v[0] + v[1]; } b / n }).collect();
        let open = d("multi_open", 0, 2); h.crowd[0] = (logit(open[1] / (open[0] + open[1])) - logit(two[0])) as f32;
        // 手の強さは順位なので、降りる割合の差がそのまま境目の差になる
        let (f, g) = (d("face", 0, 12), d("multi_face", 0, 3));
        h.crowd[1] = (g[0] / g.iter().sum::<f64>() - (f[0] + f[3] + f[6] + f[9]) / f.iter().sum::<f64>()) as f32;
        println!("== {} 差 {v:.4} 手札だけの割合 {:.2} (目安 {:.2})\n{h:?}", t["name"], h.own, fit_pre(&p, t).1);
        show(&m, t);
        // 均衡どおりに打つ相手と、同じ手札の幅で打った時の損 (1 回のフロップあたり BB)
        let r = ranges(&p, leak(h));
        let e = |h: [Option<&'static Habit>; 2]| s.sample.run(h, [&r[0], &r[1]], None);
        let me = leak(h);
        let (o, i, n) = (e([Some(me), None]), e([None, Some(me)]), e([None, None]));
        println!("  フロップ以降の損: 先に動く側 {:.2}BB 後に動く側 {:.2}BB", (n.ev[0] - o.ev[0]) / n.flops, (n.ev[1] - i.ev[1]) / n.flops);
        res.push(serde_json::json!({ "name": t["name"], "habit": h, "gap": v }));
    }
    std::fs::write(&a[2], serde_json::to_string_pretty(&serde_json::json!({ "pool": all, "types": res })).unwrap()).unwrap();
    println!("{:.0} 秒", t0.elapsed().as_secs_f32());
}
