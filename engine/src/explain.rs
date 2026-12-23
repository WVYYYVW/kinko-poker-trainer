//! 局面の「根拠データ」を作る。
//!
//! 頻度は結果であって理由ではない。後付けの説明を防ぐため、よくある理由付けを仮説として
//! 数値で検証し、支持 / 否定 / 判断不能 を付けたうえで Claude などに渡せる文章にする。
use crate::{cards::*, game::*, preflop::*, tree::*};
use rayon::prelude::*;
use serde::Serialize;
use std::collections::BTreeMap;
use std::fmt::Write;

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Supported,
    Refuted,
    Unclear,
}

#[derive(Clone, Debug, Serialize)]
pub struct Check {
    pub claim: String,
    pub verdict: Verdict,
    pub detail: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Explain {
    pub checks: Vec<Check>,
    /// Claude に渡す全文
    pub prompt: String,
}

/// 局面の説明に使う、エンジンの外側の情報
#[derive(Clone, Debug, Default)]
pub struct Context {
    /// 形式・席・スタックなど (1 行 1 項目)
    pub setup: Vec<String>,
    /// ここまでのアクション
    pub history: Vec<String>,
    /// 計算誤差 (ポット比 %)
    pub accuracy: f32,
    pub icm: bool,
    pub rake: f32,
    pub rake_cap: f32,
    /// 実際に選んだアクション
    pub chosen: Option<usize>,
}

const RULES: &str = "あなたはポーカーの戦略コーチです。下のデータは、均衡計算ソフトが出した 1 局面の計算結果です。
なぜこの局面でそのアクションが良いのかを、学習者が次に活かせる言葉で日本語で解説してください。

## 守ってほしいこと
1. 理由には必ず下のデータの数値を添える。データにない数値やハンドの内訳を作らない。
2. 頻度は計算の「結果」であり理由ではない。「頻度が高いから良い」という説明はしない。
3. 「理由の検証」で【否定】の理由は、正しそうに聞こえても使わない。よくある誤解なら、なぜ成り立たないかを説明する。【判断不能】は断定せず「可能性」と書く。
4. EV の差が「差とみなせる目安」より小さいアクション同士に優劣をつけない。その場合は「どちらでも EV がほぼ同じ (無差別)」と説明し、混合頻度に無理な意味付けをしない。
5. 1 つのハンドだけでなくレンジ全体での役割 (勝率帯ごとの行動) から説明する。相関は因果とは限らないと意識する。
6. 「データから言える事実」「そこからの解釈」「推測」を区別して書く。
7. この結論が成り立つ前提 (相手が均衡どおりに打つ、使えるベットサイズが限られる、など) と、何が変われば結論が変わりうるかを述べる。
8. データだけでは理由が決められない場合は、そう書く。

## 書いてほしい形
- 結論 (1〜2 文)
- 主な理由 (2〜3 個、重要な順。それぞれに根拠の数値)
- 成り立たない理由付け (あれば)
- 似た局面で使える考え方と、その限界
- 自分で考えるための確認問題 1 つ
";

pub fn action_name(a: &Action) -> String {
    match a {
        Action::Fold => "フォールド".into(),
        Action::Check => "チェック".into(),
        Action::Call => "コール".into(),
        Action::Bet(x) => format!("ベット {x:.1}BB"),
        Action::Raise(x) => format!("レイズ (合計 {x:.1}BB)"),
        Action::AllIn(x) => format!("オールイン (合計 {x:.1}BB)"),
    }
}

pub fn cards_str(c: &[Card]) -> String {
    c.iter().map(|&c| card_str(c)).collect::<Vec<_>>().join(" ")
}

const STRENGTH: [&str; 14] = [
    "ストレートフラッシュ/フォーカード",
    "フルハウス",
    "フラッシュ",
    "ストレート",
    "セット/トリップス",
    "ツーペア",
    "オーバーペア",
    "トップペア",
    "それ以外のペア",
    "フラッシュドロー",
    "ストレートドロー (両面)",
    "ガットショット",
    "A ハイ",
    "役なし",
];

/// ボードに対する手の種類 (STRENGTH の番号)
pub fn category(h: [Card; 2], board: &[Card]) -> usize {
    let b = board.iter().fold(0u64, |m, &c| m | 1 << c);
    let all = b | 1 << h[0] | 1 << h[1];
    let v = evaluate(all);
    let improves = v > evaluate(b);
    if improves {
        match v >> 26 {
            7 | 8 => return 0,
            6 => return 1,
            5 => return 2,
            4 => return 3,
            _ => {}
        }
    }
    let rank = |c: Card| c / 4;
    let on = |r: u8| board.iter().filter(|&&c| rank(c) == r).count();
    let top = board.iter().map(|&c| rank(c)).max().unwrap_or(0);
    let (x, y) = (rank(h[0]), rank(h[1]));
    if x == y {
        return if on(x) > 0 { 4 } else if x > top { 6 } else { 8 };
    }
    if on(x) >= 2 || on(y) >= 2 {
        return 4;
    }
    if on(x) == 1 && on(y) == 1 {
        return 5;
    }
    let paired = if on(x) == 1 { Some(x) } else if on(y) == 1 { Some(y) } else { None };
    if let Some(r) = paired {
        return if r == top { 7 } else { 8 };
    }
    if board.len() < 5 {
        for s in 0..4 {
            let own = h.iter().filter(|c| **c % 4 == s).count();
            if own > 0 && own + board.iter().filter(|c| **c % 4 == s).count() == 4 {
                return 9;
            }
        }
        // 1 枚で (ボードだけではできない) ストレートになるランクの数
        let outs = (0..13u64)
            .filter(|r| {
                let c = 1u64 << (r * 4);
                let ranks = |m: u64| (0..13).fold(0u64, |a, i| if m >> (i * 4) & 15 != 0 { a | 1 << (i * 4 + i % 4) } else { a });
                let with = evaluate(ranks(all | c));
                with >> 26 == 4 && evaluate(ranks(b | c)) < with
            })
            .count();
        if outs >= 2 {
            return 10;
        }
        if outs == 1 {
            return 11;
        }
    }
    if x.max(y) == 12 { 12 } else { 13 }
}

type Weighted = Vec<([Card; 2], f32)>;

fn overlap(a: [Card; 2], b: [Card; 2]) -> bool {
    a.contains(&b[0]) || a.contains(&b[1])
}

/// 特定のハンドと相手レンジの勝率 (残りのボードを総当たり)
pub fn matchup(board: &[Card], hero: [Card; 2], opp: &Weighted) -> Option<f32> {
    let m = board.iter().chain(&hero).fold(0u64, |m, &c| m | 1 << c);
    let opp: Vec<(u64, f32)> = opp.iter().filter(|o| !overlap(hero, o.0) && o.1 > 0.0).map(|o| (1u64 << o.0[0] | 1 << o.0[1], o.1)).collect();
    if opp.is_empty() {
        return None;
    }
    let b = board.iter().fold(0u64, |m, &c| m | 1 << c);
    let free: Vec<u64> = (0..52).filter(|c| m >> c & 1 == 0).map(|c| 1u64 << c).collect();
    let runs: Vec<u64> = match board.len() {
        5 => vec![0],
        4 => free.clone(),
        _ => (0..free.len()).flat_map(|i| (0..i).map(move |j| (i, j))).map(|(i, j)| free[i] | free[j]).collect(),
    };
    let me = 1u64 << hero[0] | 1 << hero[1];
    let (w, t) = runs
        .par_iter()
        .map(|r| {
            let s = evaluate(b | r | me);
            opp.iter().filter(|o| o.0 & r == 0).fold((0.0f64, 0.0f64), |(w, t), o| {
                let v = evaluate(b | r | o.0);
                let k = if s > v { 1.0 } else if s == v { 0.5 } else { 0.0 };
                (w + k * o.1 as f64, t + o.1 as f64)
            })
        })
        .reduce(|| (0.0, 0.0), |a, b| (a.0 + b.0, a.1 + b.1));
    (t > 0.0).then(|| (w / t) as f32)
}

/// 手の種類ごとの割合を多い順に
fn breakdown(range: &Weighted, board: &[Card], hero: [Card; 2]) -> String {
    let mut m: BTreeMap<usize, f32> = BTreeMap::new();
    let mut total = 0.0;
    for (c, w) in range.iter().filter(|x| !overlap(x.0, hero)) {
        *m.entry(category(*c, board)).or_default() += w;
        total += w;
    }
    if total <= 1e-6 {
        return "該当なし".into();
    }
    let s: Vec<String> = m.iter().filter(|x| x.1 / total >= 0.01).map(|(k, w)| format!("{} {:.0}%", STRENGTH[*k], w / total * 100.0)).collect();
    s.join(" / ")
}

fn is_aggressive(a: &Action) -> bool {
    matches!(a, Action::Bet(_) | Action::Raise(_) | Action::AllIn(_))
}

fn pct(x: f32) -> String {
    format!("{:.1}%", x * 100.0)
}

/// 攻撃的アクションへの相手の反応
struct Response {
    fold: f32,
    call: f32,
    raise: f32,
    /// 同じ勝率帯の自分の他ハンドを持っていた場合のフォールド率
    fold_peers: f32,
    /// ハンドごとの相手フォールド率 (info の並び)
    fold_each: Vec<f32>,
    equity_called: Option<f32>,
    callers: Weighted,
    folders: Weighted,
}

fn check(v: &mut Vec<Check>, claim: &str, verdict: Verdict, detail: String) {
    v.push(Check { claim: claim.into(), verdict, detail });
}

/// 均衡がこれ以上の頻度で使う行動は、最善と優劣を付けない
pub const MIXED: f32 = 0.1;

/// このハンドの頻度と EV の食い違い。均衡なら使う行動の EV はすべて最善と等しく、0 になる。
/// めったに来ない分岐では、全体の計算誤差が小さくてもここが大きく残ることがある
pub fn residual(freq: &[f32], ev: &[f32]) -> f32 {
    let best = ev.iter().copied().fold(f32::MIN, f32::max);
    freq.iter().zip(ev).map(|(f, e)| f * (best - e)).sum()
}

/// 閾値から margin 以上離れていれば判定、近ければ判断不能
fn judge(x: f32, threshold: f32, margin: f32) -> Verdict {
    if x > threshold + margin {
        Verdict::Supported
    } else if x < threshold - margin {
        Verdict::Refuted
    } else {
        Verdict::Unclear
    }
}

/// ポストフロップの局面を説明する。info は path のノードの問い合わせ結果
pub fn postflop(game: &Game, path: &[Step], info: &NodeInfo, cards: [Card; 2], cx: &Context) -> Result<Explain, String> {
    if info.kind != "action" {
        return Err("判断の場面ではありません".into());
    }
    let (me, op) = (info.player, 1 - info.player);
    let hand = info.hands[me].iter().find(|h| h.cards == cards || h.cards == [cards[1], cards[0]]).ok_or("このハンドはレンジにありません")?;
    let na = info.actions.len();
    let to_call = info.stacks[me] - info.stacks[op];
    let facing = to_call > 0.01;
    let margin = (cx.accuracy / 100.0 * info.pot).max(0.02).max(residual(&hand.strategy, &hand.action_ev));
    let opp: Weighted = info.hands[op].iter().map(|h| (h.cards, h.weight)).collect();
    let range_eq = |p: usize| {
        let (a, b) = info.hands[p].iter().fold((0.0, 0.0), |(a, b), h| (a + h.weight * h.matchups * h.equity, b + h.weight * h.matchups));
        a / b.max(1e-9)
    };
    let strong = |p: usize| {
        let (a, b) = info.hands[p].iter().fold((0.0, 0.0), |(a, b), h| (a + if h.equity > 0.8 { h.weight * h.matchups } else { 0.0 }, b + h.weight * h.matchups));
        a / b.max(1e-9)
    };
    let best = (0..na).max_by(|&a, &b| hand.action_ev[a].total_cmp(&hand.action_ev[b])).unwrap();
    let best_ev = hand.action_ev[best];
    let near: Vec<usize> = (0..na).filter(|&a| best_ev - hand.action_ev[a] < margin || hand.strategy[a] >= MIXED).collect();

    // 相手の反応
    let mut responses: Vec<Option<Response>> = vec![];
    for (a, act) in info.actions.iter().enumerate() {
        if !is_aggressive(act) {
            responses.push(None);
            continue;
        }
        let mut p = path.to_vec();
        p.push(Step::Action(a));
        let n = game.query(&p)?;
        let vs = &n.hands[op];
        let split = |f: &dyn Fn(&HandInfo) -> f32| -> Weighted { vs.iter().map(|h| (h.cards, h.weight * f(h))).collect() };
        let fold_at = |c: [Card; 2]| {
            let (f, t) = vs.iter().filter(|h| !overlap(h.cards, c)).fold((0.0, 0.0), |(f, t), h| (f + h.weight * h.strategy[0], t + h.weight));
            if t > 0.0 { f / t } else { 0.0 }
        };
        let sum = |w: &Weighted| w.iter().filter(|x| !overlap(x.0, cards)).map(|x| x.1).sum::<f32>();
        let folders = split(&|h| h.strategy[0]);
        let callers = split(&|h| h.strategy[1]);
        let t = sum(&split(&|_| 1.0)).max(1e-9);
        let (fold, call) = (sum(&folders) / t, sum(&callers) / t);
        let fold_each: Vec<f32> = info.hands[me].iter().map(|h| fold_at(h.cards)).collect();
        let (mut s, mut w) = (0.0, 0.0);
        for (h, f) in info.hands[me].iter().zip(&fold_each) {
            if h.cards != hand.cards && (h.equity - hand.equity).abs() < 0.05 {
                s += h.weight * f;
                w += h.weight;
            }
        }
        responses.push(Some(Response {
            fold,
            call,
            raise: (1.0 - fold - call).max(0.0),
            fold_peers: if w > 0.0 { s / w } else { fold },
            fold_each,
            equity_called: matchup(&info.board, cards, &callers),
            callers,
            folders,
        }));
    }

    // ---- 理由の検証 ----
    let mut checks = vec![];
    let second = (0..na).filter(|&a| a != best).map(|a| hand.action_ev[a]).fold(f32::MIN, f32::max);
    if na > 1 {
        let gap = best_ev - second;
        let name = action_name(&info.actions[best]);
        if near.len() > 1 {
            let names: Vec<String> = near.iter().map(|&a| action_name(&info.actions[a])).collect();
            check(
                &mut checks,
                &format!("{name}が他の選択肢よりはっきり優れている"),
                Verdict::Unclear,
                if near.iter().all(|&a| best_ev - hand.action_ev[a] < margin) {
                    format!("{} の EV 差は目安 {margin:.2}BB 以内で、計算誤差と区別できない。実質どちらでもよい", names.join(" と "))
                } else {
                    format!("均衡は {} を混ぜて使う。混ぜる行動の EV は本来等しいので、表の差は計算の粗さが残ったものとみて優劣を付けない", names.join(" と "))
                },
            );
        } else {
            check(&mut checks, &format!("{name}が他の選択肢よりはっきり優れている"), Verdict::Supported, format!("次点との EV 差 {gap:.2}BB は目安 {margin:.2}BB を上回る"));
        }
    }
    if facing {
        let pay = to_call.min(info.stacks[me]);
        let win = info.pot + pay;
        let rake = (win * cx.rake).min(cx.rake_cap);
        let need = pay / (win - rake);
        let call = info.actions.iter().position(|a| *a == Action::Call).unwrap();
        check(
            &mut checks,
            "勝率がコールの必要勝率を満たしている (オッズが合う)",
            judge(hand.equity, need, 0.015),
            format!(
                "勝率 {} に対し必要勝率 {}{}。ただし後のストリートがある場合、勝率どおりに利益を実現できるとは限らない (コールの EV は {:+.2}BB)",
                pct(hand.equity),
                pct(need),
                if cx.icm { " (チップ計算。賞金を考えると実際はもっと必要)" } else { "" },
                hand.action_ev[call]
            ),
        );
        if info.board.len() < 5 && hand.equity > need + 0.015 && hand.action_ev[call] < -margin {
            check(&mut checks, "オッズが合うのでコールすべき", Verdict::Refuted, format!("勝率は足りるがコールの EV は {:+.2}BB。後のベットで勝率を実現しきれない", hand.action_ev[call]));
        }
    }
    // 最も有力な攻撃的アクションについて調べる
    let aggr = (0..na).filter(|&a| responses[a].is_some()).max_by(|&a, &b| hand.action_ev[a].total_cmp(&hand.action_ev[b]));
    if let Some(a) = aggr {
        let r = responses[a].as_ref().unwrap();
        let name = action_name(&info.actions[a]);
        let amount = match info.actions[a] {
            Action::Bet(x) | Action::Raise(x) | Action::AllIn(x) => x,
            _ => 0.0,
        };
        // 新たに出す額 = 合計額 - このストリートで既に出した額
        let already = info.street_bets[me];
        let risk = amount - already;
        // 降ろした時に得るのは、レーキを引かれた後のポット
        let rake = ((info.pot + to_call.max(0.0)) * cx.rake).min(cx.rake_cap);
        let need = risk / (risk + info.pot - rake);
        match r.equity_called {
            Some(e) => check(
                &mut checks,
                &format!("{name}はバリュー (コールしてくる手に勝っている)"),
                judge(e, 0.5, 0.02),
                format!("コールするレンジに対する勝率は {}。レンジ全体に対する勝率 {} との違いに注意", pct(e), pct(hand.equity)),
            ),
            None => check(&mut checks, &format!("{name}はバリュー"), Verdict::Refuted, "相手は均衡上ほぼコールしない".into()),
        }
        check(
            &mut checks,
            &format!("{name}はフォールドだけで利益が出る"),
            judge(r.fold, need, 0.015),
            format!(
                "相手のフォールド率 {}、損益分岐は {}{}",
                pct(r.fold),
                pct(need),
                if a != best && r.fold > need { format!("。それでも {} の EV のほうが高いので、これだけでは攻める理由にならない", action_name(&info.actions[best])) } else { String::new() }
            ),
        );
        // 相手に降ろした手がどれだけ勝率を持っていたか
        if info.board.len() < 5 && r.fold > 0.03 {
            if let Some(e) = matchup(&info.board, cards, &r.folders) {
                // 降ろした手が勝っていたなら「否定」ではなくブラフの成功
                let (claim, verdict) = if e < 0.5 {
                    (format!("{name}で、今は自分に勝っている手を降ろせる (ブラフとして働く)"), judge(1.0 - e, 0.5, 0.02))
                } else {
                    (format!("{name}で、逆転の目がある手を降ろせる (エクイティ否定)"), judge(1.0 - e, 0.25, 0.05))
                };
                check(&mut checks, &claim, verdict, format!("降りる手は平均 {} の勝率を持っていた", pct(1.0 - e)));
            }
        }
        let d = r.fold - r.fold_peers;
        check(
            &mut checks,
            "ブロッカーがフォールド率を上げている",
            if d.abs() < 0.015 { Verdict::Unclear } else if d > 0.0 { Verdict::Supported } else { Verdict::Refuted },
            format!("このハンドを持つ時のフォールド率 {}、勝率が近い自分の他ハンドでは {} (差 {:+.1} ポイント)", pct(r.fold), pct(r.fold_peers), d * 100.0),
        );
        // 個別例ではなくレンジ全体で、勝率帯を揃えたうえでブロッカーと攻撃頻度が連動するか
        if let Some((c, n)) = within_bin_correlation(info, me, &r.fold_each, &responses) {
            check(
                &mut checks,
                "レンジ全体でも、フォールドを増やすブロッカーを持つ手ほど攻めている",
                if n < 30 || c.abs() < 0.2 { Verdict::Unclear } else if c > 0.0 { Verdict::Supported } else { Verdict::Refuted },
                format!("勝率帯を揃えた相関係数 {c:+.2} ({n} 通り)。相関は因果を示すとは限らない"),
            );
        }
    }
    let (mine, theirs) = (range_eq(me), range_eq(op));
    check(&mut checks, "レンジ全体で自分が有利 (レンジアドバンテージ)", judge(mine, 0.5, 0.015), format!("レンジ勝率 自分 {} / 相手 {}", pct(mine), pct(theirs)));
    let (sm, st) = (strong(me), strong(op));
    check(&mut checks, "非常に強い手を自分のほうが多く持つ (ナッツアドバンテージ)", judge(sm - st, 0.0, 0.02), format!("勝率 80% 超の手の割合 自分 {} / 相手 {}", pct(sm), pct(st)));

    // ---- 文章化 ----
    let mut s = String::from(RULES);
    let _ = write!(s, "\n# 局面\n");
    for l in &cx.setup {
        let _ = writeln!(s, "- {l}");
    }
    let _ = writeln!(s, "- ボード: {}", cards_str(&info.board));
    let _ = writeln!(s, "- 自分のハンド: {} ({})", cards_str(&cards), STRENGTH[category(cards, &info.board)]);
    let _ = writeln!(s, "- 自分は{}、ポット {:.1}BB、残りスタック 自分 {:.1}BB / 相手 {:.1}BB", if me == 0 { "先に行動する側 (OOP)" } else { "後に行動する側 (IP)" }, info.pot, info.stacks[me], info.stacks[op]);
    if !cx.history.is_empty() {
        let _ = writeln!(s, "- 経過: {}", cx.history.join(" → "));
    }
    let _ = write!(s, "\n# このハンドの計算結果\n差とみなせる目安: {margin:.2}BB (戦略全体の計算誤差と、このハンドの頻度と EV の食い違いのうち、大きいほう。誤差の上限ではない)\n頻度が 10% 以上の行動どうしは、EV に差があっても優劣を付けない (均衡で混ぜる行動の EV は本来等しく、差は計算の粗さの表れ)\n\n| アクション | EV (BB) | 最善との差 | 頻度 |\n|---|---|---|---|\n");
    for a in 0..na {
        let _ = writeln!(s, "| {} | {:.2} | {:.2} | {} |", action_name(&info.actions[a]), hand.action_ev[a], hand.action_ev[a] - best_ev, pct(hand.strategy[a]));
    }
    let _ = writeln!(s, "\n(EV はこの時点でフォールドした場合を 0 とする{})", if cx.icm { "。賞金期待値を BB に換算した値" } else { "" });
    if let Some(c) = cx.chosen {
        let _ = writeln!(s, "学習者が選んだアクション: {}", action_name(&info.actions[c]));
    }
    let _ = write!(s, "\n# 理由の検証 (アプリが数値で判定)\n");
    write_checks(&mut s, &checks);
    let _ = write!(s, "\n# 相手のレンジ (この時点)\n{}\n", breakdown(&opp, &info.board, cards));
    let _ = write!(s, "\n# 攻めた場合の相手の反応 (このハンドを持っている前提)\n");
    let mut any = false;
    for (a, r) in responses.iter().enumerate() {
        if let Some(r) = r {
            any = true;
            let _ = writeln!(
                s,
                "- {}: フォールド {} / コール {} / レイズ {}{}\n  - コールする手: {}\n  - 降りる手: {}",
                action_name(&info.actions[a]),
                pct(r.fold),
                pct(r.call),
                pct(r.raise),
                r.equity_called.map_or(String::new(), |e| format!("。コールされた時の勝率 {}", pct(e))),
                breakdown(&r.callers, &info.board, cards),
                breakdown(&r.folders, &info.board, cards)
            );
        }
    }
    if !any {
        s.push_str("(選べる攻撃的アクションなし)\n");
    }
    // 勝率帯ごとの行動
    let _ = write!(s, "\n# 自分のレンジ全体の行動 (相手レンジに対する勝率帯ごと)\n| 勝率帯 | レンジ内の割合 |");
    info.actions.iter().for_each(|a| {
        let _ = write!(s, " {} |", action_name(a));
    });
    let _ = write!(s, "\n|---|---|{}\n", "---|".repeat(na));
    let total: f32 = info.hands[me].iter().map(|h| h.weight).sum();
    for b in 0..5 {
        let hs: Vec<&HandInfo> = info.hands[me].iter().filter(|h| bin(h.equity) == b).collect();
        let w: f32 = hs.iter().map(|h| h.weight).sum();
        if w <= total * 1e-4 {
            continue;
        }
        let _ = write!(s, "| {}〜{}%{} | {} |", b * 20, b * 20 + 20, if bin(hand.equity) == b { " (このハンド)" } else { "" }, pct(w / total));
        for a in 0..na {
            let _ = write!(s, " {} |", pct(hs.iter().map(|h| h.weight * h.strategy[a]).sum::<f32>() / w));
        }
        s.push('\n');
    }
    // 近いハンドとの比較
    let _ = write!(s, "\n# 比較用: 同じ種類、または勝率が近い自分の他のハンド\n| ハンド | 種類 | 勝率 | 最善アクション | 頻度 |\n|---|---|---|---|---|\n");
    let line = |h: &HandInfo| {
        let b = (0..na).max_by(|&a, &b| h.action_ev[a].total_cmp(&h.action_ev[b])).unwrap();
        let f: Vec<String> = (0..na).filter(|&a| h.strategy[a] > 0.01).map(|a| format!("{} {:.0}%", action_name(&info.actions[a]), h.strategy[a] * 100.0)).collect();
        format!("| {} | {} | {} | {} | {} |\n", cards_str(&h.cards), STRENGTH[category(h.cards, &info.board)], pct(h.equity), action_name(&info.actions[b]), f.join(", "))
    };
    s.push_str(&line(hand).replacen("| ", "| (このハンド) ", 1));
    let own = class_of(cards[0], cards[1]);
    let max = info.hands[me].iter().map(|h| h.weight).fold(0.0, f32::max);
    let mut seen: BTreeMap<usize, usize> = BTreeMap::new();
    let mut others: Vec<&HandInfo> = info.hands[me].iter().filter(|h| h.cards != hand.cards && h.weight > max * 0.1).collect();
    others.sort_by(|a, b| (a.equity - hand.equity).abs().total_cmp(&(b.equity - hand.equity).abs()));
    let mut left = 8;
    for h in others {
        let c = class_of(h.cards[0], h.cards[1]);
        let k = seen.entry(c).or_default();
        if left > 0 && *k < if c == own { 3 } else { 1 } {
            *k += 1;
            left -= 1;
            s.push_str(&line(h));
        }
    }
    s.push_str("\n# この計算の前提と限界\n- 両者がこの計算の均衡戦略どおりに打つ前提。均衡の表には相手の癖を反映していない。\n- 選べるベットサイズは上の表にあるものだけ。\n- ここまでのレンジは簡略化したプリフロップ計算、または入力されたレンジに基づく近似。\n- 個別ハンドの頻度は、EV が同じ範囲で計算上たまたま決まることがある。\n");
    Ok(Explain { checks, prompt: s })
}

/// 相手の性格に合わせる場合の節。プレイ中は渡さず、ハンド終了後の分析でだけ本文の後ろに足す
pub fn exploit_section(actions: &[Action], about: &str, ev: &[f32]) -> String {
    let mut s = String::new();
    let top = ev.iter().copied().fold(f32::MIN, f32::max);
    let _ = write!(s, "\n# この相手に合わせる場合\n相手の性格 (アプリが決めた設定。プレイ中の学習者には見えていなかった): {about}\n上の均衡の計算とは別物なので、必ず分けて説明する。学習者が知らなかった情報なので、「その場で気づけたはず」とは書かない。相手がこの癖で打ち続け、自分が以後それに最善に合わせる前提の EV:\n");
    for (a, x) in actions.iter().zip(ev) {
        let _ = writeln!(s, "- {}: {x:.2}BB (最善との差 {:.2})", action_name(a), x - top);
    }
    s.push_str("(このストリート開始時の相手レンジは均衡のものを使った近似。癖の読みが外れていれば、合わせた打ち方は逆に損をしうる)\n");
    s
}

fn bin(e: f32) -> usize {
    ((e * 5.0) as usize).min(4)
}

/// 勝率帯ごとの平均を引いたうえでの、フォールド率と攻撃頻度の相関
fn within_bin_correlation(info: &NodeInfo, me: usize, folds: &[f32], responses: &[Option<Response>]) -> Option<(f32, usize)> {
    let hs = &info.hands[me];
    let agg = |h: &HandInfo| h.strategy.iter().zip(responses).filter(|x| x.1.is_some()).map(|x| x.0).sum::<f32>();
    let (mut sxy, mut sxx, mut syy, mut n) = (0.0f64, 0.0f64, 0.0f64, 0);
    for b in 0..5 {
        let v: Vec<(f64, f64, f64)> = hs.iter().zip(folds).filter(|(h, _)| h.weight > 1e-4 && bin(h.equity) == b).map(|(h, f)| (h.weight as f64, *f as f64, agg(h) as f64)).collect();
        let w: f64 = v.iter().map(|x| x.0).sum();
        if v.len() < 3 {
            continue;
        }
        let mx = v.iter().map(|x| x.0 * x.1).sum::<f64>() / w;
        let my = v.iter().map(|x| x.0 * x.2).sum::<f64>() / w;
        for (w, x, y) in &v {
            sxy += w * (x - mx) * (y - my);
            sxx += w * (x - mx).powi(2);
            syy += w * (y - my).powi(2);
        }
        n += v.len();
    }
    (sxx > 1e-9 && syy > 1e-9).then(|| ((sxy / (sxx * syy).sqrt()) as f32, n))
}

fn write_checks(s: &mut String, checks: &[Check]) {
    for c in checks {
        let v = match c.verdict {
            Verdict::Supported => "支持",
            Verdict::Refuted => "否定",
            Verdict::Unclear => "判断不能",
        };
        let _ = writeln!(s, "- 【{v}】{} — {}", c.claim, c.detail);
    }
}

fn pre_name(a: &str, amount: f32) -> String {
    match a {
        "fold" => "フォールド".into(),
        "check" => "チェック".into(),
        "call" => "コール".into(),
        "limp" => "リンプ (BB と同額で参加)".into(),
        "raise" => format!("レイズ (合計 {amount:.1}BB)"),
        _ => format!("オールイン (合計 {amount:.1}BB)"),
    }
}

/// プリフロップの局面を説明する。opp は相手の現在のレンジ (オープン時は None)
pub fn preflop(p: &Preflop, chart: &Chart, cards: [Card; 2], opp: Option<&[f32]>, pot: f32, put: f32, cx: &Context) -> Explain {
    let h = class_of(cards[0], cards[1]);
    let na = chart.actions.len();
    let ev = |a: usize, c: usize| chart.ev[a * 169 + c];
    let fr = |a: usize, c: usize| chart.freq[a * 169 + c];
    let best = (0..na).max_by(|&a, &b| ev(a, h).total_cmp(&ev(b, h))).unwrap();
    // 簡略モデルなので、差とみなす幅は広めに取る
    let margin = (0.02 * pot).max(0.05);
    let name = |a: usize| pre_name(chart.actions[a], chart.amounts[a]);
    let mut checks = vec![];
    let near: Vec<String> = (0..na).filter(|&a| ev(best, h) - ev(a, h) < margin).map(name).collect();
    let claim = format!("{}が他の選択肢よりはっきり優れている", name(best));
    if near.len() > 1 {
        check(&mut checks, &claim, Verdict::Unclear, format!("{} の EV 差は目安 {margin:.2}BB 以内で、このモデルでは区別できない", near.join(" と ")));
    } else {
        let gap = (0..na).filter(|&a| a != best).map(|a| ev(best, h) - ev(a, h)).fold(f32::MAX, f32::min);
        check(&mut checks, &claim, Verdict::Supported, format!("次点との EV 差 {gap:.2}BB は目安 {margin:.2}BB を上回る"));
    }
    let versus = |w: &dyn Fn(usize) -> f32| {
        let (a, b) = (0..169).fold((0.0, 0.0), |(a, b), j| {
            let k = probability(h, j) * w(j);
            (a + k * equity(h, j), b + k)
        });
        if b > 1e-7 { Some((a / b, b)) } else { None }
    };
    let mut resp = String::new();
    if let (Some(r), Some(call)) = (opp, chart.actions.iter().position(|a| *a == "call")) {
        if let Some((e, _)) = versus(&|j| r[j]) {
            let pay = chart.amounts[call] - put;
            let win = pot + pay;
            let need = pay / (win - (win * cx.rake).min(cx.rake_cap));
            check(
                &mut checks,
                "勝率がコールの必要勝率を満たしている (オッズが合う)",
                judge(e, need, 0.015),
                format!("相手レンジに対する勝率 {}、必要勝率 {}。コールの EV は {:+.2}BB で、ポジションや打ちやすさの分だけ勝率どおりにならない", pct(e), pct(need), ev(call, h)),
            );
        }
    }
    if chart.actions.contains(&"limp") {
        let mut quiet = 1.0;
        for y in chart.seat + 1..6 {
            let Some(c) = p.chart("vs_limp", y, chart.seat) else { continue };
            let raise = c.actions.iter().position(|a| matches!(*a, "raise" | "allin"));
            let f: f32 = raise.map_or(0.0, |a| (0..169).map(|j| probability(h, j) * c.freq[a * 169 + j]).sum());
            quiet *= 1.0 - f;
            let _ = writeln!(resp, "- リンプに対し {}: レイズ {}", SEATS[y], pct(f));
        }
        check(&mut checks, "リンプすれば、たいてい 1BB のままフロップを見られる", judge(quiet, 0.5, 0.05), format!("後ろの誰もレイズしてこない確率 {}", pct(quiet)));
    }
    for a in 0..na {
        if !matches!(chart.actions[a], "raise" | "allin") {
            continue;
        }
        let risk = chart.amounts[a] - put;
        let need = risk / (risk + pot);
        let n = name(a);
        if chart.kind == "rfi" {
            let kind = if chart.actions[a] == "allin" { "vs_jam" } else { "vs_open" };
            let mut all = 1.0;
            for y in chart.seat + 1..6 {
                if let Some(c) = p.chart(kind, y, chart.seat) {
                    let f: f32 = (0..169).map(|j| probability(h, j) * c.freq[j]).sum();
                    all *= f;
                    let cont = versus(&|j| 1.0 - c.freq[j]).map_or(String::new(), |x| format!("、参加してくる手に対する勝率 {}", pct(x.0)));
                    let _ = writeln!(resp, "- {n} に対し {}: フォールド {}{cont}", SEATS[y], pct(f));
                }
            }
            check(&mut checks, &format!("{n}は全員が降りるだけで利益が出る"), judge(all, need, 0.02), format!("全員が降りる確率 {}、損益分岐 {}", pct(all), pct(need)));
        } else if let Some(r) = opp {
            let next = match chart.kind {
                "vs_limp" => "vs_iso",
                "vs_open" | "vs_iso" => "vs_3bet",
                "vs_3bet" => "vs_4bet",
                _ => "vs_5bet",
            };
            if let Some(c) = p.chart(next, chart.versus, chart.seat) {
                let t = versus(&|j| r[j]).map_or(1e-9, |x| x.1);
                let f = versus(&|j| r[j] * c.freq[j]).map_or(0.0, |x| x.1) / t;
                let e = versus(&|j| r[j] * c.freq[169 + j]).map(|x| x.0);
                let _ = writeln!(resp, "- {n} に対し {}: フォールド {}{}", SEATS[chart.versus], pct(f), e.map_or(String::new(), |e| format!("、コールする手に対する勝率 {}", pct(e))));
                check(&mut checks, &format!("{n}はフォールドだけで利益が出る"), judge(f, need, 0.02), format!("相手のフォールド率 {}、損益分岐 {}", pct(f), pct(need)));
                if let Some(e) = e {
                    check(&mut checks, &format!("{n}はバリュー (コールしてくる手に勝っている)"), judge(e, 0.5, 0.02), format!("コールする手に対する勝率 {}", pct(e)));
                }
            }
        }
    }
    let mut s = String::from(RULES);
    s.push_str("\n# 局面\n");
    cx.setup.iter().for_each(|l| {
        let _ = writeln!(s, "- {l}");
    });
    let _ = writeln!(s, "- プリフロップ、自分は {}、ハンド: {} ({})", SEATS[chart.seat], cards_str(&cards), class_name(h));
    let _ = writeln!(s, "- ポット {pot:.1}BB");
    if !cx.history.is_empty() {
        let _ = writeln!(s, "- 経過: {}", cx.history.join(" → "));
    }
    let _ = write!(s, "\n# このハンドの計算結果\n差とみなせる目安: {margin:.2}BB\n\n| アクション | EV (BB) | 最善との差 | 頻度 | この席のレンジ全体での頻度 |\n|---|---|---|---|---|\n");
    for a in 0..na {
        let _ = writeln!(s, "| {} | {:.2} | {:.2} | {} | {} |", name(a), ev(a, h), ev(a, h) - ev(best, h), pct(fr(a, h)), pct(chart.total(a)));
    }
    let _ = writeln!(s, "\n(EV はフォールドを 0 とする{})", if cx.icm { "。賞金期待値を BB に換算した値" } else { "" });
    if let Some(c) = cx.chosen {
        let _ = writeln!(s, "学習者が選んだアクション: {}", name(c));
    }
    s.push_str("\n# 理由の検証 (アプリが数値で判定)\n");
    write_checks(&mut s, &checks);
    if !resp.is_empty() {
        let _ = write!(s, "\n# 攻めた場合の相手の反応\n{resp}");
    }
    s.push_str("\n# 比較用: レンジ表で隣り合うハンド\n| ハンド | 最善アクション | 最善の EV | 頻度 |\n|---|---|---|---|\n");
    let (r, k) = (h as i32 / 13, h as i32 % 13);
    for (dr, dk) in [(0, 0), (0, -1), (0, 1), (-1, 0), (1, 0), (1, 1), (-1, -1)] {
        let (x, y) = (r + dr, k + dk);
        if (0..13).contains(&x) && (0..13).contains(&y) {
            let c = (x * 13 + y) as usize;
            let b = (0..na).max_by(|&a, &b| ev(a, c).total_cmp(&ev(b, c))).unwrap();
            let f: Vec<String> = (0..na).filter(|&a| fr(a, c) > 0.01).map(|a| format!("{} {:.0}%", name(a), fr(a, c) * 100.0)).collect();
            let _ = writeln!(s, "| {}{} | {} | {:.2} | {} |", class_name(c), if c == h { " (このハンド)" } else { "" }, name(b), ev(b, c), f.join(", "));
        }
    }
    s.push_str("\n# この計算の前提と限界\n- プリフロップは簡略モデルの近似解。参加者は最大 2 人とし、フロップ以降の価値は「勝率 + ポジションやハンドの強さ・打ちやすさの補正」で見積もっている。補正は、代表的な局面のフロップ以降を解いた結果に当てはめた式。\n- そのため境界付近のハンドの判断や細かい頻度は信頼しすぎないこと。\n- 相手が計算どおりに打つ前提で、実際の相手の癖は反映していない。\n");
    Explain { checks, prompt: s }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cat(h: &str, b: &str) -> &'static str {
        let h = parse_cards(h).unwrap();
        STRENGTH[category([h[0], h[1]], &parse_cards(b).unwrap())]
    }

    #[test]
    fn hand_categories() {
        for (h, b, want) in [
            ("AhAd", "Kc7d2s", "オーバーペア"),
            ("AhKd", "Kc7d2s", "トップペア"),
            ("7h6d", "Kc7d2s", "それ以外のペア"),
            ("QhQd", "Kc7d2s", "それ以外のペア"),
            ("7h7s", "Kc7d2s", "セット/トリップス"),
            ("Kh7s", "Kc7d2s", "ツーペア"),
            ("AhQh", "Kh7h2s", "フラッシュドロー"),
            ("9h8d", "Tc7d2s", "ストレートドロー (両面)"),
            ("9h8d", "Qc7dTs", "ストレートドロー (両面)"),
            ("QhJd", "Ac9d8s", "ガットショット"),
            ("Ah3d", "KcTd7s", "A ハイ"),
            ("5h4d", "KcTd8s", "役なし"),
            ("AhQh", "Kh7h2h", "フラッシュ"),
            ("Ah3d", "KcKdKsKh2c", "ストレートフラッシュ/フォーカード"),
            ("5h3d", "AcKdQsJhTc", "役なし"),
            ("QhJd", "KcKd2s3s4h", "役なし"),
        ] {
            assert_eq!(cat(h, b), want, "{h} on {b}");
        }
    }

    fn river(ip: &[&str]) -> Game {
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
            step: 0.0,
        };
        let mut g = Game::new([&r(&["KK"]), &r(ip)], &parse_cards("3c3d3h2c2d").unwrap(), &cfg).unwrap();
        (0..1000).for_each(|_| g.step());
        g
    }

    fn find<'a>(e: &'a Explain, s: &str) -> &'a Check {
        e.checks.iter().find(|c| c.claim.contains(s)).unwrap_or_else(|| panic!("{s}: {:#?}", e.checks))
    }

    /// 答えが分かっている局面で、理由の判定が正しいこと
    #[test]
    fn reasons_are_judged_correctly() {
        let g = river(&["AA", "QQ"]);
        let cx = Context { accuracy: 0.1, ..Default::default() };
        let path = [Step::Action(0)];
        let info = g.query(&path).unwrap();
        // AA: 完全なバリュー。フォールドは不要
        let aa = postflop(&g, &path, &info, [51, 50], &cx).unwrap();
        assert_eq!(find(&aa, "バリュー").verdict, Verdict::Supported);
        assert_eq!(find(&aa, "はっきり優れている").verdict, Verdict::Supported);
        // QQ: ブラフ。バリューではなく、ベットとチェックは無差別
        let qq = postflop(&g, &path, &info, [43, 42], &cx).unwrap();
        assert_eq!(find(&qq, "バリュー").verdict, Verdict::Refuted);
        assert_eq!(find(&qq, "はっきり優れている").verdict, Verdict::Unclear);
        // KK: ブラフキャッチャー。勝率 = 必要勝率で判断不能
        let path = [Step::Action(0), Step::Action(1)];
        let info = g.query(&path).unwrap();
        let kk = postflop(&g, &path, &info, [47, 46], &cx).unwrap();
        assert_eq!(find(&kk, "オッズが合う").verdict, Verdict::Unclear);
        assert!(kk.prompt.contains("33.3%"), "{}", kk.prompt);
        // 相手がブラフを持てないなら、オッズは合わない
        let g = river(&["AA"]);
        let info = g.query(&path).unwrap();
        let kk = postflop(&g, &path, &info, [47, 46], &cx).unwrap();
        assert_eq!(find(&kk, "オッズが合う").verdict, Verdict::Refuted);
    }

    #[test]
    fn matchup_agrees_with_solver_equity() {
        let r = vec![1.0; 169];
        let cfg = TreeConfig { pot: 5.0, stack: 20.0, streets: Default::default(), max_bets: 1, allin_threshold: 0.67, donk: true, aggressor: None, rake: 0.0, rake_cap: 0.0, icm: None, step: 0.0 };
        let g = Game::new([&r, &r], &parse_cards("Kh7h2c5d").unwrap(), &cfg).unwrap();
        let i = g.query(&[]).unwrap();
        let opp: Weighted = i.hands[1].iter().map(|h| (h.cards, h.weight)).collect();
        for h in i.hands[0].iter().step_by(97) {
            assert!((matchup(&i.board, h.cards, &opp).unwrap() - h.equity).abs() < 1e-3);
        }
    }

    /// 均衡で混ぜる行動の EV が揃っていなければ、その分だけ差を信用しない
    #[test]
    fn residual_measures_disagreement() {
        assert_eq!(residual(&[1.0, 0.0], &[2.0, -3.0]), 0.0);
        assert!((residual(&[0.79, 0.0, 0.21], &[0.0, -6.92, -3.45]) - 0.7245).abs() < 1e-4);
    }
}
