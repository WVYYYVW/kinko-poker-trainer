//! 癖どおりに打つ人の統計を、解き直さずに数える。
//!
//! 解き終わった局面から「2 人の手札とターン・リバー」を何千通りか抜き出し、そのカードで起こりうる
//! 全部の行動の枝を、均衡の頻度ごと写しておく。癖を変えるたびに、その枝を割合でたどれば、
//! ベットする割合・降りる割合・ショーダウンまで行く割合・EV が、乱数の揺れなしに出る。
use super::*;
use crate::persona::{kind_of, Habit};

const ACTS: usize = 6;
/// 統計で分けた 4 つの大きさの、代表の額 (ポット比)
const SIZES: [f32; 4] = [0.3, 0.55, 0.85, 1.4];

enum Point {
    Act { who: usize, street: usize, price: f32, na: usize, moves: [Move; ACTS], eq: [f32; ACTS], kids: [u32; ACTS], sight: Sight, role: Role },
    End { pay: [f32; 2], show: bool },
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Role {
    /// まだ打たれていない
    Lead(Lead),
    /// 打たれた、打った後にレイズされた
    Face,
    Raised,
}

struct Dealt {
    class: [usize; 2],
    /// リバーでの手の強さ (ありえる 2 枚のうち何割に勝つか)
    end: [f32; 2],
    root: u32,
    /// 勝ちか引き分けか
    won: [bool; 2],
}

#[derive(Default)]
pub struct Sample {
    points: Vec<Point>,
    deals: Vec<Dealt>,
}

/// 数えた結果。割合ではなく重みの合計
#[derive(Clone, Default, Debug)]
pub struct Tally {
    /// [cbet, donk, stab][ストリート][打たない, 打つ]
    pub bet: [[[f64; 2]; 3]; 3],
    /// [打たれた, レイズされた][ストリート][降りる, コール, レイズ]
    pub face: [[[f64; 3]; 3]; 2],
    /// 打たれた額が SIZES だったとした時の [ストリート][額][降りる, コール, レイズ]
    pub size: [[[f64; 3]; 4]; 3],
    pub flops: f64,
    pub shows: f64,
    /// リバーで打ってコールされた手、コールした手、チェックで終わった手の強さ (10 段階)
    pub river: [[f64; 10]; 3],
    /// EV の合計 (flops で割ると 1 回あたり)
    pub ev: [f64; 2],
}

impl Tally {
    pub fn add(&mut self, o: &Tally) {
        let f = |a: &mut [f64], b: &[f64]| a.iter_mut().zip(b).for_each(|(x, y)| *x += y);
        f(self.bet.as_flattened_mut().as_flattened_mut(), o.bet.as_flattened().as_flattened());
        f(self.face.as_flattened_mut().as_flattened_mut(), o.face.as_flattened().as_flattened());
        f(self.river.as_flattened_mut(), o.river.as_flattened());
        f(self.size.as_flattened_mut().as_flattened_mut(), o.size.as_flattened().as_flattened());
        f(&mut self.ev, &o.ev);
        self.flops += o.flops;
        self.shows += o.shows;
    }
}

impl Sample {
    /// フロップから解いた局面 g から、n 通りを抜き出して加える
    pub fn draw(&mut self, g: &Game, n: usize, below: &mut dyn FnMut(usize) -> usize) {
        let size = [0, 1].map(|p: usize| g.players[p].cards.len());
        let mut left = n;
        while left > 0 {
            let h = size.map(&mut *below);
            let m = [0, 1].map(|p: usize| g.players[p].mask[h[p]]);
            if m[0] & m[1] != 0 {
                continue;
            }
            let mut at = 0;
            let mut way = vec![0usize];
            // 対称なカードをまとめた分は、その枚数だけ選ばれやすくする
            for lvl in 0..2 {
                let pool: Vec<&Deal> = g.levels[lvl][at].deals.iter().flat_map(|d| std::iter::repeat_n(d, 1 + d.iso.len())).filter(|d| (m[0] | m[1]) >> d.card & 1 == 0).collect();
                at = pool[below(pool.len())].child;
                way.push(at);
            }
            let board = g.levels[2][at].mask;
            let live: Vec<u64> = (0..52).map(|c| 1u64 << c).filter(|c| c & board == 0).collect();
            let all: Vec<(u64, u32)> = (0..live.len()).flat_map(|i| (0..i).map(move |j| (i, j))).map(|(i, j)| (live[i] | live[j], evaluate(live[i] | live[j] | board))).collect();
            let score = m.map(|x| evaluate(x | board));
            let end = [0, 1].map(|p: usize| {
                let (mut w, mut k) = (0.0, 0.0);
                for (o, e) in all.iter().filter(|x| x.0 & m[p] == 0) {
                    debug_assert!(*o != 0);
                    w += if *e < score[p] { 1.0 } else if *e == score[p] { 0.5 } else { 0.0 };
                    k += 1.0f32;
                }
                w / k
            });
            let root = self.copy(g, 0, &way, h, score);
            self.deals.push(Dealt { class: [0, 1].map(|p: usize| { let c = g.players[p].cards[h[p]]; class_of(c[0], c[1]) }), end, root, won: [score[0] >= score[1], score[1] >= score[0]] });
            left -= 1;
        }
    }

    fn copy(&mut self, g: &Game, ni: usize, way: &[usize], h: [usize; 2], score: [u32; 2]) -> u32 {
        let node = &g.tree.nodes[ni];
        let pays = &g.pays[ni];
        let id = self.points.len() as u32;
        match &node.kind {
            Kind::Fold { winner } => self.points.push(Point::End { pay: [0, 1].map(|p: usize| if *winner == p { pays[p].win } else { pays[p].sunk }), show: false }),
            Kind::Showdown => self.points.push(Point::End {
                pay: [0, 1].map(|p: usize| if score[p] > score[1 - p] { pays[p].win } else if score[p] < score[1 - p] { pays[p].lose } else { pays[p].tie }),
                show: true,
            }),
            Kind::Chance { child } => return self.copy(g, *child, way, h, score),
            Kind::Action { player, actions, children, offset, .. } => {
                let (p, na) = (*player, actions.len());
                assert!(na <= ACTS);
                let (lvl, bi) = (node.level, way[node.level]);
                let n = g.players[p].cards.len();
                let st = &g.store[lvl].strat[bi * g.tree.level_size[lvl] + offset..][..na * n];
                let raw: Vec<f32> = (0..na).map(|a| st[a * n + h[p]] as f32).collect();
                let sum: f32 = raw.iter().sum();
                let board = &g.levels[lvl][bi];
                let price = g.price(ni, p);
                let role = if price <= 0.0 { Role::Lead(node.st.unwrap().lead()) } else if node.commit[p] > node.street_start + 1e-3 { Role::Raised } else { Role::Face };
                let kinds: Vec<Move> = actions.iter().map(|a| kind_of(match a { Action::Fold => "fold", Action::Check | Action::Call => "call", _ => "raise" })).collect();
                let of = |f: &dyn Fn(usize) -> f32| std::array::from_fn(|a| if a < na { f(a) } else { 0.0 });
                self.points.push(Point::Act {
                    who: p,
                    street: board.mask.count_ones() as usize - 2,
                    price,
                    na,
                    moves: std::array::from_fn(|a| kinds.get(a).copied().unwrap_or(Move::Fold)),
                    eq: of(&|a| if sum > 0.0 { raw[a] / sum } else { 1.0 / na as f32 }),
                    kids: [0; ACTS],
                    sight: Sight { rank: g.ranks(board)[p][h[p]], feel: g.feels(board)[p][h[p]] },
                    role,
                });
                let mut next = [0; ACTS];
                for a in 0..na {
                    next[a] = self.copy(g, children[a], way, h, score);
                }
                if let Point::Act { kids, .. } = &mut self.points[id as usize] {
                    *kids = next;
                }
            }
        }
        id
    }

    /// 両者がそれぞれの癖で打った時の統計。habit が None なら均衡どおり。
    /// range = 169 種類の手がフロップに来る重み。side の人の行動だけを数える (None なら両方)
    pub fn run(&self, habit: [Option<&'static Habit>; 2], range: [&[f32]; 2], side: Option<usize>) -> Tally {
        let tr = habit.map(|h| Traits { habit: h, ..Default::default() });
        self.deals
            .par_chunks(64)
            .map(|v| {
                let mut t = Tally::default();
                for d in v {
                    let w = (range[0][d.class[0]] * range[1][d.class[1]]) as f64;
                    if w > 1e-7 {
                        t.flops += w;
                        self.go(d.root, w, &tr, side, d, None, &mut t);
                    }
                }
                t
            })
            .reduce(Tally::default, |mut a, b| {
                a.add(&b);
                a
            })
    }

    #[allow(clippy::too_many_arguments)]
    fn go(&self, i: u32, w: f64, tr: &[Traits; 2], side: Option<usize>, d: &Dealt, river: Option<(usize, bool)>, t: &mut Tally) {
        match &self.points[i as usize] {
            Point::End { pay, show } => {
                t.ev[0] += w * pay[0] as f64;
                t.ev[1] += w * pay[1] as f64;
                if *show {
                    t.shows += w;
                    // 実際の記録に残るのは、先に見せる人の手と、それに勝った手だけ
                    let first = river.map_or(0, |r| r.0);
                    for p in (0..2).filter(|&p| side.is_none_or(|s| s == p) && (p == first || d.won[p])) {
                        let k = match river { None => 2, Some(r) if r.0 == p => 0, _ => 1 };
                        t.river[k][((d.end[p] * 10.0) as usize).min(9)] += w;
                    }
                }
            }
            Point::Act { who, street, price, na, moves, eq, kids, sight, role } => {
                let mut p = *eq;
                let lead = if let Role::Lead(l) = role { *l } else { Lead::Open };
                bend(&tr[*who], &Setting::post(*street, *price, lead, false), &moves[..*na], &mut p[..*na], *sight);
                let count = side.is_none_or(|s| s == *who);
                let habit = tr[*who].habit;
                if count && *role == Role::Face {
                    // 額が変わった時の均衡の打ち方は、受ける割合がちょうどよい防御の割合に比例するとみなす
                    let base: [f32; 3] = std::array::from_fn(|k| (0..*na).filter(|&a| moves[a] as usize == k).map(|a| eq[a]).sum());
                    for (k, x) in SIZES.iter().enumerate() {
                        let m = (1.0 + price) / (1.0 + x);
                        let stay = ((base[1] + base[2]) * m).min(1.0);
                        let up = base[2] / (base[1] + base[2]).max(1e-6) * stay;
                        let own = habit.map_or([0.0; 3], |h| h.faces(&Setting::post(*street, *x, lead, false), *sight));
                        let rest = 1.0 - own.iter().sum::<f32>();
                        for (j, e) in [1.0 - stay, stay - up, up].into_iter().enumerate() {
                            t.size[street - 1][k][j] += w * (own[j] + rest * e) as f64;
                        }
                    }
                }
                if let (true, 1, Some(h)) = (count && matches!(role, Role::Lead(_)), *na, habit) {
                    // 均衡の枝に「打つ」が無い場面。打つはずの割合だけ数えて、先はチェックで進める
                    let b = w * h.leads(&Setting::post(*street, 0.0, lead, false), *sight) as f64;
                    let c = &mut t.bet[lead as usize][street - 1];
                    (c[0], c[1]) = (c[0] - b, c[1] + b);
                }
                for a in 0..*na {
                    let q = w * p[a] as f64;
                    if q < 1e-9 {
                        continue;
                    }
                    if count {
                        match role {
                            Role::Face | Role::Raised => t.face[(*role == Role::Raised) as usize][street - 1][moves[a] as usize] += q,
                            Role::Lead(l) => t.bet[*l as usize][street - 1][(moves[a] == Move::Aggressive) as usize] += q,
                        }
                    }
                    let river = if *street == 3 && moves[a] == Move::Aggressive { Some((*who, false)) } else { river };
                    self.go(kids[a], q, tr, side, d, river, t);
                }
            }
        }
    }
}
