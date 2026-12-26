//! 3 人以上のポットを解いた答え。相手の打ち方、採点、理由の説明に使う。
use crate::cards::*;
use crate::explain::*;
use crate::game::{HandInfo, Hands, NodeInfo};
use crate::many::{Act, Many, Scene};
use crate::tree::Action;
use std::fmt::Write;

pub struct Crowd {
    many: Many,
    /// 計算の中の並び (動く順) → 席
    pub seats: Vec<usize>,
    /// 計算誤差の目安 (ポット比 %)
    pub accuracy: f32,
    ranks: Vec<Vec<f32>>,
}

/// 額に関する、判断の材料 (BB)
#[derive(Clone, Copy, Debug)]
pub struct Money {
    pub pot: f32,
    /// コールで追加する額と、コールして勝った時に受け取れるポット (自分の額も含む。足りない分の別ポットは除く)
    pub call: f32,
    pub win: f32,
    /// このストリートで出した額と、残り
    pub already: f32,
    pub left: f32,
}

/// 攻めた後 (またはチェックやコールの後) の、後ろの人の応じ方。前の人が全員降りた (チェックした) 場合
struct Next {
    seat: usize,
    acts: Vec<Act>,
    mix: Vec<f32>,
    /// この人の番まで回ってくる割合
    chance: f32,
    callers: Weighted,
    folders: Weighted,
    called: Option<f32>,
}

fn action(a: &Act) -> Action {
    match a.0 {
        "fold" => Action::Fold,
        "check" => Action::Check,
        "call" => Action::Call,
        "bet" => Action::Bet(a.1),
        "raise" => Action::Raise(a.1),
        _ => Action::AllIn(a.1),
    }
}

impl Crowd {
    /// 先に finish を呼んでおく
    pub fn new(many: Many, seats: Vec<usize>, accuracy: f32) -> Crowd {
        let ranks = many.ranks();
        Crowd { many, seats, accuracy, ranks }
    }

    pub fn scene(&self, path: &[usize]) -> Option<Scene> {
        self.many.scene(path)
    }

    /// 行動をたどった後の、席ごとの手と重み (降りた人は空)
    pub fn ranges(&self, path: &[usize]) -> Option<Vec<(usize, Hands)>> {
        Some(self.seats.iter().copied().zip(self.many.reach(path)?).collect())
    }

    /// 今のボードでの、手の強さの順位
    pub fn rank(&self, side: usize, hand: usize) -> f32 {
        self.ranks[side][hand]
    }

    /// 2 人の局面と同じ形にまとめる。0 = 動く人、1 = 主な相手 (席 versus)。勝率は、残っている全員に勝つ割合
    pub fn info(&self, sc: &Scene, versus: usize, m: &Money, foe_left: f32) -> NodeInfo {
        let reach: Vec<Vec<f32>> = sc.ranges.iter().map(|r| r.iter().map(|x| x.1).collect()).collect();
        let eq = self.many.equity(&reach);
        let v = self.seats.iter().position(|s| *s == versus).unwrap_or(0);
        let one = |side: usize, k: usize, cards: [Card; 2], weight: f32| HandInfo {
            cards,
            weight,
            matchups: 1.0,
            ev: 0.0,
            equity: eq[side].get(k).copied().unwrap_or(0.0),
            strength: self.ranks[side][k],
            strategy: vec![],
            action_ev: vec![],
        };
        let mine = sc
            .hands
            .iter()
            .enumerate()
            .map(|(k, h)| HandInfo { ev: h.2.iter().zip(&h.3).map(|(s, e)| s * e).sum(), strategy: h.2.clone(), action_ev: h.3.clone(), ..one(sc.who, k, h.0, h.1) })
            .collect();
        NodeInfo {
            kind: "action",
            board: self.many.board.clone(),
            pot: m.pot,
            stacks: [m.left, foe_left],
            street_bets: [m.already, 0.0],
            player: 0,
            actions: sc.acts.iter().map(action).collect(),
            deals: vec![],
            hands: [mine, sc.ranges[v].iter().enumerate().map(|(k, h)| one(v, k, h.0, h.1)).collect()],
        }
    }

    /// 行動 a の後の、後ろの人の応じ方を順に
    fn after(&self, path: &[usize], a: usize, me: usize, cards: [Card; 2]) -> Vec<Next> {
        let mut p = path.to_vec();
        p.push(a);
        let mut chance = 1.0;
        let mut out = vec![];
        while let Some(sc) = self.scene(&p).filter(|s| s.who != me) {
            let live: Vec<_> = sc.hands.iter().filter(|h| !overlap(h.0, cards)).collect();
            let total = live.iter().map(|h| h.1).sum::<f32>().max(1e-9);
            let mix: Vec<f32> = (0..sc.acts.len()).map(|a| live.iter().map(|h| h.1 * h.2[a]).sum::<f32>() / total).collect();
            let take = |f: &dyn Fn(&[f32]) -> f32| -> Weighted { live.iter().map(|h| (h.0, h.1 * f(&h.2))).collect() };
            let facing = sc.acts[0].0 == "fold";
            let (callers, folders) = if facing { (take(&|s| s[1]), take(&|s| s[0])) } else { (vec![], vec![]) };
            let called = if facing { matchup(&self.many.board, cards, &callers) } else { None };
            let first = mix[0];
            out.push(Next { seat: self.seats[sc.who], acts: sc.acts, mix, chance, callers, folders, called });
            chance *= first;
            p.push(0);
        }
        out
    }

    /// 局面を説明する。versus = 主な相手の席、name = 席の呼び名
    pub fn explain(&self, path: &[usize], sc: &Scene, info: &NodeInfo, cards: [Card; 2], versus: usize, m: &Money, name: &dyn Fn(usize) -> &'static str, cx: &Context) -> Result<Explain, String> {
        let hand = info.hands[0].iter().find(|h| h.cards == cards || h.cards == [cards[1], cards[0]]).ok_or("このハンドはレンジにありません")?;
        let board = &info.board;
        let na = info.actions.len();
        let rivals: Vec<usize> = (0..self.seats.len()).filter(|&s| s != sc.who && !sc.ranges[s].is_empty()).collect();
        let players = rivals.len() + 1;
        let margin = (cx.accuracy / 100.0 * info.pot).max(0.02).max(residual(&hand.strategy, &hand.action_ev));
        let mut checks = vec![];
        clear_best(&mut checks, &info.actions, hand, margin);

        let rake = |pot: f32| (pot * cx.rake).min(cx.rake_cap);
        if m.call > 0.01 {
            let need = m.call / (m.win - rake(m.win));
            let call = info.actions.iter().position(|a| *a == Action::Call).unwrap();
            check(
                &mut checks,
                ("odds", Some(call), &[hand.equity, need, hand.action_ev[call]]),
                "勝率がコールの必要勝率を満たしている (オッズが合う)",
                judge(hand.equity, need, 0.015),
                format!(
                    "残っている {} 人全員に勝つ割合 {} に対し必要勝率 {}{}。後ろの人の行動や先のベットがあるので、勝率どおりに利益を実現できるとは限らない。コールの EV は {:+.2}BB",
                    rivals.len(),
                    pct(hand.equity),
                    pct(need),
                    if cx.icm { " (チップ計算。賞金を考えると実際はもっと必要)" } else { "" },
                    hand.action_ev[call]
                ),
            );
            if hand.equity > need + 0.015 && hand.action_ev[call] < -margin {
                check(&mut checks, ("odds_trap", Some(call), &[hand.action_ev[call]]), "オッズが合うのでコールすべき", Verdict::Refuted, format!("勝率は足りるがコールの EV は {:+.2}BB。後ろの人の行動や先のベットで、勝率を実現しきれない", hand.action_ev[call]));
            }
        }

        let next: Vec<Vec<Next>> = (0..na).map(|a| if info.actions[a] == Action::Fold { vec![] } else { self.after(path, a, sc.who, cards) }).collect();
        let pushes = |a: usize| is_aggressive(&info.actions[a]) && !next[a].is_empty();
        let need_of = |a: usize| {
            let risk = label(&info.actions[a]).1 - m.already;
            risk / (risk + info.pot - rake(info.pot + m.call))
        };
        // 誰か 1 人がコールした時の勝率。コールしやすい人ほど重く数える
        let called = |a: usize| {
            let (x, w) = next[a].iter().filter_map(|n| n.called.map(|e| (e, n.chance * n.mix[1]))).fold((0.0, 0.0), |(x, w), (e, k)| (x + e * k, w + k));
            (w > 0.005).then(|| x / w)
        };
        let all_fold = |a: usize| next[a].iter().map(|n| n.mix[0]).product::<f32>();
        let aggr = (0..na).filter(|&a| pushes(a)).max_by(|&a, &b| hand.action_ev[a].total_cmp(&hand.action_ev[b]));
        let own = cx.chosen.filter(|&a| Some(a) != aggr && a < na && pushes(a));
        for a in aggr.into_iter().chain(own) {
            let n = action_name(&info.actions[a]);
            match called(a) {
                Some(e) => check(
                    &mut checks,
                    ("value", Some(a), &[e, hand.equity]),
                    &format!("{n}はバリュー (コールしてくる手に勝っている)"),
                    judge(e, 0.5, 0.02),
                    format!("誰か 1 人がコールした時の、その手に対する勝率は {}。全員に勝つ割合 {} との違いに注意", pct(e), pct(hand.equity)),
                ),
                None => check(&mut checks, ("value_none", Some(a), &[]), &format!("{n}はバリュー"), Verdict::Refuted, "計算上、ほぼ誰もコールしない".into()),
            }
            let (all, need) = (all_fold(a), need_of(a));
            check(
                &mut checks,
                ("all_fold", Some(a), &[all, need]),
                &format!("{n}は全員が降りるだけで利益が出る"),
                judge(all, need, 0.015),
                format!("全員が降りる割合 {} ({})、損益分岐は {}", pct(all), next[a].iter().map(|x| format!("{} {}", name(x.seat), pct(x.mix[0]))).collect::<Vec<_>>().join(" × "), pct(need)),
            );
        }
        let (a, b) = info.hands[0].iter().fold((0.0, 0.0), |(a, b), h| (a + h.weight * h.equity, b + h.weight));
        let (mine, fair) = (a / b.max(1e-9), 1.0 / players as f32);
        check(&mut checks, ("range_many", None, &[mine, fair]), "レンジ全体で自分が有利", judge(mine, fair, 0.015), format!("{players} 人が残っているので、互角なら 1 人 {}。自分のレンジが全員に勝つ割合は {}", pct(fair), pct(mine)));

        // ---- 画面に出す材料 ----
        let replies: Vec<Reply> = (0..na)
            .flat_map(|a| {
                let push = pushes(a);
                let need = need_of(a);
                next[a].iter().enumerate().map(move |(i, n)| Reply {
                    action: a,
                    seat: Some(n.seat),
                    mix: n.acts.iter().zip(&n.mix).map(|(x, p)| (x.0, if x.0 == "call" { 0.0 } else { x.1 }, *p)).collect(),
                    need: (push && i == 0).then_some(need),
                    called: n.called.filter(|_| push),
                    callers: if push { parts(&n.callers, board, cards) } else { vec![] },
                    folders: if push { parts(&n.folders, board, cards) } else { vec![] },
                }).collect::<Vec<_>>()
            })
            .collect();
        let foe: Weighted = info.hands[1].iter().map(|h| (h.cards, h.weight)).collect();
        let [kinds, bands] = overview(info, Some(cards));
        let facts = Facts {
            kind: Some(STRENGTH[category(cards, board)]),
            equity: Some(hand.equity),
            margin,
            foe: by_weight(&info.hands[1]),
            foe_parts: parts(&foe, board, cards),
            kinds,
            bands,
            replies,
            evs: (0..na).flat_map(|a| by_class(&info.hands[0], |h| h.action_ev[a])).collect(),
            eqs: by_class(&info.hands[0], |h| h.equity),
            rivals: rivals.iter().map(|&s| self.seats[s]).collect(),
            party: false,
        };

        // ---- 文章化 ----
        let mut s = String::from(RULES);
        let _ = write!(s, "9. {players} 人が残るポットの計算では、均衡は 1 つに決まらず、2 人の時のような「この打ち方なら損をしない」という保証もない。「この計算では」と前置きし、2 人の時ほど強く言い切らない。\n\n# 局面\n");
        for l in &cx.setup {
            let _ = writeln!(s, "- {l}");
        }
        let _ = writeln!(s, "- ボード: {}", cards_str(board));
        let _ = writeln!(s, "- 自分のハンド: {} ({})", cards_str(&cards), STRENGTH[category(cards, board)]);
        let _ = writeln!(s, "- 残っている相手: {} (フロップ以降に動く順は {})。ポット {:.1}BB、自分の残り {:.1}BB", rivals.iter().map(|&s| name(self.seats[s])).collect::<Vec<_>>().join("、"), self.seats.iter().map(|&s| name(s)).collect::<Vec<_>>().join(" → "), info.pot, m.left);
        if !cx.history.is_empty() {
            let _ = writeln!(s, "- 経過: {}", cx.history.join(" → "));
        }
        write_table(&mut s, &info.actions, hand, margin, cx);
        let _ = write!(s, "\n# 理由の検証 (アプリが数値で判定)\n");
        write_checks(&mut s, &checks);
        let _ = write!(s, "\n# 相手のレンジ (この時点)\n");
        for &r in &rivals {
            let w: Weighted = sc.ranges[r].iter().copied().collect();
            let _ = writeln!(s, "- {}{}: {}", name(self.seats[r]), if self.seats[r] == versus { " (主な相手)" } else { "" }, breakdown(&w, board, cards));
        }
        let _ = write!(s, "\n# 攻めた場合の相手の反応 (このハンドを持っている前提。前の人が全員降りた時の割合)\n");
        let mut any = false;
        for a in (0..na).filter(|&a| pushes(a)) {
            any = true;
            let _ = writeln!(s, "- {}: 全員が降りる割合 {}", action_name(&info.actions[a]), pct(all_fold(a)));
            for n in &next[a] {
                let list: Vec<String> = n.acts.iter().zip(&n.mix).map(|(x, p)| format!("{} {}", action_name(&action(x)), pct(*p))).collect();
                let _ = writeln!(s, "  - {}: {}{}\n    - コールする手: {}\n    - 降りる手: {}", name(n.seat), list.join(" / "), n.called.map_or(String::new(), |e| format!("。コールされた時の勝率 {}", pct(e))), breakdown(&n.callers, board, cards), breakdown(&n.folders, board, cards));
            }
        }
        if !any {
            s.push_str("(選べる攻撃的アクションなし)\n");
        }
        write_range(&mut s, info, 0, hand, cards, &format!("残っている {} 人全員に勝つ割合の帯ごと", rivals.len()));
        s.push_str("\n# この計算の前提と限界\n- 全員がこの計算の戦略どおりに打つ前提。相手の癖は反映していない。\n- 3 人以上の均衡は 1 つとは限らず、ここに出しているのは、その 1 つを近似したもの。\n- 先のストリートは、強さの似た手をまとめて読んでいる。相手どうしの手札が重なる分は数えていない。\n- 選べるベットサイズは上の表にあるものだけ。\n- ここまでのレンジは簡略化したプリフロップ計算に基づく近似。\n- 個別ハンドの頻度は、EV が同じ範囲で計算上たまたま決まることがある。\n");
        Ok(Explain { checks, facts, prompt: s })
    }
}
