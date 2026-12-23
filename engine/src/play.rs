//! プリフロップからリバーまでの通し対戦。リング / S&G / MTT に対応。
//!
//! 簡略化: フロップに進むのは最大 2 人。オープン後に最初に参加した人以外は自動で降りる。
//! ヒーローの判断が残っている間、手前のボットはコール参加を控える。
use crate::{cards::*, explain::{self, Check, Context, Explain}, game::*, icm::Icm, persona::*, preflop::*, tree::*};
use serde::{Deserialize, Serialize};
use std::sync::{
    atomic::{AtomicBool, Ordering::Relaxed},
    Arc,
};
use std::time::Instant;

#[derive(Clone)]
pub struct Rng(u64);
impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed ^ 0x5DEE_CE66_D1CE_4E5B)
    }
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    pub fn f(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn pick(&mut self, p: &[f32]) -> usize {
        let mut x = self.f() * p.iter().sum::<f32>();
        for (i, w) in p.iter().enumerate() {
            if x < *w {
                return i;
            }
            x -= w;
        }
        p.iter().rposition(|w| *w > 0.0).unwrap_or(0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Ring,
    Sng,
    Mtt,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    Start,
    Bubble,
    Final,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Rules {
    pub format: Format,
    pub players: usize,
    pub stack: f32,
    pub open: f32,
    pub ante: f32,
    pub rake: f32,
    pub rake_cap: f32,
    /// MTT の参加人数
    pub entrants: usize,
    /// 何ハンドごとにブラインドが上がるか
    pub level_hands: usize,
    pub stage: Stage,
    /// 相手の性格の id、"mixed" (席ごとに別々)、"custom" (custom の値を全員に使う)
    pub opponent: String,
    #[serde(default)]
    pub custom: Traits,
    /// 許容する誤差 (ポット比 %) と、フロップ計算の上限時間 (秒)。先に届いたほうで止める
    pub target: f32,
    pub limit: f32,
    /// フロップのベットサイズを 2 種類にする (計算は重くなる)
    pub two_sizes: bool,
    /// 明らかなフォールドは自動で処理して次のハンドへ
    pub skip_easy: bool,
    /// レッスン練習用: この種類の判断が来るハンドだけを配る (リングのみ)
    #[serde(default)]
    pub focus: Option<String>,
    /// アンティを BB の席だけが払う (ante はその 1 人分の額)
    #[serde(default)]
    pub bb_ante: bool,
    /// ブラインドの表。空なら標準の表を level_hands ごとに進む
    #[serde(default)]
    pub levels: Vec<Level>,
    /// MTT の 1 卓の人数。残りが 6 人以下になると 1 卓にまとまる (0 なら 6 人)
    #[serde(default)]
    pub seats: usize,
    /// 順位ごとの賞の比率 (合計は自由)。空なら標準の比率
    #[serde(default)]
    pub prizes: Vec<f32>,
    /// 入賞とみなす人数 (0 なら賞のある順位まで)
    #[serde(default)]
    pub paid: usize,
}

/// ブラインド表の 1 段
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Level {
    /// 最初の BB の何倍か
    pub bb: f32,
    /// SB が BB の何倍か
    pub sb: f32,
    /// この段のハンド数
    pub hands: usize,
}

const LEVELS: [f32; 16] = [1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0, 16.0, 24.0, 32.0, 48.0, 64.0, 96.0, 128.0, 192.0];
const POSTFLOP: [&str; 4] = ["preflop", "flop", "turn", "river"];

#[derive(Clone, Debug, Serialize)]
pub struct Event {
    pub street: &'static str,
    pub pos: usize,
    /// fold / check / call / limp / bet / raise / allin / win
    pub action: &'static str,
    /// そのストリートの合計額 (win は獲得額)
    pub amount: f32,
}

/// 記録から作り直す時の 1 行動。Event のうち必要な部分だけ
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Past {
    pub pos: usize,
    pub action: String,
    pub amount: f32,
}

/// 配る直前の状態。これと行動の記録があれば、ハンドのどの時点でも作り直せる
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Save {
    pub rules: Rules,
    /// u64 は JavaScript の数値に収まらないので文字にする
    rng: String,
    chips: Vec<f32>,
    /// (性格の id、荒れている残りハンド数、観察した傾向)
    foes: Vec<(String, u32, Tendency)>,
    others: usize,
    others_chips: f32,
    button: usize,
    level: usize,
    hands_in_level: usize,
    hand_no: usize,
    skipped: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct Choice {
    pub action: &'static str,
    pub amount: f32,
    pub freq: f32,
    pub ev: f32,
}

/// ヒーローの 1 判断の採点
#[derive(Clone, Debug, Serialize)]
pub struct Record {
    pub street: &'static str,
    pub situation: String,
    pub cards: [Card; 2],
    pub board: Vec<Card>,
    pub pos: usize,
    pub versus: usize,
    pub pot: f32,
    pub choices: Vec<Choice>,
    pub chosen: usize,
    pub loss: f32,
    /// best / good / inaccuracy / mistake / blunder
    pub grade: &'static str,
    /// レンジ全体の戦略 [action * 169 + class] とレンジの重み
    pub grid: Vec<f32>,
    pub range: Vec<f32>,
    /// 計算誤差の目安 (ポット比 %)。プリフロップは近似モデル
    pub accuracy: Option<f32>,
    pub checks: Vec<Check>,
    /// Claude に渡す文章
    pub prompt: String,
    /// 相手の性格と、それに合わせた場合の EV。ハンドが終わるまで view に載せない
    pub foe: Option<Character>,
    pub exploit: Option<Exploit>,
    /// 終了後に prompt の末尾へ足す文章
    #[serde(skip)]
    secret: String,
}

/// 分析で見せる相手の性格
#[derive(Clone, Debug, Serialize)]
pub struct Character {
    pub kind: &'static str,
    pub about: &'static str,
    /// このハンドの間、荒れていたか
    pub tilted: bool,
}

impl Record {
    /// 画面に渡す形。ハンドが終わるまで性格に関わるものを外す
    fn published(mut self, done: bool) -> Record {
        if done {
            self.prompt.push_str(&self.secret);
        } else {
            self.foe = None;
            self.exploit = None;
            self.secret.clear();
        }
        self
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Seat {
    pub pos: usize,
    pub player: usize,
    pub name: String,
    /// ハンド開始時のスタック (アンティ後、ブラインド込み) と強制ベット。進行の再生に使う
    pub start: f32,
    pub blind: f32,
    pub stack: f32,
    pub bet: f32,
    pub folded: bool,
    pub hero: bool,
    /// ヒーロー以外はハンド終了後のみ
    pub cards: Option<[Card; 2]>,
    /// 性格。ハンド終了後のみ
    pub character: Option<Character>,
    pub stats: Tendency,
    /// ボードの枚数ごとの役。見えている手だけ
    pub made: Vec<Made>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Made {
    pub board: usize,
    pub name: &'static str,
    pub cards: Vec<Card>,
}

/// 全額が入った後、残りのボードを開く間の勝率
#[derive(Clone, Debug, Serialize)]
pub struct Odds {
    pub board: usize,
    pub pos: [usize; 2],
    /// pos[0] の勝率
    pub share: f32,
}

/// 観察できた傾向。実際に判断した回数だけ数える
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct Tendency {
    pub hands: u32,
    pub entered: u32,
    pub raised: u32,
    pub faced: u32,
    pub folded: u32,
}

/// 相手の癖に合わせた場合の EV
#[derive(Clone, Debug, Serialize)]
pub struct Exploit {
    pub ev: Vec<f32>,
    pub best: usize,
    /// 均衡で最善の手を選んだ場合と比べた得
    pub gain: f32,
}

#[derive(Clone)]
struct Foe {
    persona: Persona,
    /// 荒れている残りハンド数
    tilt: u32,
    stats: Tendency,
}

#[derive(Clone, Debug, Serialize)]
pub struct Decision {
    pub actions: Vec<(&'static str, f32)>,
    pub to_call: f32,
}

#[derive(Clone, Debug, Serialize)]
pub struct HandResult {
    /// ヒーローの増減 (BB)
    pub net: f32,
    pub winner: usize,
    pub showdown: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct Tourney {
    pub remaining: usize,
    pub entrants: usize,
    pub paid: usize,
    pub average: f32,
    pub level: usize,
    pub next_level_in: usize,
    pub icm: bool,
    /// 終了時の順位と賞金割合
    pub place: Option<usize>,
    pub prize: f32,
}

#[derive(Clone, Debug, Serialize)]
pub struct View {
    pub hand_no: usize,
    pub skipped: usize,
    /// 今の 1BB が、最初の 1BB の何倍か。チップの数で表示する時に使う
    pub scale: f32,
    pub street: &'static str,
    pub seats: Vec<Seat>,
    pub board: Vec<Card>,
    pub pot: f32,
    pub antes: f32,
    /// 今のブラインドとアンティ [SB, アンティ] (BB 単位)
    pub blinds: [f32; 2],
    pub bb_ante: bool,
    pub log: Vec<Event>,
    pub odds: Vec<Odds>,
    pub decision: Option<Decision>,
    pub records: Vec<Record>,
    pub result: Option<HandResult>,
    pub tourney: Option<Tourney>,
    pub finished: bool,
    /// 後から作り直すためのデータ。相手の性格を含むので、ハンドが終わってから載せる
    pub save: Option<Save>,
}

#[derive(Clone)]
struct Hand {
    origin: Save,
    cfg: PreflopConfig,
    pre: Preflop,
    /// 位置 → プレイヤー番号
    who: [usize; 6],
    cards: [[Card; 2]; 6],
    deck: [Card; 5],
    hero: usize,
    /// アンティ後の開始スタック、総投資 (アンティ除く)、このストリートの投資
    start: [f32; 6],
    /// start の写し (精算後も残す)
    begin: [f32; 6],
    /// 配った時点での相手の性格 (荒れた状態は精算で変わるため写しを持つ)
    foes: [Character; 6],
    put: [f32; 6],
    bet: [f32; 6],
    folded: [bool; 6],
    acted: [bool; 6],
    log: Vec<Event>,
    records: Vec<Record>,
    board: Vec<Card>,
    odds: Vec<Odds>,
    // プリフロップの進行
    opener: Option<(usize, bool)>,
    caller: Option<usize>,
    depth: usize,
    ranges: [Vec<f32>; 6],
    post: Option<Post>,
    result: Option<HandResult>,
    /// ヒーローの番なら局面
    turn: Option<Turn>,
}

#[derive(Clone)]
enum Turn {
    Pre(usize), // charts の番号
    Post(NodeInfo),
}

#[derive(Clone)]
struct Post {
    game: Arc<Game>,
    path: Vec<Step>,
    /// OOP, IP の位置
    pos: [usize; 2],
    accuracy: f32,
    /// このストリートの開始時の投資額
    base: f32,
}

#[derive(Clone)]
pub struct Session {
    pub rules: Rules,
    rng: Rng,
    chips: Vec<f32>, // 最初の BB 単位
    foes: Vec<Foe>,
    others: usize,
    others_chips: f32,
    entrants: usize,
    payouts: Vec<f32>,
    button: usize,
    level: usize,
    hands_in_level: usize,
    hand_no: usize,
    skipped: usize,
    hand: Option<Hand>,
    place: Option<usize>,
    /// 計算時間の倍率 (テスト用に短縮できる)
    pub time_scale: f32,
    /// 立てると計算を途中でやめる (先読みの取り消し)
    pub cancel: Arc<AtomicBool>,
    cache: Option<Preflop>,
    /// 巻き戻し用: ここに書かれた分までは、全員が記録どおりに行動する
    script: Vec<Past>,
    /// 記録どおりの進行が終わったら、相手の手札と残りのカードを引き直す (乱数の種)
    redraw: Option<u64>,
    /// 巻き戻した後のハンドが、元と同じ配りにならないようにする
    fresh: Option<u64>,
}

fn payouts(format: Format, entrants: usize) -> Vec<f32> {
    let n = match format {
        Format::Mtt => (entrants as f32 * 0.15).round().max(2.0) as usize,
        _ if entrants >= 4 => return vec![0.65, 0.35],
        _ => return vec![1.0],
    };
    let w: Vec<f32> = (1..=n).map(|i| (i as f32).powf(-0.9)).collect();
    let s: f32 = w.iter().sum();
    w.iter().map(|x| x / s).collect()
}

fn grade(loss: f32, freq: f32, pot: f32) -> &'static str {
    let r = loss / pot.max(1.0);
    if loss < 0.005 || r < 0.005 || freq >= explain::MIXED {
        if freq > 0.15 { "best" } else { "good" }
    } else if r < 0.02 {
        "good"
    } else if r < 0.06 {
        "inaccuracy"
    } else if r < 0.15 {
        "mistake"
    } else {
        "blunder"
    }
}

fn persona(r: &Rules, mixed: usize) -> Persona {
    match r.opponent.as_str() {
        "mixed" => PERSONAS[mixed].clone(),
        "custom" => Persona { id: "custom", kind: "自分で設定", about: "設定した傾向どおりに打つ", traits: r.custom.clamp(), tilt: 0.0 },
        id => PERSONAS.iter().find(|p| p.id == id).unwrap_or(&PERSONAS[0]).clone(),
    }
}

impl Foe {
    fn character(&self) -> Character {
        Character { kind: self.persona.kind, about: self.persona.about, tilted: self.tilt > 0 }
    }
    /// 荒れている間は、参加が広がり攻撃的になる
    fn traits(&self) -> Traits {
        let k = if self.tilt > 0 { self.persona.tilt } else { 0.0 };
        let t = self.persona.traits;
        Traits { loose: t.loose + 0.6 * k, aggressive: t.aggressive + 0.6 * k, bluff: t.bluff + 0.9 * k, sticky: t.sticky + 0.5 * k }.clamp()
    }
}

/// 169 種類の手の強さの順位 (ランダムな手に対する勝率順)
fn class_rank(c: usize) -> f32 {
    static T: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        let e: Vec<f32> = (0..169).map(|h| (0..169).map(|j| probability(h, j) * equity(h, j)).sum()).collect();
        (0..169).map(|h| (0..169).filter(|&j| e[j] < e[h]).map(class_combos).sum::<f32>() / 1326.0).collect()
    })[c]
}

impl Rules {
    fn level_count(&self) -> usize {
        if self.levels.is_empty() { LEVELS.len() } else { self.levels.len() }
    }
    fn level(&self, i: usize) -> Level {
        self.levels.get(i).copied().unwrap_or(Level { bb: LEVELS[i.min(LEVELS.len() - 1)], sb: 0.5, hands: self.level_hands })
    }
}

impl Session {
    pub fn new(rules: Rules, seed: u64) -> Result<Session, String> {
        let r = &rules;
        if r.format != Format::Mtt && !(2..=6).contains(&r.players) {
            return Err("人数は 2〜6 人にしてください".into());
        }
        if !(5.0..=300.0).contains(&r.stack) {
            return Err("スタックは 5〜300BB にしてください".into());
        }
        if r.format == Format::Mtt && !(7..=1000).contains(&r.entrants) {
            return Err("参加人数は 7〜1000 人にしてください".into());
        }
        if r.format != Format::Ring && !(1..=200).contains(&r.level_hands) {
            return Err("ブラインドの上昇間隔は 1〜200 ハンドにしてください".into());
        }
        if r.levels.len() > 40 || r.levels.iter().any(|l| !(1.0..=1e5).contains(&l.bb) || !(0.1..=1.0).contains(&l.sb) || !(1..=1000).contains(&l.hands)) {
            return Err("ブラインドの表が正しくありません".into());
        }
        if !(r.seats == 0 || (2..=6).contains(&r.seats)) || r.prizes.iter().any(|p| !(0.0..=1e6).contains(p)) || !r.prizes.is_empty() && r.prizes.iter().sum::<f32>() <= 0.0 {
            return Err("卓の人数か賞の比率が正しくありません".into());
        }
        let mut rng = Rng::new(seed);
        let entrants = if r.format == Format::Mtt { r.entrants } else { r.players };
        let pay = if r.prizes.is_empty() {
            payouts(r.format, entrants)
        } else {
            let p = &r.prizes[..r.prizes.len().min(entrants)];
            p.iter().map(|x| x / p.iter().sum::<f32>()).collect()
        };
        let paid = if r.paid > 0 { r.paid.min(pay.len()) } else { pay.len() };
        let total = entrants as f32 * r.stack;
        let remaining = match (r.format, r.stage) {
            (Format::Ring, _) | (_, Stage::Start) => entrants,
            (_, Stage::Bubble) => (paid + if r.format == Format::Mtt { (paid / 8).max(1) } else { 1 }).clamp(2, entrants),
            (Format::Mtt, Stage::Final) => 6,
            (_, Stage::Final) => paid.max(2).min(entrants),
        };
        let table = remaining.min(if r.format != Format::Mtt { r.players } else if remaining <= 6 || r.seats == 0 { 6 } else { r.seats });
        let avg = total / remaining as f32;
        // 途中開始では席ごとにスタックをばらつかせる
        let mut chips: Vec<f32> = (0..table).map(|_| if remaining == entrants { avg } else { avg * (0.35 + 1.3 * rng.f()) }).collect();
        let others = remaining - table;
        if others == 0 {
            let k = total / chips.iter().sum::<f32>();
            chips.iter_mut().for_each(|c| *c *= k);
        }
        let others_chips = if others == 0 { 0.0 } else { total - chips.iter().sum::<f32>() };
        // 途中開始のブラインドは平均 20〜30BB 前後に合わせる
        let level = if remaining == entrants { 0 } else { (0..r.level_count()).rfind(|&i| avg / r.level(i).bb >= 18.0).unwrap_or(0) };
        if !(0.05..=10.0).contains(&r.target) || !(0.5..=300.0).contains(&r.limit) {
            return Err("許容誤差は 0.05〜10%、計算時間は 0.5〜300 秒にしてください".into());
        }
        if !["mixed", "custom"].contains(&r.opponent.as_str()) && !PERSONAS.iter().any(|p| p.id == r.opponent) {
            return Err("相手の性格が見つかりません".into());
        }
        // 混合では、まず全種類が 1 人ずつ出るように並べる
        let mut order: Vec<usize> = (0..PERSONAS.len()).collect();
        (0..order.len()).for_each(|i| {
            let j = i + rng.below(order.len() - i);
            order.swap(i, j);
        });
        let foes = (0..6).map(|i| Foe { persona: persona(r, order[i]), tilt: 0, stats: Default::default() }).collect();
        let button = rng.below(table);
        let s = Session {
            rng,
            chips,
            foes,
            others,
            others_chips,
            entrants,
            payouts: pay,
            button,
            level,
            hands_in_level: 0,
            hand_no: 0,
            skipped: 0,
            hand: None,
            place: None,
            time_scale: 1.0,
            cancel: Default::default(),
            cache: None,
            script: vec![],
            redraw: None,
            fresh: None,
            rules,
        };
        s.config(&s.positions()).0.validate()?;
        Ok(s)
    }

    fn bb(&self) -> f32 {
        if self.rules.format == Format::Ring { 1.0 } else { self.rules.level(self.level).bb }
    }

    /// 入賞とみなす人数
    fn paid(&self) -> usize {
        if self.rules.paid > 0 { self.rules.paid.min(self.payouts.len()) } else { self.payouts.len() }
    }

    fn remaining(&self) -> usize {
        self.others + self.chips.iter().filter(|c| **c > 0.0).count()
    }

    /// 位置 → プレイヤー番号 (空席は usize::MAX)
    fn positions(&self) -> [usize; 6] {
        let n = self.chips.len();
        let order: Vec<usize> = (0..n).map(|i| (self.button + i) % n).filter(|&i| self.chips[i] > 0.0).collect();
        let k = order.len();
        let slots: Vec<usize> = if k == 2 { vec![4, 5] } else { [3, 4, 5].into_iter().chain(6 - k..3).collect() };
        let mut w = [usize::MAX; 6];
        slots.iter().zip(&order).for_each(|(s, p)| w[*s] = *p);
        w
    }

    fn config(&self, who: &[usize; 6]) -> (PreflopConfig, bool) {
        let r = &self.rules;
        let bb = self.bb();
        let players = who.iter().filter(|w| **w != usize::MAX).count();
        let mut st = [0.0; 6];
        (0..6).filter(|&i| who[i] != usize::MAX).for_each(|i| st[i] = self.chips[who[i]] / bb);
        // 入賞が遠いうちは ICM の影響がほぼ無いのでチップ期待値で計算する
        let icm = r.format == Format::Sng || r.format == Format::Mtt && (self.entrants <= 18 || self.remaining() <= self.payouts.len() * 8 / 5 + 1);
        let cfg = PreflopConfig {
            players,
            stack: r.stack.min(500.0),
            stacks: Some(st),
            ante: r.ante,
            bb_ante: r.bb_ante,
            sb: if r.format == Format::Ring { 0.5 } else { r.level(self.level).sb },
            open: r.open,
            open_sb: if r.open <= 1.0 { r.open } else { r.open.max(3.0).min(r.open + 0.5) },
            rake: if r.format == Format::Ring { r.rake } else { 0.0 },
            rake_cap: r.rake_cap,
            icm: icm.then(|| Icm {
                payouts: self.payouts.clone(),
                others: self.others,
                other_stack: if self.others > 0 { self.others_chips / self.others as f32 / bb } else { 0.0 },
            }),
        };
        (cfg, icm)
    }

    pub fn next_hand(&mut self) -> Result<View, String> {
        if self.hand.as_ref().is_some_and(|h| h.result.is_none()) {
            return Err("ハンドの途中です".into());
        }
        if self.place.is_some() {
            return Err("トーナメントは終了しています".into());
        }
        self.skipped = 0;
        for tries in 0..200 {
            if self.cancel.load(Relaxed) {
                return Err("取り消しました".into());
            }
            self.deal()?;
            self.run()?;
            let easy = match &self.hand {
                Some(Hand { turn: Some(Turn::Pre(c)), pre, cards, hero, .. }) => {
                    pre.charts[*c].actions[0] == "fold" && pre.charts[*c].freq[class_of(cards[*hero][0], cards[*hero][1])] > 0.98
                }
                Some(h) => h.turn.is_none(),
                None => false,
            };
            let off_topic = self.rules.format == Format::Ring
                && self.rules.focus.as_ref().is_some_and(|f| match &self.hand {
                    Some(Hand { turn: Some(Turn::Pre(c)), pre, .. }) => pre.charts[*c].kind != f,
                    _ => true,
                });
            if !off_topic && (!easy || !self.rules.skip_easy) || self.place.is_some() || tries == 199 {
                break;
            }
            if self.hand.as_ref().unwrap().turn.is_some() {
                self.apply_hero(0)?;
                self.run()?;
            }
            if self.place.is_some() {
                break;
            }
            self.skipped += 1;
        }
        Ok(self.view())
    }

    /// 今の状態 (配る直前) を保存する
    fn save(&self) -> Save {
        Save {
            rules: self.rules.clone(),
            rng: self.rng.0.to_string(),
            chips: self.chips.clone(),
            foes: self.foes.iter().map(|f| (f.persona.id.to_string(), f.tilt, f.stats)).collect(),
            others: self.others,
            others_chips: self.others_chips,
            button: self.button,
            level: self.level,
            hands_in_level: self.hands_in_level,
            hand_no: self.hand_no,
            skipped: self.skipped,
        }
    }

    /// 保存した状態から、そのハンドを配ったところまで作り直す
    pub fn restore(save: &Save) -> Result<Session, String> {
        let bad = || "この記録は読み取れません".to_string();
        let mut s = Session::new(save.rules.clone(), 0)?;
        let n = save.chips.len();
        if !(2..=6).contains(&n) || save.button >= n || save.level >= save.rules.level_count() || save.foes.len() != 6 || save.chips.iter().any(|c| !c.is_finite() || *c < 0.0) {
            return Err(bad());
        }
        s.rng = Rng(save.rng.parse().map_err(|_| bad())?);
        s.chips = save.chips.clone();
        for (f, (id, tilt, stats)) in s.foes.iter_mut().zip(&save.foes) {
            let i = PERSONAS.iter().position(|p| p.id == id);
            f.persona = if id == "custom" { persona(&save.rules, 0) } else { PERSONAS[i.ok_or_else(bad)?].clone() };
            f.tilt = *tilt;
            f.stats = *stats;
        }
        s.others = save.others;
        s.others_chips = save.others_chips;
        s.button = save.button;
        s.level = save.level;
        s.hands_in_level = save.hands_in_level;
        s.hand_no = save.hand_no;
        s.skipped = save.skipped;
        s.deal()?;
        Ok(s)
    }

    /// 記録どおりに past の分だけ進め、その先は普通に続ける。
    /// redraw = (見えているボードの枚数, 乱数の種) なら、まだ見えていないカードを引き直す
    pub fn replay(&mut self, past: Vec<Past>, redraw: Option<(usize, u64)>, next: u64) -> Result<View, String> {
        if let Some((seen, seed)) = redraw {
            self.shuffle_rest(seen, &mut Rng::new(seed));
            self.redraw = Some(seed.rotate_left(17));
        }
        self.script = past;
        let r = self.run();
        self.script.clear();
        self.redraw = None;
        self.fresh = Some(next);
        r?;
        Ok(self.view())
    }

    /// 今のハンドの保存データと、ここまでの行動
    pub fn record(&self) -> Option<(Save, Vec<Past>)> {
        let h = self.hand.as_ref()?;
        Some((h.origin.clone(), h.log.iter().filter(|e| e.street != "end").map(|e| Past { pos: e.pos, action: e.action.into(), amount: e.amount }).collect()))
    }

    /// ここまでの行動の数
    pub fn steps(&self) -> usize {
        self.hand.as_ref().map_or(0, |h| h.log.len())
    }

    /// 記録に続きがあれば、この席が選んだ行動の番号
    fn scripted(&self, seat: usize, options: &[(&'static str, f32)]) -> Result<Option<usize>, String> {
        let h = self.hand.as_ref().unwrap();
        let Some(e) = self.script.get(h.log.len()) else { return Ok(None) };
        let same = |o: &(&'static str, f32)| o.0 == e.action && (["fold", "check", "call"].contains(&o.0) || (o.1 - e.amount).abs() < 0.02);
        match options.iter().position(same) {
            Some(a) if e.pos == seat => Ok(Some(a)),
            _ => Err("この記録は、今の版の計算では作り直せません".into()),
        }
    }

    /// 今の局面で選べる行動 (記録に残る名前と額)
    fn options(&self) -> Vec<(&'static str, f32)> {
        let h = self.hand.as_ref().unwrap();
        match &h.turn {
            Some(Turn::Pre(c)) => h.pre_options(*c),
            Some(Turn::Post(i)) => i.actions.iter().map(label).collect(),
            None => vec![],
        }
    }

    /// ボードの seen 枚目より後を、残りの山から引き直す
    fn shuffle_rest(&mut self, seen: usize, rng: &mut Rng) {
        let Some(h) = self.hand.as_mut() else { return };
        let seen = seen.max(h.board.len()).min(5);
        let used = h.cards.iter().flatten().chain(&h.deck[..seen]).fold(0u64, |m, c| m | 1 << c);
        let mut rest: Vec<Card> = (0..52).filter(|c| used >> c & 1 == 0).collect();
        for i in seen..5 {
            h.deck[i] = rest.swap_remove(rng.below(rest.len()));
        }
    }

    /// 相手の手札を、ここまでの行動に合う手の中から引き直す
    fn redeal(&mut self, seed: u64) -> Result<(), String> {
        let mut rng = Rng::new(seed);
        let h = self.hand.as_mut().unwrap();
        if h.result.is_some() {
            return Ok(());
        }
        let post = match &h.post {
            Some(p) => Some((p.pos, p.game.query(&p.path)?)),
            None => None,
        };
        for s in (h.cfg.first_seat()..6).filter(|s| *s != h.hero && !h.folded[*s]) {
            let used = (0..6).filter(|o| *o != s).flat_map(|o| h.cards[o]).chain(h.board.iter().copied()).fold(0u64, |m, c| m | 1 << c);
            let free = |c: &[Card; 2]| used >> c[0] & 1 == 0 && used >> c[1] & 1 == 0;
            let pool: Vec<([Card; 2], f32)> = match &post {
                Some((pos, i)) => {
                    let Some(p) = pos.iter().position(|q| *q == s) else { continue };
                    i.hands[p].iter().filter(|x| free(&x.cards)).map(|x| (x.cards, x.weight)).collect()
                }
                None => (0..52u8).flat_map(|a| (0..a).map(move |b| [a, b])).filter(|c| free(c)).map(|c| (c, h.ranges[s][class_of(c[0], c[1])])).collect(),
            };
            if pool.iter().map(|x| x.1).sum::<f32>() > 0.0 {
                h.cards[s] = pool[rng.pick(&pool.iter().map(|x| x.1).collect::<Vec<_>>())].0;
            }
        }
        self.shuffle_rest(0, &mut rng);
        self.rng = rng;
        Ok(())
    }

    fn deal(&mut self) -> Result<(), String> {
        if let Some(seed) = self.fresh.take() {
            self.rng = Rng::new(seed);
        }
        let origin = self.save();
        if self.rules.format == Format::Ring {
            self.chips = vec![self.rules.stack; self.rules.players];
        }
        let n = self.chips.len();
        loop {
            self.button = (self.button + 1) % n;
            if self.chips[self.button] > 0.0 {
                break;
            }
        }
        self.hand_no += 1;
        if self.rules.format != Format::Ring {
            self.hands_in_level += 1;
            if self.hands_in_level > self.rules.level(self.level).hands {
                self.hands_in_level = 1;
                self.level = (self.level + 1).min(self.rules.level_count() - 1);
            }
        }
        let who = self.positions();
        let (cfg, _) = self.config(&who);
        // リングは毎回同じ条件なので表を使い回す
        let pre = match self.cache.take() {
            Some(p) if p.config == cfg => p,
            _ => solve(&cfg, if self.time_scale < 0.1 { 60 } else { 400 })?, // テストでは粗く解く
        };
        self.cache = Some(pre.clone());
        let mut deck: Vec<Card> = (0..52).collect();
        for i in 0..17 {
            let j = i + self.rng.below(52 - i);
            deck.swap(i, j);
        }
        let hero = who.iter().position(|w| *w == 0).ok_or("席が見つかりません")?;
        let first = cfg.first_seat();
        let start: [f32; 6] = std::array::from_fn(|s| cfg.behind(s));
        let blinds: [f32; 6] = std::array::from_fn(|s| if s >= first { cfg.blind(s) } else { 0.0 });
        let foes = std::array::from_fn(|s| self.foes.get(who[s]).unwrap_or(&self.foes[0]).character()); // 空席は使われない
        self.hand = Some(Hand {
            origin,
            who,
            foes,
            cards: std::array::from_fn(|i| [deck[i * 2], deck[i * 2 + 1]]),
            deck: std::array::from_fn(|i| deck[12 + i]),
            hero,
            start,
            begin: start,
            put: blinds,
            bet: blinds,
            folded: std::array::from_fn(|s| s < first),
            acted: [false; 6],
            log: vec![],
            records: vec![],
            board: vec![],
            odds: vec![],
            opener: None,
            caller: None,
            depth: 0,
            ranges: std::array::from_fn(|_| vec![1.0; 169]),
            post: None,
            result: None,
            turn: None,
            cfg,
            pre,
        });
        Ok(())
    }

    fn foe(&self, pos: usize) -> &Foe {
        &self.foes[self.hand.as_ref().unwrap().who[pos]]
    }

    /// ヒーローの番かハンド終了まで進める
    fn run(&mut self) -> Result<(), String> {
        loop {
            let h = self.hand.as_ref().ok_or("ハンドがありません")?;
            if h.log.len() >= self.script.len() {
                if let Some(seed) = self.redraw.take() {
                    self.redeal(seed)?;
                }
            }
            let h = self.hand.as_ref().unwrap();
            if h.result.is_some() {
                return Ok(());
            }
            if h.turn.is_some() {
                let Some(a) = self.scripted(h.hero, &self.options())? else { return Ok(()) };
                self.apply_hero(a)?;
                continue;
            }
            if h.post.is_some() {
                self.run_post()?;
            } else {
                self.run_pre()?;
            }
        }
    }

    fn run_pre(&mut self) -> Result<(), String> {
        let h = self.hand.as_mut().unwrap();
        // 次に判断する席と使う表
        let next = match (h.opener, h.caller) {
            (None, _) => (h.cfg.first_seat()..5).find(|&s| !h.acted[s]).map(|s| ("rfi", s, s)),
            (Some((x, jam)), None) => (x + 1..6).find(|&s| !h.acted[s]).map(|s| (h.cfg.kind(x, jam, 0), s, x)),
            (Some((x, _)), Some(y)) => {
                let k = h.cfg.kind(x, false, h.depth);
                Some(if h.depth % 2 == 1 { (k, x, y) } else { (k, y, x) })
            }
        };
        let Some((kind, seat, versus)) = next else {
            // 全員降りた
            let w = h.opener.map_or(5, |o| o.0);
            return self.settle(w, false, None);
        };
        let ci = h.pre.charts.iter().position(|c| c.kind == kind && c.seat == seat && c.versus == versus).ok_or("レンジ表がありません")?;
        // 選べる行動が 1 つなら自動で進める
        if h.pre.charts[ci].actions.len() == 1 {
            return self.apply_pre(ci, 0);
        }
        if seat == h.hero {
            h.turn = Some(Turn::Pre(ci));
            return Ok(());
        }
        let (hero, waiting) = (h.hero, !h.acted[h.hero]);
        let c = &h.pre.charts[ci];
        let cl = class_of(h.cards[seat][0], h.cards[seat][1]);
        let na = c.actions.len();
        let mut p: Vec<f32> = (0..na).map(|a| c.freq[a * 169 + cl]).collect();
        let moves: Vec<Move> = c.actions.iter().map(|a| kind_of(a)).collect();
        // ヒーローの番が残っているなら、ボット同士で先に勝負を決めない
        if h_waits(kind, seat, hero, waiting) {
            return self.apply_pre(ci, 0);
        }
        let first = ["rfi", "vs_open", "vs_limp"].contains(&kind);
        let free = c.actions[0] == "check";
        bend(&self.foe(seat).traits(), true, &moves, &mut p, class_rank(cl));
        let mut a = self.rng.pick(&p);
        let options = self.hand.as_ref().unwrap().pre_options(ci);
        if let Some(x) = self.scripted(seat, &options)? {
            a = x;
        }
        if first {
            let who = self.hand.as_ref().unwrap().who[seat];
            let st = &mut self.foes[who].stats;
            st.hands += 1;
            st.entered += (a > 0 && !free || moves[a] == Move::Aggressive) as u32;
            st.raised += (moves[a] == Move::Aggressive) as u32;
        }
        self.apply_pre(ci, a)
    }

    fn apply_pre(&mut self, ci: usize, a: usize) -> Result<(), String> {
        let h = self.hand.as_mut().unwrap();
        let c = h.pre.charts[ci].clone();
        let s = c.seat;
        h.acted[s] = true;
        let (name, amount) = h.pre_options(ci)[a];
        for (r, f) in h.ranges[s].iter_mut().zip(c.action(a)) {
            *r *= f;
        }
        let act = c.actions[a];
        if act == "fold" {
            h.folded[s] = true;
            h.log.push(Event { street: "preflop", pos: s, action: "fold", amount: 0.0 });
        } else {
            h.bet[s] = amount;
            h.put[s] = amount;
            h.log.push(Event { street: "preflop", pos: s, action: name, amount: if name == "check" { 0.0 } else { amount } });
        }
        match (c.kind, act) {
            ("rfi", "fold") => {}
            ("rfi", _) => h.opener = Some((s, act == "allin")),
            ("vs_open" | "vs_limp" | "vs_jam", "fold") if h.caller.is_none() => {}
            (_, "fold") => return self.settle(c.versus, false, None),
            (_, "call" | "check") => {
                h.caller.get_or_insert(s);
                return self.to_flop(c.seat, c.versus);
            }
            _ => {
                if h.caller.is_none() {
                    h.caller = Some(s);
                }
                h.depth += 1;
            }
        }
        Ok(())
    }

    /// 2 人が残ってプリフロップ終了
    fn to_flop(&mut self, a: usize, b: usize) -> Result<(), String> {
        let h = self.hand.as_mut().unwrap();
        for s in 0..6 {
            if s != a && s != b && !h.folded[s] {
                h.folded[s] = true;
                h.log.push(Event { street: "preflop", pos: s, action: "fold", amount: 0.0 });
            }
        }
        let x = h.put[a].min(h.put[b]);
        h.put[a] = x;
        h.put[b] = x;
        h.bet = [0.0; 6];
        let left = (h.start[a] - x).min(h.start[b] - x);
        if left < 0.05 {
            return self.runout(a, b);
        }
        if a != h.hero && b != h.hero {
            // ボット同士: 簡易的に追加のベットを 1 回だけ想定してショーダウン
            let pot = h.cfg.dead() - h.cfg.blind(a) - h.cfg.blind(b) + 2.0 * x;
            let extra = ((self.rng.f() * 0.6 * pot * 10.0).round() / 10.0).min(left);
            let h = self.hand.as_mut().unwrap();
            h.put[a] += extra;
            h.put[b] += extra;
            return self.runout(a, b);
        }
        let pos = if h.cfg.in_position(a, b) { [b, a] } else { [a, b] };
        // 最後に攻めた人が主導権を持つ
        let last = h.log.iter().rev().find(|e| ["raise", "allin"].contains(&e.action)).map(|e| e.pos);
        let aggr = last.map(|l| (l == pos[1]) as usize);
        h.board = h.deck[..3].to_vec();
        let mut hands: Vec<Hands> = vec![];
        for p in pos {
            // 実際のハンドが均衡レンジ外でも計算に含める
            let mut r = h.ranges[p].clone();
            let max = r.iter().copied().fold(0.0, f32::max).max(1e-6);
            r.iter_mut().for_each(|x| {
                *x /= max;
                if *x < 0.02 {
                    *x = 0.0;
                }
            });
            let own = &mut r[class_of(h.cards[p][0], h.cards[p][1])];
            *own = own.max(0.02);
            hands.push(expand(&r, &h.board)?);
        }
        self.start_street([hands.remove(0), hands.remove(0)], pos, aggr)
    }

    fn start_street(&mut self, hands: [Hands; 2], pos: [usize; 2], aggressor: Option<usize>) -> Result<(), String> {
        let f = self.rules.limit;
        let limit = [f, (f * 0.25).max(0.4), (f * 0.1).max(0.25)];
        let scale = self.time_scale;
        let cancel = self.cancel.clone();
        let h = self.hand.as_mut().unwrap();
        let st = h.board.len() - 3;
        // 後のストリートほど速く解けるので、その分だけ目標を厳しくする
        let (target, two) = (self.rules.target * [1.0, 0.4, 0.1][st], self.rules.two_sizes);
        let base = h.put[pos[0]];
        let pot = pot_of(h);
        let stacks = [h.start[pos[0]] - base, h.start[pos[1]] - base];
        let z = |b: &[f32], r: &[f32], allin| Sizes { bets: b.to_vec(), raises: r.to_vec(), allin };
        let spr = stacks[0].min(stacks[1]) / pot;
        // 今のストリートは細かく、先のストリートは粗く読む
        let plan = |s: usize| -> Sizes {
            match (s as i32 - st as i32, s) {
                (0, 0) => z(if two { &[33.0, 75.0] } else { &[50.0] }, &[60.0], spr < 2.5),
                (0, 1) => z(&[40.0, 80.0], &[60.0], spr < 3.0),
                (0, 2) => z(&[33.0, 75.0, 130.0], &[70.0], spr < 4.0),
                (_, _) => z(&[75.0], if spr < 4.0 { &[60.0] } else { &[] }, spr < 1.5),
            }
        };
        let streets = std::array::from_fn(|s| if s < st { Default::default() } else { [plan(s), plan(s)] });
        let table = (h.cfg.first_seat()..6).filter(|s| !pos.contains(s)).map(|s| h.start[s] - h.put[s]).collect();
        let cfg = TreeConfig {
            pot,
            stack: stacks[0].min(stacks[1]),
            streets,
            max_bets: if st == 0 { 2 } else { 3 },
            allin_threshold: 0.67,
            donk: st > 0,
            aggressor,
            rake: h.cfg.rake,
            rake_cap: h.cfg.rake_cap,
            icm: h.cfg.icm.clone().map(|icm| Prize { icm, stacks, table }),
            step: 0.1,
        };
        let mut game = Game::from_hands(hands, &h.board, &cfg)?;
        // 広いレンジのフロップは 1 反復が重い。待ち時間が短い設定では、カードの一部ずつを通って反復を稼ぐ
        let wide = game.bytes() > 250_000_000 && scale > 0.0;
        if wide && limit[st] < 6.0 {
            game.part = [3, 3];
        }
        let end = limit[st] * scale * if wide { 1.4 } else { 1.0 };
        let least = if scale > 0.0 { 12 } else { 1 };
        let block = 20.max(game.part[0] * game.part[1]) as u32;
        let t = Instant::now();
        let spent = || t.elapsed().as_secs_f32();
        let mut acc;
        loop {
            // 誤差の計算も数反復ぶんの時間がかかるので、まとまって進むまでは測らない
            let (from, begin) = (game.iterations, spent());
            while game.iterations - from < block || spent() - begin < (end * 0.3).min(1.0) {
                if cancel.load(Relaxed) {
                    return Err("取り消しました".into());
                }
                game.step();
                // 時間切れでも最低限の反復は確保する。結果だけが必要な作り直し (scale = 0) では 1 回で足りる
                if spent() > end && game.iterations >= least {
                    break;
                }
            }
            acc = game.exploitability().0 / pot * 100.0;
            if acc < target || spent() > end {
                break;
            }
        }
        h.post = Some(Post { game: Arc::new(game), path: vec![], pos, accuracy: acc.max(0.0), base });
        Ok(())
    }

    fn run_post(&mut self) -> Result<(), String> {
        let h = self.hand.as_mut().unwrap();
        let post = h.post.as_ref().unwrap();
        let info = post.game.query(&post.path)?;
        let pos = post.pos;
        match info.kind {
            "fold" => self.settle(pos[info.player], false, None),
            "showdown" => self.runout(pos[0], pos[1]),
            "chance" => {
                h.bet = [0.0; 6];
                if info.stacks[0].min(info.stacks[1]) < 0.05 {
                    return self.runout(pos[0], pos[1]);
                }
                let st = POSTFLOP[h.board.len() - 2];
                let aggr = h
                    .log
                    .iter()
                    .rev()
                    .take_while(|e| e.street == st)
                    .find(|e| ["bet", "raise", "allin"].contains(&e.action))
                    .map(|e| (e.pos == pos[1]) as usize);
                h.board = h.deck[..h.board.len() + 1].to_vec();
                let card = *h.board.last().unwrap();
                let mut next: [Hands; 2] = Default::default();
                for p in 0..2 {
                    let max = info.hands[p].iter().map(|x| x.weight).fold(0.0, f32::max).max(1e-9);
                    let own = class_of(h.cards[pos[p]][0], h.cards[pos[p]][1]);
                    next[p] = info.hands[p]
                        .iter()
                        .filter(|x| !x.cards.contains(&card))
                        .map(|x| {
                            let w = x.weight / max;
                            let keep = class_of(x.cards[0], x.cards[1]) == own;
                            (x.cards, if keep { w.max(0.02) } else { w })
                        })
                        .filter(|x| x.1 > 0.01)
                        .collect();
                }
                self.start_street(next, pos, aggr)
            }
            _ => {
                let seat = pos[info.player];
                if info.actions.len() == 1 {
                    return self.apply_post(&info, 0); // 選択肢が無い時は自動で進める
                }
                if seat == h.hero {
                    h.turn = Some(Turn::Post(info));
                    return Ok(());
                }
                let me = find_hand(&info, h.cards[seat]).ok_or("ハンドが見つかりません")?;
                let moves: Vec<Move> = info.actions.iter().map(|a| kind_of(label(a).0)).collect();
                let (mut p, strength) = (me.strategy.clone(), me.strength);
                bend(&self.foe(seat).traits(), false, &moves, &mut p, strength);
                let mut a = self.rng.pick(&p);
                let options: Vec<_> = info.actions.iter().map(label).collect();
                if let Some(x) = self.scripted(seat, &options)? {
                    a = x;
                }
                if moves[0] == Move::Fold {
                    let who = self.hand.as_ref().unwrap().who[seat];
                    let st = &mut self.foes[who].stats;
                    st.faced += 1;
                    st.folded += (a == 0) as u32;
                }
                self.apply_post(&info, a)
            }
        }
    }

    fn apply_post(&mut self, info: &NodeInfo, a: usize) -> Result<(), String> {
        let h = self.hand.as_mut().unwrap();
        let post = h.post.as_mut().unwrap();
        let seat = post.pos[info.player];
        let other = post.pos[1 - info.player];
        let (name, amount) = label(&info.actions[a]);
        let amount = match name {
            "call" => h.bet[other],
            "fold" | "check" => h.bet[seat],
            _ => amount,
        };
        h.bet[seat] = amount;
        h.put[seat] = post.base + amount;
        if name == "fold" {
            h.folded[seat] = true;
        }
        post.path.push(Step::Action(a));
        h.log.push(Event { street: POSTFLOP[h.board.len() - 2], pos: seat, action: name, amount: if name == "fold" || name == "check" { 0.0 } else { amount } });
        Ok(())
    }

    /// 残りのボードを開いて勝敗を決める
    fn runout(&mut self, a: usize, b: usize) -> Result<(), String> {
        let h = self.hand.as_mut().unwrap();
        h.odds = [0, 3, 4].into_iter().filter(|n| *n >= h.board.len()).map(|n| Odds { board: n, pos: [a, b], share: share(&h.deck[..n], h.cards[a], h.cards[b]) }).collect();
        h.board = h.deck.to_vec();
        let bd = h.deck.iter().fold(0u64, |m, &c| m | 1 << c);
        let v = |s: usize| evaluate(bd | 1 << h.cards[s][0] | 1 << h.cards[s][1]);
        let (x, y) = (v(a), v(b));
        if x == y {
            self.settle(a, true, Some(b))
        } else {
            self.settle(if x > y { a } else { b }, true, None)
        }
    }

    fn settle(&mut self, winner: usize, showdown: bool, split: Option<usize>) -> Result<(), String> {
        let bb = self.bb();
        let h = self.hand.as_mut().unwrap();
        // 相手が払えない分は返ってくる
        let second = (0..6).filter(|&s| s != winner).map(|s| h.put[s]).fold(0.0, f32::max);
        h.put[winner] = h.put[winner].min(second);
        let pot = pot_of(h);
        // 0.01BB 未満の端数は取らない
        let rake = if h.board.is_empty() { 0.0 } else { ((pot * h.cfg.rake).min(h.cfg.rake_cap) * 100.0 + 0.01).floor() / 100.0 };
        let mut fin: [f32; 6] = std::array::from_fn(|s| h.start[s] - h.put[s]);
        match split {
            Some(o) => {
                fin[winner] += (pot - rake) / 2.0;
                fin[o] += (pot - rake) / 2.0;
            }
            None => fin[winner] += pot - rake,
        }
        h.log.push(Event { street: "end", pos: winner, action: if split.is_some() { "split" } else { "win" }, amount: pot - rake });
        h.bet = [0.0; 6];
        let before = h.start[h.hero] + h.cfg.ante_at(h.hero);
        h.result = Some(HandResult { net: fin[h.hero] - before, winner, showdown });
        let hero = h.hero;
        let who = h.who;
        for s in h.cfg.first_seat()..6 {
            let foe = &mut self.foes[who[s]];
            let lost = h.put[s] - if s == winner || split == Some(s) { h.put[s] } else { 0.0 };
            // 15BB 以上かスタックの 4 割以上を失うと、その後 5 ハンド荒れる
            foe.tilt = if foe.persona.tilt > 0.0 && (lost >= 15.0 || lost > 4.0 && lost >= h.start[s] * 0.4) { 5 } else { foe.tilt.saturating_sub(1) };
        }
        let first = h.cfg.first_seat();
        h.start = fin; // 表示用の最終スタック
        h.put = [0.0; 6];
        if self.rules.format == Format::Ring {
            return Ok(());
        }
        for s in first..6 {
            self.chips[who[s]] = if fin[s] < 0.02 { 0.0 } else { fin[s] * bb };
        }
        // 端数処理で消えた分は勝者へ戻し、総チップ量を保つ
        let lost: f32 = (first..6).filter(|&s| fin[s] < 0.02).map(|s| fin[s].max(0.0)).sum();
        self.chips[who[winner]] += lost * bb;
        if self.chips[who[hero]] <= 0.0 {
            // 同時に飛んだ人の中ではヒーローを上位とみなす
            self.place = Some(self.remaining() + 1);
            return Ok(());
        }
        self.other_tables();
        if self.remaining() == 1 {
            self.place = Some(1);
        }
        Ok(())
    }

    /// 他卓の進行: 一定の割合で脱落し、空席は他卓から補充する
    fn other_tables(&mut self) {
        if self.others == 0 {
            return;
        }
        let avg_bb = self.others_chips / self.others as f32 / self.bb();
        let rate = (0.25 / avg_bb.max(4.0)).min(0.05);
        for _ in 0..self.others {
            if self.others > 1 && self.rng.f() < rate {
                self.others -= 1; // チップは残りの人の平均に吸収される
            }
        }
        for i in 0..self.chips.len() {
            if self.chips[i] <= 0.0 && self.others > 0 {
                let avg = self.others_chips / self.others as f32;
                let c = if self.others == 1 { self.others_chips } else { avg * (0.4 + 1.2 * self.rng.f()) };
                self.chips[i] = c;
                self.others -= 1;
                self.others_chips -= c;
                let k = self.rng.below(PERSONAS.len());
                self.foes[i] = Foe { persona: persona(&self.rules, k), tilt: 0, stats: Default::default() };
            }
        }
        // 残りが 6 人以下になったら、他卓の人も加わって 1 卓になる
        if self.remaining() <= 6 {
            while self.others > 0 && self.chips.len() < 6 {
                let i = self.chips.len();
                let c = if self.others == 1 { self.others_chips } else { self.others_chips / self.others as f32 * (0.4 + 1.2 * self.rng.f()) };
                self.chips.push(c);
                self.others -= 1;
                self.others_chips -= c;
                let k = self.rng.below(PERSONAS.len());
                self.foes[i] = Foe { persona: persona(&self.rules, k), tilt: 0, stats: Default::default() };
            }
        }
    }

    /// 次のハンドへ進める状態か
    pub fn can_deal(&self) -> bool {
        self.place.is_none() && self.hand.as_ref().is_some_and(|h| h.result.is_some())
    }

    /// 選べる手を、均衡で選ばれやすい順に
    pub fn likely_actions(&self) -> Vec<usize> {
        let Some(h) = &self.hand else { return vec![] };
        let f: Vec<f32> = match &h.turn {
            Some(Turn::Pre(c)) => {
                let c = &h.pre.charts[*c];
                let k = class_of(h.cards[h.hero][0], h.cards[h.hero][1]);
                (0..c.actions.len()).map(|a| c.freq[a * 169 + k]).collect()
            }
            Some(Turn::Post(i)) => find_hand(i, h.cards[h.hero]).map_or(vec![], |x| x.strategy.clone()),
            None => vec![],
        };
        let mut v: Vec<usize> = (0..f.len()).collect();
        v.sort_by(|&a, &b| f[b].total_cmp(&f[a]));
        v
    }

    pub fn act(&mut self, a: usize) -> Result<View, String> {
        self.apply_hero(a)?;
        self.run()?;
        Ok(self.view())
    }

    /// 相手の癖を固定した時の各アクションの EV (フロップ以降、癖のある相手だけ)
    fn exploit(&self) -> Option<Vec<f32>> {
        let h = self.hand.as_ref()?;
        let (Some(Turn::Post(i)), Some(p)) = (&h.turn, &h.post) else { return None };
        let t = self.foes[h.who[p.pos[1 - i.player]]].traits();
        if t.is_neutral() {
            return None;
        }
        p.game.exploit(&p.path, &t, h.cards[h.hero]).ok()
    }

    /// 今の局面の根拠データ。行動前でも呼べるので、相手の性格は含めない
    pub fn explain(&self, chosen: Option<usize>) -> Result<Explain, String> {
        let h = self.hand.as_ref().ok_or("ハンドがありません")?;
        let turn = h.turn.as_ref().ok_or("あなたの番ではありません")?;
        let r = &self.rules;
        let name = |s: usize| if h.cfg.players == 2 && s == 4 { "BTN/SB" } else { SEATS[s] };
        let mut setup = vec![match r.format {
            Format::Ring => format!("リングゲーム {} 人、レーキ {:.1}% (上限 {:.1}BB)", h.cfg.players, r.rake * 100.0, r.rake_cap),
            Format::Sng => format!("S&G 残り {} 人、入賞 {} 人", self.remaining(), self.paid()),
            Format::Mtt => format!("MTT {} 人参加、残り {} 人、入賞 {} 人", self.entrants, self.remaining(), self.paid()),
        }];
        if h.cfg.ante > 0.0 {
            setup.push(if h.cfg.bb_ante { format!("アンティは BB の席だけが {:.3}BB を払う", h.cfg.ante) } else { format!("アンティ 1 人 {:.3}BB", h.cfg.ante) });
        }
        if (h.cfg.sb - 0.5).abs() > 1e-3 {
            setup.push(format!("SB は {:.2}BB", h.cfg.sb));
        }
        if r.format != Format::Ring {
            setup.push(if h.cfg.icm.is_some() { "賞金期待値 (ICM) で計算".into() } else { "入賞まで遠いためチップ期待値で計算".into() });
        }
        let st: Vec<String> = (h.cfg.first_seat()..6).map(|s| format!("{}{} {:.1}", name(s), if s == h.hero { "(自分)" } else { "" }, h.start[s])).collect();
        setup.push(format!("開始時スタック (BB): {}", st.join(", ")));
        let history = h
            .log
            .iter()
            .filter(|e| e.action != "fold" || e.street != "preflop" || h.opener.is_some())
            .map(|e| {
                let street = ["プリフロップ", "フロップ", "ターン", "リバー"][POSTFLOP.iter().position(|x| *x == e.street).unwrap_or(0)];
                let a = match e.action {
                    "fold" => "フォールド".into(),
                    "check" => "チェック".into(),
                    "call" => "コール".into(),
                    "limp" => "リンプ".into(),
                    "bet" => format!("ベット {:.1}", e.amount),
                    "raise" => format!("レイズ {:.1}", e.amount),
                    _ => format!("オールイン {:.1}", e.amount),
                };
                format!("[{street}] {} {a}", name(e.pos))
            })
            .collect();
        let mut cx = Context { setup, history, accuracy: 0.0, icm: h.cfg.icm.is_some(), rake: h.cfg.rake, rake_cap: h.cfg.rake_cap, chosen };
        match turn {
            Turn::Pre(c) => {
                let c = &h.pre.charts[*c];
                if chosen.is_some_and(|a| a >= c.actions.len()) {
                    return Err("そのアクションは選べません".into());
                }
                let opp = (c.versus != c.seat).then(|| h.ranges[c.versus].as_slice());
                Ok(explain::preflop(&h.pre, c, h.cards[h.hero], opp, pot_of(h), h.put[h.hero], &cx))
            }
            Turn::Post(i) => {
                if chosen.is_some_and(|a| a >= i.actions.len()) {
                    return Err("そのアクションは選べません".into());
                }
                let p = h.post.as_ref().unwrap();
                cx.accuracy = p.accuracy;
                explain::postflop(&p.game, &p.path, i, h.cards[h.hero], &cx)
            }
        }
    }

    fn apply_hero(&mut self, a: usize) -> Result<(), String> {
        let ev = self.exploit();
        let why = self.explain(Some(a))?;
        let h = self.hand.as_mut().ok_or("ハンドがありません")?;
        let turn = h.turn.take().ok_or("あなたの番ではありません")?;
        let n = match &turn {
            Turn::Pre(c) => h.pre.charts[*c].actions.len(),
            Turn::Post(i) => i.actions.len(),
        };
        if a >= n {
            h.turn = Some(turn);
            return Err("そのアクションは選べません".into());
        }
        let hero = h.hero;
        let cards = h.cards[hero];
        let finish = |choices: Vec<Choice>, pot: f32| {
            let best = choices.iter().map(|c| c.ev).fold(f32::MIN, f32::max);
            let mut loss = (best - choices[a].ev).max(0.0);
            if choices[a].freq >= explain::MIXED {
                // 均衡が混ぜて使う行動。残った EV 差は計算の粗さなので、損として数えない
                loss = 0.0;
            }
            (grade(loss, choices[a].freq, pot), loss, choices)
        };
        match turn {
            Turn::Pre(ci) => {
                let c = h.pre.charts[ci].clone();
                let cl = class_of(cards[0], cards[1]);
                let choices = (0..n)
                    .map(|i| Choice { action: c.actions[i], amount: c.amounts[i].min(h.start[hero]), freq: c.freq[i * 169 + cl], ev: c.ev[i * 169 + cl] })
                    .collect();
                let pot = pot_of(h);
                let (grade, loss, choices) = finish(choices, pot);
                h.records.push(Record {
                    street: "preflop",
                    situation: c.kind.into(),
                    cards,
                    board: vec![],
                    pos: hero,
                    versus: c.versus,
                    pot,
                    choices,
                    chosen: a,
                    loss,
                    grade,
                    grid: c.freq.clone(),
                    range: h.ranges[hero].clone(),
                    accuracy: None,
                    checks: why.checks,
                    prompt: why.prompt,
                    foe: (c.versus != c.seat).then(|| h.foes[c.versus].clone()),
                    exploit: None,
                    secret: String::new(),
                });
                self.apply_pre(ci, a)
            }
            Turn::Post(info) => {
                let post = h.post.as_ref().unwrap();
                let me = find_hand(&info, cards).ok_or("ハンドが見つかりません")?;
                let choices = (0..n)
                    .map(|i| {
                        let (action, amount) = label(&info.actions[i]);
                        Choice { action, amount, freq: me.strategy[i], ev: me.action_ev[i] }
                    })
                    .collect();
                let (grade, loss, choices) = finish(choices, info.pot);
                let versus = post.pos[1 - info.player];
                let foe = h.foes[versus].clone();
                let about = format!("{} — {}{}", foe.kind, foe.about, if foe.tilted { "。このハンドでは負けが続いて荒れていた" } else { "" });
                let secret = ev.as_ref().map_or(String::new(), |ev| explain::exploit_section(&info.actions, &about, ev));
                let exploit = ev.map(|ev| {
                    let top = |v: &dyn Fn(usize) -> f32| (0..n).max_by(|&a, &b| v(a).total_cmp(&v(b))).unwrap();
                    let (best, usual) = (top(&|i| ev[i]), top(&|i| choices[i].ev));
                    Exploit { gain: ev[best] - ev[usual], best, ev }
                });
                let (grid, range) = summarize(&info);
                h.records.push(Record {
                    street: POSTFLOP[h.board.len() - 2],
                    situation: if h.bet.iter().any(|b| *b > 0.0) { "facing".into() } else { "first".into() },
                    cards,
                    board: h.board.clone(),
                    pos: hero,
                    versus,
                    pot: info.pot,
                    choices,
                    chosen: a,
                    loss,
                    grade,
                    grid,
                    range,
                    accuracy: Some(post.accuracy),
                    checks: why.checks,
                    prompt: why.prompt,
                    foe: Some(foe),
                    exploit,
                    secret,
                });
                self.apply_post(&info, a)
            }
        }
    }

    pub fn view(&self) -> View {
        let h = self.hand.as_ref().unwrap();
        let done = h.result.is_some();
        let seats = (h.cfg.first_seat()..6)
            .map(|s| Seat {
                pos: s,
                player: h.who[s],
                name: if h.cfg.players == 2 && s == 4 { "BTN/SB".into() } else { SEATS[s].into() },
                start: h.begin[s],
                blind: h.cfg.blind(s),
                stack: (h.start[s] - h.put[s]).max(0.0),
                bet: h.bet[s],
                folded: h.folded[s],
                hero: s == h.hero,
                cards: (s == h.hero || done && !h.folded[s]).then_some(h.cards[s]),
                character: (s != h.hero && done).then(|| h.foes[s].clone()),
                stats: self.foes[h.who[s]].stats,
                made: if s == h.hero || h.result.as_ref().is_some_and(|r| r.showdown) && !h.folded[s] {
                    (3..=h.board.len())
                        .map(|n| {
                            let (v, cards) = made(&[&h.cards[s][..], &h.board[..n]].concat());
                            Made { board: n, name: hand_name(v), cards }
                        })
                        .collect()
                } else {
                    vec![]
                },
            })
            .collect();
        let decision = h.turn.as_ref().map(|t| {
            let actions: Vec<(&'static str, f32)> = match t {
                Turn::Pre(c) => {
                    let c = &h.pre.charts[*c];
                    c.actions.iter().copied().zip(c.amounts.iter().map(|a| a.min(h.start[h.hero]))).collect()
                }
                Turn::Post(i) => i.actions.iter().map(label).collect(),
            };
            let max = h.bet.iter().copied().fold(0.0, f32::max);
            Decision { actions, to_call: (max.min(h.start[h.hero]) - h.bet[h.hero]).max(0.0) }
        });
        let bb = self.bb();
        let place = self.place;
        View {
            hand_no: self.hand_no,
            scale: bb,
            skipped: self.skipped,
            street: if h.board.is_empty() { "preflop" } else { POSTFLOP[h.board.len() - 2] },
            seats,
            board: h.board.clone(),
            pot: if done { h.log.last().map_or(0.0, |e| e.amount) } else { pot_of(h) },
            antes: (0..6).map(|s| h.cfg.ante_at(s)).sum(),
            blinds: [h.cfg.sb, h.cfg.ante],
            bb_ante: h.cfg.bb_ante,
            log: h.log.clone(),
            odds: h.odds.clone(),
            decision,
            records: h.records.iter().cloned().map(|r| r.published(done)).collect(),
            result: h.result.clone(),
            tourney: (self.rules.format != Format::Ring).then(|| Tourney {
                remaining: self.remaining(),
                entrants: self.entrants,
                paid: self.paid(),
                average: self.entrants as f32 * self.rules.stack / self.remaining().max(1) as f32 / bb,
                level: self.level + 1,
                next_level_in: (self.rules.level(self.level).hands + 1).saturating_sub(self.hands_in_level.max(1)),
                icm: h.cfg.icm.is_some(),
                place,
                prize: place.and_then(|p| self.payouts.get(p - 1).copied()).unwrap_or(0.0),
            }),
            finished: place.is_some(),
            save: done.then(|| h.origin.clone()),
        }
    }
}

impl Hand {
    /// プリフロップの表の各行動を、記録に残る名前と額で表す
    fn pre_options(&self, ci: usize) -> Vec<(&'static str, f32)> {
        let c = &self.pre.charts[ci];
        (0..c.actions.len())
            .map(|a| {
                let amount = c.amounts[a].min(self.start[c.seat]);
                let all = amount >= self.start[c.seat] - 1e-3;
                (if all && c.actions[a] == "raise" { "allin" } else { c.actions[a] }, amount)
            })
            .collect()
    }
}

/// ヒーローより手前のボットはコール / 3bet で参加しない (ヒーローの判断機会を残す)
fn h_waits(kind: &str, seat: usize, hero: usize, waiting: bool) -> bool {
    waiting && seat < hero && ["vs_open", "vs_limp", "vs_jam"].contains(&kind)
}

fn pot_of(h: &Hand) -> f32 {
    h.put.iter().sum::<f32>() + (0..6).map(|s| h.cfg.ante_at(s)).sum::<f32>()
}

fn label(a: &Action) -> (&'static str, f32) {
    match *a {
        Action::Fold => ("fold", 0.0),
        Action::Check => ("check", 0.0),
        Action::Call => ("call", 0.0),
        Action::Bet(x) => ("bet", x),
        Action::Raise(x) => ("raise", x),
        Action::AllIn(x) => ("allin", x),
    }
}

fn find_hand(i: &NodeInfo, c: [Card; 2]) -> Option<&HandInfo> {
    i.hands[i.player].iter().find(|h| h.cards == c || h.cards == [c[1], c[0]])
}

/// 実ハンドの戦略を 13x13 にまとめる
pub fn summarize(i: &NodeInfo) -> (Vec<f32>, Vec<f32>) {
    let na = i.actions.len();
    let (mut grid, mut w, mut plain, mut cnt) = (vec![0.0; na * 169], vec![0.0; 169], vec![0.0; na * 169], vec![0.0; 169]);
    for h in &i.hands[i.player] {
        let c = class_of(h.cards[0], h.cards[1]);
        w[c] += h.weight;
        cnt[c] += 1.0;
        for a in 0..na {
            grid[a * 169 + c] += h.weight * h.strategy[a];
            plain[a * 169 + c] += h.strategy[a];
        }
    }
    for c in 0..169 {
        for a in 0..na {
            let i = a * 169 + c;
            grid[i] = if w[c] > 1e-6 { grid[i] / w[c] } else if cnt[c] > 0.0 { plain[i] / cnt[c] } else { 0.0 };
        }
        if cnt[c] > 0.0 {
            w[c] /= cnt[c];
        }
    }
    (grid, w)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(format: Format) -> Rules {
        Rules {
            format,
            players: 6,
            stack: if format == Format::Ring { 100.0 } else { 25.0 },
            open: 2.3,
            ante: if format == Format::Mtt { 0.125 } else { 0.0 },
            rake: 0.05,
            rake_cap: 3.0,
            entrants: 45,
            level_hands: 6,
            stage: Stage::Start,
            opponent: "mixed".into(),
            custom: Default::default(),
            target: 1.5,
            limit: 3.0,
            two_sizes: false,
            skip_easy: true,
            focus: None,
            bb_ante: false,
            levels: vec![],
            seats: 0,
            prizes: vec![],
            paid: 0,
        }
    }

    fn total(s: &Session) -> f32 {
        s.chips.iter().sum::<f32>() + s.others_chips
    }

    /// プレイ中に渡すデータ (ヒントも含む) に、性格が分かる言葉や計算が入っていないこと
    fn hidden(v: &View, s: &Session) {
        let mut all = format!("{v:?}");
        assert!(v.records.iter().all(|r| r.foe.is_none() && r.exploit.is_none()));
        assert!(v.seats.iter().all(|x| x.character.is_none()));
        if v.decision.is_some() {
            all += &s.explain(None).unwrap().prompt;
        }
        for p in PERSONAS {
            assert!(!all.contains(p.kind) && !all.contains(p.about), "{} が見えている", p.kind);
        }
    }

    /// ランダムに打ち続けても破綻せず、チップ総量が保たれること
    fn drive(r: Rules, seed: u64, hands: usize, check_raise: bool) -> (Session, usize) {
        let mut s = Session::new(r, seed).unwrap();
        s.time_scale = 0.1;
        let mut rng = Rng::new(seed + 99);
        let mut post = 0;
        let mut revealed = 0;
        for _ in 0..hands {
            let before = total(&s);
            let mut v = s.next_hand().unwrap();
            let mut steps = 0;
            while let Some(d) = &v.decision {
                assert!(v.result.is_none());
                let n = d.actions.len();
                let a = if check_raise { rng.below(n) } else { (n > 1) as usize };
                v = s.act(a).unwrap();
                let rec = v.records.last().unwrap();
                assert!(rec.prompt.contains("理由の検証") && rec.checks.len() >= 2 && !rec.prompt.contains("NaN"));
                if v.result.is_none() {
                    hidden(&v, &s);
                }
                for rec in &v.records {
                    assert_eq!(rec.exploit.is_some(), rec.prompt.contains("この相手に合わせる場合"));
                    if let Some(x) = &rec.exploit {
                        assert!(x.gain >= 0.0 && x.ev.len() == rec.choices.len() && x.ev.iter().all(|e| e.is_finite()));
                        revealed += 1;
                    }
                }
                assert!(rec.loss.is_finite() && rec.loss >= 0.0 && rec.loss < 2000.0);
                assert!((rec.choices.iter().map(|c| c.freq).sum::<f32>() - 1.0).abs() < 1e-2);
                post += (rec.street != "preflop") as usize;
                steps += 1;
                assert!(steps < 30);
            }
            assert!(v.result.is_some());
            assert!(v.seats.iter().all(|x| x.character.is_some() != x.hero));
            assert!(v.records.iter().all(|x| x.foe.is_some() == (x.versus != x.pos)));
            assert!(v.seats.iter().all(|x| x.stack >= 0.0));
            if s.rules.format != Format::Ring {
                assert!((total(&s) - before).abs() < before * 1e-3, "{before} -> {}", total(&s));
            } else {
                let sum: f32 = v.seats.iter().map(|x| x.stack).sum();
                assert!(sum <= 600.01 && sum > 595.0, "{sum}");
            }
            if v.finished {
                break;
            }
        }
        assert!(post < 6 || revealed > 0);
        (s, post)
    }

    #[test]
    fn ring_plays_through() {
        let (_, post) = drive(rules(Format::Ring), 3, 8, false);
        assert!(post > 0);
    }

    #[test]
    fn sng_finishes_with_a_place() {
        for seed in 0..4 {
            let (s, _) = drive(rules(Format::Sng), seed, 300, true);
            assert!((1..=6).contains(&s.place.unwrap()), "{:?}", s.place);
        }
    }

    #[test]
    fn mtt_stages_run() {
        for (stage, seed) in [(Stage::Start, 1), (Stage::Bubble, 2), (Stage::Final, 3)] {
            let mut r = rules(Format::Mtt);
            r.stage = stage;
            let (s, _) = drive(r, seed, 12, true);
            assert!(s.remaining() <= 45);
        }
    }

    #[test]
    fn heads_up_plays_through() {
        let mut r = rules(Format::Ring);
        r.players = 2;
        r.skip_easy = false;
        let mut s = Session::new(r, 5).unwrap();
        s.time_scale = 0.1;
        for _ in 0..4 {
            let mut v = s.next_hand().unwrap();
            while v.decision.is_some() {
                let n = v.decision.as_ref().unwrap().actions.len();
                assert!(n > 1);
                v = s.act(1).unwrap();
            }
            let sum: f32 = v.seats.iter().map(|x| x.stack).sum();
            assert!(sum <= 200.01 && sum > 195.0);
        }
    }

    /// 12 人・4 人卓・BB アンティの短時間トーナメント。残り 6 人で 1 卓になり、チップの総量は変わらない
    #[test]
    fn short_tournament_merges_tables() {
        let levels = [(1.0, 0.5), (1.5, 2.0 / 3.0), (2.0, 0.5), (3.0, 0.5), (5.0, 0.5), (8.0, 0.5), (10.0, 0.5), (15.0, 0.5), (20.0, 0.5)];
        let r = Rules {
            entrants: 12,
            stack: 40.0,
            ante: 1.0,
            bb_ante: true,
            open: 2.0,
            seats: 4,
            levels: levels.iter().map(|&(bb, sb)| Level { bb, sb, hands: 2 }).collect(),
            prizes: vec![25.0, 17.0, 10.0, 5.0, 4.0, 3.0],
            ..rules(Format::Mtt)
        };
        let (mut merged, mut sb) = (false, false);
        for seed in 1..=2 {
            let mut s = Session::new(r.clone(), seed).unwrap();
            s.time_scale = 0.01;
            assert_eq!((s.chips.len(), s.others, s.paid()), (4, 8, 6));
            for hand in 0..40 {
                let mut v = s.next_hand().unwrap();
                while v.result.is_none() {
                    let a = s.likely_actions()[0];
                    v = s.act(a).unwrap();
                }
                assert!((s.chips.iter().sum::<f32>() + s.others_chips - 480.0).abs() < 0.5, "チップの総量");
                // 記録からやり直しても同じ結果になる
                if hand % 4 == 0 {
                    let (save, past) = s.record().unwrap();
                    let save: Save = serde_json::from_str(&serde_json::to_string(&save).unwrap()).unwrap();
                    let mut e = Session::restore(&save).unwrap();
                    e.time_scale = 0.0;
                    let w = e.replay(past, None, 1).unwrap();
                    assert_eq!((w.result.unwrap().net, w.blinds, &e.chips), (v.result.as_ref().unwrap().net, v.blinds, &s.chips));
                }
                assert!(s.remaining() > 6 && s.chips.len() == 4 || s.others == 0, "残り {} 卓 {} 他卓 {}", s.remaining(), s.chips.len(), s.others);
                merged |= s.chips.len() > 4;
                sb |= (v.blinds[0] - 2.0 / 3.0).abs() < 1e-3;
                if s.place.is_some() {
                    break;
                }
            }
        }
        assert!(merged && sb, "まとまった {merged}、2/3 の SB {sb}");
    }

    /// オープン 1BB (リンプ)。BB は降りず、ほかの席はレイズか降りる。チップの総量も合う
    #[test]
    fn limped_pots_play_through() {
        let r = Rules { open: 1.0, skip_easy: false, opponent: "theory".into(), ..rules(Format::Ring) };
        let mut s = Session::new(r, 5).unwrap();
        s.time_scale = 0.01;
        let (mut limps, mut checks) = (0, 0);
        for _ in 0..30 {
            let mut v = s.next_hand().unwrap();
            loop {
                if let Some(d) = &v.decision {
                    let names: Vec<_> = d.actions.iter().map(|a| a.0).collect();
                    let limped = v.log.iter().any(|e| e.action == "limp") && !v.log.iter().any(|e| e.action == "raise" || e.action == "allin");
                    if v.street == "preflop" && limped {
                        let me = v.seats.iter().find(|x| x.hero).unwrap().pos;
                        assert_eq!(names.contains(&"check"), me == 5, "{names:?}");
                        assert_eq!(names.contains(&"fold"), me != 5, "{names:?}");
                        assert!(!names.contains(&"call"));
                    }
                }
                if v.result.is_some() {
                    break;
                }
                let a = s.likely_actions()[0];
                v = s.act(a).unwrap();
            }
            limps += v.log.iter().any(|e| e.action == "limp") as u32;
            checks += v.log.iter().any(|e| e.action == "check" && e.street == "preflop") as u32;
            assert!(v.log.iter().filter(|e| e.street == "preflop" && e.action == "raise").all(|e| e.amount >= 2.0));
            let sum: f32 = v.seats.iter().map(|x| x.stack).sum();
            assert!(sum <= 600.01 && sum > 595.0, "{sum}");
        }
        assert!(limps > 5 && checks > 1, "{limps} {checks}");
    }

    #[test]
    fn payouts_sum_to_one() {
        for n in [12, 45, 100, 1000] {
            assert!((payouts(Format::Mtt, n).iter().sum::<f32>() - 1.0).abs() < 1e-3);
        }
    }

    #[test]
    fn invalid_actions_do_not_break_the_hand() {
        let mut s = Session::new(rules(Format::Ring), 1).unwrap();
        s.next_hand().unwrap();
        assert!(s.act(9).is_err());
        assert!(s.next_hand().is_err());
        assert!(s.act(0).is_ok());
    }

    /// 記録から、ハンドのどの時点でも同じ局面を作り直せること
    #[test]
    fn replay_rebuilds_any_point() {
        let mut points = 0;
        for (format, seed) in [(Format::Ring, 3), (Format::Sng, 5), (Format::Mtt, 8)] {
            let mut s = Session::new(Rules { skip_easy: false, ..rules(format) }, seed).unwrap();
            s.time_scale = 0.02;
            let mut rng = Rng::new(seed);
            for _ in 0..5 {
                let mut v = s.next_hand().unwrap();
                while let Some(d) = &v.decision {
                    v = s.act(if d.actions.len() > 1 { 1 + rng.below(d.actions.len() - 1) } else { 0 }).unwrap();
                }
                let (save, past) = s.record().unwrap();
                // 画面側では JSON で保存する
                let save: Save = serde_json::from_str(&serde_json::to_string(&save).unwrap()).unwrap();
                let same = |a: &Event, b: &Past| a.pos == b.pos && a.action == b.action && (a.amount - b.amount).abs() < 1e-3;
                // 終わりまで進めると、増減もボードも一致する
                let mut e = Session::restore(&save).unwrap();
                e.time_scale = 0.0;
                let w = e.replay(past.clone(), None, 1).unwrap();
                assert_eq!((w.result.as_ref().unwrap().net, &w.board), (v.result.as_ref().unwrap().net, &v.board));
                assert_eq!(e.chips, s.chips);
                if s.place.is_some() {
                    break;
                }
                // 途中まで進めると、そこまでの行動が一致する。引き直した時も、見えているものは変わらない
                for cut in (0..past.len()).step_by(3) {
                    let mut m = Session::restore(&save).unwrap();
                    m.time_scale = 0.01;
                    let seen = v.board.len().min([0, 3, 4, 5][POSTFLOP.iter().position(|x| *x == v.log[cut.max(1) - 1].street).unwrap()]);
                    let redraw = cut % 2 == 1;
                    let w = m.replay(past[..cut].to_vec(), redraw.then_some((seen, 77 + cut as u64)), 1).unwrap();
                    assert!(w.log.iter().zip(&past[..cut]).all(|(a, b)| same(a, b)) && w.log.len() >= cut);
                    let h = m.hand.as_ref().unwrap();
                    assert_eq!(h.deck[..seen], s.hand.as_ref().unwrap().deck[..seen]);
                    assert_eq!(h.cards[h.hero], s.hand.as_ref().unwrap().cards[h.hero]);
                    let all: std::collections::HashSet<Card> = h.cards.iter().flatten().chain(&h.deck).copied().collect();
                    assert_eq!(all.len(), 17, "同じカードが 2 枚ある");
                    points += 1;
                }
            }
        }
        println!("{points} 地点");
        assert!(points > 15);
    }

    /// 引き直した相手の手札は、ここまでの行動に合うレンジから出る
    #[test]
    fn redeal_follows_the_range() {
        let mut s = Session::new(Rules { players: 2, skip_easy: false, opponent: "theory".into(), ..rules(Format::Ring) }, 21).unwrap();
        s.time_scale = 0.02;
        // 相手 (SB) が開いてくるハンドを探す
        let v = loop {
            let v = s.next_hand().unwrap();
            if v.decision.is_some() && v.log.iter().any(|e| e.action == "raise") {
                break v;
            }
            while s.hand.as_ref().unwrap().turn.is_some() {
                s.act(0).unwrap();
            }
        };
        let (save, past) = s.record().unwrap();
        let foe = v.log[0].pos;
        let mut seen = std::collections::HashSet::new();
        for i in 0..40 {
            let mut m = Session::restore(&save).unwrap();
            m.replay(past.clone(), Some((0, i)), 1).unwrap();
            let h = m.hand.as_ref().unwrap();
            let c = class_of(h.cards[foe][0], h.cards[foe][1]);
            assert!(h.ranges[foe][c] > 0.0, "{} は開かない手", class_name(c));
            seen.insert(c);
        }
        assert!(seen.len() > 20);
    }
}
