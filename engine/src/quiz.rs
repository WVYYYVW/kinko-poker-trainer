//! レッスンの確認問題。場面を毎回作り、正解はすべて計算で求める。
use crate::{cards::*, explain::*, game::*, icm::Icm, persona::*, play::Rng, preflop::*, tree::*};
use serde::Serialize;
use std::sync::OnceLock;

#[derive(Clone, Debug, Serialize)]
pub struct Quiz {
    pub question: String,
    /// 見出しとカード
    pub cards: Vec<(String, Vec<Card>)>,
    pub choices: Vec<String>,
    pub answer: usize,
    pub why: String,
}

pub const KINDS: [&str; 17] = [
    "showdown", "position", "potodds", "outs", "equity", "open", "defend", "combos", "breakeven", "advantage", "polar", "blocker", "noise", "pushfold", "icm",
    "exploit", "bluffcatch",
];

fn standard() -> &'static Preflop {
    static T: OnceLock<Preflop> = OnceLock::new();
    T.get_or_init(|| solve(&PreflopConfig::default(), 1000).expect("既定値は常に有効"))
}

fn short() -> &'static Preflop {
    static T: OnceLock<Preflop> = OnceLock::new();
    T.get_or_init(|| solve(&PreflopConfig { stack: 8.0, ante: 0.125, rake: 0.0, ..Default::default() }, 1000).expect("既定値は常に有効"))
}

fn deal(r: &mut Rng, n: usize) -> Vec<Card> {
    let mut v: Vec<Card> = vec![];
    while v.len() < n {
        let c = r.below(52) as Card;
        if !v.contains(&c) {
            v.push(c);
        }
    }
    v
}

/// 正解の割合と、よくある間違いを並べた選択肢。正解の位置で当てられないよう、正解より小さい選択肢の数を変える
fn percents(r: &mut Rng, correct: f32, others: &[f32]) -> (Vec<String>, usize) {
    let c = (correct * 100.0).round() as i32;
    let mut v = vec![c];
    let below = 1 + r.below(3); // 正解を含めた、正解以下の数
    let pool: Vec<i32> = others.iter().map(|x| (x * 100.0).round() as i32).chain([12, 24, 36].into_iter().flat_map(|d| [c - d, c + d])).collect();
    let add = |low: Option<bool>, until: usize, v: &mut Vec<i32>| {
        for &x in &pool {
            if v.len() < until && low.map_or(true, |l| (x < c) == l) && (1..=99).contains(&x) && v.iter().all(|y| (x - y).abs() >= 5) {
                v.push(x);
            }
        }
    };
    add(Some(true), below, &mut v);
    add(Some(false), 4, &mut v);
    add(None, 4, &mut v);
    v.sort_unstable();
    let a = v.iter().position(|x| *x == c).unwrap();
    (v.iter().map(|x| format!("約 {x}%")).collect(), a)
}

fn mask(c: &[Card]) -> u64 {
    c.iter().fold(0, |m, &c| m | 1 << c)
}

fn strs(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

fn class_cards(r: &mut Rng, c: usize) -> Vec<Card> {
    loop {
        let v = deal(r, 2);
        if class_of(v[0], v[1]) == c {
            return v;
        }
    }
}

/// 理論解のある形: ポット 10、リバー。相手は必ず勝つ手 (AA) か必ず負ける手 (QQ)、自分は KK
fn toy() -> &'static Game {
    static T: OnceLock<Game> = OnceLock::new();
    T.get_or_init(|| {
        let r = |v: &[&str]| -> Vec<f32> { (0..169).map(|c| v.contains(&class_name(c).as_str()) as u8 as f32).collect() };
        let z = |b: &[f32]| Sizes { bets: b.to_vec(), raises: vec![], allin: false };
        let cfg = TreeConfig {
            pot: 10.0,
            stack: 10.0,
            streets: std::array::from_fn(|_| [z(&[]), z(&[100.0])]),
            max_bets: 1,
            allin_threshold: 0.67,
            donk: true,
            aggressor: None,
            rake: 0.0,
            rake_cap: 0.0,
            icm: None,
            step: 0.0, start: None,
        };
        let mut g = Game::new([&r(&["KK"]), &r(&["AA", "QQ"])], &parse_cards("3c3d3h2c2d").unwrap(), &cfg).expect("固定の条件");
        (0..1000).for_each(|_| g.step());
        g
    })
}

fn btn_equity(open: &[f32], call: &[f32], b: &[Card]) -> Result<f32, String> {
    let cfg = TreeConfig { pot: 5.5, stack: 97.5, streets: Default::default(), max_bets: 1, allin_threshold: 0.67, donk: true, aggressor: None, rake: 0.0, rake_cap: 0.0, icm: None, step: 0.0, start: None };
    let i = Game::new([call, open], b, &cfg)?.query(&[])?;
    let (a, w) = i.hands[1].iter().fold((0.0, 0.0), |(a, w), h| (a + h.weight * h.matchups * h.equity, w + h.weight * h.matchups));
    Ok(a / w)
}

pub fn make(kind: &str, seed: u64) -> Result<Quiz, String> {
    let r = &mut Rng::new(seed);
    // 条件に合う場面が出るまで作り直す
    for _ in 0..5000 {
        if let Some(q) = attempt(kind, r)? {
            return Ok(q);
        }
    }
    Err("問題を作れませんでした".into())
}

fn attempt(kind: &str, r: &mut Rng) -> Result<Option<Quiz>, String> {
    let bet = |r: &mut Rng| {
        let pot = (r.below(12) + 4) as f32;
        let k = [1.0 / 3.0, 0.5, 2.0 / 3.0, 0.75, 1.0, 1.5][r.below(6)];
        (pot, ((pot * k * 2.0).round() / 2.0).max(1.0))
    };
    Ok(match kind {
        "showdown" => {
            let c = deal(r, 9);
            let b = mask(&c[4..]);
            let (x, y) = (evaluate(b | mask(&c[..2])), evaluate(b | mask(&c[2..4])));
            // 勝ち・負け・役の強さが偏らないよう、強い役の場面を選びやすくする
            if (x.max(y) >> 26) < 2 && r.below(5) > 0 {
                return Ok(None);
            }
            Some(Quiz {
                question: "勝つのはどちら?".into(),
                cards: vec![("ボード".into(), c[4..].to_vec()), ("A さん".into(), c[..2].to_vec()), ("B さん".into(), c[2..4].to_vec())],
                choices: strs(&["A さん", "B さん", "引き分け"]),
                answer: if x > y { 0 } else if y > x { 1 } else { 2 },
                why: format!(
                    "A さんは{}、B さんは{}。{}",
                    hand_name(x),
                    hand_name(y),
                    if x == y { "使う 5 枚の強さがまったく同じなので引き分けです。" } else if x >> 26 == y >> 26 { "役が同じなので、役の数字、次に残りのカードの数字で決まります。" } else { "役の強いほうが勝ちます。" }
                ),
            })
        }
        "position" => {
            let c = PreflopConfig::default();
            let (a, b) = (r.below(6), r.below(6));
            if a == b {
                return Ok(None);
            }
            let ip = c.in_position(a, b);
            Some(Quiz {
                question: format!("{} と {} の 2 人でフロップに進みました。後から行動できる (有利な) のは?", SEATS[a], SEATS[b]),
                cards: vec![],
                choices: vec![SEATS[a].into(), SEATS[b].into()],
                answer: !ip as usize,
                why: "フロップ以降は SB → BB → UTG → HJ → CO → BTN の順に行動します。順番が後の人ほど、相手の動きを見てから決められます。".into(),
            })
        }
        "potodds" => {
            let (p, b) = bet(r);
            let need = b / (p + 2.0 * b);
            let (choices, answer) = percents(r, need, &[b / (p + b), b / p, p / (p + b)]);
            Some(Quiz {
                question: format!("ポット {p}BB に、相手が {b}BB をベットしました。最後のベットだとして、コールで損をしないために必要な勝率は?"),
                cards: vec![],
                choices,
                answer,
                why: format!("コールする額 ÷ コール後のポット = {b} ÷ ({p} + {b} + {b}) = {:.1}%。自分のコール分も分母に入れるのがポイントです。", need * 100.0),
            })
        }
        "breakeven" => {
            let (p, b) = bet(r);
            let need = b / (p + b);
            let (choices, answer) = percents(r, need, &[b / (p + 2.0 * b), p / (p + b), b / p]);
            Some(Quiz {
                question: format!("ポット {p}BB に {b}BB のブラフを打ちます。コールされたら必ず負けるとして、相手が何 % 以上降りれば得になりますか?"),
                cards: vec![],
                choices,
                answer,
                why: format!("失う額 ÷ (失う額 + 得る額) = {b} ÷ ({b} + {p}) = {:.1}%。コールの必要勝率とは分母が違います。", need * 100.0),
            })
        }
        "polar" => {
            let (p, b) = bet(r);
            let f = b / (p + 2.0 * b);
            let (choices, answer) = percents(r, f, &[b / (p + b), 0.5, 0.05]);
            Some(Quiz {
                question: format!("リバーでポット {p}BB に {b}BB をベットします。相手はブラフにだけ勝てる手を持っています。均衡では、ベットする手のうちブラフは何 % ですか?"),
                cards: vec![],
                choices,
                answer,
                why: format!(
                    "相手の必要勝率 {b} ÷ ({p} + {b} + {b}) = {:.1}% とブラフの割合が同じになると、相手はコールしても降りても損得なしになります。ブラフがこれより多いと毎回コールされ、少ないと毎回降りられます。",
                    f * 100.0
                ),
            })
        }
        "outs" => {
            let c = deal(r, 7);
            let (h, o, b) = ([c[0], c[1]], [c[2], c[3]], &c[4..]);
            let (x, y) = (category(h, b), category(o, b));
            if !(9..=11).contains(&x) || y != 7 {
                return Ok(None);
            }
            let Some(e) = matchup(b, h, &vec![(o, 1.0)]) else { return Ok(None) };
            let (choices, answer) = percents(r, e, &[]);
            Some(Quiz {
                question: "このままリバーまで進んだら、あなたが勝つ割合は?".into(),
                cards: vec![("ボード".into(), b.to_vec()), ("あなた".into(), h.to_vec()), ("相手".into(), o.to_vec())],
                choices,
                answer,
                why: format!(
                    "正確には {:.1}% です。あなたは{}。逆転できるカード 1 枚につき、残り 2 枚で約 4%、残り 1 枚で約 2% と数えると、おおよその勝率が分かります。",
                    e * 100.0,
                    ["フラッシュドロー", "両面のストレートドロー (または同等)", "ガットショット"][x - 9]
                ),
            })
        }
        "equity" => {
            let l = ["AA", "KK", "QQ", "TT", "77", "22", "AKs", "AKo", "AQs", "AJo", "A5s", "KQs", "KTo", "QJs", "JTs", "98s", "76s", "72o"];
            let id = |s: &str| (0..169).find(|&c| class_name(c) == s).unwrap();
            let (a, b) = (id(l[r.below(l.len())]), id(l[r.below(l.len())]));
            if a == b {
                return Ok(None);
            }
            let e = equity(a, b);
            let (choices, answer) = percents(r, e, &[]);
            Some(Quiz {
                question: format!("プリフロップで全額を入れました。{} は {} に対して何 % 勝てますか?", class_name(a), class_name(b)),
                cards: vec![],
                choices,
                answer,
                why: format!("全ボードを数えると {:.1}% です。目安: 大きいペア対小さいペアは約 80%、ペア対 2 枚の高い札は約 50〜57%、高い札同士で片方が共通なら約 70% です。", e * 100.0),
            })
        }
        "open" | "pushfold" => {
            let push = kind == "pushfold";
            let p = if push { short() } else { standard() };
            let s = r.below(5);
            let h = r.below(169);
            let c = p.chart("rfi", s, s).ok_or("表がありません")?;
            let act = c.actions.len() - 1;
            let ev = c.ev[act * 169 + h];
            // どちらとも言えない手と、明らかなゴミ手は出さない
            let raise = r.below(2) == 1;
            if ev.abs() < 0.12 || (ev > 0.0) != raise || ev < -0.8 {
                return Ok(None);
            }
            Some(Quiz {
                question: if push {
                    if s == 0 {
                        format!("トーナメント、全員 8BB、アンティ 0.125BB。{} のあなたが最初に行動します。どうしますか?", SEATS[s])
                    } else {
                        format!("トーナメント、全員 8BB、アンティ 0.125BB。{} まで全員が降りました。どうしますか?", SEATS[s])
                    }
                } else {
                    if s == 0 {
                        format!("6 人のリングゲーム、100BB。{} のあなたが最初に行動します。どうしますか?", SEATS[s])
                    } else {
                        format!("6 人のリングゲーム、100BB。{} まで全員が降りました。どうしますか?", SEATS[s])
                    }
                },
                cards: vec![(format!("{} ({})", SEATS[s], class_name(h)), class_cards(r, h))],
                choices: strs(&["フォールド", if push { "オールイン" } else { "レイズ (オープン)" }]),
                answer: raise as usize,
                why: format!(
                    "降りた場合を 0 とすると、{}の EV は {ev:+.2}BB。この席では全体の約 {:.0}% のハンドで参加します。後ろに残る人が少ないほど広くなります。(本アプリの近似モデルでの計算)",
                    if push { "オールイン" } else { "レイズ" },
                    c.total(act) * 100.0
                ),
            })
        }
        "defend" => {
            let (x, y) = (r.below(4), if r.below(3) == 0 { 3 } else { 5 });
            if x >= y {
                return Ok(None);
            }
            let c = standard().chart("vs_open", y, x).ok_or("表がありません")?;
            let h = r.below(169);
            let ev: Vec<f32> = (0..3).map(|a| c.ev[a * 169 + h]).collect();
            let mut o = [0, 1, 2];
            o.sort_by(|&a, &b| ev[b].total_cmp(&ev[a]));
            let want = r.below(3);
            if o[0] != want || ev[o[0]] - ev[o[1]] < 0.2 || (want == 0 && ev[o[1]] < -1.2) {
                return Ok(None);
            }
            Some(Quiz {
                question: format!("{} が 2.5BB にオープンし、{} のあなたまで全員が降りました。どうしますか?", SEATS[x], SEATS[y]),
                cards: vec![(format!("{} ({})", SEATS[y], class_name(h)), class_cards(r, h))],
                choices: strs(&["フォールド", "コール", "3ベット"]),
                answer: want,
                why: format!(
                    "EV はフォールド 0、コール {:+.2}BB、3ベット {:+.2}BB。この場面全体ではコール {:.0}%、3ベット {:.0}% です。(本アプリの近似モデルでの計算)",
                    ev[1],
                    ev[2],
                    c.total(1) * 100.0,
                    c.total(2) * 100.0
                ),
            })
        }
        "combos" => {
            let c = deal(r, 5);
            let t = r.below(169);
            let (i, j) = (t / 13, t % 13);
            let seen: Vec<usize> = c.iter().map(|x| 12 - (x / 4) as usize).collect();
            // 見えているカードと関係のある手を選ぶ。スーテッド/オフスートは区別しない
            if i > j || !(seen.contains(&i) || seen.contains(&j)) {
                return Ok(None);
            }
            let used = mask(&c);
            let mut n = 0;
            for a in 0..52u8 {
                for b in 0..a {
                    let k = class_of(a, b);
                    n += (used & (1 << a | 1 << b) == 0 && (k == t || k == j * 13 + i)) as i32;
                }
            }
            let mut v = vec![n];
            for x in [if i == j { 6 } else { 16 }, 12, 9, 8, 6, 4, 3, 1] {
                if v.len() < 4 && !v.contains(&x) {
                    v.push(x);
                }
            }
            v.sort_unstable();
            let name = class_name(t).replace('s', "");
            Some(Quiz {
                question: format!("相手が {name} を持っている組み合わせは、何通り残っていますか?"),
                cards: vec![("あなた".into(), c[..2].to_vec()), ("ボード".into(), c[2..].to_vec())],
                answer: v.iter().position(|x| *x == n).unwrap(),
                choices: v.iter().map(|x| format!("{x} 通り")).collect(),
                why: format!(
                    "何も見えていなければ、{}。見えているカードを除いて数えると {n} 通りです。",
                    if i == j { "ペアは 6 通り" } else { "ペアでない手は 4 × 4 = 16 通り" }
                ),
            })
        }
        "advantage" => {
            let p = standard();
            let open = p.chart("rfi", 3, 3).ok_or("表がありません")?.action(1).to_vec();
            let call = p.chart("vs_open", 5, 3).ok_or("表がありません")?.action(1).to_vec();
            // 差の小さい組は出さない (呼び出し側が作り直す)
            let c = deal(r, 6);
            let (a, b) = (btn_equity(&open, &call, &c[..3])?, btn_equity(&open, &call, &c[3..])?);
            if (a - b).abs() < 0.02 {
                return Ok(None);
            }
            Some(Quiz {
                question: "BTN がオープンし、BB がコールしました。BTN のレンジ全体の勝率が高くなるのは、どちらのフロップですか?".into(),
                cards: vec![("ボード A".into(), c[..3].to_vec()), ("ボード B".into(), c[3..].to_vec())],
                choices: strs(&["ボード A", "ボード B"]),
                answer: (b > a) as usize,
                why: format!(
                    "BTN のレンジの勝率は、A で {:.1}%、B で {:.1}%。BTN は高いカードの強い手を多く持つので、A や K のあるボードで有利になりやすく、中くらいの数字が続くボードでは BB が追いつきます。(レンジは本アプリの近似モデル)",
                    a * 100.0,
                    b * 100.0
                ),
            })
        }
        "blocker" => {
            // 同じスートが 3 枚のリバー。相手がコールできる手 = フラッシュ以上とする
            let c = deal(r, 7);
            let b = &c[..5];
            let s = (0..4u8).find(|s| b.iter().filter(|x| *x % 4 == *s).count() == 3);
            let Some(s) = s else { return Ok(None) };
            let ranks: Vec<u8> = b.iter().map(|x| x / 4).collect();
            let pick = |skip: &[u8]| (0..13u8).rev().find(|x| !ranks.contains(x) && !skip.contains(x)).unwrap();
            let hi = pick(&[]);
            let low = pick(&[hi]);
            let other = (s + 1) % 4;
            let good = [hi * 4 + s, low * 4 + other];
            let bad = [hi * 4 + other, low * 4 + (s + 2) % 4];
            let range = standard().chart("vs_open", 5, 3).ok_or("表がありません")?.action(1);
            let count = |h: [Card; 2]| {
                let used = mask(b) | mask(&h);
                let mut n = 0.0;
                for x in 0..52u8 {
                    for y in 0..x {
                        if used & (1 << x | 1 << y) == 0 && category([x, y], b) <= 2 {
                            n += range[class_of(x, y)];
                        }
                    }
                }
                n
            };
            let (g, w) = (count(good), count(bad));
            if g >= w - 1.0 || category(good, b) != category(bad, b) {
                return Ok(None);
            }
            let first = r.below(2);
            let (a, z) = if first == 0 { (good, bad) } else { (bad, good) };
            Some(Quiz {
                question: "大きなブラフを打ちます。相手がフラッシュ以上でだけコールするなら、どちらの手で打つほうが成功しやすいですか?".into(),
                cards: vec![("ボード".into(), b.to_vec()), ("手 A".into(), a.to_vec()), ("手 B".into(), z.to_vec())],
                choices: strs(&["手 A", "手 B"]),
                answer: first,
                why: format!(
                    "相手 (BTN のオープンにコールした BB) が持てるフラッシュ以上の組み合わせは、手 {} なら約 {g:.0} 通り、もう一方なら約 {w:.0} 通り。必要なスートの高い札を自分が持つと、相手の強い手が減ります。",
                    ["A", "B"][first]
                ),
            })
        }
        "noise" => {
            let m = 0.1 + r.below(10) as f32 / 100.0;
            let clear = r.below(2) == 0;
            let gap = if clear { m * (2.0 + 3.0 * r.f()) } else { m * (0.1 + 0.5 * r.f()) };
            let e = 1.0 + 3.0 * r.f();
            let f = 0.6 + 0.35 * r.f();
            Some(Quiz {
                question: format!(
                    "計算結果は、チェック EV {e:.2} (頻度 {:.0}%)、ベット EV {:.2} (頻度 {:.0}%)。計算誤差の目安は {m:.2}BB です。どう読むのが正しいですか?",
                    f * 100.0,
                    e - gap,
                    100.0 - f * 100.0
                ),
                cards: vec![],
                choices: strs(&["チェックのほうがはっきり良い", "この結果だけでは優劣をつけられない"]),
                answer: !clear as usize,
                why: format!(
                    "EV の差は {gap:.2}BB で、誤差の目安 {m:.2}BB {}。頻度の大きさは理由になりません。まず EV の差が誤差より大きいかを見ます。",
                    if clear { "を大きく上回ります" } else { "より小さいので、偶然の範囲かもしれません" }
                ),
            })
        }
        "icm" => {
            let h = (8 + r.below(13)) as f32;
            let v = h + (2 + r.below(15)) as f32;
            let o = (3 + r.below(18)) as f32;
            let i = Icm { payouts: vec![0.65, 0.35], others: 0, other_stack: 0.0 };
            let (fold, win) = (i.equity(&[h - 1.0, v + 1.0, o])[0], i.equity(&[2.0 * h, v - h, o])[0]);
            let (need, chip) = (fold / win, (h - 1.0) / (2.0 * h));
            if need - chip < 0.05 {
                return Ok(None);
            }
            let (choices, answer) = percents(r, need, &[chip, 0.33]);
            Some(Quiz {
                question: format!(
                    "S&G の残り 3 人、賞金は 1 位 65%・2 位 35%。あなたは BB で {h}BB (うち 1BB は支払い済み)、SB の相手 ({v}BB) が全額を入れました。もう 1 人は {o}BB です。コールに必要な勝率は?"
                ),
                cards: vec![],
                choices,
                answer,
                why: format!(
                    "降りた時の賞金期待値 {:.1}%、勝った時 {:.1}%、負けたら 0% なので、必要勝率は {:.1}%。チップだけで考えた {:.1}% より高くなります。飛んだ時に失うものが、勝って増えるものより大きいからです。",
                    fold * 100.0,
                    win * 100.0,
                    need * 100.0,
                    chip * 100.0
                ),
            })
        }
        "exploit" | "bluffcatch" => {
            let p = &PERSONAS[1 + r.below(PERSONAS.len() - 1)];
            let (path, cards, side): (Vec<Step>, [Card; 2], _) =
                if kind == "exploit" { (vec![Step::Action(0)], [43, 42], true) } else { (vec![Step::Action(0), Step::Action(1)], [47, 46], false) };
            let ev = toy().exploit(&path, &p.traits, cards)?;
            let d = ev[1] - ev[0];
            if d.abs() < 0.4 {
                return Ok(None);
            }
            Some(if side {
                Quiz {
                    question: format!("リバー、ポット 10BB。相手は「{}」({})。あなたは相手に必ず負けている手で、10BB のブラフができます。均衡ではどちらでも同じですが、この相手には?", p.kind, p.about),
                    cards: vec![],
                    choices: strs(&["ブラフする", "あきらめてチェックする"]),
                    answer: (d < 0.0) as usize,
                    why: format!("この性格の打ち方を固定して計算すると、ブラフの EV は {:+.2}BB、チェックは {:+.2}BB。降りない相手にブラフは通らず、降りすぎる相手にはよく通ります。", ev[1], ev[0]),
                }
            } else {
                Quiz {
                    question: format!("リバー、ポット 10BB。相手は「{}」({})で、10BB をベットしました。あなたはブラフにだけ勝てる手です。均衡ではどちらでも同じですが、この相手には?", p.kind, p.about),
                    cards: vec![],
                    choices: strs(&["コールする", "降りる"]),
                    answer: (d < 0.0) as usize,
                    why: format!("この性格の打ち方を固定して計算すると、コールの EV は {:+.2}BB (降りると 0)。ブラフが多い相手には広くコールし、少ない相手には降ります。", d),
                }
            })
        }
        _ => return Err("その種類の問題はありません".into()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    #[ignore]
    fn print_distributions() {
        let p = standard();
        let open = p.chart("rfi", 3, 3).unwrap().action(1).to_vec();
        let call = p.chart("vs_open", 5, 3).unwrap().action(1).to_vec();
        let eq = |b: &[Card]| btn_equity(&open, &call, b).unwrap();
        for b in ["AhKd7c", "AhQd5c", "Ah8d3c", "KhTd4c", "Kh7d2c", "QhJd6c", "Jh7d4c", "Th9d8c", "8h7d6c", "7h6d5c", "6h5d4c", "5h4d2c", "9h9d4c", "3h3d2c"] {
            println!("BD {b} {:.3}", eq(&parse_cards(b).unwrap()));
        }
        let r = &mut Rng::new(5);
        let mut v: Vec<f32> = (0..60).map(|_| eq(&deal(r, 3))).collect();
        v.sort_by(f32::total_cmp);
        println!("Q {:.3} {:.3} {:.3} {:.3} {:.3}", v[0], v[15], v[30], v[45], v[59]);
        let i = Icm { payouts: vec![0.65, 0.35], others: 0, other_stack: 0.0 };
        for (h, w, o) in [(10.0, 20.0, 3.0), (10.0, 20.0, 10.0), (10.0, 12.0, 18.0), (15.0, 20.0, 5.0), (20.0, 25.0, 3.0)] {
            println!("ICM {h} {w} {o} {:.3}", i.equity(&[h - 1.0, w + 1.0, o])[0] / i.equity(&[2.0 * h, w - h, o])[0]);
        }
    }

    #[test]
    fn every_kind_makes_valid_questions() {
        let mut same = vec![];
        for k in KINDS {
            let n = if k == "advantage" { 12 } else { 60 };
            let mut answers = HashSet::new();
            for s in 0..n {
                let q = make(k, s * 7919 + 1).unwrap_or_else(|e| panic!("{k}: {e}"));
                assert!(q.answer < q.choices.len() && q.choices.len() >= 2, "{k}");
                assert_eq!(q.choices.iter().collect::<HashSet<_>>().len(), q.choices.len(), "{k} {:?}", q.choices);
                assert!(!q.why.contains("NaN") && !q.question.contains("NaN"));
                let all: Vec<Card> = q.cards.iter().flat_map(|c| c.1.clone()).collect();
                if k != "blocker" {
                    assert_eq!(all.iter().collect::<HashSet<_>>().len(), all.len());
                }
                answers.insert(q.answer);
            }
            if answers.len() < 2 {
                same.push(k);
            }
        }
        assert!(same.is_empty(), "答えが毎回同じ: {same:?}");
    }
}
