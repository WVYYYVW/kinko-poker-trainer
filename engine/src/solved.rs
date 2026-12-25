//! 解いた局面の読み取り口。正確に解いたものと、手をまとめて速く解いたもの (や収録済みの答え) を、同じ形で読む。
use crate::cards::*;
use crate::game::{Game, HandInfo, Hands, NodeInfo, Spot, Step};
use crate::many::Many;
use crate::persona::Traits;
use crate::tree::{Kind, St, Tree, TreeConfig};
use std::collections::HashMap;
use std::sync::OnceLock;

pub enum Solved {
    Exact(Game),
    Sheet(Sheet),
}

/// 2 人の、1 ストリートぶんの答え
pub struct Sheet {
    tree: Tree,
    board: Vec<Card>,
    hands: [Hands; 2],
    /// 節 → (戦略, 行動の EV)。並びは [行動 * 手の数 + 手]
    nodes: HashMap<usize, (Vec<f32>, Vec<f32>)>,
    /// 相手の癖を計算する時に使う、先のストリートの打ち方。収録済みの答えでは、必要になった時に求める
    many: OnceLock<Many>,
    /// 前もって解いてあった答えか
    pub stored: bool,
}

/// 癖に合わせた打ち方を学ぶ回数と、その前に先のストリートを覚える回数
const HABIT: usize = 40;
const LATER: usize = 60;

impl crate::explain::Answers for Solved {
    fn query(&self, path: &[Step]) -> Result<NodeInfo, String> {
        Solved::query(self, path)
    }
}

impl Solved {
    pub fn cfg(&self) -> &TreeConfig {
        match self {
            Solved::Exact(g) => &g.tree.cfg,
            Solved::Sheet(s) => &s.tree.cfg,
        }
    }

    pub fn query(&self, path: &[Step]) -> Result<NodeInfo, String> {
        match self {
            Solved::Exact(g) => g.query(path),
            Solved::Sheet(s) => s.query(path),
        }
    }

    pub fn start_at(&self, path: &[Step], to: f32) -> Result<(St, f32), String> {
        match self {
            Solved::Exact(g) => g.start_at(path, to),
            Solved::Sheet(s) => {
                let n = &s.tree.nodes[s.locate(path)?.0];
                Ok((n.st.ok_or("ここでは上げられません")?, n.street_start + to))
            }
        }
    }

    pub fn exploit(&self, path: &[Step], traits: &Traits, cards: [Card; 2]) -> Result<Vec<f32>, String> {
        match self {
            Solved::Exact(g) => g.exploit(path, traits, cards),
            Solved::Sheet(s) => s.exploit(path, traits, cards),
        }
    }

    pub fn spot(&self, path: &[Step]) -> Spot {
        match self {
            Solved::Exact(g) => Spot::new(g, path),
            Solved::Sheet(s) => Spot::from(&s.hands, &s.board, &s.tree.cfg, path),
        }
    }
}

impl Sheet {
    /// 収録と同じ条件か (解いていないフロップでも数える)
    #[cfg(test)]
    pub fn known(&self) -> bool {
        crate::library::books().iter().any(|b| b.fits(&self.hands, &self.tree.cfg))
    }

    /// 速い方法で解いた結果から作る。先に finish を呼んでおく
    pub fn new(many: Many, tree: Tree, board: &[Card]) -> Sheet {
        let nodes = many.sheet().into_iter().map(|(id, s, e)| (id, (s, e))).collect();
        let h = many.hands();
        let hands = [h[0].clone(), h[1].clone()];
        let s = Sheet { tree, board: board.to_vec(), hands, nodes, many: OnceLock::new(), stored: false };
        let _ = s.many.set(many);
        s
    }

    /// 収録済みの答えから作る。癖の計算に使う先のストリートは、必要になった時に学ぶ
    pub fn ready(tree: Tree, board: &[Card], hands: [Hands; 2], nodes: HashMap<usize, (Vec<f32>, Vec<f32>)>) -> Sheet {
        Sheet { tree, board: board.to_vec(), hands, nodes, many: OnceLock::new(), stored: true }
    }

    fn locate(&self, path: &[Step]) -> Result<(usize, [Vec<f32>; 2]), String> {
        let mut reach = [0, 1].map(|p: usize| self.hands[p].iter().map(|h| h.1).collect::<Vec<f32>>());
        let mut ni = 0;
        for s in path {
            let (Kind::Action { player, actions, children, .. }, Step::Action(a)) = (&self.tree.nodes[ni].kind, s) else { return Err("手順が正しくありません".into()) };
            if *a >= actions.len() {
                return Err("存在しないアクションです".into());
            }
            let n = reach[*player].len();
            let share = &self.nodes.get(&ni).ok_or("この先は計算していません")?.0;
            reach[*player].iter_mut().zip(&share[a * n..]).for_each(|(r, x)| *r *= x);
            ni = children[*a];
        }
        Ok((ni, reach))
    }

    fn query(&self, path: &[Step]) -> Result<NodeInfo, String> {
        let (ni, reach) = self.locate(path)?;
        let node = &self.tree.nodes[ni];
        let (kind, player, actions) = match &node.kind {
            Kind::Action { player, actions, .. } => ("action", *player, actions.clone()),
            Kind::Chance { .. } => ("chance", 0, vec![]),
            Kind::Fold { winner } => ("fold", *winner, vec![]),
            Kind::Showdown => ("showdown", 0, vec![]),
        };
        let table = if kind == "action" { Some(self.nodes.get(&ni).ok_or("この先は計算していません")?) } else { None };
        let read = (kind != "fold").then(|| crate::many::odds(&self.hands, &reach, &self.board));
        let hands = [0, 1].map(|p: usize| {
            let me = &self.hands[p];
            let n = me.len();
            let meet = crate::many::compat(me, &self.hands[1 - p], &reach[1 - p]);
            (0..n)
                .map(|h| {
                    let of = |v: &[f32]| (0..actions.len()).map(|a| v[a * n + h]).collect::<Vec<f32>>();
                    let (strategy, action_ev) = table.filter(|_| p == player).map_or((vec![], vec![]), |t| (of(&t.0), of(&t.1)));
                    HandInfo {
                        cards: me[h].0,
                        weight: reach[p][h],
                        matchups: meet[h],
                        // 動かない側の EV は求めていない (対戦と採点では使わない)
                        ev: strategy.iter().zip(&action_ev).map(|(s, e)| s * e).sum(),
                        equity: read.as_ref().map_or(0.0, |r| r.0[p][h]),
                        strength: read.as_ref().map_or(0.0, |r| r.1[p][h]),
                        strategy,
                        action_ev,
                    }
                })
                .collect()
        });
        let c = &self.tree.cfg;
        let used = self.board.iter().fold(0u64, |m, &c| m | 1 << c);
        Ok(NodeInfo {
            kind,
            pot: c.pot + node.commit[0] + node.commit[1],
            stacks: node.commit.map(|x| c.stack - x),
            street_bets: node.commit.map(|x| x - node.street_start),
            player,
            actions,
            deals: if kind == "chance" { (0..52).filter(|c| used >> c & 1 == 0).collect() } else { vec![] },
            board: self.board.clone(),
            hands,
        })
    }

    fn exploit(&self, path: &[Step], traits: &Traits, cards: [Card; 2]) -> Result<Vec<f32>, String> {
        let (ni, _) = self.locate(path)?;
        let Kind::Action { player, .. } = &self.tree.nodes[ni].kind else { return Err("判断の場面ではありません".into()) };
        let many = match self.many.get() {
            Some(m) => m,
            None => {
                let mut m = Many::two(self.hands.clone(), &self.board, &self.tree.cfg)?.0;
                (0..LATER).for_each(|_| m.step());
                self.many.get_or_init(|| m)
            }
        };
        let mut m = many.against(*player, &[*traits; 2]);
        (0..HABIT).for_each(|_| m.step());
        m.finish(12);
        let steps: Vec<usize> = path.iter().filter_map(|s| if let Step::Action(a) = s { Some(*a) } else { None }).collect();
        let s = m.scene(&steps).ok_or("この先は計算していません")?;
        s.hands.into_iter().find(|h| h.0 == cards || h.0 == [cards[1], cards[0]]).map(|h| h.3).ok_or("このハンドはレンジにないか、相手のレンジがありません".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{game::expand, tree::Sizes};

    /// 決まった形のレンジと、対戦と同じ形の木
    fn setup(board: &str) -> ([Hands; 2], Vec<Card>, TreeConfig) {
        let b = cards(board);
        let wide: Vec<f32> = (0..169).map(|c| if c % 7 == 0 { 0.4 } else { 1.0 }).collect();
        let hands = [expand(&wide, &b).unwrap(), expand(&wide.iter().map(|x| 1.4 - x).collect::<Vec<_>>(), &b).unwrap()];
        let st = b.len() - 3;
        let z = |b: &[f32], r: &[f32]| Sizes { bets: b.to_vec(), raises: r.to_vec(), allin: false };
        let plan = |s: usize| if s == st { z(&[50.0], &[60.0]) } else { z(&[75.0], &[]) };
        let cfg = TreeConfig {
            pot: 5.5,
            stack: 60.0,
            streets: std::array::from_fn(|s| if s < st { Default::default() } else { [plan(s), plan(s)] }),
            max_bets: 2,
            allin_threshold: 0.67,
            donk: true,
            aggressor: Some(1),
            rake: 0.05,
            rake_cap: 3.0,
            icm: None,
            step: 0.1,
            start: None,
        };
        (hands, b, cfg)
    }

    fn cards(s: &str) -> Vec<Card> {
        parse_cards(s).unwrap()
    }

    /// 速い方法の読み取り値を、正確に解いたものと同じ問い合わせで比べる
    fn compare(board: &str, exact_steps: u32, steps: usize) -> [f64; 3] {
        let (hands, b, cfg) = setup(board);
        let mut g = Game::from_hands(hands.clone(), &b, &cfg).unwrap();
        (0..exact_steps).for_each(|_| g.step());
        let (mut m, tree) = Many::two(hands, &b, &cfg).unwrap();
        (0..steps).for_each(|_| m.step());
        m.finish(46);
        let (g, s) = (Solved::Exact(g), Solved::Sheet(Sheet::new(m, tree, &b)));
        let mut sum = [0.0f64; 4];
        for path in [vec![], vec![Step::Action(0)], vec![Step::Action(1)], vec![Step::Action(0), Step::Action(1)]] {
            let (x, y) = (g.query(&path).unwrap(), s.query(&path).unwrap());
            assert_eq!((x.kind, x.player, &x.actions, &x.board), (y.kind, y.player, &y.actions, &y.board));
            assert!((x.pot - y.pot).abs() < 1e-4 && (x.stacks[0] - y.stacks[0]).abs() < 1e-4);
            for p in 0..2 {
                assert_eq!(x.hands[p].len(), y.hands[p].len());
                for h in &x.hands[p] {
                    let k = y.hands[p].iter().find(|k| k.cards == h.cards || k.cards == [h.cards[1], h.cards[0]]).unwrap();
                    assert!((k.strength - h.strength).abs() < 1e-4);
                    if path.is_empty() {
                        // まだ誰も行動していなければ、戦略によらず同じ値になる
                        assert!((k.equity - h.equity).abs() < 1e-3 && (k.matchups - h.matchups).abs() < 1e-2 * h.matchups.max(1.0), "{} {}", k.equity, h.equity);
                    }
                    if p == x.player && h.weight > 0.01 {
                        let w = (h.weight * h.matchups) as f64;
                        let top = |v: &[f32]| v.iter().copied().fold(f32::MIN, f32::max);
                        let gap = |v: &[f32], a: usize| top(v) - v[a];
                        sum[0] += w * (0..x.actions.len()).map(|a| (gap(&h.action_ev, a) - gap(&k.action_ev, a)).abs()).fold(0.0, f32::max) as f64;
                        sum[1] += w * (0..x.actions.len()).map(|a| k.strategy[a] * gap(&h.action_ev, a)).sum::<f32>() as f64;
                        sum[2] += w * (h.ev - k.ev).abs() as f64;
                        sum[3] += w;
                    }
                }
            }
        }
        [0, 1, 2].map(|i| sum[i] / sum[3] / cfg.pot as f64 * 100.0)
    }

    #[test]
    fn fast_answers_agree_with_exact_ones() {
        // [損の差, 打ち方の損, EV の差] (ポット比 %)
        let river = compare("Kh7d2c9sJd", 300, 300);
        println!("river {river:?}");
        assert!(river[0] < 3.0 && river[1] < 0.1 && river[2] < 0.8, "river {river:?}");
        let turn = compare("Kh7d2c9s", 200, 300);
        println!("turn {turn:?}");
        assert!(turn[0] < 3.5 && turn[1] < 0.3 && turn[2] < 1.2, "turn {turn:?}");
    }

    #[test]
    fn habits_are_punished_like_in_the_exact_game() {
        let (hands, b, cfg) = setup("Qs8h3d5c");
        let mut g = Game::from_hands(hands.clone(), &b, &cfg).unwrap();
        (0..150).for_each(|_| g.step());
        let (mut m, tree) = Many::two(hands, &b, &cfg).unwrap();
        (0..200).for_each(|_| m.step());
        m.finish(46);
        let s = Sheet::new(m, tree, &b);
        // 粘り屋には、弱い手のブラフの得が減る
        let sticky = Traits { sticky: 1.0, ..Default::default() };
        for (hand, path) in [("7c6c", vec![Step::Action(0)]), ("AhQd", vec![Step::Action(0)]), ("KsJs", vec![Step::Action(1)])] {
            let c = cards(hand);
            let (x, y) = (g.exploit(&path, &sticky, [c[0], c[1]]).unwrap(), s.exploit(&path, &sticky, [c[0], c[1]]).unwrap());
            println!("{hand} {x:?} {y:?}");
            assert_eq!(x.len(), y.len());
            for (x, y) in x.iter().zip(&y) {
                assert!((x - y).abs() < 0.08 * cfg.pot, "{hand} {x} {y}");
            }
        }
    }
}
