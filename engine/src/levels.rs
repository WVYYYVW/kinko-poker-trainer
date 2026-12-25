//! 相手の強さ。公開されているハンド履歴から、強さの段階ごとの打ち方を数え、それを再現する相手を用意する。
//!
//! 段階の分け方と数値の決め方は engine/examples/habits.rs と census.rs。
//! 元のデータ: Juho Kim「Poker Hand Histories」(CC BY 4.0、https://zenodo.org/records/13997158) の集計値だけを使う。
use crate::persona::{Habit, Persona, Traits, PERSONAS};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

/// 段階の中の、打ち方の型
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Kind {
    pub id: String,
    pub kind: String,
    pub about: String,
    /// 段階の中での割合 (ハンド数の比)
    pub share: f32,
    /// 実際のデータでの統計 (%)。画面の説明に使う
    pub stats: Stats,
    pub habit: Habit,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Stats {
    /// 参加率、プリフロップでレイズした率、最初の参加がリンプの率
    pub vpip: f32,
    pub pfr: f32,
    pub limp: f32,
    /// レイズされた時に降りる率、フロップ・ターン・リバーのベットに降りる率
    pub fold_pre: f32,
    pub fold: [f32; 3],
    /// 攻めた側としてフロップで打つ率、受けた側から先に打つ率
    pub cbet: f32,
    pub donk: f32,
    /// ショーダウンまで行く率
    pub wtsd: f32,
    /// 100 ハンドあたりの収支 (BB) と、その誤差 (標準誤差)
    pub win: f32,
    pub err: f32,
    pub people: u32,
    pub hands: u64,
}

/// 強さの段階
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Tier {
    pub id: String,
    pub name: String,
    pub about: String,
    pub stats: Stats,
    /// 記録全体に占める割合 (ハンド数の比)
    pub share: f32,
    pub kinds: Vec<Kind>,
}

/// いろいろな強さが混ざった卓
pub const ANY: &str = "levels";

pub fn tiers() -> &'static [Tier] {
    static T: OnceLock<Vec<Tier>> = OnceLock::new();
    T.get_or_init(|| serde_json::from_str(include_str!("../data/levels.json")).expect("levels.json"))
}

/// 段階ごとの相手。personas()[i] は tiers()[i] の型の順
fn personas() -> &'static [Vec<Persona>] {
    static P: OnceLock<Vec<Vec<Persona>>> = OnceLock::new();
    P.get_or_init(|| {
        let one = |k: &'static Kind| Persona { id: &k.id, kind: &k.kind, about: &k.about, traits: Traits { habit: Some(&k.habit), ..Default::default() }, tilt: 0.0 };
        tiers().iter().map(|t| t.kinds.iter().map(one).collect()).collect()
    })
}

pub fn known(id: &str) -> bool {
    id == ANY || tiers().iter().any(|t| t.id == id)
}

/// 段階 id の卓に座る相手と、実際にいた割合
pub fn cast(id: &str) -> Vec<(&'static Persona, f32)> {
    tiers()
        .iter()
        .zip(personas())
        .filter(|(t, _)| id == ANY || t.id == id)
        .flat_map(|(t, p)| t.kinds.iter().zip(p).map(move |(k, p)| (p, k.share * if id == ANY { t.share } else { 1.0 })))
        .collect()
}

/// 段階 id の相手を 1 人選ぶ。x は 0〜1 の乱数。型は、実際にいた割合で出る
pub fn draw(id: &str, x: f32) -> Option<Persona> {
    let list = cast(id);
    let mut left = x * list.iter().map(|l| l.1).sum::<f32>();
    for (p, w) in &list {
        left -= w;
        if left <= 0.0 {
            return Some((*p).clone());
        }
    }
    list.last().map(|l| l.0.clone())
}

/// 記録に残した id から探す
pub fn find(id: &str) -> Option<Persona> {
    PERSONAS.iter().chain(personas().iter().flatten()).find(|p| p.id == id).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 収録した数値がそろっていて、割合どおりに選ばれる
    #[test]
    fn data_is_sound() {
        let t = tiers();
        assert_eq!(t.len(), 5);
        let mut ids: Vec<&str> = t.iter().flat_map(|t| t.kinds.iter().map(|k| k.id.as_str()).chain([t.id.as_str()])).chain(PERSONAS.iter().map(|p| p.id)).collect();
        let n = ids.len();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), n, "id が重なっている");
        assert!((t.iter().map(|t| t.share).sum::<f32>() - 1.0).abs() < 0.01);
        for t in t {
            assert!((t.kinds.iter().map(|k| k.share).sum::<f32>() - 1.0).abs() < 0.01);
            for k in &t.kinds {
                assert!(k.habit.pre.iter().all(|r| r.iter().all(|x| (0.0..=1.0).contains(x))), "{}", k.id);
                assert!((0.0..=1.0).contains(&k.habit.own));
                assert!(find(&k.id).is_some());
            }
            let hit = |k: &Kind| (0..1000).filter(|i| draw(&t.id, (*i as f32 + 0.5) / 1000.0).unwrap().id == k.id).count() as f32 / 1000.0;
            assert!(t.kinds.iter().all(|k| (hit(k) - k.share).abs() < 0.01));
        }
        // 強い段階ほど、参加とリンプが少なく、収支が良い
        assert!(t[..4].windows(2).all(|w| w[0].stats.vpip > w[1].stats.vpip && w[0].stats.limp > w[1].stats.limp && w[0].stats.win < w[1].stats.win));
        assert!(draw("nobody", 0.5).is_none() && find("nobody").is_none());
    }
}
