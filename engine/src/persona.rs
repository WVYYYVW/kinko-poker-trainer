//! 対戦相手の性格。均衡戦略を「癖」に沿って崩す。
//!
//! 癖は自分の手の強さ (今のボードでの順位) だけで決まる関数にしてあり、
//! 対戦で使う打ち方と、搾取の計算で仮定する打ち方が完全に一致する。
use crate::cards::*;
use serde::{Deserialize, Serialize};

/// それぞれ -1〜1。0 なら均衡どおり
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Traits {
    /// プリフロップの参加の広さ
    pub loose: f32,
    /// 強い手・普通の手で攻める度合い
    pub aggressive: f32,
    /// 弱い手で攻める度合い
    pub bluff: f32,
    /// ベットに対して降りない度合い
    pub sticky: f32,
    /// 実際のプレイヤーの打ち方から作った癖。ある時は、上の 4 つを使わない
    #[serde(skip)]
    pub habit: Option<&'static Habit>,
}

/// 癖を計算する場面
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Setting {
    /// 0 プリフロップ、1〜3 フロップ・ターン・リバー
    pub street: usize,
    /// プリフロップの場面の種類 (ROWS の順)
    pub row: usize,
    /// コールする額が、それを除いたポットの何倍か (打たれていなければ 0)。オールインを受けるプリフロップでは、コールする額 (BB)
    pub price: f32,
    pub lead: Lead,
    /// 3 人以上のポットか
    pub crowd: bool,
}

/// まだ打たれていない時の立場
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Lead {
    /// 前のストリートで最後に攻めた
    Own,
    /// 最後に攻めた人より先に動く
    Ahead,
    /// 攻めた人が打たなかった後か、誰も攻めていない
    #[default]
    Open,
}

/// プリフロップの場面。最初に参加するか (前の席、CO と BTN、SB)、リンプの後 (BB 以外、BB)、
/// レイズの後 (SB と BB 以外、SB、BB)、リンプにレイズされた、オープンに 3 ベットされた、4 ベット以上、
/// オールインされた (25BB 以上、15BB 以下)、2 人戦の SB と BB
pub const ROWS: usize = 15;

impl Setting {
    pub fn post(street: usize, price: f32, lead: Lead, crowd: bool) -> Setting {
        Setting { street, row: 0, price, lead, crowd }
    }
    /// free = 降りる必要がない (BB がチェックできる)
    pub fn pre(kind: &str, seat: usize, players: usize, free: bool, to_call: f32) -> Setting {
        let row = match kind {
            "vs_jam" => 11,
            "rfi" if players == 2 => 13,
            "rfi" => [0, 0, 1, 1, 2, 2][seat],
            "vs_limp" => 3 + free as usize,
            "vs_open" if players == 2 => 14,
            "vs_open" => [5, 5, 5, 5, 6, 7][seat],
            "vs_iso" => 8,
            "vs_3bet" => 9,
            _ => 10,
        };
        Setting { street: 0, row, price: if row == 11 { to_call } else { 0.0 }, lead: Lead::Open, crowd: false }
    }
}

/// 手の見え方
#[derive(Clone, Copy, Debug, Default)]
pub struct Sight {
    /// 今の時点での強さの順位 (0〜1)
    pub rank: f32,
    /// 人が感じる強さ (0〜1)。ドローは実際の順位より強く、プリフロップでは絵札やスーテッドが強く見える
    pub feel: f32,
}

/// 実際のプレイヤーの打ち方。own の割合だけ「自分の手札だけを見た決め方」をし、残りは均衡どおりに打つ。
/// 数値は engine/examples/habits.rs で数えた傾向に合うように、census.rs で決めたもの
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Habit {
    /// プリフロップの場面ごとに、自分の手札だけで決める割合と、その時に参加する手・レイズする手の割合 (どちらも全部の手に対する割合)。
    /// 境目の近くは迷うので、実際に選ぶ割合は少しずれる。0 はその行動をしない印で、ごく小さい値でも 2% ほどは残る
    pub pre: [[f32; 3]; ROWS],
    /// フロップ以降で、自分の手札だけで決める割合
    pub own: f32,
    /// 打たれていない時に、中くらいの手で打つ度合い (ロジット)。立場 (Lead の順) × ストリート
    pub lead: [[f32; 3]; 3],
    /// 弱い手と強い手では、そこからどれだけ増えるか。ストリートごと
    pub form: [[f32; 2]; 3],
    /// 打たれた時。ストリートごとに、降りる境目の強さ、額が上がった時の境目の動き、強い手と弱い手でレイズする割合、額が上がるとレイズが減る度合い
    pub face: [[f32; 5]; 3],
    /// 3 人以上のポットで、打つ度合い (ロジット) と、降りる境目がどれだけ動くか
    pub crowd: [f32; 2],
}

fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

impl Habit {
    /// プリフロップの場面の数値。オールインされた時は、額が大きいほど絞る
    fn row(&self, sc: &Setting) -> [f32; 3] {
        if sc.row != 11 {
            return self.pre[sc.row];
        }
        let k = ((sc.price.max(1.0) / 15.0).ln() / (25.0f32 / 15.0).ln()).clamp(0.0, 1.0);
        std::array::from_fn(|i| self.pre[12][i] + (self.pre[11][i] - self.pre[12][i]) * k)
    }

    /// 自分の手札だけを見た時に、(降りる, チェックかコール, 打つかレイズ) を選ぶ割合
    fn alone(&self, sc: &Setting, facing: bool, sight: Sight) -> [f32; 3] {
        if sc.street == 0 {
            // 上から x の割合の手。境目の近くは迷う
            let top = |x: f32| if x <= 0.0 { 0.0 } else { sigmoid((sight.feel - 1.0 + x) / 0.035) };
            let row = self.row(sc);
            let up = top(row[2]);
            let stay = if facing { top(row[1]).max(up) } else { 1.0 };
            return [1.0 - stay, stay - up, up];
        }
        let s = sc.street - 1;
        if !facing {
            // 強さ 0.2・0.55・0.9 の間を直線でつなぐ
            let x = ((sight.feel - 0.55) / 0.35).clamp(-1.0, 1.0);
            let bet = sigmoid(self.lead[sc.lead as usize][s] + self.form[s][(x > 0.0) as usize] * x.abs() + if sc.crowd { self.crowd[0] } else { 0.0 });
            return [0.0, 1.0 - bet, bet];
        }
        let f = &self.face[s];
        let edge = f[0] + f[1] * (sc.price.clamp(0.1, 3.0) / 0.6).ln() + if sc.crowd { self.crowd[1] } else { 0.0 };
        let stay = sigmoid((sight.feel - edge) / 0.06);
        let up = (f[2] * sigmoid((sight.rank - 0.82) / 0.05) + f[3] * sigmoid((0.5 - sight.rank) / 0.05)) * (sc.price.clamp(0.1, 3.0) / 0.6).powf(-f[4]);
        let up = up.min(1.0);
        [(1.0 - stay) * (1.0 - up), stay * (1.0 - up), up]
    }

    fn bend(&self, sc: &Setting, moves: &[Move], p: &mut [f32], sight: Sight) {
        let own = if sc.street > 0 { self.own } else { self.row(sc)[0] };
        self.mix(own, self.alone(sc, moves[0] == Move::Fold, sight), moves, p);
    }

    /// レイズかフォールドだけの表で最初に参加する時。リンプする割合を返し、p はリンプしなかった時の割合にする
    pub fn opens(&self, sc: &Setting, moves: &[Move], p: &mut [f32], sight: Sight) -> f32 {
        let own = self.row(sc)[0];
        let q = self.alone(sc, true, sight);
        self.mix(own, [q[0], 0.0, q[2]], moves, p);
        let rest: f32 = p.iter().sum();
        if rest > 1e-6 {
            p.iter_mut().for_each(|x| *x /= rest);
        }
        own * q[1]
    }

    /// 自分の手札だけで決めた割合 q (降りる, チェックかコール, 打つかレイズ) を own だけ混ぜる
    fn mix(&self, own: f32, mut q: [f32; 3], moves: &[Move], p: &mut [f32]) {
        let has = |m: Move| moves.contains(&m);
        // 選べない行動の分は、近い行動へ
        if !has(Move::Aggressive) {
            q[1] += std::mem::take(&mut q[2]);
        }
        if !has(Move::Passive) {
            q[if has(Move::Aggressive) { 2 } else { 0 }] += std::mem::take(&mut q[1]);
        }
        let up: f32 = (0..p.len()).filter(|&i| moves[i] == Move::Aggressive).map(|i| p[i]).sum();
        let first = moves.iter().position(|m| *m == Move::Aggressive);
        for i in 0..p.len() {
            let alone = match moves[i] {
                Move::Fold => q[0],
                Move::Passive => q[1],
                // 額の選び方は均衡と同じ比率。均衡が打たない手なら、一番小さい額
                Move::Aggressive if up > 1e-4 => q[2] * p[i] / up,
                Move::Aggressive => q[2] * (Some(i) == first) as u8 as f32,
            };
            p[i] = own * alone + (1.0 - own) * p[i];
        }
    }

    /// 打たれていない時に、自分の手札だけを見て打つ割合。均衡に「打つ」が無い場面で使う
    pub fn leads(&self, sc: &Setting, sight: Sight) -> f32 {
        self.own * self.alone(sc, false, sight)[2]
    }

    /// 打たれた時に、自分の手札だけを見て (降りる, コール, レイズ) を選ぶ割合
    pub fn faces(&self, sc: &Setting, sight: Sight) -> [f32; 3] {
        self.alone(sc, true, sight).map(|x| x * self.own)
    }

}

/// ドローを含めた、人が感じる手の強さ。river では実際の順位と同じ
pub fn feel(rank: f32, own: u64, board: u64) -> f32 {
    let n = board.count_ones();
    if n >= 5 {
        return rank;
    }
    let suits = 0x1_1111_1111_1111u64;
    let flush = (0..4).any(|s| own & suits << s != 0 && ((own | board) & suits << s).count_ones() == 4);
    let outs = |m: u64| {
        let r = (0..13).fold(0u32, |a, r| if m >> (r * 4) & 15 != 0 { a | 1 << (r + 1) } else { a });
        let made = |x: u32| {
            let x = x | (x >> 13 & 1);
            (0..10).any(|k| x >> k & 31 == 31)
        };
        if made(r) { 0 } else { (1..14).filter(|k| r >> k & 1 == 0 && made(r | 1 << k)).count() }
    };
    let (a, b) = (outs(own | board), outs(board));
    let turn = n == 4;
    let seen = if flush || a >= 2 && b < a { [0.68, 0.62][turn as usize] } else if a == 1 && b == 0 { [0.46, 0.4][turn as usize] } else { 0.0 };
    rank.max(seen)
}

/// 169 種類の手が、人にとってどれくらい良く見えるか (0〜1 の順位)。
/// 勝率に加えて、スーテッド・つながり・ポケットペアを高く見る (よく知られた Chen の点数)
pub fn pre_feel(class: usize) -> f32 {
    static T: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        let mut score = vec![0.0f32; 169];
        for a in 0..52u8 {
            for b in 0..a {
                let (hi, lo) = ((a / 4).max(b / 4), (a / 4).min(b / 4));
                let of = |r: u8| match r { 12 => 10.0, 11 => 8.0, 10 => 7.0, 9 => 6.0, r => (r as f32 + 2.0) / 2.0 };
                let mut x = of(hi);
                if hi == lo {
                    x = (x * 2.0).max(5.0);
                } else {
                    x += if a % 4 == b % 4 { 2.0 } else { 0.0 };
                    let gap = hi - lo - 1;
                    x -= [0.0, 1.0, 2.0, 4.0, 5.0][gap.min(4) as usize];
                    x += if gap <= 1 && hi < 10 { 1.0 } else { 0.0 };
                    x += lo as f32 * 0.01; // 同点は低いほうのカードで決める
                }
                score[class_of(a, b)] = x;
            }
        }
        let all: f32 = (0..169).map(class_combos).sum();
        (0..169).map(|c| (0..169).map(|j| class_combos(j) * if score[j] < score[c] { 1.0 } else if score[j] == score[c] { 0.5 } else { 0.0 }).sum::<f32>() / all).collect()
    })[class]
}

impl Traits {
    pub fn is_neutral(&self) -> bool {
        *self == Traits::default()
    }
    pub fn clamp(self) -> Traits {
        let c = |x: f32| if x.is_finite() { x.clamp(-1.0, 1.0) } else { 0.0 };
        Traits { loose: c(self.loose), aggressive: c(self.aggressive), bluff: c(self.bluff), sticky: c(self.sticky), habit: self.habit }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Persona {
    pub id: &'static str,
    pub kind: &'static str,
    pub about: &'static str,
    pub traits: Traits,
    /// 大きく負けた後に荒れる度合い (0〜1)
    pub tilt: f32,
}

const fn t(loose: f32, aggressive: f32, bluff: f32, sticky: f32) -> Traits {
    Traits { loose, aggressive, bluff, sticky, habit: None }
}

pub const PERSONAS: [Persona; 6] = [
    Persona { id: "theory", kind: "理論派", about: "均衡どおりに打つ。癖がなく、つけ込む隙もない", traits: t(0.0, 0.0, 0.0, 0.0), tilt: 0.0 },
    Persona { id: "station", kind: "粘り屋", about: "最後まで見たがり、なかなか降りない。自分からはあまり攻めない", traits: t(0.6, -0.5, -0.7, 0.9), tilt: 0.2 },
    Persona { id: "nit", kind: "慎重派", about: "強い手だけで参加し、大きなベットにはすぐ降りる", traits: t(-0.7, -0.2, -0.8, -0.8), tilt: 0.0 },
    Persona { id: "maniac", kind: "強気", about: "手が弱くてもどんどん攻める。ブラフがとても多い", traits: t(0.6, 0.9, 1.0, 0.2), tilt: 0.4 },
    Persona { id: "emotional", kind: "感情型", about: "普段は普通だが、大きく負けると数ハンド荒れる", traits: t(0.2, 0.0, -0.1, 0.2), tilt: 1.0 },
    Persona { id: "regular", kind: "常連", about: "参加は絞り、強い手はしっかり攻める。ブラフは少なめ", traits: t(-0.25, 0.5, -0.4, -0.2), tilt: 0.1 },
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Move {
    Fold,
    /// チェックまたはコール
    Passive,
    Aggressive,
}

pub fn kind_of(name: &str) -> Move {
    match name {
        "fold" => Move::Fold,
        "check" | "call" | "limp" => Move::Passive,
        _ => Move::Aggressive,
    }
}

/// 均衡の頻度 p を、性格か実際の癖に沿って変える
pub fn bend(tr: &Traits, scene: &Setting, moves: &[Move], p: &mut [f32], sight: Sight) {
    if tr.is_neutral() || p.len() < 2 {
        return;
    }
    if let Some(h) = tr.habit {
        return h.bend(scene, moves, p, sight);
    }
    let preflop = scene.street == 0;
    let s = sight.rank.clamp(0.0, 1.0);
    let ramp = |x: f32| (x * 2.0).clamp(0.0, 1.0);
    let stay = if preflop { tr.loose } else { tr.sticky };
    let weak = ramp(0.5 - s); // 弱い手ほど 1
    let facing = moves[0] == Move::Fold;
    let can_call = moves.contains(&Move::Passive);
    let first_raise = moves.iter().position(|m| *m == Move::Aggressive);
    for (i, m) in moves.iter().enumerate() {
        let (bias, leak) = match m {
            Move::Fold => (-1.1 * stay, 0.45 * (-stay).max(0.0) * (1.0 - s)),
            Move::Passive if facing => (0.5 * stay, 0.6 * stay.max(0.0) * ramp(s - 0.25)),
            Move::Passive => (-0.5 * tr.aggressive, 0.4 * (-tr.aggressive).max(0.0)),
            Move::Aggressive => {
                let bias = tr.aggressive * (1.0 - weak) + 1.3 * tr.bluff * weak;
                let mut leak = 0.0;
                if Some(i) == first_raise {
                    let k = if facing { 0.35 } else { 1.0 };
                    leak = k * (0.4 * tr.aggressive.max(0.0) * s + 0.45 * tr.bluff.max(0.0) * weak);
                    if preflop && !can_call {
                        leak += 0.6 * tr.loose.max(0.0) * ramp(s - 0.3);
                    }
                }
                (bias, leak)
            }
        };
        p[i] = p[i] * bias.exp() + leak;
    }
    let sum: f32 = p.iter().sum();
    p.iter_mut().for_each(|x| *x /= sum);
}

#[cfg(test)]
mod tests {
    use super::*;
    const FACING: [Move; 3] = [Move::Fold, Move::Passive, Move::Aggressive];

    fn run(id: &str, moves: &[Move], p: &[f32], s: f32) -> Vec<f32> {
        let mut v = p.to_vec();
        bend(&PERSONAS.iter().find(|x| x.id == id).unwrap().traits, &Setting::post(1, 0.6, Lead::Open, false), moves, &mut v, Sight { rank: s, feel: s });
        assert!((v.iter().sum::<f32>() - 1.0).abs() < 1e-5);
        v
    }

    #[test]
    fn personalities_differ_as_described() {
        let base = [0.5, 0.4, 0.1];
        assert_eq!(run("theory", &FACING, &base, 0.5), base);
        assert!(run("station", &FACING, &base, 0.5)[0] < 0.25);
        assert!(run("nit", &FACING, &base, 0.5)[0] > 0.65);
        let open = [Move::Passive, Move::Aggressive];
        assert!(run("maniac", &open, &[0.8, 0.2], 0.1)[1] > 0.5);
        assert!(run("station", &open, &[0.8, 0.2], 0.1)[1] < 0.1);
        // 慎重派でも最強クラスの手は降りない
        assert!(run("nit", &FACING, &[0.0, 0.6, 0.4], 0.99)[0] < 0.02);
    }
}
