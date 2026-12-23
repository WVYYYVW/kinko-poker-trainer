//! 対戦相手の性格。均衡戦略を「癖」に沿って崩す。
//!
//! 癖は自分の手の強さ (今のボードでの順位) だけで決まる関数にしてあり、
//! 対戦で使う打ち方と、搾取の計算で仮定する打ち方が完全に一致する。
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
}

impl Traits {
    pub fn is_neutral(&self) -> bool {
        *self == Traits::default()
    }
    pub fn clamp(self) -> Traits {
        let c = |x: f32| if x.is_finite() { x.clamp(-1.0, 1.0) } else { 0.0 };
        Traits { loose: c(self.loose), aggressive: c(self.aggressive), bluff: c(self.bluff), sticky: c(self.sticky) }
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
    Traits { loose, aggressive, bluff, sticky }
}

pub const PERSONAS: [Persona; 6] = [
    Persona { id: "theory", kind: "理論派", about: "均衡どおりに打つ。癖がなく、つけ込む隙もない", traits: t(0.0, 0.0, 0.0, 0.0), tilt: 0.0 },
    Persona { id: "station", kind: "粘り屋", about: "最後まで見たがり、なかなか降りない。自分からはあまり攻めない", traits: t(0.6, -0.5, -0.7, 0.9), tilt: 0.2 },
    Persona { id: "nit", kind: "慎重派", about: "強い手だけで参加し、大きなベットにはすぐ降りる", traits: t(-0.7, -0.2, -0.8, -0.8), tilt: 0.0 },
    Persona { id: "maniac", kind: "強気", about: "手が弱くてもどんどん攻める。ブラフがとても多い", traits: t(0.6, 0.9, 1.0, 0.2), tilt: 0.4 },
    Persona { id: "emotional", kind: "感情型", about: "普段は普通だが、大きく負けると数ハンド荒れる", traits: t(0.2, 0.0, -0.1, 0.2), tilt: 1.0 },
    Persona { id: "regular", kind: "常連", about: "参加は絞り、強い手はしっかり攻める。ブラフは少なめ", traits: t(-0.25, 0.5, -0.4, -0.2), tilt: 0.1 },
];

#[derive(Clone, Copy, PartialEq)]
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

/// 均衡の頻度 p を性格に沿って変える。strength は手の強さの順位 (0〜1)
pub fn bend(tr: &Traits, preflop: bool, moves: &[Move], p: &mut [f32], strength: f32) {
    if tr.is_neutral() || p.len() < 2 {
        return;
    }
    let s = strength.clamp(0.0, 1.0);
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
        bend(&PERSONAS.iter().find(|x| x.id == id).unwrap().traits, false, moves, &mut v, s);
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
