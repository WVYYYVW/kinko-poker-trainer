//! ベットツリー。カードに依存しない「ひな形」を作り、盤面ごとの違いは game.rs が扱う。
use crate::icm::Icm;
use crate::persona::Lead;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(tag = "type", content = "amount", rename_all = "lowercase")]
pub enum Action {
    Fold,
    Check,
    Call,
    /// このストリートでの合計額
    Bet(f32),
    Raise(f32),
    #[serde(rename = "allin")]
    AllIn(f32),
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Sizes {
    /// ポットに対する %
    pub bets: Vec<f32>,
    /// コール後のポットに対する %
    pub raises: Vec<f32>,
    pub allin: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TreeConfig {
    pub pot: f32,
    pub stack: f32,
    /// [flop, turn, river][OOP, IP]
    pub streets: [[Sizes; 2]; 3],
    /// 1 ストリートのベット+レイズの最大回数
    pub max_bets: u8,
    /// 残りスタックのこの割合を超えるベットはオールインにまとめる
    pub allin_threshold: f32,
    /// 前のストリートで主導権がない OOP の先打ち (ドンク) を認める
    pub donk: bool,
    /// ルートのストリートの直前のアグレッサー (0=OOP, 1=IP)
    pub aggressor: Option<usize>,
    pub rake: f32,
    pub rake_cap: f32,
    /// トーナメント用。省略時はチップ期待値で計算
    #[serde(default)]
    pub icm: Option<Prize>,
    /// ベット額の刻み (BB)。0 なら 0.01
    #[serde(default)]
    pub step: f32,
    /// ストリートの途中から始める時の状態と、そこで決まったサイズの代わりに使う額 (ルートからの投資額)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<(St, f32)>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Prize {
    pub icm: Icm,
    /// ルート時点の両者の実スタック (OOP, IP)
    pub stacks: [f32; 2],
    /// 同卓の他の人のスタック
    pub table: Vec<f32>,
}

#[derive(Clone, Debug)]
pub enum Kind {
    Action { player: usize, actions: Vec<Action>, children: Vec<usize>, offset: usize, id: usize },
    Chance { child: usize },
    Fold { winner: usize },
    Showdown,
}

#[derive(Clone, Debug)]
pub struct Node {
    pub kind: Kind,
    /// ルートからの追加投資額
    pub commit: [f32; 2],
    /// ルートから数えたストリート
    pub level: usize,
    /// このストリート開始時の投資額
    pub street_start: f32,
    /// 行動する局面での進み具合
    pub st: Option<St>,
}

pub struct Tree {
    pub nodes: Vec<Node>,
    /// ストリートごとの (要素数, アクションノード数)
    pub level_size: [usize; 3],
    pub level_nodes: [usize; 3],
    pub cfg: TreeConfig,
}

/// 行動する直前の、賭けの進み具合
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct St {
    street: usize,
    commit: [f32; 2],
    street_start: f32,
    to_act: usize,
    nbets: u8,
    checked: bool,
    prev_aggr: Option<usize>,
    aggr: Option<usize>,
}

impl St {
    /// まだ打たれていない時の立場。最後に攻めた人か、その人より先に動くか
    pub fn lead(&self) -> Lead {
        match self.prev_aggr {
            Some(p) if p == self.to_act => Lead::Own,
            Some(1) if !self.checked => Lead::Ahead,
            _ => Lead::Open,
        }
    }

    /// 記録から読んだ値が、このストリートの状態としてありうるか
    pub fn fits(&self, street: usize) -> bool {
        self.street == street && self.to_act < 2 && [self.commit[0], self.commit[1], self.street_start].iter().all(|x| x.is_finite() && *x >= 0.0) && [self.prev_aggr, self.aggr].iter().flatten().all(|x| *x < 2)
    }
}

const MAX_NODES: usize = 200_000;

impl Tree {
    /// root_street: 0=フロップ 1=ターン 2=リバー / n: 各プレイヤーのハンド数
    pub fn build(cfg: &TreeConfig, root_street: usize, n: [usize; 2]) -> Result<Tree, String> {
        let ok = |x: f32| x.is_finite();
        if !(ok(cfg.pot) && cfg.pot > 0.0) || !(ok(cfg.stack) && cfg.stack > 0.0) {
            return Err("ポットとスタックは 0 より大きい値にしてください".into());
        }
        if !(0.0..=0.2).contains(&cfg.rake) || !ok(cfg.rake_cap) || cfg.rake_cap < 0.0 {
            return Err("レーキの値が正しくありません".into());
        }
        for s in cfg.streets.iter().flatten() {
            if s.bets.iter().chain(&s.raises).any(|&x| !(1.0..=1000.0).contains(&x)) {
                return Err("ベットサイズは 1〜1000% にしてください".into());
            }
        }
        let mut t = Tree { nodes: vec![], level_size: [0; 3], level_nodes: [0; 3], cfg: cfg.clone() };
        let st = St {
            street: root_street,
            commit: [0.0; 2],
            street_start: 0.0,
            to_act: 0,
            nbets: 0,
            checked: false,
            prev_aggr: cfg.aggressor,
            aggr: None,
        };
        t.add(cfg.start.map_or(st, |s| s.0), root_street, n);
        if t.nodes.len() >= MAX_NODES {
            return Err("ベットサイズが多すぎます。減らしてください".into());
        }
        Ok(t)
    }

    fn push(&mut self, kind: Kind, commit: [f32; 2], level: usize, street_start: f32) -> usize {
        self.nodes.push(Node { kind, commit, level, street_start, st: None });
        self.nodes.len() - 1
    }

    /// ストリート終了 (コール / チェックバック)
    fn close(&mut self, st: St, root: usize, n: [usize; 2]) -> usize {
        let level = st.street - root;
        if st.street == 2 {
            return self.push(Kind::Showdown, st.commit, level, st.street_start);
        }
        let id = self.push(Kind::Chance { child: 0 }, st.commit, level, st.street_start);
        let next = St {
            street: st.street + 1,
            street_start: st.commit[0],
            to_act: 0,
            nbets: 0,
            checked: false,
            prev_aggr: st.aggr,
            aggr: None,
            ..st
        };
        let child = if st.commit[0] >= self.cfg.stack - 1e-4 {
            self.close(next, root, n) // オールイン後はカードを配るだけ
        } else {
            self.add(next, root, n)
        };
        self.nodes[id].kind = Kind::Chance { child };
        id
    }

    fn add(&mut self, st: St, root: usize, n: [usize; 2]) -> usize {
        if self.nodes.len() >= MAX_NODES {
            return 0;
        }
        let (me, op) = (st.to_act, 1 - st.to_act);
        let stack = self.cfg.stack;
        let sizes = self.cfg.streets[st.street][me].clone();
        let facing = st.commit[op] - st.commit[me];
        let pot = self.cfg.pot + st.commit[0] + st.commit[1];
        let mut acts: Vec<(Action, f32)> = vec![]; // (action, 自分の新しい commit)
        let thr = self.cfg.allin_threshold.clamp(0.0, 1.0);
        // 0.1 は f32 で正確に表せないので、逆数を掛けて丸める
        let grid = if self.cfg.step > 0.0 { (1.0 / self.cfg.step).round() } else { 100.0 };
        let round = |x: f32| (x * grid).round() / grid;
        if facing <= 1e-4 {
            acts.push((Action::Check, st.commit[me]));
            let donk_blocked = !self.cfg.donk && me == 0 && !st.checked && st.prev_aggr == Some(1);
            if !donk_blocked {
                let left = stack - st.commit[me];
                let mut to: Vec<f32> = sizes.bets.iter().map(|p| round((p / 100.0 * pot).max(1.0_f32.min(left)))).collect();
                if sizes.allin {
                    to.push(left);
                }
                for x in to.iter_mut() {
                    if *x >= left * thr {
                        *x = left;
                    }
                }
                to.sort_by(f32::total_cmp);
                to.dedup_by(|a, b| (*a - *b).abs() < 0.01);
                for x in to {
                    let c = st.commit[me] + x;
                    acts.push((if x >= left - 1e-4 { Action::AllIn(c - st.street_start) } else { Action::Bet(c - st.street_start) }, c));
                }
            }
        } else {
            acts.push((Action::Fold, st.commit[me]));
            acts.push((Action::Call, st.commit[op]));
            let left = stack - st.commit[op];
            if left > 1e-4 && st.nbets < self.cfg.max_bets {
                let after = pot + facing;
                let mut to: Vec<f32> = sizes.raises.iter().map(|p| round((p / 100.0 * after).max(facing.max(1.0)).min(left))).collect();
                if sizes.allin {
                    to.push(left);
                }
                for x in to.iter_mut() {
                    if *x >= left * thr {
                        *x = left;
                    }
                }
                to.sort_by(f32::total_cmp);
                to.dedup_by(|a, b| (*a - *b).abs() < 0.01);
                for x in to {
                    let c = st.commit[op] + x;
                    acts.push((if x >= left - 1e-4 { Action::AllIn(c - st.street_start) } else { Action::Raise(c - st.street_start) }, c));
                }
            }
        }
        if let (true, Some((_, c))) = (self.nodes.is_empty(), self.cfg.start) {
            // 人が選んだ額。その額だけを使う場合を解くので、ほかのサイズは外す
            let c = c.min(stack);
            let x = c - st.street_start;
            let a = if c >= stack - 1e-4 { Action::AllIn(x) } else if facing > 1e-4 { Action::Raise(x) } else { Action::Bet(x) };
            acts.retain(|o| !matches!(o.0, Action::Bet(_) | Action::Raise(_) | Action::AllIn(_)));
            acts.push((a, c));
        }
        let level = st.street - root;
        let offset = self.level_size[level];
        let id = self.level_nodes[level];
        self.level_size[level] += acts.len() * n[me];
        self.level_nodes[level] += 1;
        let ni = self.push(Kind::Showdown, st.commit, level, st.street_start);
        let mut children = vec![];
        for &(a, c) in &acts {
            let mut s = st;
            s.commit[me] = c;
            s.to_act = op;
            children.push(match a {
                Action::Fold => self.push(Kind::Fold { winner: op }, st.commit, level, st.street_start),
                Action::Call => self.close(s, root, n),
                Action::Check if st.checked => self.close(s, root, n),
                Action::Check => {
                    // OOP のチェック。IP のチェックバックで終了する
                    s.checked = true;
                    self.add(s, root, n)
                }
                _ => {
                    s.nbets += 1;
                    s.aggr = Some(me);
                    self.add(s, root, n)
                }
            });
        }
        let actions = acts.into_iter().map(|x| x.0).collect();
        self.nodes[ni].kind = Kind::Action { player: me, actions, children, offset, id };
        self.nodes[ni].st = Some(st);
        ni
    }
}
