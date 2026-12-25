//! 公開されているハンド履歴 (PHH 形式) から、プレイヤーごとの打ち方の傾向を数える。
//!
//! データ: Juho Kim ほか「A Dataset of Poker Hand Histories」(CC BY 4.0、https://zenodo.org/records/13997158)
//! 使い方: habits <zip> <出力> <対象の種類: handhq | pluribus>
//! 出力は、1 行目が項目名、2 行目からがプレイヤーごとの数。名前は書き出さない。
use kinko_engine::cards::evaluate;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::{atomic::{AtomicUsize, Ordering::Relaxed}, Mutex};

/// (名前, 個数) の並び。個数の内側は、下の数え方の順
const ITEMS: [(&str, usize); 38] = [
    ("stake", 7),        // 25NL, 50, 100, 200, 400, 600, 1000 のハンド数
    ("hands", 1),
    ("vpip", 1),
    ("pfr", 1),
    ("first", 3),        // 最初に参加するか (ブラインド以外): 降りる、リンプ、レイズ
    ("first_btn", 3),    // そのうち BTN と CO
    ("first_sb", 3),
    ("open_size", 4),    // 2.2BB まで、3.2 まで、4.5 まで、それより上
    ("vs_limp", 3),      // リンプの後 (BB 以外)
    ("vs_limp_bb", 2),   // リンプの後の BB: チェック、レイズ
    ("vs_open", 3),      // 1 回レイズされた後 (ブラインド以外)
    ("vs_open_sb", 3),
    ("vs_open_bb", 3),
    ("limp_raised", 3),  // リンプした後にレイズされた
    ("vs_3bet", 3),      // 自分のオープンに 3 ベットされた
    ("vs_4bet", 3),
    ("vs_jam", 6),       // プリフロップでオールインされた: コールする額が 15BB まで、それより上 × (降りる、受ける、さらに上げる)
    ("hu_first", 3),     // 2 人戦の SB と、レイズされた BB
    ("hu_vs_open", 3),
    ("flops", 1),
    ("showdowns", 1),
    ("sd_won", 1),
    ("cbet", 6),         // ストリートごとに (打たない、打つ)。前のストリートで最後に攻めた人
    ("donk", 6),         // 攻めた人より先に打つか
    ("stab", 6),         // 攻めた人がチェックした後や、誰も攻めていない時
    ("face", 36),        // ストリート 3 × 大きさ 4 × (降りる、コール、レイズ)。2 人のポット
    ("raised", 9),       // 打った後にレイズされた: ストリート 3 × 3
    ("size", 12),        // 打つ大きさ: ストリート 3 × 4
    ("multi_open", 6),   // 3 人以上: ストリート 3 × (打たない、打つ)
    ("multi_face", 9),
    ("river_bet", 10),   // リバーで打ってコールされた手の強さ
    ("river_call", 10),
    ("river_check", 10), // チェックで終わったリバーの手の強さ
    ("flop_call", 10),   // フロップのベットにコールし、最後に見えた手の、その時の強さ
    ("turn_call", 10),
    ("flop_kind", 4),    // その手が: ペア以上、強いドロー (8 枚以上)、ガットショット、それ以外
    ("turn_kind", 4),
    ("counted", 1),      // 収支が分かるハンド数
];
const K: usize = { let (mut s, mut i) = (0, 0); while i < ITEMS.len() { s += ITEMS[i].1; i += 1; } s };
fn at(name: &str) -> usize {
    let mut s = 0;
    for (n, c) in ITEMS { if n == name { return s; } s += c; }
    panic!("{name}")
}

#[derive(Clone)]
struct Row { n: [u32; K], net: f64, sq: f64, name: String }
type Table = HashMap<u64, Row>;

#[derive(Default)]
struct Raw { variant: bool, blinds: Vec<f32>, antes: Vec<f32>, stacks: Vec<f32>, finish: Vec<f32>, wins: Vec<f32>, actions: String, players: String, venue: String, count: usize }

fn nums(s: &str) -> Vec<f32> { s.trim().trim_start_matches('[').trim_end_matches(']').split(',').filter_map(|x| x.trim().parse().ok()).collect() }
fn card(b: &[u8]) -> Option<u8> { Some((b"23456789TJQKA".iter().position(|x| *x == b[0])? * 4 + b"cdhs".iter().position(|x| *x == b[1])?) as u8) }
fn mask(s: &str) -> Option<u64> { let b = s.as_bytes(); let mut m = 0; for c in b.chunks(2) { if c.len() < 2 { return None; } m |= 1u64 << card(c)?; } Some(m) }

/// そのボードで、ありえる 2 枚のうち何割に勝っているか
fn rank(own: u64, board: u64) -> f32 {
    let me = evaluate(own | board);
    let live: Vec<u64> = (0..52).map(|c| 1u64 << c).filter(|m| m & (own | board) == 0).collect();
    let (mut w, mut n) = (0.0, 0.0);
    for i in 0..live.len() { for j in 0..i { let o = evaluate(live[i] | live[j] | board); n += 1.0; w += if o < me { 1.0 } else if o == me { 0.5 } else { 0.0 }; } }
    w / n
}
fn straight_outs(all: u64) -> usize {
    let r = (0..13).fold(0u32, |a, r| if all >> (r * 4) & 15 != 0 { a | 1 << (r + 1) } else { a });
    let ok = |x: u32| { let x = x | (x >> 13 & 1); (0..10).any(|k| x >> k & 31 == 31) };
    if ok(r) { 0 } else { (1..14).filter(|k| r >> k & 1 == 0 && ok(r | 1 << k)).count() }
}
/// 0 ペア以上、1 強いドロー、2 ガットショット、3 それ以外
fn kind(own: u64, board: u64) -> usize {
    let ranks = |m: u64| (0..13).map(|r| (m >> (r * 4) & 15).count_ones()).collect::<Vec<_>>();
    let (a, b) = (ranks(own), ranks(board));
    if a.iter().zip(&b).any(|(x, y)| *x == 2 || *x > 0 && *y > 0) || evaluate(own | board) >> 26 >= 4 { return 0; }
    let fd = (0..4).any(|s| { let suit = 0x1111111111111u64 << s; own & suit != 0 && ((own | board) & suit).count_ones() == 4 });
    let outs = straight_outs(own | board);
    if fd || outs >= 2 && straight_outs(board) < outs { 1 } else if outs == 1 && straight_outs(board) == 0 { 2 } else { 3 }
}
fn bucket(x: f32) -> usize { if x <= 0.4 { 0 } else if x <= 0.7 { 1 } else if x <= 1.05 { 2 } else { 3 } }

fn key(venue: &str, p: &str) -> u64 { venue.bytes().chain(p.bytes()).fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3)) }

/// 2 人戦は、プリフロップの最初の 2 手だけを数える
fn duel(r: &Raw, t: &mut Table) {
    let who: Vec<u64> = r.players.split('\'').skip(1).step_by(2).map(|p| key(&r.venue, p)).collect();
    let acts: Vec<&str> = r.actions.split('\'').skip(1).step_by(2).filter(|x| x.starts_with('p')).take(2).collect();
    if who.len() != 2 || acts.is_empty() || r.stacks.iter().any(|s| *s < 40.0 * r.blinds.iter().copied().fold(0.0, f32::max)) { return; }
    let k = |x: &str| if x.contains("cbr") { 2 } else if x.contains(" cc") { 1 } else { 0 };
    let p = (acts[0].as_bytes()[1] - b'1') as usize;
    // ブラインドの並び順はサイトによって違うが、2 人戦で最初に動くのは必ず SB (ボタン)
    if p > 1 { return; }
    let mut add = |i: usize, c: usize| t.entry(who[i]).or_insert_with(|| Row { n: [0; K], net: 0.0, sq: 0.0, name: String::new() }).n[c] += 1;
    add(p, at("hu_first") + k(acts[0]));
    if k(acts[0]) == 2 && acts.len() > 1 && acts[1].as_bytes()[1] - b'1' == 1 - p as u8 { add(1 - p, at("hu_vs_open") + k(acts[1])); }
}

fn hand(r: &Raw, t: &mut Table, skip: &[AtomicUsize; 6]) {
    let n = r.stacks.len();
    let miss = |i: usize| { skip[i].fetch_add(1, Relaxed); };
    if !r.variant { return miss(0); }
    if !(2..=6).contains(&n) || n == 3 || r.blinds.len() != n || r.count > 6 { return miss(1); }
    if n == 2 { return duel(r, t); }
    let (sb, bb) = (r.blinds[0], r.blinds[1]);
    if bb <= 0.0 || sb <= 0.0 || sb > bb || r.blinds[2..].iter().any(|x| *x != 0.0) || r.antes.iter().any(|x| *x != 0.0) { return miss(2); }
    let who: Vec<u64> = r.players.split('\'').skip(1).step_by(2).map(|p| key(&r.venue, p)).collect();
    let names: Vec<&str> = r.players.split('\'').skip(1).step_by(2).collect();
    if who.len() != n { return miss(3); }
    let mut add: Vec<(usize, usize)> = vec![]; // (席, 項目)
    let (mut put, mut bet) = (vec![0f32; n], vec![0f32; n]); // 前のストリートまで、今のストリート
    let (mut out, mut cards) = (vec![false; n], vec![0u64; n]);
    (bet[0], bet[1]) = (sb.min(r.stacks[0]), bb.min(r.stacks[1]));
    let (mut street, mut level, mut limpers) = (0usize, 0usize, 0usize);
    let (mut opener, mut last, mut prev): (Option<usize>, Option<usize>, Option<usize>) = (None, None, None);
    let (mut vol, mut raised, mut limped, mut acted) = (vec![false; n], vec![false; n], vec![false; n], vec![false; n]);
    let mut board = 0u64;
    let mut boards = [0u64; 4];
    let mut called = [[false; 2]; 6]; // フロップ、ターンのベットにコールした
    let mut river: Option<(usize, bool)> = None; // 最後に打った人、コールされたか
    for tok in r.actions.split('\'').skip(1).step_by(2) {
        let mut w = tok.split(' ');
        let (a, b, c) = (w.next().unwrap_or(""), w.next().unwrap_or(""), w.next().unwrap_or(""));
        if a == "d" {
            if b == "db" {
                for p in 0..n { put[p] += bet[p]; bet[p] = 0.0; }
                street += 1;
                if street > 3 { return miss(4); }
                board |= match mask(c) { Some(m) => m, None => return miss(4) };
                boards[street] = board;
                if street == 1 { (0..n).filter(|p| !out[*p]).for_each(|p| add.push((p, at("flops")))); }
                prev = last; last = None; level = 0; acted.iter_mut().for_each(|x| *x = false);
            } else if b == "dh" {
                if let (Ok(p), Some(m)) = (c[1..].parse::<usize>(), w.next().and_then(mask)) { cards[p - 1] = m; }
            }
            continue;
        }
        let Some(p) = a.strip_prefix('p').and_then(|x| x.parse::<usize>().ok()).map(|x| x - 1).filter(|p| *p < n) else { return miss(4) };
        if b == "sm" { if let Some(m) = mask(c) { cards[p] = m; } continue; }
        let top = bet.iter().copied().fold(0.0, f32::max);
        let to = if b == "cbr" { match c.parse::<f32>() { Ok(x) => x, _ => return miss(4) } } else { top };
        let k = match b { "f" => 0, "cc" => 1, "cbr" => 2, _ => return miss(4) };
        let alive = out.iter().filter(|o| !**o).count();
        if street == 0 {
            let free = p == 1 && level == 0;
            let jam = level > 0 && last.is_some_and(|q| bet[q] >= r.stacks[q] - 1e-3);
            if jam && !vol[p] { add.push((p, at("vs_jam") + if (top.min(r.stacks[p]) - bet[p]) / bb <= 15.0 { 0 } else { 3 } + k)); }
            match level {
                _ if jam => {}
                0 if limpers == 0 && p != 1 => {
                    add.push((p, at(if p == 0 { "first_sb" } else { "first" }) + k));
                    if p + 2 >= n && p >= 2 { add.push((p, at("first_btn") + k)); }
                    if k == 2 { add.push((p, at("open_size") + [2.2, 3.2, 4.5].iter().filter(|x| to / bb > **x).count())); }
                }
                0 if limpers > 0 && free => add.push((p, at("vs_limp_bb") + (k == 2) as usize)),
                0 if limpers > 0 && !vol[p] => add.push((p, at("vs_limp") + k)),
                1 if !vol[p] => add.push((p, at(["vs_open_sb", "vs_open_bb", "vs_open"][p.min(2)]) + k)),
                1 if limped[p] => add.push((p, at("limp_raised") + k)),
                2 if opener == Some(p) => add.push((p, at("vs_3bet") + k)),
                3 if raised[p] => add.push((p, at("vs_4bet") + k)),
                _ => {}
            }
            if k == 2 { if level == 0 { opener = Some(p); } level += 1; last = Some(p); vol[p] = true; raised[p] = true; }
            else if k == 1 && !free { if level == 0 { limpers += 1; limped[p] = true; } vol[p] = true; }
        } else {
            let s = street - 1;
            let pot = put.iter().sum::<f32>() + bet.iter().sum::<f32>();
            if level == 0 {
                let b = (k == 2) as usize;
                if alive > 2 { add.push((p, at("multi_open") + s * 2 + b)); } else {
                    let name = if prev == Some(p) { "cbet" } else if prev.is_some_and(|q| !out[q] && !acted[q]) { "donk" } else { "stab" };
                    add.push((p, at(name) + s * 2 + b));
                }
                if k == 2 { add.push((p, at("size") + s * 4 + bucket(to / pot))); }
            } else if alive > 2 { add.push((p, at("multi_face") + s * 3 + k)); }
            else if level == 1 {
                add.push((p, at("face") + s * 12 + bucket(top / (pot - top)) * 3 + k));
                if k == 1 && s < 2 { called[p][s] = true; }
            } else { add.push((p, at("raised") + s * 3 + k)); }
            if k == 2 { level += 1; last = Some(p); }
            if street == 3 { if k == 2 { river = Some((p, false)); } else if k == 1 && level > 0 { river = river.map(|x| (x.0, true)); } }
        }
        acted[p] = true;
        if k == 0 { out[p] = true; } else { bet[p] = to.min(r.stacks[p] - put[p]); }
    }
    for p in 0..n { put[p] += bet[p]; }
    // コールされなかった分は戻る
    let mut v = put.clone(); v.sort_by(|a, b| b.total_cmp(a));
    let pot: f32 = put.iter().map(|x| x.min(v[1])).sum();
    let alive: Vec<usize> = (0..n).filter(|p| !out[*p]).collect();
    let paid = |p: usize| put[p].min(v[1]);
    let show = alive.len() > 1 && street == 3;
    // 「winnings」は、コールされずに戻った額を含むサイトと含まないサイトがあり、0 のままのサイトもある。
    // 勝った人だけを読み取り、額はポットから計算する。レーキは 5% (上限 3 ドル) とみなす
    let take = pot - if street > 0 { (pot * 0.05).min(3.0) } else { 0.0 };
    let give = |w: &[(usize, f32)]| -> Vec<f32> { let all: f32 = w.iter().map(|x| x.1).sum(); (0..n).map(|p| w.iter().find(|x| x.0 == p).map_or(0.0, |x| take * x.1 / all) - paid(p)).collect() };
    let mut net: Option<Vec<f32>> = None;
    let shown: Vec<usize> = alive.iter().copied().filter(|p| cards[*p] != 0).collect();
    if r.finish.len() == n && r.finish.iter().chain(&r.stacks).all(|x| x.is_finite()) { net = Some((0..n).map(|p| r.finish[p] - r.stacks[p]).collect()); }
    else if alive.len() == 1 { net = Some(give(&[(alive[0], 1.0)])); }
    else if show && alive.len() == 2 && shown.len() == 2 {
        let e: Vec<u32> = alive.iter().map(|p| evaluate(cards[*p] | board)).collect();
        net = Some(if e[0] == e[1] { give(&[(alive[0], 0.5), (alive[1], 0.5)]) } else { give(&[(alive[(e[1] > e[0]) as usize], 1.0)]) });
    } else if r.wins.len() == n && alive.iter().any(|p| r.wins[*p] > 0.0) {
        net = Some(give(&alive.iter().map(|&p| (p, r.wins[p])).filter(|x| x.1 > 0.0).collect::<Vec<_>>()));
    } else if show && shown.len() == 1 {
        // 負けた人は手を見せずに捨てるので、見せた 1 人が勝者
        net = Some(give(&[(shown[0], 1.0)]));
    } else { miss(5); }
    if show {
        for &p in &alive {
            add.push((p, at("showdowns")));
            if net.as_ref().is_some_and(|v| v[p] > 0.0) { add.push((p, at("sd_won"))); }
            if cards[p] == 0 { continue; }
            let bin = |x: f32| ((x * 10.0) as usize).min(9);
            if alive.len() == 2 {
                let name = match river { Some((q, true)) if q == p => "river_bet", Some((_, true)) => "river_call", None => "river_check", _ => continue };
                add.push((p, at(name) + bin(rank(cards[p], board))));
            }
            for s in 0..2 { if called[p][s] {
                add.push((p, at(["flop_call", "turn_call"][s]) + bin(rank(cards[p], boards[s + 1]))));
                add.push((p, at(["flop_kind", "turn_kind"][s]) + kind(cards[p], boards[s + 1])));
            } }
        }
    }
    let stake = [0.3, 0.6, 1.1, 2.1, 4.1, 6.1].iter().filter(|x| bb > **x).count();
    for p in 0..n {
        let row = t.entry(who[p]).or_insert_with(|| Row { n: [0; K], net: 0.0, sq: 0.0, name: if r.venue.is_empty() { names[p].to_string() } else { String::new() } });
        row.n[stake] += 1; row.n[at("hands")] += 1;
        if vol[p] { row.n[at("vpip")] += 1; }
        if raised[p] { row.n[at("pfr")] += 1; }
        if let Some(v) = &net { let x = (v[p] / bb) as f64; row.net += x; row.sq += x * x; row.n[at("counted")] += 1; }
    }
    for (p, i) in add { t.get_mut(&who[p]).unwrap().n[i] += 1; }
}

fn read(raw: &mut Raw, line: &str) {
    let Some((k, v)) = line.split_once(" = ") else { return };
    match k {
        "variant" => raw.variant = v.trim() == "'NT'",
        "blinds_or_straddles" => raw.blinds = nums(v),
        "antes" => raw.antes = nums(v),
        "starting_stacks" => raw.stacks = nums(v),
        "finishing_stacks" => raw.finish = nums(v),
        "winnings" => raw.wins = nums(v),
        "actions" => raw.actions = v.to_string(),
        "players" => raw.players = v.to_string(),
        "venue" => raw.venue = v.trim().to_string(),
        "seat_count" => raw.count = v.trim().parse().unwrap_or(0),
        _ => {}
    }
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let unzip = std::env::var("UNZIP_PATH").unwrap_or("unzip".into());
    let list = String::from_utf8(Command::new(&unzip).args(["-Z1", &a[1]]).output().unwrap().stdout).unwrap();
    let head = format!("data/{}/", a[3]);
    let mut dirs: Vec<String> = list.lines().filter(|l| l.starts_with(&head) && l.contains(".phh")).map(|l| l[..l.rfind('/').unwrap()].to_string()).collect();
    dirs.sort(); dirs.dedup();
    let (next, skip, done) = (AtomicUsize::new(0), std::array::from_fn::<AtomicUsize, 6, _>(|_| AtomicUsize::new(0)), AtomicUsize::new(0));
    let all: Mutex<Table> = Mutex::new(HashMap::new());
    std::thread::scope(|s| for _ in 0..a.get(4).and_then(|x| x.parse().ok()).unwrap_or(10) {
        s.spawn(|| while let Some(d) = dirs.get(next.fetch_add(1, Relaxed)) {
            let mut t: Table = HashMap::new();
            let mut ch = Command::new(&unzip).args(["-p", &a[1], &format!("{d}/*")]).stdout(Stdio::piped()).spawn().unwrap();
            let mut rd = BufReader::with_capacity(1 << 20, ch.stdout.take().unwrap());
            let (mut line, mut raw) = (String::new(), Raw::default());
            loop {
                line.clear();
                let end = rd.read_line(&mut line).unwrap_or(0) == 0;
                // 改行で終わらないファイルでは、次のファイルの先頭が同じ行につながる
                if let Some(i) = line.find("variant = ").filter(|i| *i > 0) { read(&mut raw, &line[..i]); line = line[i..].to_string(); }
                if end || line.starts_with("variant") {
                    if !raw.actions.is_empty() { hand(&raw, &mut t, &skip); done.fetch_add(1, Relaxed); }
                    if end { break; }
                    raw = Raw::default();
                }
                read(&mut raw, &line);
            }
            ch.wait().unwrap();
            let mut g = all.lock().unwrap();
            for (k, r) in t {
                let e = g.entry(k).or_insert_with(|| Row { n: [0; K], net: 0.0, sq: 0.0, name: r.name.clone() });
                e.n.iter_mut().zip(&r.n).for_each(|(a, b)| *a += b); e.net += r.net; e.sq += r.sq;
            }
        });
    });
    let g = all.into_inner().unwrap();
    let mut f = std::io::BufWriter::new(std::fs::File::create(&a[2]).unwrap());
    let cols: Vec<String> = ITEMS.iter().flat_map(|(n, c)| (0..*c).map(move |i| if *c > 1 { format!("{n}.{i}") } else { n.to_string() })).collect();
    let pl = a[3] == "pluribus";
    writeln!(f, "{}net,sq,{}", if pl { "name," } else { "" }, cols.join(",")).unwrap();
    for r in g.values().filter(|r| r.n[at("hands")] >= 30) {
        writeln!(f, "{}{:.2},{:.1},{}", if pl { format!("{},", r.name) } else { String::new() }, r.net, r.sq, r.n.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",")).unwrap();
    }
    println!("ハンド {}、人 {} (30 ハンド以上 {})。除外: 種類 {} 人数 {} ブラインド {} 名前 {} 書式 {}、収支不明 {}", done.load(Relaxed), g.len(), g.values().filter(|r| r.n[at("hands")] >= 30).count(), skip[0].load(Relaxed), skip[1].load(Relaxed), skip[2].load(Relaxed), skip[3].load(Relaxed), skip[4].load(Relaxed), skip[5].load(Relaxed));
}
