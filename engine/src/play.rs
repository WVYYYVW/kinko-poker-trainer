//! プリフロップからリバーまでの通し対戦。リング / S&G / MTT に対応。
//!
//! プリフロップは 2 人の勝負として計算する。最初のコールの後ろの人もコールで加わると 3 人以上のポットになり、
//! そのポットは crowd.rs の計算で打ち、採点する。後ろの人がレイズで加わることは無い。
//! ヒーローの判断が残っている間、手前のボットはコール参加を控える。
use crate::{cards::*, explain::{self, label, Check, Context, Explain, Facts}, game::*, icm::Icm, multi, persona::*, preflop::*, progress::Progress, tree::*};
use crate::{crowd::{Crowd, Money}, party::{Guess, Party}, many::{self, Detail, Many, Mid, Scene, Side}, solved::{Sheet, Solved}, levels};
use serde::{Deserialize, Serialize};
use std::sync::{
    atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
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
    /// open = 1 (リンプ) の時に、ほかに使うオープンレイズの額。0 ならリンプだけ
    #[serde(default)]
    pub raise: f32,
    pub ante: f32,
    /// 最初の 1BB のチップ数。トーナメントでは、アンティをチップの整数に揃えるために使う (0 なら揃えない)
    #[serde(default)]
    pub chip: f32,
    pub rake: f32,
    pub rake_cap: f32,
    /// MTT の参加人数
    pub entrants: usize,
    /// 何ハンドごとにブラインドが上がるか
    pub level_hands: usize,
    pub stage: Stage,
    /// 相手の性格の id、"mixed" (席ごとに別々)、強さの段階の id、"levels" (いろいろな強さ)、"custom" (custom の値を全員に使う)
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
    /// この種類の判断が来るハンドだけを配る (リングのみ)。postflop なら、自分のプリフロップを
    /// 均衡の頻度で進めておき、フロップから始める
    #[serde(default)]
    pub focus: Option<String>,
    /// アンティを BB の席だけが払う (ante はその 1 人分の額)
    #[serde(default)]
    pub bb_ante: bool,
    /// 3 人以上でフロップに進むことがあるか。false なら、最初にコールした人の後ろは必ず降りる (0.1.1 までの進み方)
    #[serde(default)]
    pub multiway: bool,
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
/// 均衡でこれより少ししか使わない参加のしかたは、相手の対応の計算が進まない
const RARE: f32 = 0.03;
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
    #[serde(default)]
    skipped_net: f32,
    /// 相手の番号と、最後に加わった相手の番号。0.1.5 までの記録にはない
    #[serde(default)]
    numbers: Vec<usize>,
    #[serde(default)]
    newest: usize,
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
    /// 好きな額で上げた時の、普段の額だけで解いた選択肢。choices とは別に解いた結果で、割合と EV はこの中で揃っている
    pub usual: Vec<Choice>,
    pub loss: f32,
    /// best / good / inaccuracy / mistake / blunder。計算の誤差より小さい差で良し悪しを決められない時は unsure
    pub grade: &'static str,
    /// 賞金期待値で採点した時の、場にある全チップ (BB)。EV はこの全体を賞金総額とみなして BB に直してある
    pub prize: Option<f32>,
    /// レンジ全体の戦略 [action * 169 + class] とレンジの重み
    pub grid: Vec<f32>,
    pub range: Vec<f32>,
    /// 計算誤差の目安 (ポット比 %)。プリフロップは近似モデル
    pub accuracy: Option<f32>,
    /// 前もって解いてあった答えで採点したか
    pub stored: bool,
    pub checks: Vec<Check>,
    pub facts: Facts,
    /// ソルバーで同じ局面を開くための条件 (フロップ以降)
    pub spot: Option<Spot>,
    /// Claude に渡す文章
    pub prompt: String,
    /// 相手の性格と、それに合わせた場合の EV。ハンドが終わるまで view に載せない
    pub foe: Option<Character>,
    pub exploit: Option<Exploit>,
    /// 終了後に prompt の末尾へ足す文章
    #[serde(skip)]
    secret: String,
}

/// 採点していない判断。理由は why: only = 計算に選択肢が 1 つしか無い、callers = 先にコールした人がいて、2 人用のプリフロップの計算では比べられない
#[derive(Clone, Debug, Serialize)]
pub struct Loose {
    pub why: &'static str,
    pub street: &'static str,
    pub pos: usize,
    pub action: &'static str,
    pub amount: f32,
    pub pot: f32,
    pub to_call: f32,
    pub players: usize,
    /// 残っている全員に勝つ割合の目安
    pub equity: Option<f32>,
}

/// 分析で見せる相手の性格
#[derive(Clone, Debug, Serialize)]
pub struct Character {
    pub id: &'static str,
    pub kind: &'static str,
    pub about: &'static str,
    /// このハンドの間、荒れていたか
    pub tilted: bool,
}

/// 1 つの判断の結果。採点したか、比べる手がなくて採点しなかったか
enum Judged {
    Graded(Box<Record>),
    Loose(Loose),
}

impl Judged {
    fn graded(r: Record) -> Judged {
        Judged::Graded(Box::new(r))
    }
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
    /// 対戦を通して変わらない番号。自分は 0、相手は加わった順に 1 から。飛んだ人の番号は使い回さない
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
    pub name: String,
    pub cards: Vec<Card>,
}

/// 全額が入った後、残りのボードを開く間の勝率
#[derive(Clone, Debug, Serialize)]
pub struct Odds {
    pub board: usize,
    /// 最後まで残った人と、それぞれが一番強い手になる割合
    pub pos: Vec<usize>,
    pub share: Vec<f32>,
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
    /// 画面に出す番号 (Seat::player)
    number: usize,
    persona: Persona,
    /// 荒れている残りハンド数
    tilt: u32,
    stats: Tendency,
}

#[derive(Clone, Debug, Serialize)]
pub struct Decision {
    pub actions: Vec<(&'static str, f32)>,
    pub to_call: f32,
    /// 好きな額で上げられる範囲 (このストリートの合計額)
    pub raise: Option<[f32; 2]>,
    /// 1 回で打てるようにする額。actions にあるものは除く
    pub quick: Vec<f32>,
    /// 選択肢に無くても、BB と同額で参加 (リンプ) できるか
    pub limp: bool,
    /// プリフロップで、自分より先にコールで加わった人の数。計算はこの人たちがいないものとして解いてある
    pub callers: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct HandResult {
    /// ヒーローの増減 (BB)
    pub net: f32,
    pub winner: usize,
    pub showdown: bool,
    /// 同じ名前の役どうしで勝負がついた時の決め手
    pub why: Option<String>,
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
    /// 省略したハンドで払ったブラインドとアンティ (BB、0 以下)
    pub skipped_net: f32,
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
    /// 採点していない判断
    pub loose: Vec<Loose>,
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
    /// 配った時点での相手の番号
    numbers: [usize; 6],
    /// 飛んだ人の所に次の人が座る前の、観察した傾向の写し
    watched: Option<[Tendency; 6]>,
    put: [f32; 6],
    bet: [f32; 6],
    folded: [bool; 6],
    acted: [bool; 6],
    log: Vec<Event>,
    records: Vec<Record>,
    loose: Vec<Loose>,
    board: Vec<Card>,
    odds: Vec<Odds>,
    // プリフロップの進行。最初に参加した席と、その形
    opener: Option<(usize, Entry)>,
    caller: Option<usize>,
    depth: usize,
    /// 自分の番より前に、最初の参加者へコールで加わった席。上げ返されて答えたら空に戻る
    early: Vec<usize>,
    /// early に入ったことのある席 (答えた後も残る)
    joined: Vec<usize>,
    /// 最初の参加者の全額を超えて、自分が選んだ額。None なら、残っている相手に届く全額
    over: Option<f32>,
    ranges: [Vec<f32>; 6],
    /// 相手の手の幅の見積もり。採点に使う ranges (均衡の幅) と違い、設定した相手の傾向で直してある。勝率の目安にだけ使う
    seen: [Vec<f32>; 6],
    post: Option<Post>,
    multi: Option<Multi>,
    result: Option<HandResult>,
    /// ヒーローの番なら局面
    turn: Option<Turn>,
    /// 先にコールした人がいるプリフロップなら、残っている全員を数えた見積もり
    party: Option<Arc<Guess>>,
}

#[derive(Clone, Copy, PartialEq)]
enum Entry {
    Limp,
    Raise,
    Jam,
}

#[derive(Clone)]
enum Turn {
    Pre(usize), // charts の番号
    Post(NodeInfo),
    /// 3 人以上のポット。場面の 0 は自分、1 は主な相手
    Multi(Box<Look>),
}

/// 3 人以上のポットでの、自分の判断
#[derive(Clone)]
struct Look {
    info: NodeInfo,
    versus: usize,
    money: Money,
}

/// 3 人以上が残っているポット
#[derive(Clone)]
struct Multi {
    /// 席ごとのハンドの候補 (参加していない席は空)
    ranges: [Hands; 6],
    acted: [bool; 6],
    /// このストリートの開始時の投資額
    base: [f32; 6],
    /// 次に番を探し始める場所 (ORDER の番号)
    next: usize,
    raises: usize,
    /// 直前の上げ幅
    step: f32,
    /// 今のストリートを解いた答えと、そこからの手順。まだ解いていなければ None
    answer: Option<Arc<Crowd>>,
    path: Vec<usize>,
}
/// フロップ以降に行動する順
const ORDER: [usize; 6] = [4, 5, 0, 1, 2, 3];

#[derive(Clone)]
struct Post {
    game: Arc<Solved>,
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
    /// 最後に加わった相手の番号
    newest: usize,
    others: usize,
    others_chips: f32,
    entrants: usize,
    payouts: Vec<f32>,
    button: usize,
    level: usize,
    hands_in_level: usize,
    hand_no: usize,
    skipped: usize,
    skipped_net: f32,
    hand: Option<Hand>,
    place: Option<usize>,
    /// 計算時間の倍率 (テスト用に短縮できる)
    pub time_scale: f32,
    /// 立てると計算を途中でやめる (先読みの取り消し)
    pub cancel: Arc<AtomicBool>,
    /// 計算の進み具合を書き込む先
    pub progress: Arc<Progress>,
    cache: Option<Preflop>,
    /// 巻き戻し用: ここに書かれた分までは、全員が記録どおりに行動する
    script: Vec<Past>,
    /// 記録どおりの進行が終わったら、相手の手札と残りのカードを引き直す (乱数の種)
    redraw: Option<u64>,
    /// 巻き戻した後のハンドが、元と同じ配りにならないようにする
    fresh: Option<u64>,
    /// 練習する場面へ向けて自動で進めている間。フロップに入ったら、計算せずにそのハンドを終える
    steer: bool,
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

/// これより計算誤差 (ポット比 %) が大きい場面は、はっきりした損のほかは採点しない
const ROUGH: f32 = 5.0;
/// 均衡でその行動が起こる割合が、設定した相手で起こる割合のこの倍に届かなければ、相手の手の見積もりに実際の傾向を混ぜる
const COMMON: f32 = 0.3;
/// 3 人以上の計算で、この 2 倍より選ばれにくい行動は、どの手でもこの割合で選ぶとみなして解き直す
const UNLIKELY: f32 = 0.02;
/// ポットの 1 割に満たない額を求められただけなら、コールで得をする手は降りない。
/// 計算の誤差 (ポット比) がコールの額より大きいと、ただ同然の額にも降りる割合が残るため
fn keep_price(moves: &[Move], p: &mut [f32], ev: &[f32], call: f32, pot: f32) {
    if moves.first() == Some(&Move::Fold) && moves.get(1) == Some(&Move::Passive) && call < 0.1 * (pot - call) && ev[1] > ev[0] {
        p[1] += std::mem::take(&mut p[0]);
    }
}

/// 飛んだ人の順位。left = 残っている人数、mine = 自分の始めのチップ、out = 同じハンドで飛んだ、ほかの人の始めのチップ。
/// 同時に飛んだ時は、始めのチップが多かった人が上の順位になる
fn place_out(left: usize, mine: f32, out: &[f32]) -> usize {
    left + 1 + out.iter().filter(|&&x| x > mine + 1e-3).count()
}

/// 許容誤差がこれ以下の設定では、2 人のフロップも手をまとめずに解く (ポット比 %)
const EXACT: f32 = 0.3;

fn grade(loss: f32, freq: f32, pot: f32) -> &'static str {
    let r = loss / pot.max(1.0);
    if loss < 0.005 || freq >= explain::MIXED {
        "best"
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

/// 相手を 1 人決める。mixed = 性格を混ぜる時の番号
fn persona(r: &Rules, mixed: usize, rng: &mut Rng) -> Persona {
    match r.opponent.as_str() {
        id if levels::known(id) => levels::draw(id, rng.f()).unwrap(),
        "mixed" => PERSONAS[mixed].clone(),
        "custom" => Persona { id: "custom", kind: "自分で設定", about: "設定した傾向どおりに打つ", traits: r.custom.clamp(), tilt: 0.0 },
        id => PERSONAS.iter().find(|p| p.id == id).unwrap_or(&PERSONAS[0]).clone(),
    }
}

impl Foe {
    fn character(&self) -> Character {
        Character { id: self.persona.id, kind: self.persona.kind, about: self.persona.about, tilted: self.tilt > 0 }
    }
    /// 荒れている間は、参加が広がり攻撃的になる
    fn traits(&self) -> Traits {
        let k = if self.tilt > 0 { self.persona.tilt } else { 0.0 };
        let t = self.persona.traits;
        Traits { loose: t.loose + 0.6 * k, aggressive: t.aggressive + 0.6 * k, bluff: t.bluff + 0.9 * k, sticky: t.sticky + 0.5 * k, habit: t.habit }.clamp()
    }
}

/// 169 種類の手の強さの順位 (ランダムな手に対する勝率順)
pub fn class_rank(c: usize) -> f32 {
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
        if !["mixed", "custom"].contains(&r.opponent.as_str()) && !levels::known(&r.opponent) && !PERSONAS.iter().any(|p| p.id == r.opponent) {
            return Err("相手の性格が見つかりません".into());
        }
        // 混合では、まず全種類が 1 人ずつ出るように並べる
        let mut order: Vec<usize> = (0..PERSONAS.len()).collect();
        (0..order.len()).for_each(|i| {
            let j = i + rng.below(order.len() - i);
            order.swap(i, j);
        });
        let foes = (0..6).map(|i| Foe { number: i, persona: persona(r, order[i], &mut rng), tilt: 0, stats: Default::default() }).collect();
        let button = rng.below(table);
        let s = Session {
            rng,
            newest: chips.len() - 1,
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
            skipped_net: 0.0,
            hand: None,
            place: None,
            time_scale: 1.0,
            cancel: Default::default(),
            progress: Default::default(),
            cache: None,
            script: vec![],
            redraw: None,
            fresh: None,
            steer: false,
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
        // 賞金をもらえるのが 1 位だけなら、賞金の期待額はチップの量に比例する。ICM を使っても答えは同じ
        let icm = self.payouts.len() > 1 && (r.format == Format::Sng || r.format == Format::Mtt && (self.entrants <= 18 || self.remaining() <= self.payouts.len() * 8 / 5 + 1));
        // トーナメントでは、強制ベットをチップの整数に揃える
        let whole = |x: f32| match r.chip * bb {
            one if r.format != Format::Ring && one.is_finite() && one >= 1.0 => (x * one).round() / one,
            _ => x,
        };
        let cfg = PreflopConfig {
            players,
            stack: r.stack.min(500.0),
            stacks: Some(st),
            ante: whole(r.ante),
            bb_ante: r.bb_ante,
            sb: if r.format == Format::Ring { 0.5 } else { whole(r.level(self.level).sb) },
            open: r.open,
            // 2 人の時の SB はボタンなので、ほかの席と同じ額で開く
            open_sb: if r.open <= 1.0 || players == 2 { r.open } else { open_from_sb(r.open) },
            raise: if r.open <= 1.0 { r.raise } else { 0.0 },
            custom: vec![],
            only: None,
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
        self.skipped_net = 0.0;
        let deep = self.rules.format == Format::Ring && matches!(self.rules.focus.as_deref(), Some("vs_iso" | "vs_3bet" | "vs_4bet" | "vs_5bet"));
        let most = if deep { 4000 } else { 200 };
        for tries in 0..most {
            if self.cancel.load(Relaxed) {
                return Err("取り消しました".into());
            }
            self.deal()?;
            self.run()?;
            if self.from_flop() {
                self.reach_flop()?;
            }
            if deep {
                self.steer = true;
                let r = self.approach();
                self.steer = false;
                r?;
            }
            let easy = match &self.hand {
                Some(Hand { turn: Some(Turn::Pre(c)), pre, cards, hero, joined, party, .. }) => {
                    let [a, b] = cards[*hero];
                    // 先にコールした人がいる時は、見積もりで参加がはっきり損になる手だけを飛ばす
                    let k = class_of(a, b);
                    pre.charts[*c].actions[0] == "fold" && match party {
                        Some(g) => (1..g.quiet.len()).all(|i| g.ev[i * 169 + k] < -g.margin(k, i, 0)),
                        None => joined.is_empty() && pre.charts[*c].freq[k] > 0.98,
                    }
                }
                // 自分が選ぶ場面のなかったハンド。ブラインドだけで全額になって勝負した時は、結果を見せる
                Some(h) => h.turn.is_none() && (h.folded[h.hero] || !h.result.as_ref().is_some_and(|r| r.showdown)),
                None => false,
            };
            let off_topic = self.rules.format == Format::Ring
                && self.rules.focus.as_ref().is_some_and(|f| match &self.hand {
                    Some(Hand { turn: Some(Turn::Pre(c)), pre, .. }) => pre.charts[*c].kind != f,
                    Some(Hand { turn: Some(Turn::Post(_)), .. }) => f != "postflop",
                    _ => true,
                });
            if !off_topic && (!easy || !self.rules.skip_easy) || self.place.is_some() || tries + 1 == most {
                break;
            }
            if self.hand.as_ref().unwrap().turn.is_some() {
                self.apply_hero(0, vec![])?;
                self.run()?;
            }
            if self.place.is_some() {
                break;
            }
            if self.rules.focus.is_some() && self.rules.format == Format::Ring {
                self.hand_no -= 1; // 配り直した分は、ハンドの番号に数えない
            }
            self.skipped += 1;
            self.skipped_net += self.hand.as_ref().and_then(|h| h.result.as_ref()).map_or(0.0, |r| r.net);
        }
        if self.rules.focus.is_some() {
            // 場面を選ぶために配り直した分は、省略したフォールドではない
            (self.skipped, self.skipped_net) = (0, 0.0);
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
            skipped_net: self.skipped_net,
            numbers: self.foes.iter().map(|f| f.number).collect(),
            newest: self.newest,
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
            f.persona = if id == "custom" { persona(&save.rules, 0, &mut Rng::new(0)) } else { levels::find(id).ok_or_else(bad)? };
            f.tilt = *tilt;
            f.stats = *stats;
        }
        for (f, k) in s.foes.iter_mut().zip(&save.numbers) {
            f.number = *k;
        }
        s.newest = save.newest.max(n - 1);
        s.others = save.others;
        s.others_chips = save.others_chips;
        s.button = save.button;
        s.level = save.level;
        s.hands_in_level = save.hands_in_level;
        s.hand_no = save.hand_no;
        s.skipped = save.skipped;
        s.skipped_net = save.skipped_net;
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
        self.script = in_turn(past);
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
            Some(Turn::Multi(l)) => l.info.actions.iter().map(label).collect(),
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
                None if h.multi.is_some() => h.multi.as_ref().unwrap().ranges[s].iter().filter(|x| free(&x.0)).copied().collect(),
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

    fn from_flop(&self) -> bool {
        self.rules.format == Format::Ring && self.rules.focus.as_deref() == Some("postflop")
    }

    /// 自分のプリフロップを、均衡の頻度で選んで進める
    fn reach_flop(&mut self) -> Result<(), String> {
        // 記録からの作り直しと食い違わないよう、進行用の乱数は使わない
        let mut rng = Rng(self.rng.0.rotate_left(23));
        while let Some(Hand { turn: Some(Turn::Pre(c)), pre, cards, hero, .. }) = &self.hand {
            let (c, k) = (&pre.charts[*c], class_of(cards[*hero][0], cards[*hero][1]));
            let a = rng.pick(&(0..c.actions.len()).map(|a| c.freq[a * 169 + k]).collect::<Vec<_>>());
            self.apply_hero(a, vec![])?;
            self.run()?;
        }
        Ok(())
    }

    /// 練習する場面が自分の 2 回目以降の判断なら、そこへ行くために今選ぶ行動の番号
    fn toward(&self) -> Option<usize> {
        let (Some(f), Some(Hand { turn: Some(Turn::Pre(c)), pre, .. })) = (self.rules.focus.as_deref(), &self.hand) else { return None };
        if self.rules.format != Format::Ring {
            return None;
        }
        let want = match (f, pre.charts[*c].kind) {
            ("vs_iso", "rfi") => "limp",
            ("vs_3bet", "rfi") | ("vs_4bet", "vs_open") | ("vs_5bet", "rfi" | "vs_3bet") => "raise",
            _ => return None,
        };
        pre.charts[*c].actions.iter().position(|a| *a == want)
    }

    /// 練習する場面まで、自分の手を均衡の頻度で進める。均衡がその行動を選ばなければ降りる
    fn approach(&mut self) -> Result<(), String> {
        let mut rng = Rng(self.rng.0.rotate_left(23));
        while let Some(a) = self.toward() {
            let Some(Hand { turn: Some(Turn::Pre(c)), pre, cards, hero, .. }) = &self.hand else { break };
            let go = rng.f() < pre.charts[*c].freq[a * 169 + class_of(cards[*hero][0], cards[*hero][1])];
            self.apply_hero(if go { a } else { 0 }, vec![])?;
            self.run()?;
        }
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
                let before = self.bb();
                self.level = (self.level + 1).min(self.rules.level_count() - 1);
                // ブラインドが上がると 1BB の大きさが変わる。チップの量は同じなので、新しい 1BB で数え直す
                self.skipped_net *= before / self.bb();
            }
        }
        let who = self.positions();
        let (cfg, _) = self.config(&who);
        // リングは毎回同じ条件なので表を使い回す
        let pre = match self.cache.take() {
            Some(p) if p.config == cfg => p,
            _ => self.solve_pre(&cfg, None)?,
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
        let numbers = std::array::from_fn(|s| self.foes.get(who[s]).map_or(0, |f| f.number));
        self.hand = Some(Hand {
            origin,
            who,
            foes,
            numbers,
            watched: None,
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
            loose: vec![],
            board: vec![],
            odds: vec![],
            opener: None,
            caller: None,
            depth: 0,
            early: vec![],
            joined: vec![],
            over: None,
            ranges: std::array::from_fn(|_| vec![1.0; 169]),
            seen: std::array::from_fn(|_| vec![1.0; 169]),
            post: None,
            multi: None,
            result: None,
            turn: None,
            party: None,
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
                match self.scripted(h.hero, &self.options()) {
                    Ok(None) => return Ok(()),
                    Ok(Some(a)) => self.apply_hero(a, vec![])?,
                    Err(e) => {
                        // 決まったサイズに無い額なら、人が選んだ額として作り直す
                        let p = &self.script[h.log.len()];
                        if p.pos != h.hero || !["bet", "raise", "allin", "limp"].contains(&p.action.as_str()) {
                            return Err(e);
                        }
                        let to = p.amount;
                        self.apply_raise(to)?
                    }
                }
                continue;
            }
            if h.post.is_some() {
                self.run_post()?;
            } else if h.multi.is_some() {
                self.run_multi()?;
            } else {
                self.run_pre()?;
            }
        }
    }

    fn run_pre(&mut self) -> Result<(), String> {
        let h = self.hand.as_mut().unwrap();
        // ブラインドを払っただけでオールインになった席は、もう何も選ばない。降りたことにもならない
        for s in 0..6 {
            h.acted[s] |= h.posted_out(s);
        }
        // 次に判断する席と使う表
        let next = match (h.opener, h.caller) {
            (None, _) => (h.cfg.first_seat()..5).find(|&s| !h.acted[s]).map(|s| ("rfi", s, s)),
            (Some((x, e)), None) => (x + 1..6).find(|&s| !h.acted[s]).map(|s| (PreflopConfig::kind(e == Entry::Limp, e == Entry::Jam, 0), s, x)),
            (Some((x, e)), Some(y)) => {
                let k = PreflopConfig::kind(e == Entry::Limp, false, h.depth);
                Some(if h.depth % 2 == 1 { (k, x, y) } else { (k, y, x) })
            }
        };
        let Some((kind, seat, versus)) = next else {
            // 全員降りた
            let w = h.opener.map_or(5, |o| o.0);
            return self.settle(w, false, None);
        };
        if kind == "rfi" && seat == 4 && h.posted_out(5) && h.put[4] >= h.put[5] - 1e-4 && !self.steer {
            h.acted[4] = true; // SB まで全員降り、BB の全額より SB のほうが多い。払い足す額はないので、そのまま見せ合う
            return self.runout_multi();
        }
        let ci = h.pre.charts.iter().position(|c| c.kind == kind && c.seat == seat && c.versus == versus).ok_or("レンジ表がありません")?;
        // 選べる行動が 1 つなら自動で進める
        if h.pre.charts[ci].actions.len() == 1 {
            return self.apply_pre(ci, 0);
        }
        // ブラインドで払った額より少ないオールインには、払い足さずに受けられる
        if h.opener.is_some_and(|(_, e)| e == Entry::Jam) && h.caller.is_none() {
            if let Some(a) = h.pre_options(ci).iter().position(|o| ["call", "check"].contains(&o.0) && o.1 <= h.put[seat] + 1e-4) {
                return self.apply_pre(ci, a);
            }
        }
        if seat == h.hero {
            h.turn = Some(Turn::Pre(ci));
            h.party = h.reckon(&h.pre, ci);
            return Ok(());
        }
        let (hero, waiting) = (h.hero, !h.acted[h.hero]);
        let c = &h.pre.charts[ci];
        let moves: Vec<Move> = c.actions.iter().map(|a| kind_of(a)).collect();
        // ヒーローの番が残っているなら、ボット同士で先に勝負を決めない。加わる時はコールだけにする
        if h_waits(kind, seat, hero, waiting) {
            if !self.rules.multiway || self.rules.focus.is_some() || self.steer || kind == "vs_jam" || moves[0] != Move::Fold {
                return self.apply_pre(ci, 0);
            }
            if self.joins(kind, seat, versus)? {
                let h = self.hand.as_mut().unwrap();
                h.early.push(seat);
                h.joined.push(seat);
            }
            return Ok(());
        }
        let first = ["rfi", "vs_open", "vs_limp"].contains(&kind);
        let free = c.actions[0] == "check";
        let h = self.hand.as_ref().unwrap();
        let c = h.pre.charts[ci].clone();
        let cl = class_of(h.cards[seat][0], h.cards[seat][1]);
        let to_call = c.actions.iter().position(|a| *a == "call").map_or(0.0, |a| c.amounts[a] - h.put[seat]);
        let (players, stack) = (h.cfg.players, h.start[seat]);
        let (limp, p) = lean(&self.foe(seat).traits(), &c, cl, players, to_call, stack);
        if limp > 0.0 {
            let limp = self.rng.f() < limp;
            let h = self.hand.as_ref().unwrap();
            if self.script.get(h.log.len()).map_or(limp, |e| e.action == "limp") {
                self.watch(seat, &c, to_call, |limp, _| limp);
                return self.limp_in(seat);
            }
        }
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
        if moves[a] != Move::Fold {
            self.watch(seat, &c, to_call, |limp, p| (1.0 - limp) * p[a]);
        }
        self.apply_pre(ci, a)
    }

    /// 席 s の行動を見て、手の幅の見積もりを絞る。did = その傾向の相手が、今の行動を選ぶ割合。
    /// 相手の型は見えないので、設定した相手としてありえる型を、いる割合で平均する
    fn watch(&mut self, s: usize, c: &Chart, to_call: f32, did: impl Fn(f32, &[f32]) -> f32) {
        let r = &self.rules;
        let cast: Vec<(f32, Traits)> = match r.opponent.as_str() {
            id if levels::known(id) => levels::cast(id).iter().map(|(p, w)| (*w, p.traits)).collect(),
            "mixed" => PERSONAS.iter().map(|p| (1.0, p.traits)).collect(),
            "custom" => vec![(1.0, r.custom.clamp())],
            id => PERSONAS.iter().filter(|p| p.id == id).map(|p| (1.0, p.traits)).collect(),
        };
        let all: f32 = cast.iter().map(|c| c.0).sum::<f32>().max(1e-9);
        let h = self.hand.as_mut().unwrap();
        let (players, stack) = (h.cfg.players, h.start[s]);
        for (k, x) in h.seen[s].iter_mut().enumerate() {
            *x *= cast.iter().map(|(w, t)| { let (limp, p) = lean(t, c, k, players, to_call, stack); w / all * did(limp, &p) }).sum::<f32>();
        }
    }

    /// レイズだけの表で、席 s がリンプで参加する。その展開を解いてから進める
    fn limp_in(&mut self, s: usize) -> Result<(), String> {
        let mut cfg = self.hand.as_ref().unwrap().pre.config.clone();
        cfg.custom.push(Custom { x: s, y: 0, limp: false, depth: 0, size: 1.0 });
        let pre = self.solve_pre(&cfg, Some(s))?;
        let ci = pre.charts.iter().position(|c| c.kind == "rfi" && c.seat == s).ok_or("レンジ表がありません")?;
        let a = pre.charts[ci].actions.iter().position(|a| *a == "limp").ok_or("レンジ表がありません")?;
        let who = self.hand.as_ref().unwrap().who[s];
        self.foes[who].stats.hands += 1;
        self.foes[who].stats.entered += 1;
        self.hand.as_mut().unwrap().pre = pre;
        self.apply_pre(ci, a)
    }

    fn apply_pre(&mut self, ci: usize, a: usize) -> Result<(), String> {
        let h = self.hand.as_ref().unwrap();
        let mut c = h.pre.charts[ci].clone();
        let (s, mut kept) = (c.seat, a);
        let (name, amount) = h.pre_options(ci)[a];
        if c.kind == "rfi" && ["limp", "raise"].contains(&c.actions[a]) && c.actions.len() > 2 && c.total(a) < RARE {
            // 均衡がほとんど使わない参加のしかた。相手の対応が粗いままなので、その形だけで参加する前提で解き直す
            let cfg = PreflopConfig { only: Some(c.actions[a] == "limp"), ..h.pre.config.clone() };
            let pre = self.solve_pre(&cfg, Some(s))?;
            if let Some(i) = pre.charts.iter().position(|n| n.kind == "rfi") {
                (c, kept) = (pre.charts[i].clone(), 1);
                self.hand.as_mut().unwrap().pre = pre;
            }
        }
        let h = self.hand.as_mut().unwrap();
        h.acted[s] = true;
        for (r, f) in h.ranges[s].iter_mut().zip(c.action(kept)) {
            *r *= f;
        }
        let act = c.actions[kept];
        if act == "fold" {
            h.folded[s] = true;
            h.log.push(Event { street: "preflop", pos: s, action: "fold", amount: 0.0 });
        } else {
            let amount = amount.max(h.put[s]);
            h.bet[s] = amount;
            h.put[s] = amount;
            h.log.push(Event { street: "preflop", pos: s, action: name, amount: if name == "check" { 0.0 } else { amount } });
        }
        // 先にコールしていた人は、最初の参加者が 3 ベットなどに答えた後で、続けるかを決める
        if s != h.hero && h.depth > 0 && !h.early.is_empty() {
            return self.early_answers(ci, act);
        }
        match (c.kind, act) {
            ("rfi", "fold") => {}
            ("vs_open" | "vs_limp", "fold") if s == h.hero && !h.early.is_empty() => {
                // 自分が降りた後は、残った人どうしで最後まで見せ合う
                for i in s + 1..6 {
                    if !self.hand.as_ref().unwrap().acted[i] {
                        self.joins(c.kind, i, c.versus)?;
                    }
                }
                return self.runout_multi();
            }
            ("rfi", _) => h.opener = Some((s, if act == "allin" { Entry::Jam } else if act == "limp" { Entry::Limp } else { Entry::Raise })),
            ("vs_open" | "vs_limp" | "vs_jam", "fold") if h.caller.is_none() => {}
            (_, "fold") => return self.settle(c.versus, false, None),
            (_, "call" | "check") => {
                h.caller.get_or_insert(s);
                return self.to_flop(c.seat, c.versus);
            }
            _ => {
                if h.caller.is_none() {
                    h.caller = Some(s);
                    // 最初の人に番が戻る前に、後ろの席が順に動く。この計算では、3 人目は加わらずに降りる
                    for i in s + 1..6 {
                        if !h.acted[i] && !h.folded[i] {
                            h.acted[i] = true;
                            h.folded[i] = true;
                            h.log.push(Event { street: "preflop", pos: i, action: "fold", amount: 0.0 });
                        }
                    }
                }
                h.depth += 1;
            }
        }
        Ok(())
    }

    /// プリフロップ終了。a と b のほかに加わる人がいなければ 2 人の勝負
    fn to_flop(&mut self, a: usize, b: usize) -> Result<(), String> {
        if self.steer {
            return self.settle(a, false, None);
        }
        if self.over_calls(a, b)? {
            return Ok(());
        }
        let h = self.hand.as_mut().unwrap();
        // リンプにコールした時、BB は降りる必要がない。チェックしてフロップを見てから降りる
        let stays = a != 5 && b != 5 && !h.folded[5] && h.put[a].max(h.put[b]) <= 1.0 && h.start[a].min(h.start[b]) > 1.05;
        let x = h.put[a].min(h.put[b]);
        let left = (h.start[a] - x).min(h.start[b] - x);
        // 払い足す額のない席は降りない。ブラインドで全額を払った席と、1BB より少ないオールインを受けた BB
        let top = h.put[a].max(h.put[b]).max(1.0);
        let stuck = |h: &Hand, s: usize| h.posted_out(s) || h.called_out(s) || left < 0.05 && h.put[s] > 0.0 && h.put[s] >= top - 1e-4;
        let more = (0..6).any(|s| s != a && s != b && !h.folded[s] && stuck(h, s));
        for s in 0..6 {
            if s != a && s != b && !h.folded[s] {
                if stuck(h, s) {
                    if !h.posted_out(s) && !h.called_out(s) {
                        h.log.push(Event { street: "preflop", pos: s, action: "check", amount: 0.0 });
                    }
                    continue;
                }
                h.folded[s] = true;
                if s == 5 && stays {
                    h.log.push(Event { street: "preflop", pos: s, action: "check", amount: 0.0 });
                    h.log.push(Event { street: "flop", pos: s, action: "fold", amount: 0.0 });
                    continue;
                }
                h.log.push(Event { street: "preflop", pos: s, action: "fold", amount: 0.0 });
            }
        }
        if more {
            return if left < 0.05 || a != h.hero && b != h.hero { self.runout_multi() } else { self.start_multi() };
        }
        // 降りた人のブラインドが短いほうの全額より大きければ、その差は長いほうのもの
        let cover = if left < 0.05 { (0..6).filter(|&s| h.folded[s]).map(|s| h.put[s]).fold(x, f32::max) } else { x };
        h.put[a] = h.put[a].min(cover);
        h.put[b] = h.put[b].min(cover);
        h.bet = [0.0; 6];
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
            hands.push(h.on_board(p)?);
        }
        self.start_street([hands.remove(0), hands.remove(0)], pos, aggr)
    }

    /// 最初の参加者 x に続いて、席 s がコールで加わるかを決めて進める。加わったら true
    fn joins(&mut self, kind: &str, s: usize, x: usize) -> Result<bool, String> {
        let h = self.hand.as_ref().unwrap();
        let c = h.pre.charts.iter().find(|c| c.kind == kind && c.seat == s && c.versus == x).ok_or("レンジ表がありません")?.clone();
        let free = c.actions[0] != "fold";
        let k = self.follows(&c, s, free)?;
        let h = self.hand.as_ref().unwrap();
        let who = h.who[s];
        let st = &mut self.foes[who].stats;
        st.hands += 1;
        st.entered += (k && !free) as u32;
        Ok(k)
    }

    /// 先に入った全員と同じ額で席 s が続けるかを、表 c の割合と癖で決めて進める。均衡でレイズする手は、コールで続ける
    fn follows(&mut self, c: &Chart, s: usize, free: bool) -> Result<bool, String> {
        let h = self.hand.as_ref().unwrap();
        let cl = class_of(h.cards[s][0], h.cards[s][1]);
        let stay: Vec<f32> = (0..169).map(|k| (1.0 - if free { 0.0 } else { c.freq[k] }).clamp(0.0, 1.0)).collect();
        let to = h.put.iter().copied().fold(0.0, f32::max).min(h.start[s]);
        let to_call = to - h.put[s];
        let p = lean(&self.foe(s).traits(), c, cl, h.cfg.players, to_call, h.start[s]).1;
        let options: &[(&'static str, f32)] = if free { &[("check", 0.0)] } else { &[("fold", 0.0), ("call", to)] };
        let mut k = self.rng.f() >= p[0] || free;
        if let Some(i) = self.scripted(s, options)? {
            k = i > 0 || free;
        }
        if k && !free {
            self.watch(s, c, to_call, |_, p| 1.0 - p[0]);
        }
        let h = self.hand.as_mut().unwrap();
        h.acted[s] = true;
        if !k {
            h.folded[s] = true;
            h.log.push(Event { street: "preflop", pos: s, action: "fold", amount: 0.0 });
            return Ok(false);
        }
        h.put[s] = h.put[s].max(to);
        h.bet[s] = h.put[s];
        h.ranges[s].iter_mut().zip(&stay).for_each(|(r, f)| *r *= f);
        h.log.push(Event { street: "preflop", pos: s, action: if free { "check" } else { "call" }, amount: if free { 0.0 } else { to } });
        Ok(true)
    }

    /// 自分が上げ返し、最初の参加者が act で答えた後に、先にコールしていた人が順に答える
    fn early_answers(&mut self, ci: usize, act: &str) -> Result<(), String> {
        let h = self.hand.as_mut().unwrap();
        let early = std::mem::take(&mut h.early);
        let (c, hero) = (h.pre.charts[ci].clone(), h.hero);
        if !["fold", "call"].contains(&act) {
            // さらに上げ返された時は、全員が降りる
            for s in early {
                if h.called_out(s) {
                    continue;
                }
                h.folded[s] = true;
                h.log.push(Event { street: "preflop", pos: s, action: "fold", amount: 0.0 });
            }
            h.depth += 1;
            return Ok(());
        }
        let mut stay = if act == "call" { vec![c.seat] } else { vec![] };
        for s in early {
            // コールで全額になった人は、もう降りられない
            if self.hand.as_ref().unwrap().called_out(s) || self.follows(&c, s, false)? {
                stay.push(s);
            }
        }
        match stay[..] {
            [] => self.settle(hero, false, None),
            [one] => self.to_flop(one, hero),
            _ => self.start_multi(),
        }
    }

    /// 最初のコールの後ろに残っている人が、コールで加わるかを決める。3 人以上になったら true
    fn over_calls(&mut self, a: usize, b: usize) -> Result<bool, String> {
        let h = self.hand.as_ref().unwrap();
        let Some((x, entry)) = h.opener else { return Ok(false) };
        let y = if x == a { b } else { a };
        let left = |s: usize| h.start[s] - h.put[s];
        if !self.rules.multiway || self.rules.focus.is_some() || h.depth > 0 || entry == Entry::Jam || ![a, b].contains(&h.hero) || h.early.is_empty() && left(x).min(left(y)) < 0.05 {
            return Ok(false);
        }
        let kind = PreflopConfig::kind(entry == Entry::Limp, false, 0);
        for s in y + 1..6 {
            let h = self.hand.as_ref().unwrap();
            if !h.acted[s] && !h.folded[s] {
                self.joins(kind, s, x)?;
            }
        }
        if self.hand.as_ref().unwrap().folded.iter().filter(|f| !**f).count() < 3 {
            return Ok(false);
        }
        self.start_multi()?;
        Ok(true)
    }

    /// 3 人以上でフロップを見る
    fn start_multi(&mut self) -> Result<(), String> {
        let h = self.hand.as_mut().unwrap();
        h.board = h.deck[..3].to_vec();
        h.bet = [0.0; 6];
        let mut ranges: [Hands; 6] = Default::default();
        for s in 0..6 {
            if !h.folded[s] {
                ranges[s] = h.on_board(s)?;
            }
        }
        h.multi = Some(Multi { ranges, acted: [false; 6], base: h.put, next: 0, raises: 0, step: 1.0, answer: None, path: vec![] });
        Ok(())
    }

    /// 3 人以上のポットを 1 手進める
    fn run_multi(&mut self) -> Result<(), String> {
        let h = self.hand.as_mut().unwrap();
        let m = h.multi.as_ref().unwrap();
        let alive: Vec<usize> = (0..6).filter(|&s| !h.folded[s]).collect();
        if alive.len() == 1 {
            return self.settle(alive[0], false, None);
        }
        let top = h.bet.iter().copied().fold(0.0, f32::max);
        let room = |s: usize| h.start[s] - h.put[s] > 0.02;
        let able = alive.iter().filter(|&&s| room(s)).count();
        // ほかの全員がオールインなら、払う額が無い人は番を飛ばす
        let due = |s: usize| !h.folded[s] && room(s) && (h.bet[s] < top - 1e-3 || !m.acted[s] && able > 1);
        if let Some(k) = (0..6).map(|i| (m.next + i) % 6).find(|&k| due(ORDER[k])) {
            let s = ORDER[k];
            let (crowd, sc) = self.crowd(s)?;
            let h = self.hand.as_ref().unwrap();
            let options: Vec<(&'static str, f32)> = sc.acts.clone();
            if s == h.hero {
                let look = h.look(&crowd, &sc);
                self.hand.as_mut().unwrap().turn = Some(Turn::Multi(Box::new(look)));
                if options.len() > 1 || self.raise_range().is_some() {
                    return Ok(());
                }
                self.hand.as_mut().unwrap().turn = None;
                return self.apply_multi(s, options[0].0, options[0].1, 0);
            }
            let me = sc.hands.iter().position(|c| same_cards(c.0, h.cards[s])).ok_or("ハンドが見つかりません")?;
            let mut p = sc.hands[me].2.clone();
            let moves: Vec<Move> = options.iter().map(|o| kind_of(o.0)).collect();
            let bits = |c: &[Card]| c.iter().fold(0u64, |m, c| m | 1 << c);
            let call = options.iter().find(|o| o.0 == "call").map_or(0.0, |o| o.1 - h.bet[s]);
            let rank = crowd.rank(sc.who, me);
            bend(&self.foe(s).traits(), &Setting::post(h.board.len() - 2, call / (pot_of(h) - call).max(0.01), h.lead(s), alive.len() > 2), &moves, &mut p, Sight { rank, feel: feel(rank, bits(&h.cards[s]), bits(&h.board)) });
            keep_price(&moves, &mut p, &sc.hands[me].3, call, pot_of(h));
            let mut a = self.rng.pick(&p);
            // 計算を軽くするために省いたレイズも、前の版の記録には出てくる
            let extra: Vec<_> = h.multi_options(s).into_iter().filter(|o| kind_of(o.0) == Move::Aggressive && moves[moves.len() - 1] != Move::Aggressive).collect();
            let all = [options.clone(), extra].concat();
            if let Some(x) = self.scripted(s, &all)? {
                a = x;
            }
            if moves[0] == Move::Fold {
                let who = self.hand.as_ref().unwrap().who[s];
                let st = &mut self.foes[who].stats;
                st.faced += 1;
                st.folded += (a == 0) as u32;
            }
            if a >= options.len() {
                let crowd = self.solve_multi(Some(all[a].1))?;
                let sc = crowd.scene(&[]).ok_or("この場面は計算できません")?;
                a = sc.acts.iter().position(|x| kind_of(x.0) == Move::Aggressive).ok_or("この場面は計算できません")?;
                let m = self.hand.as_mut().unwrap().multi.as_mut().unwrap();
                (m.answer, m.path) = (Some(Arc::new(crowd)), vec![]);
                return self.apply_multi(s, sc.acts[a].0, sc.acts[a].1, a);
            }
            return self.apply_multi(s, options[a].0, options[a].1, a);
        }
        // このストリートは終わり
        if h.board.len() == 5 || able <= 1 {
            return self.runout_multi();
        }
        let st = POSTFLOP[h.board.len() - 2];
        let last = h.log.iter().rev().take_while(|e| e.street == st).find(|e| ["bet", "raise", "allin"].contains(&e.action)).map(|e| e.pos);
        h.board = h.deck[..h.board.len() + 1].to_vec();
        h.bet = [0.0; 6];
        let card = *h.board.last().unwrap();
        let m = h.multi.as_mut().unwrap();
        m.ranges.iter_mut().for_each(|r| r.retain(|c| !c.0.contains(&card)));
        if let [a, b] = alive[..] {
            // 2 人に減ったので、ここからは均衡を計算する
            let ranges = h.multi.take().unwrap().ranges;
            let pos = if h.cfg.in_position(a, b) { [b, a] } else { [a, b] };
            let hands = pos.map(|p| trimmed(&ranges[p], h.cards[p]));
            return self.start_street(hands, pos, last.filter(|l| pos.contains(l)).map(|l| (l == pos[1]) as usize));
        }
        (m.acted, m.base, m.next, m.raises, m.step) = ([false; 6], h.put, 0, 0, 1.0);
        (m.answer, m.path) = (None, vec![]);
        Ok(())
    }

    /// 席 s が行動 a (解いた答えの中の番号) を選ぶ。候補の重みは、答えの戦略に合わせて変わる
    fn apply_multi(&mut self, s: usize, name: &'static str, amount: f32, a: usize) -> Result<(), String> {
        let h = self.hand.as_mut().unwrap();
        let top = h.bet.iter().copied().fold(0.0, f32::max);
        let st = POSTFLOP[h.board.len() - 2];
        let amount = if name == "call" { top.min(h.start[s] - h.multi.as_ref().unwrap().base[s]) } else { amount };
        let m = h.multi.as_mut().unwrap();
        m.path.push(a);
        let c = m.answer.as_ref().ok_or("この場面は計算できません")?;
        let before = c.ranges(&m.path[..m.path.len() - 1]).ok_or("この場面は計算できません")?;
        for (seat, r) in c.ranges(&m.path).ok_or("この場面は計算できません")? {
            m.ranges[seat] = r;
        }
        // 計算ではほとんど選ばれない行動の先は、応じ方がよく学べていない。
        // どの手でもたまに選ぶとみなした候補に直し、次の人の番で解き直す
        let total = |r: &Hands| r.iter().map(|x| x.1).sum::<f32>();
        if let Some((_, old)) = before.iter().find(|x| x.0 == s).filter(|_| name != "fold") {
            if total(&m.ranges[s]) < 2.0 * UNLIKELY * total(old) {
                m.ranges[s].iter_mut().zip(old).for_each(|(x, o)| x.1 += UNLIKELY * o.1);
                m.answer = None;
                m.path.clear();
            }
        }
        m.acted[s] = true;
        m.next = (ORDER.iter().position(|o| *o == s).unwrap() + 1) % 6;
        if kind_of(name) == Move::Aggressive {
            m.raises += 1;
            m.step = (amount - top).max(m.step);
        }
        if name == "fold" {
            h.folded[s] = true;
        } else if name != "check" {
            h.bet[s] = amount;
            h.put[s] = m.base[s] + amount;
        }
        h.log.push(Event { street: st, pos: s, action: name, amount: if ["fold", "check"].contains(&name) { 0.0 } else { amount } });
        Ok(())
    }

    /// 席 s の番の、解いた答えとその場面。まだ解いていなければ、ここで解く
    fn crowd(&mut self, s: usize) -> Result<(Arc<Crowd>, Scene), String> {
        let find = |m: &Multi| {
            let c = m.answer.clone()?;
            let sc = c.scene(&m.path)?;
            (c.seats[sc.who] == s).then_some((c, sc))
        };
        let h = self.hand.as_ref().unwrap();
        let m = h.multi.as_ref().unwrap();
        if let Some(x) = find(m) {
            // 人数が多いと、はじめはレイズを省いて解く。ベットが入ったら、残りをレイズ込みで解き直す
            let up = |o: &(&'static str, f32)| kind_of(o.0) == Move::Aggressive;
            if m.raises == 0 || m.raises > 2 || x.1.acts.iter().any(up) || !h.multi_options(s).iter().any(up) {
                return Ok(x);
            }
        }
        let c = Arc::new(self.solve_multi(None)?);
        let m = self.hand.as_mut().unwrap().multi.as_mut().unwrap();
        (m.answer, m.path) = (Some(c), vec![]);
        find(m).ok_or_else(|| "この場面は計算できません".into())
    }

    /// 3 人以上のポットの、今のストリートの残りを解く。own = 次に動く人が、決まった額の代わりに使う額
    fn solve_multi(&self, own: Option<f32>) -> Result<Crowd, String> {
        let h = self.hand.as_ref().unwrap();
        let m = h.multi.as_ref().unwrap();
        let st = h.board.len() - 3;
        let seats: Vec<usize> = ORDER.into_iter().filter(|&s| !h.folded[s]).collect();
        let gone: Vec<usize> = (h.cfg.first_seat()..6).filter(|&s| h.folded[s]).collect();
        let mut sides = vec![];
        for &s in &seats {
            sides.push(Side { hands: trimmed(&m.ranges[s], h.cards[s]), put: m.base[s], left: h.start[s] - m.base[s] });
        }
        let begun = m.acted.iter().any(|a| *a) || own.is_some();
        let next = (0..6).map(|i| ORDER[(m.next + i) % 6]).filter_map(|s| seats.iter().position(|x| *x == s)).next().unwrap_or(0);
        fn pick<T: Copy + Default>(seats: &[usize], v: &[T; 6]) -> [T; 6] {
            std::array::from_fn(|i| seats.get(i).map_or(T::default(), |&s| v[s]))
        }
        let mid = begun.then(|| Mid { bet: pick(&seats, &h.bet), acted: pick(&seats, &m.acted), raises: m.raises.min(9) as u8, step: m.step, next, own });
        let table = many::Table {
            sides,
            gone: gone.iter().map(|&s| h.put[s]).collect(),
            dead: pot_of(h) - h.put.iter().sum::<f32>(),
            rake: h.cfg.rake,
            rake_cap: h.cfg.rake_cap,
            icm: h.cfg.icm.clone().map(|i| (i, gone.iter().map(|&s| h.start[s] - h.put[s]).collect())),
            board: h.board.clone(),
            mid,
            aggressor: h.attacker(h.board.len() - 3).and_then(|s| seats.iter().position(|x| *x == s)),
        };
        let end = (self.rules.limit * 0.17).clamp(0.5, 4.0) * [1.0, 0.6, 0.4][st] * if m.raises > 0 { 0.6 } else { 1.0 } * self.time_scale;
        let whole = Instant::now();
        let id = self.progress.start(["フロップ", "ターン", "リバー"][st], end * 1.4);
        let mut many = Many::new(table, Detail::Within(end.max(0.05) * 1000.0 / [45.0, 70.0, 100.0][st]))?;
        let ready = whole.elapsed().as_secs_f32();
        let t = Instant::now();
        let n = self.learn(&mut many, end, if self.time_scale > 0.0 { 24 } else { 1 }, [500, 800, 1500][st], &|k| self.progress.estimate(id, ready + (t.elapsed().as_secs_f32() / k).min(end * 4.0) * 1.2))?;
        many.finish(if self.time_scale > 0.0 { [12, 12, 12, 6, 4][seats.len().clamp(2, 6) - 2] } else { 1 });
        self.progress.finish(id);
        Ok(Crowd::new(many, seats.clone(), rough_crowd(seats.len(), st, n, h.cfg.icm.is_some())))
    }

    /// 残りのボードを開いて、3 人以上 (または払った額の違う人どうし) で精算する
    fn runout_multi(&mut self) -> Result<(), String> {
        let h = self.hand.as_mut().unwrap();
        h.open_up((0..6).filter(|&s| !h.folded[s]).collect());
        // 誰も受けていない分は戻る
        let most = (0..6).max_by(|&a, &b| h.put[a].total_cmp(&h.put[b])).unwrap();
        let second = (0..6).filter(|&s| s != most).map(|s| h.put[s]).fold(0.0, f32::max);
        h.put[most] = second;
        let pot = pot_of(h);
        let rake = ((pot * h.cfg.rake).min(h.cfg.rake_cap) * 100.0 + 0.01).floor() / 100.0;
        let bd = h.deck.iter().fold(0u64, |m, &c| m | 1 << c);
        let value: Vec<Option<u32>> = (0..6).map(|s| (!h.folded[s]).then(|| evaluate(bd | 1 << h.cards[s][0] | 1 << h.cards[s][1]))).collect();
        let raw = multi::divide(&h.put, pot - h.put.iter().sum::<f32>(), &value);
        let got: [f32; 6] = std::array::from_fn(|s| raw[s] * (pot - rake) / pot);
        // 一番強い手を持つ人から順に並べる
        let mut order: Vec<usize> = (0..6).filter(|&s| value[s].is_some()).collect();
        order.sort_by_key(|&s| std::cmp::Reverse(value[s]));
        let seven = |s: usize| [&h.cards[s][..], &h.deck[..]].concat();
        let why = (value[order[0]] != value[order[1]]).then(|| decider(&seven(order[0]), &seven(order[1]))).flatten();
        let end = order.iter().filter(|&&s| got[s] > 0.0).map(|&s| Event { street: "end", pos: s, action: "win", amount: got[s] }).collect();
        self.close(got, order[0], true, end)?;
        if let Some(r) = self.hand.as_mut().and_then(|h| h.result.as_mut()) {
            r.why = why;
        }
        Ok(())
    }

    /// 1 ストリートを解く。pot = 誤差の基準にするポット。戻り値は (解いたゲーム, 誤差 [ポット比 %])
    fn solve_street(&self, hands: [Hands; 2], board: &[Card], cfg: &TreeConfig, st: usize, pot: f32) -> Result<(Solved, f32), String> {
        // よくある組み合わせのフロップは、前もって正確に解いた答えを読む
        if let Some((sheet, accuracy)) = crate::library::find(&hands, board, cfg).filter(|x| x.1 <= self.rules.target) {
            return Ok((Solved::Sheet(sheet), accuracy));
        }
        if st == 0 && self.rules.target > EXACT {
            return self.solve_flop(hands, board, cfg);
        }
        let f = self.rules.limit;
        let limit = [f, (f * 0.25).max(0.4), (f * 0.1).max(0.25)];
        let (scale, cancel) = (self.time_scale, &self.cancel);
        // 後のストリートほど速く解けるので、その分だけ目標を厳しくする。
        // 目標に届いたらすぐ止めるので、フロップも許容誤差より少し厳しくしておく
        let target = self.rules.target * [0.7, 0.4, 0.1][st];
        // ターンとリバーは一瞬で目標に届く。待たせない範囲で、もう少し詰める
        let short = [0.0, 0.12, 0.05][st] * scale;
        let whole = Instant::now();
        let id = self.progress.start(["フロップ", "ターン", "リバー"][st], limit[st] * scale * 1.4);
        let mut game = Game::from_hands(hands, board, cfg)?;
        // 広いレンジのフロップは 1 反復が重い。待ち時間が短い設定では、カードの一部ずつを通って反復を稼ぐ
        let wide = game.bytes() > 250_000_000 && scale > 0.0;
        if wide && limit[st] < 6.0 {
            game.part = [3, 3];
        }
        let end = limit[st] * scale * if wide { 1.4 } else { 1.0 };
        let least = if scale > 0.0 { 12 } else { 1 };
        // カードの一部ずつを通る時は、1 周するまで先のストリートが埋まらない
        let round = (game.part[0] * game.part[1]) as u32;
        let mut goal = if round > 1 { 12 * round } else { 20 };
        let t = Instant::now();
        let spent = || t.elapsed().as_secs_f32();
        let ready = whole.elapsed().as_secs_f32();
        self.progress.cap(id, ready + end);
        let mut acc;
        loop {
            // 目標に届く見込みの回数まで進めてから、誤差を測る
            let (from, begin) = (game.iterations, spent());
            while game.iterations < goal {
                if cancel.load(Relaxed) {
                    return Err("取り消しました".into());
                }
                game.step();
                // 時間切れでも最低限の反復は確保する。結果だけが必要な作り直し (scale = 0) では 1 回で足りる
                if spent() > end && game.iterations >= least && (from == 0 || spent() - begin > end * 0.25) {
                    break;
                }
            }
            let done = spent();
            acc = game.exploitability().0 / pot * 100.0;
            // 時間切れでも、採点できないほど粗いうちは続ける。遅い PC でも待たせすぎないよう、上限は 3 倍まで
            if acc < target && spent() >= short || spent() > end && (acc < ROUGH || spent() > end * 3.0) {
                break;
            }
            if spent() > end {
                self.progress.cap(id, ready + end * 3.0);
            }
            // 誤差は、回数の 2.5 乗にほぼ反比例して小さくなる。測るのにかかる時間の 3 倍は進めてから次を測る
            let each = (done - begin) / (game.iterations - from).max(1) as f32;
            let least = ((spent() - done) * 3.0 / each.max(1e-7)).clamp(1.0, 200.0);
            let more = (game.iterations as f32 * ((acc / target).powf(0.4) - 1.0)).max((short - spent()) / each.max(1e-7));
            goal = game.iterations + more.clamp(least, game.iterations as f32 + least).ceil() as u32;
            self.progress.estimate(id, ready + spent() * (goal as f32 / game.iterations as f32).max(1.05));
        }
        self.progress.finish(id);
        Ok((Solved::Exact(game), acc.max(0.0)))
    }

    /// 2 人のフロップを、先のストリートの似た手をまとめて速く解く
    fn solve_flop(&self, hands: [Hands; 2], board: &[Card], cfg: &TreeConfig) -> Result<(Solved, f32), String> {
        let end = (self.rules.limit * 0.08).clamp(0.2, 0.6) * self.time_scale;
        let whole = Instant::now();
        let id = self.progress.start("フロップ", end * 1.6);
        let (mut m, tree) = Many::two(hands, board, cfg)?;
        let t = Instant::now();
        let ready = whole.elapsed().as_secs_f32();
        let n = self.learn(&mut m, end, 60, 500, &|k| self.progress.estimate(id, ready + (t.elapsed().as_secs_f32() / k).min(end * 4.0) * 1.2))?;
        m.finish(if self.time_scale > 0.0 { 46 } else { 1 });
        self.progress.finish(id);
        Ok((Solved::Sheet(Sheet::new(m, tree, board)), 1.2 + 40.0 / n.max(1) as f32))
    }

    /// 決まった時間だけ学ぶ。遅い PC でも least 回は進めるが、時間は 4 倍までにする。戻り値は回数
    fn learn(&self, m: &mut Many, end: f32, least: u32, most: u32, show: &dyn Fn(f32)) -> Result<u32, String> {
        let t = Instant::now();
        while m.iterations < most {
            if self.cancel.load(Relaxed) {
                return Err("取り消しました".into());
            }
            m.step();
            let x = t.elapsed().as_secs_f32();
            if x >= end && (m.iterations >= least || x >= end * 4.0) {
                break;
            }
            // 進み具合は、時間と回数の遅いほうで決まる
            show((x / end.max(1e-6)).min(m.iterations as f32 / least as f32).max(m.iterations as f32 / most as f32).clamp(0.01, 1.0));
        }
        Ok(m.iterations)
    }

    fn start_street(&mut self, hands: [Hands; 2], pos: [usize; 2], aggressor: Option<usize>) -> Result<(), String> {
        let h = self.hand.as_ref().unwrap();
        let st = h.board.len() - 3;
        let base = h.put[pos[0]];
        let pot = pot_of(h);
        let stacks = [h.start[pos[0]] - base, h.start[pos[1]] - base];
        let table = (h.cfg.first_seat()..6).filter(|s| !pos.contains(s)).map(|s| h.start[s] - h.put[s]).collect();
        let icm = h.cfg.icm.clone().map(|icm| Prize { icm, stacks, table });
        let cfg = TreeConfig { icm, ..street_tree(st, self.rules.two_sizes, pot, stacks[0].min(stacks[1]), aggressor, [h.cfg.rake, h.cfg.rake_cap]) };
        let board = h.board.clone();
        let (game, accuracy) = self.solve_street(hands, &board, &cfg, st, pot)?;
        self.hand.as_mut().unwrap().post = Some(Post { game: Arc::new(game), path: vec![], pos, accuracy, base });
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
                // ほとんど選ばれない行動の後は、どの手でもたまにはそうするとみなした分を足す
                let first = post.game.query(&[])?;
                let total = |v: &[HandInfo]| v.iter().map(|x| x.weight).sum::<f32>();
                let hands = [0, 1].map(|p: usize| {
                    let (mut now, old) = (info.hands[p].clone(), &first.hands[p]);
                    if now.len() == old.len() && total(&now) < 2.0 * UNLIKELY * total(old) {
                        now.iter_mut().zip(old).for_each(|(x, o)| x.weight += UNLIKELY * o.weight);
                    }
                    now
                });
                let next = [0, 1].map(|p| kept(&hands[p], h.cards[pos[p]], Some(card)));
                self.start_street(next, pos, aggr)
            }
            _ => {
                let seat = pos[info.player];
                if seat == h.hero {
                    // 計算に入れているのがチェックだけの場面でも、好きな額で打てるので止まる
                    h.turn = Some(Turn::Post(info));
                    if self.options().len() > 1 || self.raise_range().is_some() {
                        return Ok(());
                    }
                    let Some(Turn::Post(info)) = self.hand.as_mut().unwrap().turn.take() else { unreachable!() };
                    return self.apply_post(&info, 0);
                }
                if info.actions.len() == 1 {
                    if let Some(to) = self.early_bet(&info, seat) {
                        // 均衡の計算に無いベットなので、その額だけを足して解き直す
                        let (post, next) = self.with_size(&info, to)?;
                        if let Some(a) = next.actions.iter().position(|x| (label(x).1 - to).abs() < 0.05 && kind_of(label(x).0) == Move::Aggressive) {
                            self.hand.as_mut().unwrap().post = Some(post);
                            return self.apply_post(&next, a);
                        }
                    }
                    return self.apply_post(&info, 0); // 選択肢が無い時は自動で進める
                }
                let me = find_hand(&info, h.cards[seat]).ok_or("ハンドが見つかりません")?;
                let moves: Vec<Move> = info.actions.iter().map(|a| kind_of(label(a).0)).collect();
                let (mut p, strength) = (me.strategy.clone(), me.strength);
                let h = self.hand.as_ref().unwrap();
                let bits = |c: &[Card]| c.iter().fold(0u64, |m, c| m | 1 << c);
                let call = info.street_bets[1 - info.player] - info.street_bets[info.player];
                let scene = Setting::post(h.board.len() - 2, call / (info.pot - call).max(0.01), h.lead(seat), false);
                bend(&self.foe(seat).traits(), &scene, &moves, &mut p, Sight { rank: strength, feel: feel(strength, bits(&h.cards[seat]), bits(&h.board)) });
                keep_price(&moves, &mut p, &me.action_ev, call, info.pot);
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
        h.open_up(vec![a, b]);
        let bd = h.deck.iter().fold(0u64, |m, &c| m | 1 << c);
        let v = |s: usize| evaluate(bd | 1 << h.cards[s][0] | 1 << h.cards[s][1]);
        let (x, y) = (v(a), v(b));
        if x == y {
            self.settle(a, true, Some(b))
        } else {
            let (win, lose) = if x > y { (a, b) } else { (b, a) };
            let seven = |s: usize| [&h.cards[s][..], &h.deck[..]].concat();
            let why = decider(&seven(win), &seven(lose));
            self.settle(win, true, None)?;
            if let Some(r) = self.hand.as_mut().and_then(|h| h.result.as_mut()) {
                r.why = why;
            }
            Ok(())
        }
    }

    fn settle(&mut self, winner: usize, showdown: bool, split: Option<usize>) -> Result<(), String> {
        let h = self.hand.as_mut().unwrap();
        // ブラインドだけで全額を払った席が残っていれば、降りた人がいても勝負は続く
        if !showdown && !self.steer && (0..6).any(|s| s != winner && (h.posted_out(s) || h.called_out(s))) {
            return self.runout_multi();
        }
        // 相手が払えない分は返ってくる
        let second = (0..6).filter(|&s| s != winner).map(|s| h.put[s]).fold(0.0, f32::max);
        h.put[winner] = h.put[winner].min(second);
        let pot = pot_of(h);
        // 0.01BB 未満の端数は取らない
        let rake = if h.board.is_empty() { 0.0 } else { ((pot * h.cfg.rake).min(h.cfg.rake_cap) * 100.0 + 0.01).floor() / 100.0 };
        // 払った額が違えば、額の段ごとに分ける
        let value: Vec<Option<u32>> = (0..6).map(|s| if s == winner || Some(s) == split { Some(1) } else { (showdown && !h.folded[s]).then_some(0) }).collect();
        let raw = multi::divide(&h.put, pot - h.put.iter().sum::<f32>(), &value);
        let got: [f32; 6] = std::array::from_fn(|s| raw[s] * (pot - rake) / pot);
        let even = split.map_or(got[winner] > pot - rake - 0.005, |o| (got[winner] - got[o]).abs() < 0.005);
        let end = if even {
            vec![Event { street: "end", pos: winner, action: if split.is_some() { "split" } else { "win" }, amount: pot - rake }]
        } else {
            let mut to: Vec<usize> = (0..6).filter(|&s| got[s] > 0.0).collect();
            to.sort_by_key(|&s| s != winner);
            to.into_iter().map(|pos| Event { street: "end", pos, action: "win", amount: got[pos] }).collect()
        };
        self.close(got, winner, showdown, end)
    }

    /// 受け取る額 got を配って、ハンドを終える
    fn close(&mut self, got: [f32; 6], winner: usize, showdown: bool, end: Vec<Event>) -> Result<(), String> {
        let bb = self.bb();
        let h = self.hand.as_mut().unwrap();
        let mut fin: [f32; 6] = std::array::from_fn(|s| h.start[s] - h.put[s]);
        for s in 0..6 {
            fin[s] += got[s];
        }
        h.log.extend(end);
        h.bet = [0.0; 6];
        let before = h.start[h.hero] + h.cfg.ante_at(h.hero);
        h.result = Some(HandResult { net: fin[h.hero] - before, winner, showdown, why: None });
        let hero = h.hero;
        let who = h.who;
        for s in h.cfg.first_seat()..6 {
            let foe = &mut self.foes[who[s]];
            let lost = if got[s] > 0.0 { 0.0 } else { h.put[s] };
            // 15BB 以上かスタックの 4 割以上を失うと、その後 5 ハンド荒れる
            foe.tilt = if foe.persona.tilt > 0.0 && (lost >= 15.0 || lost > 4.0 && lost >= h.start[s] * 0.4) { 5 } else { foe.tilt.saturating_sub(1) };
        }
        let first = h.cfg.first_seat();
        let began = std::mem::replace(&mut h.start, fin); // 表示用の最終スタック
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
            let out: Vec<f32> = (first..6).filter(|&s| s != hero && self.chips[who[s]] <= 0.0).map(|s| began[s]).collect();
            self.place = Some(place_out(self.remaining(), began[hero], &out));
            return Ok(());
        }
        let watched = std::array::from_fn(|s| self.foes.get(who[s]).map_or(Default::default(), |f| f.stats));
        self.hand.as_mut().unwrap().watched = Some(watched);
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
                self.sit(i);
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
                self.sit(i);
            }
        }
    }

    /// 他卓から来た新しい相手を、空いた所に座らせる
    fn sit(&mut self, i: usize) {
        let k = self.rng.below(PERSONAS.len());
        self.newest += 1;
        self.foes[i] = Foe { number: self.newest, persona: persona(&self.rules, k, &mut self.rng), tilt: 0, stats: Default::default() };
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
            Some(Turn::Multi(l)) => find_hand(&l.info, h.cards[h.hero]).map_or(vec![], |x| x.strategy.clone()),
            None => vec![],
        };
        let mut v: Vec<usize> = (0..f.len()).collect();
        v.sort_by(|&a, &b| f[b].total_cmp(&f[a]));
        v
    }

    pub fn act(&mut self, a: usize) -> Result<View, String> {
        self.apply_hero(a, vec![])?;
        self.run()?;
        Ok(self.view())
    }

    /// 好きな額で上げる。to = このストリートの合計額
    pub fn raise_to(&mut self, to: f32) -> Result<View, String> {
        self.apply_raise(to)?;
        self.run()?;
        Ok(self.view())
    }

    /// 上げられる額の下限と上限 (このストリートの合計額)。上げられない時は None
    fn raise_range(&self) -> Option<[f32; 2]> {
        let h = self.hand.as_ref()?;
        let me = h.hero;
        let top = h.bet.iter().copied().fold(0.0, f32::max);
        // BB の残りが 1BB に満たなくても、最初の参加の下限は 1BB を基準にする
        let top = if h.post.is_none() { top.max(1.0) } else { top };
        let (last, high) = match h.turn.as_ref()? {
            Turn::Pre(_) => match h.opener {
                None => (1.0, h.start[me].min((me + 1..6).map(|s| h.start[s]).fold(0.0, f32::max))),
                Some((_, Entry::Jam)) => return None,
                // 直前の上げ幅。最初の参加に対しては BB からの差
                Some(_) => (top - if h.depth == 0 { 1.0 } else { h.bet[me] }, h.cover(me)),
            },
            Turn::Post(_) => {
                let p = h.post.as_ref()?;
                (top - h.bet[me], h.start[p.pos[0]].min(h.start[p.pos[1]]) - p.base)
            }
            Turn::Multi(_) if h.shut(me) => return None,
            Turn::Multi(_) => {
                let m = h.multi.as_ref()?;
                let most = |s: usize| h.start[s] - m.base[s];
                (m.step, most(me).min((0..6).filter(|&s| s != me && !h.folded[s]).map(most).fold(0.0, f32::max)))
            }
        };
        (high > top + 0.05).then(|| [(top + last.max(1.0)).min(high), high])
    }

    /// 1 回で打てる額のうち、決まったサイズに無いもの。レイズは 2・2.5・3 倍 (誰かが上げた後は 5 倍も)、
    /// ベットはポットの 1/3・2/3・1 倍で、決まったサイズに近いものは省く
    pub fn quick(&self) -> Vec<f32> {
        let (Some(h), Some([low, high])) = (&self.hand, self.raise_range()) else { return vec![] };
        let top = h.bet.iter().copied().fold(0.0, f32::max);
        let fixed: Vec<f32> = self.options().iter().filter(|o| ["bet", "raise", "allin"].contains(&o.0)).map(|o| o.1).collect();
        let pot = pot_of(h);
        let raised = h.post.is_some() || h.multi.is_some() || matches!(h.opener, Some((_, Entry::Raise))) || h.depth > 0;
        let (list, gap) = if top > 0.0 {
            ([2.0, 2.5, 3.0, 5.0][..if raised { 4 } else { 3 }].iter().map(|t| top * t).collect::<Vec<_>>(), 0.05)
        } else {
            ([1.0 / 3.0, 2.0 / 3.0, 1.0].iter().map(|t| pot * t).collect(), 0.15 * pot)
        };
        let round = |x: f32| (x * 100.0).round() / 100.0;
        list.into_iter().map(round).filter(|x| *x >= low - 0.01 && *x < high - 0.5 && !fixed.iter().any(|f| (f - x).abs() < gap.max(0.02 * x))).collect()
    }

    /// 最初に参加する時、オープンのサイズがレイズだけの設定でも、BB と同額で参加できる
    fn can_limp(&self) -> bool {
        self.hand.as_ref().is_some_and(|h| matches!(h.turn, Some(Turn::Pre(_))) && h.opener.is_none() && h.start[h.hero] > 1.0 && !self.options().iter().any(|o| o.0 == "limp"))
    }

    /// 決まったサイズに無い額で上げる。その額だけを使う場合を解き直してから、普通の行動として進める。
    /// 決まったサイズの EV は元の計算から取り、採点ではそれとも比べる
    fn apply_raise(&mut self, to: f32) -> Result<(), String> {
        let limp = to == 1.0 && self.can_limp();
        let to = if limp {
            1.0
        } else {
            let [low, high] = self.raise_range().ok_or("ここでは上げられません")?;
            if !(low - 0.05..=high + 0.05).contains(&to) {
                return Err(format!("{low:.1}〜{high:.1}BB の間で選んでください"));
            }
            // 0.5BB も残らないなら全額にする
            if high - to < 0.5 { high } else { (to.max(low) * 100.0).round() / 100.0 }
        };
        let near = |v: &[(&'static str, f32)]| v.iter().position(|o| (if limp { o.0 == "limp" } else { ["bet", "raise", "allin"].contains(&o.0) }) && (o.1 - to).abs() < 0.05);
        if let Some(a) = near(&self.options()) {
            return self.apply_hero(a, vec![]);
        }
        let missing = "その額では計算できません";
        let h = self.hand.as_ref().ok_or("ハンドがありません")?;
        match h.turn.clone().ok_or("あなたの番ではありません")? {
            Turn::Multi(_) => {
                let crowd = Arc::new(self.solve_multi(Some(to))?);
                let sc = crowd.scene(&[]).ok_or(missing)?;
                let h = self.hand.as_mut().unwrap();
                let Some(Turn::Multi(old)) = h.turn.take() else { unreachable!() };
                let me = find_hand(&old.info, h.cards[h.hero]).ok_or(missing)?;
                let usual = old.info.actions.iter().enumerate().map(|(i, x)| Choice { action: label(x).0, amount: label(x).1, freq: me.strategy[i], ev: me.action_ev[i] }).collect();
                h.turn = Some(Turn::Multi(Box::new(h.look(&crowd, &sc))));
                let m = h.multi.as_mut().unwrap();
                let before = (m.answer.replace(crowd), std::mem::take(&mut m.path));
                let r = near(&self.options()).ok_or(missing.to_string()).and_then(|a| self.apply_hero(a, usual));
                if r.is_err() {
                    let h = self.hand.as_mut().unwrap();
                    h.turn = Some(Turn::Multi(old));
                    let m = h.multi.as_mut().unwrap();
                    (m.answer, m.path) = before;
                }
                r
            }
            Turn::Pre(ci) => {
                let c = &h.pre.charts[ci];
                let cl = class_of(h.cards[h.hero][0], h.cards[h.hero][1]);
                // 最初の参加者の全額を超える分は、後からコールで加わった人との勝負。表は最初の参加者の全額で解く
                let full = h.opener.map(|_| h.start[h.hero].min(h.start[c.versus])).filter(|f| to > f - 0.5);
                let (over, to) = (full.map(|f| to.max(f)), full.unwrap_or(to));
                let custom = match h.opener {
                    None => Custom { x: h.hero, y: 0, limp: false, depth: 0, size: to },
                    Some((x, e)) => Custom { x, y: if x == h.hero { c.versus } else { h.hero }, limp: e == Entry::Limp, depth: h.depth + 1, size: to },
                };
                // それまでに選んだ額 (pre.config に残っている) も合わせて解く
                let mut cfg = h.pre.config.clone();
                cfg.custom.push(custom);
                let pre = self.solve_pre(&cfg, Some(custom.x))?;
                let next = pre.charts.iter().position(|n| n.kind == c.kind && n.seat == c.seat && n.versus == c.versus).ok_or(missing)?;
                let names = h.pre_options(ci);
                let guess = h.party.as_ref().map(|g| g.chart(c, &names, pot_of(h)));
                let c = guess.as_ref().unwrap_or(c);
                let usual = names.iter().enumerate().map(|(a, n)| Choice { action: n.0, amount: n.1, freq: c.freq[a * 169 + cl], ev: c.ev[a * 169 + cl] }).collect();
                let h = self.hand.as_mut().unwrap();
                h.over = over;
                let to = over.unwrap_or(to);
                let near = |v: &[(&'static str, f32)]| v.iter().position(|o| (if limp { o.0 == "limp" } else { ["bet", "raise", "allin"].contains(&o.0) }) && (o.1 - to).abs() < 0.05);
                let party = h.reckon(&pre, next);
                let before = std::mem::replace(&mut h.party, party);
                let old = (std::mem::replace(&mut h.pre, pre), h.turn.replace(Turn::Pre(next)));
                let r = near(&self.options()).ok_or(missing.to_string()).and_then(|a| self.apply_hero(a, usual));
                if r.is_err() {
                    let h = self.hand.as_mut().unwrap();
                    (h.pre, h.turn) = old;
                    h.party = before;
                }
                self.hand.as_mut().unwrap().over = None;
                r
            }
            Turn::Post(info) => {
                let me = find_hand(&info, h.cards[h.hero]).ok_or(missing)?;
                let usual = info.actions.iter().enumerate().map(|(i, x)| Choice { action: label(x).0, amount: label(x).1, freq: me.strategy[i], ev: me.action_ev[i] }).collect();
                let (post, next) = self.with_size(&info, to)?;
                let h = self.hand.as_mut().unwrap();
                let old = (h.post.replace(post), h.turn.replace(Turn::Post(next)));
                let r = near(&self.options()).ok_or(missing.to_string()).and_then(|a| self.apply_hero(a, usual));
                if r.is_err() {
                    let h = self.hand.as_mut().unwrap();
                    (h.post, h.turn) = old;
                }
                r
            }
        }
    }

    /// 2 人のポットで、今の番の人が決まった額の代わりに to を使う場合を解く
    fn with_size(&self, info: &NodeInfo, to: f32) -> Result<(Post, NodeInfo), String> {
        let h = self.hand.as_ref().unwrap();
        let p = h.post.as_ref().unwrap();
        let start = p.game.start_at(&p.path, to)?;
        let cfg = TreeConfig { start: Some(start), ..p.game.cfg().clone() };
        let hands = [0, 1].map(|i| kept(&info.hands[i], h.cards[p.pos[i]], None));
        let (game, accuracy) = self.solve_street(hands, &h.board, &cfg, h.board.len() - 3, info.pot)?;
        let next = game.query(&[])?;
        Ok((Post { game: Arc::new(game), path: vec![], accuracy, ..p.clone() }, next))
    }

    /// 均衡ではチェックしか使わない場面で、相手が自分の手札だけを見て先に打つ額 (ポットの半分)
    fn early_bet(&mut self, info: &NodeInfo, seat: usize) -> Option<f32> {
        let habit = self.foe(seat).traits().habit?;
        let h = self.hand.as_ref()?;
        let left = info.stacks[0].min(info.stacks[1]);
        if left < info.pot {
            return None;
        }
        let bits = |c: &[Card]| c.iter().fold(0u64, |m, c| m | 1 << c);
        let rank = find_hand(info, h.cards[seat])?.strength;
        let sight = Sight { rank, feel: feel(rank, bits(&h.cards[seat]), bits(&h.board)) };
        let p = habit.leads(&Setting::post(h.board.len() - 2, 0.0, h.lead(seat), false), sight);
        let to = ((info.pot * 5.0).round() / 10.0).max(1.0);
        let at = h.log.len();
        let go = self.rng.f() < p;
        match self.script.get(at) {
            Some(e) => (e.pos == seat && e.action == "bet").then_some(e.amount),
            None => go.then_some(to),
        }
    }

    /// プリフロップを解く。seat があれば、その席が最初に参加する展開だけ
    fn solve_pre(&self, cfg: &PreflopConfig, seat: Option<usize>) -> Result<Preflop, String> {
        let begin = Instant::now();
        let id = self.progress.start("プリフロップ", 1.0);
        // 画面が読むのは 0.1 秒おきなので、書き換えは少しずつ進んだ時だけにする
        let last = AtomicU32::new(0);
        let r = solve_with(cfg, seat, if self.time_scale < 0.1 { 60 } else { 400 }, &|done| {
            let k = (done * 50.0) as u32;
            if last.fetch_max(k, Relaxed) < k {
                self.progress.estimate(id, begin.elapsed().as_secs_f32() / done);
            }
            !self.cancel.load(Relaxed)
        });
        self.progress.finish(id);
        r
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
            setup.push(if h.cfg.icm.is_some() { "賞金期待値 (ICM) で計算".into() } else if self.payouts.len() < 2 { "賞金は 1 位だけなので、チップ期待値で計算 (賞金の期待額に比例する)".into() } else { "入賞まで遠いためチップ期待値で計算".into() });
        }
        let st: Vec<String> = (h.cfg.first_seat()..6).map(|s| format!("{}{} {:.1}", name(s), if s == h.hero { "(自分)" } else { "" }, h.start[s])).collect();
        setup.push(format!("開始時スタック (BB): {}", st.join(", ")));
        if !h.joined.is_empty() && matches!(turn, Turn::Pre(_)) {
            setup.push(format!("自分より先に、{} 人がコールで加わっている。下の表は、その人たちも数えた見積もり", h.joined.len()));
        }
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
                if let Some(g) = &h.party {
                    let pot = pot_of(h);
                    return Ok(explain::party(g, &g.chart(c, &h.pre_options_of(c), pot), h.cards[h.hero], &h.ranges[c.versus], pot, &cx));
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
                explain::postflop(&*p.game, &p.path, i, h.cards[h.hero], &cx)
            }
            Turn::Multi(l) => {
                if chosen.is_some_and(|a| a >= l.info.actions.len()) {
                    return Err("そのアクションは選べません".into());
                }
                let m = h.multi.as_ref().unwrap();
                let c = m.answer.as_ref().ok_or("この場面は計算できません")?;
                cx.accuracy = c.accuracy;
                let sc = c.scene(&m.path).ok_or("この場面は計算できません")?;
                c.explain(&m.path, &sc, &l.info, h.cards[h.hero], l.versus, &l.money, &name, &cx)
            }
        }
    }

    /// usual = 好きな額で上げた時の、普段の額だけで解いた選択肢 (普段の選択肢から選んだ時は空)
    fn apply_hero(&mut self, a: usize, usual: Vec<Choice>) -> Result<(), String> {
        // プリフロップを自動で進めた分は、本人の判断ではないので採点に入れない
        let auto = self.from_flop() || self.toward().is_some();
        let judged = self.judge(Some(a), usual, self.exploit())?;
        let h = self.hand.as_mut().ok_or("ハンドがありません")?;
        match judged {
            Judged::Graded(r) if auto && r.street == "preflop" => {}
            Judged::Graded(r) => h.records.push(*r),
            Judged::Loose(l) => h.loose.push(l),
        }
        let hero = h.hero;
        match h.turn.take().ok_or("あなたの番ではありません")? {
            Turn::Pre(ci) => self.apply_pre(ci, a),
            Turn::Post(info) => self.apply_post(&info, a),
            Turn::Multi(l) => {
                let (action, amount) = label(&l.info.actions[a]);
                self.apply_multi(hero, action, amount, a)
            }
        }
    }

    /// 今の判断のヒント。一番良い手を選んだものとして、採点と同じ形で返す。良し悪しを決めない場面では None
    pub fn hint(&self) -> Result<Option<Record>, String> {
        Ok(match self.judge(None, vec![], None)? {
            Judged::Graded(r) => Some(r.published(false)),
            Judged::Loose(_) => None,
        })
    }

    /// a を選んだ時の採点。None なら、一番良い手を選んだものとする。局面は進めない
    fn judge(&self, a: Option<usize>, usual: Vec<Choice>, ev: Option<Vec<f32>>) -> Result<Judged, String> {
        let why = self.explain(a)?;
        let h = self.hand.as_ref().ok_or("ハンドがありません")?;
        let turn = h.turn.as_ref().ok_or("あなたの番ではありません")?;
        let n = match turn {
            Turn::Pre(c) => h.pre.charts[*c].actions.len(),
            Turn::Post(i) => i.actions.len(),
            Turn::Multi(l) => l.info.actions.len(),
        };
        let a = a.or(why.checks.iter().find(|c| c.id == "clear_best").and_then(|c| c.action)).unwrap_or(0);
        if a >= n {
            return Err("そのアクションは選べません".into());
        }
        let hero = h.hero;
        let cards = h.cards[hero];
        let extra = if usual.is_empty() {
            String::new()
        } else {
            let list: Vec<String> = usual.iter().map(|c| format!("{}{} EV {:.2}BB 頻度 {:.0}%", c.action, if c.amount > 0.0 { format!(" {:.1}BB", c.amount) } else { String::new() }, c.ev, c.freq * 100.0)).collect();
            format!("\n# 額についての補足\n学習者は額を自分で決めた。上の表は、上げる時にその額だけを使う場合の計算。普段の額だけで解いた時の選択肢は次のとおり (別の計算なので、計算誤差より小さい差は区別しない): {}\n", list.join("、"))
        };
        let margin = why.facts.margin;
        // error = 計算誤差 (BB)。別々に解いた結果どうしは、これを超えた差だけを損に数える。rough = 誤差が大きすぎて、最善も決められない
        let finish = |choices: Vec<Choice>, pot: f32, error: f32, rough: bool| {
            // 額を自分で決めた時は、普段の額だけで解いた選択肢と比べる
            let own = !usual.is_empty();
            let best = if own { &usual } else { &choices }.iter().map(|c| c.ev).fold(f32::MIN, f32::max);
            let gap = (best - choices[a].ev).max(0.0);
            let small = ["best", "good"].contains(&grade(gap, 0.0, pot));
            // 均衡が混ぜて使う行動どうしの EV は本来同じ。残った差は計算の粗さなので、損に数えない
            let mixed = !own && choices[a].freq >= explain::MIXED;
            // 額を変えて別々に解いた答えは、両方の誤差が重なる。はっきり超えた時だけ損とする
            if !mixed && gap >= if own { error * 1.5 } else { margin } {
                return (grade(gap, 0.0, pot), gap, choices);
            }
            // 損とは言えないが、見かけの差が大きい時は、良いとも言わない
            let vague = !small && (!mixed || gap > error);
            (if vague || rough { "unsure" } else { "best" }, 0.0, choices)
        };
        let prize = h.cfg.icm.as_ref().map(|i| h.start.iter().sum::<f32>() + i.others as f32 * i.other_stack);
        Ok(match turn {
            Turn::Pre(ci) => {
                let c = &h.pre.charts[*ci];
                let names = h.pre_options(*ci);
                let cl = class_of(cards[0], cards[1]);
                let pot = pot_of(h);
                let guess = h.party.as_ref().map(|g| (g, g.chart(c, &names, pot)));
                let c = guess.as_ref().map_or(c, |g| &g.1);
                let choices: Vec<Choice> = (0..n)
                    .map(|i| Choice { action: names[i].0, amount: names[i].1, freq: c.freq[i * 169 + cl], ev: c.ev[i * 169 + cl] })
                    .collect();
                if !h.joined.is_empty() && guess.is_none() {
                    let to_call = c.actions.iter().position(|a| *a == "call").map_or(0.0, |a| names[a].1 - h.put[hero]);
                    let foes: Vec<usize> = (0..6).filter(|&s| s != hero && !h.folded[s] && h.acted[s]).collect();
                    let equity = h.share_against(&foes);
                    return Ok(Judged::Loose(Loose { why: "callers", street: "preflop", pos: hero, action: names[a].0, amount: names[a].1, pot, to_call, players: foes.len() + 1, equity }));
                }
                // 額を変えて別々に解いた時の EV のずれは、レイズが重なってポットが大きいほど広がる
                let (grade, loss, choices) = match &guess {
                    // 見積もりは行動ごとに誤差が違う。誤差を超えた差だけを損に数え、超えない差は、小さい時だけ正解とする
                    Some((g, _)) => {
                        let own = !usual.is_empty();
                        let list = if own { &usual } else { &choices };
                        let best = (0..list.len()).max_by(|&i, &j| list[i].ev.total_cmp(&list[j].ev)).unwrap();
                        let gap = (list[best].ev - choices[a].ev).max(0.0);
                        let least = g.margin(cl, a, best.min(n - 1));
                        if gap >= least {
                            (grade(gap, 0.0, pot), gap, choices)
                        } else {
                            (if ["best", "good"].contains(&grade(gap, 0.0, pot)) { "best" } else { "unsure" }, 0.0, choices)
                        }
                    }
                    None => finish(choices, pot, margin, false),
                };
                Judged::graded(Record {
                    street: "preflop",
                    situation: c.kind.into(),
                    cards,
                    board: vec![],
                    pos: hero,
                    versus: c.versus,
                    pot,
                    choices,
                    chosen: a,
                    usual,
                    loss,
                    grade,
                    prize,
                    grid: c.freq.clone(),
                    range: h.ranges[hero].clone(),
                    accuracy: None,
                    stored: false,
                    checks: why.checks,
                    facts: why.facts,
                    spot: None,
                    prompt: why.prompt + &extra,
                    foe: (c.versus != c.seat).then(|| h.foes[c.versus].clone()),
                    exploit: None,
                    secret: String::new(),
                })
            }
            Turn::Post(info) => {
                let post = h.post.as_ref().unwrap();
                let me = find_hand(info, cards).ok_or("ハンドが見つかりません")?;
                let choices = (0..n)
                    .map(|i| {
                        let (action, amount) = label(&info.actions[i]);
                        Choice { action, amount, freq: me.strategy[i], ev: me.action_ev[i] }
                    })
                    .collect();
                let (grade, loss, choices) = finish(choices, info.pot, 2.0 * post.accuracy / 100.0 * info.pot, post.accuracy > ROUGH);
                let versus = post.pos[1 - info.player];
                let foe = h.foes[versus].clone();
                let about = format!("{} — {}{}", foe.kind, foe.about, if foe.tilted { "。このハンドでは負けが続いて荒れていた" } else { "" });
                let secret = ev.as_ref().map_or(String::new(), |ev| explain::exploit_section(&info.actions, &about, ev));
                let exploit = ev.map(|ev| {
                    let top = |v: &dyn Fn(usize) -> f32| (0..n).max_by(|&a, &b| v(a).total_cmp(&v(b))).unwrap();
                    let (best, usual) = (top(&|i| ev[i]), top(&|i| choices[i].ev));
                    Exploit { gain: ev[best] - ev[usual], best, ev }
                });
                let (grid, range) = summarize(info);
                // チェックしか計算に入れていない場面は、比べる相手が無いので採点しない
                if n == 1 {
                    return Ok(Judged::Loose(Loose { why: "only", street: POSTFLOP[h.board.len() - 2], pos: hero, action: "check", amount: 0.0, pot: info.pot, to_call: 0.0, players: 2, equity: None }));
                }
                Judged::graded(Record {
                    street: POSTFLOP[h.board.len() - 2],
                    situation: if h.bet.iter().any(|b| *b > 0.0) { "facing".into() } else { "first".into() },
                    cards,
                    board: h.board.clone(),
                    pos: hero,
                    versus,
                    pot: info.pot,
                    choices,
                    chosen: a,
                    usual,
                    loss,
                    grade,
                    prize,
                    grid,
                    range,
                    accuracy: Some(post.accuracy),
                    stored: matches!(&*post.game, Solved::Sheet(s) if s.stored),
                    checks: why.checks,
                    facts: why.facts,
                    spot: Some(post.game.spot(&post.path)),
                    prompt: why.prompt + &extra,
                    foe: Some(foe),
                    exploit,
                    secret,
                })
            }
            Turn::Multi(l) => {
                let (info, versus) = (&l.info, l.versus);
                let accuracy = h.multi.as_ref().and_then(|m| m.answer.as_ref()).map_or(ROUGH, |c| c.accuracy);
                let me = find_hand(info, cards).ok_or("ハンドが見つかりません")?;
                let choices = (0..n)
                    .map(|i| {
                        let (action, amount) = label(&info.actions[i]);
                        Choice { action, amount, freq: me.strategy[i], ev: me.action_ev[i] }
                    })
                    .collect();
                if n == 1 {
                    Judged::Loose(Loose { why: "only", street: POSTFLOP[h.board.len() - 2], pos: hero, action: "check", amount: 0.0, pot: info.pot, to_call: 0.0, players: why.facts.rivals.len() + 1, equity: None })
                } else {
                    let (grade, loss, choices) = finish(choices, info.pot, 2.0 * accuracy / 100.0 * info.pot, accuracy > ROUGH);
                    let (grid, range) = summarize(info);
                    Judged::graded(Record {
                        street: POSTFLOP[h.board.len() - 2],
                        situation: if h.bet.iter().any(|b| *b > 0.0) { "facing".into() } else { "first".into() },
                        cards,
                        board: h.board.clone(),
                        pos: hero,
                        versus,
                        pot: info.pot,
                        choices,
                        chosen: a,
                        usual,
                        loss,
                        grade,
                        prize,
                        grid,
                        range,
                        accuracy: Some(accuracy),
                        stored: false,
                        checks: why.checks,
                        facts: why.facts,
                        spot: None,
                        prompt: why.prompt + &extra,
                        foe: Some(h.foes[versus].clone()),
                        exploit: None,
                        secret: String::new(),
                    })
                }
            }
        })
    }

    pub fn view(&self) -> View {
        let h = self.hand.as_ref().unwrap();
        let done = h.result.is_some();
        let seats = (h.cfg.first_seat()..6)
            .map(|s| Seat {
                pos: s,
                player: h.numbers[s],
                name: if h.cfg.players == 2 && s == 4 { "BTN/SB".into() } else { SEATS[s].into() },
                start: h.begin[s],
                blind: h.cfg.blind(s),
                stack: (h.start[s] - h.put[s]).max(0.0),
                bet: h.bet[s],
                folded: h.folded[s],
                hero: s == h.hero,
                cards: (s == h.hero || done && !h.folded[s]).then_some(h.cards[s]),
                character: (s != h.hero && done).then(|| h.foes[s].clone()),
                stats: h.watched.map_or(self.foes[h.who[s]].stats, |w| w[s]),
                made: if s == h.hero || h.result.as_ref().is_some_and(|r| r.showdown) && !h.folded[s] {
                    (3..=h.board.len())
                        .map(|n| {
                            let (_, cards) = made(&[&h.cards[s][..], &h.board[..n]].concat());
                            Made { board: n, name: describe(h.cards[s], &h.board[..n]), cards }
                        })
                        .collect()
                } else {
                    vec![]
                },
            })
            .collect();
        let decision = h.turn.as_ref().map(|t| {
            let actions: Vec<(&'static str, f32)> = match t {
                Turn::Pre(c) => h.pre_options(*c),
                Turn::Post(i) => i.actions.iter().map(label).collect(),
                Turn::Multi(l) => l.info.actions.iter().map(label).collect(),
            };
            let max = h.bet.iter().copied().fold(0.0, f32::max);
            Decision { actions, to_call: (max.min(h.start[h.hero]) - h.bet[h.hero]).max(0.0), raise: self.raise_range(), quick: self.quick(), limp: self.can_limp(), callers: if h.board.is_empty() { h.joined.len() } else { 0 } }
        });
        let bb = self.bb();
        let place = self.place;
        View {
            hand_no: self.hand_no,
            scale: bb,
            skipped: self.skipped,
            skipped_net: self.skipped_net,
            street: if h.board.is_empty() { "preflop" } else { POSTFLOP[h.board.len() - 2] },
            seats,
            board: h.board.clone(),
            pot: if done { h.log.iter().filter(|e| e.street == "end").map(|e| e.amount).sum() } else { pot_of(h) },
            antes: (0..6).map(|s| h.cfg.ante_at(s)).sum(),
            blinds: [h.cfg.sb, h.cfg.ante],
            bb_ante: h.cfg.bb_ante,
            log: h.log.clone(),
            odds: h.odds.clone(),
            decision,
            records: h.records.iter().cloned().map(|r| r.published(done)).collect(),
            loose: h.loose.clone(),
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
    /// 残りのボードを開く。その途中の、live の人それぞれの勝率も出しておく
    fn open_up(&mut self, live: Vec<usize>) {
        let hands: Vec<_> = live.iter().map(|&s| self.cards[s]).collect();
        let from = self.board.len();
        self.odds = [0, 3, 4].into_iter().filter(|n| *n >= from).map(|n| Odds { board: n, pos: live.clone(), share: win_shares(&self.deck[..n], &hands) }).collect();
        self.board = self.deck.to_vec();
    }

    /// フロップの前に、foes 全員に勝つ割合の見積もり。それまでの行動に合う手札とボードを無作為に引く
    fn share_against(&self, foes: &[usize]) -> Option<f32> {
        let own = self.cards[self.hero];
        let pool = |s: usize| {
            let top = self.seen[s].iter().copied().fold(0.0, f32::max).max(1e-9);
            expand(&self.seen[s].iter().map(|x| (x / top).clamp(0.0, 1.0)).collect::<Vec<_>>(), &own)
        };
        Hand::share(own, foes.iter().map(|&s| pool(s)).collect::<Result<_, _>>().ok()?)
    }

    /// 手札 own が、pools の幅を持つ全員と最後まで見せ合った時に取る割合
    fn share(own: [Card; 2], pools: Vec<Hands>) -> Option<f32> {
        let used = own.iter().fold(0u64, |m, c| m | 1 << c);
        let sums: Vec<Vec<f32>> = pools
            .iter()
            .map(|p| {
                let mut t = 0.0;
                p.iter().map(|x| { t += x.1; t }).collect()
            })
            .collect();
        if sums.is_empty() || sums.iter().any(|s| s.last().is_none_or(|t| *t <= 0.0)) {
            return None;
        }
        let mut rng = Rng::new(used);
        let (mut won, mut n) = (0.0, 0);
        for _ in 0..12000 {
            let (mut m, mut clash) = (used, false);
            let hands: Vec<u64> = pools
                .iter()
                .zip(&sums)
                .map(|(p, t)| {
                    let x = rng.f() * t[t.len() - 1];
                    let c = p[t.partition_point(|y| *y < x).min(p.len() - 1)].0;
                    let b = 1u64 << c[0] | 1 << c[1];
                    clash |= m & b != 0;
                    m |= b;
                    b
                })
                .collect();
            if clash {
                continue;
            }
            let mut bd = 0u64;
            while bd.count_ones() < 5 {
                let c = 1u64 << rng.below(52);
                if m & c == 0 {
                    bd |= c;
                }
            }
            let (me, v) = (evaluate(bd | used), hands.iter().map(|h| evaluate(bd | h)).collect::<Vec<_>>());
            if v.iter().all(|x| *x <= me) {
                won += 1.0 / (1 + v.iter().filter(|x| **x == me).count()) as f32;
            }
            n += 1;
        }
        (n > 500).then(|| won / n as f32)
    }

    fn on_board(&self, p: usize) -> Result<Hands, String> {
        let mut r = self.ranges[p].clone();
        // 均衡がめったに使わない行動 (浅い持ち分でのコールだけの参加など) をした相手の手は、均衡の割合からは読めない。
        // 設定した相手がその行動をする割合の COMMON 倍に届かない分だけ、その相手たちが持っている手を混ぜる
        let mass = |v: &[f32]| v.iter().enumerate().map(|(k, x)| x * class_combos(k)).sum::<f32>();
        let (own, seen) = (mass(&r), mass(&self.seen[p]));
        let trust = own / (COMMON * seen).max(1e-9);
        if p != self.hero && trust < 1.0 && seen > 1e-6 {
            r.iter_mut().zip(&self.seen[p]).for_each(|(x, s)| *x = trust * *x / own.max(1e-9) + (1.0 - trust) * s / seen);
        }
        let max = r.iter().copied().fold(0.0, f32::max).max(1e-6);
        r.iter_mut().for_each(|x| {
            *x /= max;
            if *x < 0.02 {
                *x = 0.0;
            }
        });
        let own = &mut r[class_of(self.cards[p][0], self.cards[p][1])];
        *own = own.max(0.02);
        expand(&r, &self.board)
    }
    /// 自分の番の材料をまとめる。主な相手は、最後に攻めた人。いなければ、次に動く人
    fn look(&self, c: &Crowd, sc: &Scene) -> Look {
        let me = self.hero;
        let m = self.multi.as_ref().unwrap();
        let foes: Vec<usize> = ORDER.into_iter().filter(|&s| s != me && !self.folded[s]).collect();
        let aggr = self.log.iter().rev().find(|e| kind_of(e.action) == Move::Aggressive && e.action != "limp").map(|e| e.pos).filter(|s| foes.contains(s));
        let at = |s: usize| ORDER.iter().position(|o| *o == s).unwrap();
        let after = foes.iter().copied().find(|&s| at(s) > at(me)).unwrap_or(foes[0]);
        let versus = aggr.unwrap_or(after);
        let left = |s: usize| self.start[s] - self.put[s];
        let top = self.bet.iter().copied().fold(0.0, f32::max);
        let call = (top - self.bet[me]).min(left(me)).max(0.0);
        // 自分が払う合計を超える分は、ほかの人どうしの別ポットになる
        let cap = self.put[me] + call;
        let win = pot_of(self) - self.put.iter().map(|p| (p - cap).max(0.0)).sum::<f32>() + call;
        let money = Money { pot: pot_of(self), call, win, already: self.put[me] - m.base[me], left: left(me) };
        Look { info: c.info(sc, versus, &money, left(versus)), versus, money }
    }
    /// 上げ幅に足りないオールインしか間に無く、もう動いているので、上げ直せない席か
    fn shut(&self, s: usize) -> bool {
        let top = self.bet.iter().copied().fold(0.0, f32::max);
        self.multi.as_ref().is_some_and(|m| m.acted[s] && top - self.bet[s] < m.step - 1e-3)
    }
    /// 3 人以上のポットで選べる行動。攻める額は、ベットがポットの半分、レイズがポットの 6 割ほど
    fn multi_options(&self, s: usize) -> Vec<(&'static str, f32)> {
        let m = self.multi.as_ref().unwrap();
        let top = self.bet.iter().copied().fold(0.0, f32::max);
        let most = |s: usize| self.start[s] - m.base[s];
        let high = most(s).min((0..6).filter(|&o| o != s && !self.folded[o]).map(most).fold(0.0, f32::max));
        let round = |x: f32| (x * 10.0).round() / 10.0;
        let facing = top > self.bet[s] + 1e-3;
        let mut v = if facing { vec![("fold", 0.0), ("call", top.min(most(s)))] } else { vec![("check", self.bet[s])] };
        if high > top + 0.05 && m.raises < 4 && !self.shut(s) {
            let to = if top > 0.0 { top + 0.6 * (pot_of(self) + top - self.bet[s]) } else { 0.5 * pot_of(self) };
            let to = round(to).max(top + m.step.max(1.0));
            v.push(if to >= 0.67 * high { ("allin", high) } else if top > 0.0 { ("raise", to) } else { ("bet", to) });
        }
        v
    }
    /// 先にコールで加わって、それだけで全額を出し終えた席
    fn called_out(&self, s: usize) -> bool {
        self.board.is_empty() && self.joined.contains(&s) && !self.folded[s] && self.start[s] - self.put[s] < 0.02
    }

    /// ブラインドを払っただけで全額を出し終えた席
    fn posted_out(&self, s: usize) -> bool {
        !self.folded[s] && self.put[s] > 0.0 && self.start[s] <= self.cfg.blind(s) + 0.005
    }

    /// ストリート k (0 = プリフロップ) で最後に攻めた席
    fn attacker(&self, k: usize) -> Option<usize> {
        self.log.iter().rev().find(|e| e.street == POSTFLOP[k] && ["bet", "raise", "allin"].contains(&e.action)).map(|e| e.pos)
    }

    /// まだ打たれていない時の、席 s の立場
    fn lead(&self, s: usize) -> Lead {
        let k = self.board.len() - 3;
        match self.attacker(k) {
            Some(p) if p == s => Lead::Own,
            Some(p) if !self.folded[p] && !self.log.iter().any(|e| e.street == POSTFLOP[k + 1] && e.pos == p) => Lead::Ahead,
            _ => Lead::Open,
        }
    }

    /// プリフロップの表の各行動を、記録に残る名前と額で表す
    fn pre_options(&self, ci: usize) -> Vec<(&'static str, f32)> {
        self.pre_options_of(&self.pre.charts[ci])
    }
    /// 先にコールした人がいる時に、残っている全員を数えて価値を見積もる。いなければ None
    fn reckon(&self, pre: &Preflop, ci: usize) -> Option<Arc<Guess>> {
        let limp = self.opener.is_some_and(|(_, e)| e == Entry::Limp);
        if self.joined.is_empty() || self.opener.is_some_and(|(_, e)| e == Entry::Jam) {
            return None;
        }
        let chart = &pre.charts[ci];
        let p = Party { pre, chart, options: self.pre_options_of(chart), start: self.start, put: self.put, folded: self.folded, acted: self.acted, ranges: &self.ranges, limp, depth: self.depth };
        p.guess(class_of(self.cards[self.hero][0], self.cards[self.hero][1])).map(Arc::new)
    }
    /// 席 s が全額を出した時に、残っているほかの人のだれかが受けられる額
    fn cover(&self, s: usize) -> f32 {
        self.start[s].min((0..6).filter(|&i| i != s && !self.folded[i]).map(|i| self.start[i]).fold(0.0, f32::max))
    }
    fn pre_options_of(&self, c: &Chart) -> Vec<(&'static str, f32)> {
        (0..c.actions.len())
            .map(|a| {
                // 先のオールインが 1BB より少なくても、コールには 1BB が要る
                let least = if c.actions[a] == "call" { 1.0 } else { 0.0 };
                let mut amount = c.amounts[a].max(least).min(self.start[c.seat]);
                // 表の全額は、最初の参加者と 2 人だけの勝負の額。自分の全額は、残っている相手の一番多い人に届くところまで
                if c.seat == self.hero && c.versus != c.seat && ["raise", "allin"].contains(&c.actions[a]) && amount >= self.start[c.seat].min(self.start[c.versus]) - 1e-3 {
                    amount = self.over.unwrap_or(self.cover(c.seat)).max(amount);
                    return (if amount >= self.cover(c.seat) - 1e-3 { "allin" } else { "raise" }, amount);
                }
                let all = amount >= self.start[c.seat] - 1e-3;
                (if all && c.actions[a] == "raise" { "allin" } else { c.actions[a] }, amount)
            })
            .collect()
    }
}

/// 0.1.1 までの記録は、3ベットの後に後ろの席が降りる順番が後回しになっていた。正しい順に並べ直す
fn in_turn(mut past: Vec<Past>) -> Vec<Past> {
    let up = |p: &Past| ["raise", "allin", "limp"].contains(&p.action.as_str());
    let Some(first) = past.iter().position(up) else { return past };
    // 3ベット = 2 回目の上げのうち、その席の最初の行動 (フロップ以降のレイズは、すでに 1 回動いた席のもの)
    let Some(i) = (first + 1..past.len()).find(|&i| up(&past[i])) else { return past };
    let y = past[i].pos;
    if y <= past[first].pos || past[..i].iter().any(|p| p.pos == y) {
        return past;
    }
    let mut rest = past.split_off(i + 1);
    past.extend((y + 1..6).map(|pos| Past { pos, action: "fold".into(), amount: 0.0 }));
    rest.retain(|p| p.pos <= y);
    past.append(&mut rest);
    past
}

/// 傾向 t の相手が、表 c の手 k で選ぶ割合。(表に無いリンプをする割合, リンプしない時の各行動の割合)
fn lean(t: &Traits, c: &Chart, k: usize, players: usize, to_call: f32, stack: f32) -> (f32, Vec<f32>) {
    let mut p: Vec<f32> = (0..c.actions.len()).map(|a| c.freq[a * 169 + k]).collect();
    let moves: Vec<Move> = c.actions.iter().map(|a| kind_of(a)).collect();
    let (scene, sight) = (Setting::pre(c.kind, c.seat, players, moves[0] != Move::Fold, to_call), Sight { rank: class_rank(k), feel: pre_feel(k) });
    let limp = match t.habit {
        // レイズだけの設定でも、実際のプレイヤーの癖がある相手はリンプで参加することがある
        Some(x) if c.kind == "rfi" && !c.actions.contains(&"limp") && stack > 1.05 => x.opens(&scene, &moves, &mut p, sight),
        _ => {
            bend(t, &scene, &moves, &mut p, sight);
            0.0
        }
    };
    // 受け身な相手ほど、レイズの代わりにリンプで参加する
    let calm = (-t.aggressive).clamp(0.0, 1.0) * 0.8;
    let at = |n: &str| c.actions.iter().position(|a| *a == n);
    if let (Some(l), Some(r)) = (at("limp"), at("raise")) {
        p[l] += p[r] * calm;
        p[r] *= 1.0 - calm;
    }
    (limp, p)
}

/// 最初に参加した人とヒーローの間の席か。ヒーローの判断機会を残すため、ここではボットどうしの勝負を始めない
fn h_waits(kind: &str, seat: usize, hero: usize, waiting: bool) -> bool {
    waiting && seat < hero && ["vs_open", "vs_limp", "vs_jam"].contains(&kind)
}

fn pot_of(h: &Hand) -> f32 {
    h.put.iter().sum::<f32>() + (0..6).map(|s| h.cfg.ante_at(s)).sum::<f32>()
}

/// ここまで残っているハンドと重み。ほとんど残っていない手は外し、実際に持っている手の種類は必ず残す
fn kept(hands: &[HandInfo], own: [Card; 2], new: Option<Card>) -> Hands {
    let max = hands.iter().map(|x| x.weight).fold(0.0, f32::max).max(1e-9);
    let own = class_of(own[0], own[1]);
    hands
        .iter()
        .filter(|x| new.is_none_or(|c| !x.cards.contains(&c)))
        .map(|x| {
            let w = x.weight / max;
            (x.cards, if class_of(x.cards[0], x.cards[1]) == own { w.max(0.02) } else { w })
        })
        .filter(|x| x.1 > 0.01)
        .collect()
}

/// 2 人のポットで使うベットの組み立て。今のストリートは細かく、先のストリートは粗く読む
pub fn street_tree(st: usize, two: bool, pot: f32, stack: f32, aggressor: Option<usize>, rake: [f32; 2]) -> TreeConfig {
    let z = |b: &[f32], r: &[f32], allin| Sizes { bets: b.to_vec(), raises: r.to_vec(), allin };
    let spr = stack / pot;
    let plan = |s: usize| -> Sizes {
        match (s as i32 - st as i32, s) {
            (0, 0) => z(if two { &[33.0, 75.0] } else { &[50.0] }, &[60.0], spr < 2.5),
            (0, 1) => z(&[40.0, 80.0], &[60.0], spr < 3.0),
            (0, 2) => z(&[33.0, 75.0, 130.0], &[70.0], spr < 4.0),
            (_, _) => z(&[75.0], if spr < 4.0 { &[60.0] } else { &[] }, spr < 1.5),
        }
    };
    TreeConfig {
        pot,
        stack,
        streets: std::array::from_fn(|s| if s < st { Default::default() } else { [plan(s), plan(s)] }),
        max_bets: if st == 0 { 2 } else { 3 },
        allin_threshold: 0.67,
        donk: st > 0,
        aggressor,
        rake: rake[0],
        rake_cap: rake[1],
        icm: None,
        step: 0.1,
        start: None,
    }
}

/// 重みを最大 1 に直し、ほとんど来ない手を省く。実際に持っている手は残す
fn trimmed(hands: &Hands, own: [Card; 2]) -> Hands {
    let max = hands.iter().map(|x| x.1).fold(0.0, f32::max).max(1e-9);
    let own = class_of(own[0], own[1]);
    hands.iter().map(|x| (x.0, if class_of(x.0[0], x.0[1]) == own { (x.1 / max).max(0.02) } else { x.1 / max })).filter(|x| x.1 > 0.01).collect()
}

/// 3 人以上の計算の、誤差の目安 (ポット比 %)。人数とストリートごとに、長く計算した答えと比べて決めた。
/// 相手どうしが同じカードを持てないことを省いた分 (リバーのコールで平均 0.3%、最大 0.8%) と、
/// 賞金で計算する時に誰がポットを取るかを等しい割合とみなした分も含める
fn rough_crowd(players: usize, st: usize, iterations: u32, icm: bool) -> f32 {
    let base = [[1.5, 1.6, 1.8, 2.0], [1.0, 1.2, 1.5, 1.8], [1.0, 1.2, 1.4, 1.6]][st][players.clamp(3, 6) - 3];
    base + if icm { 2.0 } else { 0.0 } + 60.0 / iterations.max(1) as f32
}

fn same_cards(a: [Card; 2], b: [Card; 2]) -> bool {
    a == b || a == [b[1], b[0]]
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
            raise: 0.0,
            ante: if format == Format::Mtt { 0.125 } else { 0.0 },
            chip: 0.0,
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
            multiway: false,
            levels: vec![],
            seats: 0,
            prizes: vec![],
            paid: 0,
        }
    }

    /// 対戦の評価 (S〜C) の境目を決めるための測定。打ち方ごとに「EV ロス ÷ ポット」の平均を出す
    #[test]
    fn payouts_keep_a_tiny_price() {
        let m = [Move::Fold, Move::Passive, Move::Aggressive];
        let run = |ev: [f32; 3], call: f32, pot: f32| { let mut p = [0.4, 0.5, 0.1]; keep_price(&m, &mut p, &ev, call, pot); p };
        assert_eq!(run([0.0, 3.0, 1.0], 1.0, 140.7), [0.0, 0.9, 0.1], "139.7 のポットに 1 なら降りない");
        assert_eq!(run([0.0, -0.1, -1.0], 1.0, 140.7), [0.4, 0.5, 0.1], "勝ち目がない手は降りてよい");
        assert_eq!(run([0.0, 3.0, 1.0], 5.0, 15.0), [0.4, 0.5, 0.1], "普通の額なら、計算と性格のとおりに打つ");
    }

    /// 均衡がめったに使わない行動 (SB のコールだけの参加など) をした相手は、設定した相手が実際に持っている手で見積もる
    #[test]
    fn rare_actions_borrow_the_habits() {
        let mut s = Session::new(Rules { opponent: "novice".into(), stack: 20.0, ..rules(Format::Ring) }, 3).unwrap();
        s.time_scale = 0.0;
        s.deal().unwrap();
        let h = s.hand.as_mut().unwrap();
        h.hero = 2;
        h.board = h.deck[..3].to_vec();
        let aa = class_of(48, 49);
        let kj = class_of(44, 37);
        let part = |h: &Hand, c: usize| { let v = h.on_board(4).unwrap(); v.iter().filter(|x| class_of(x.0[0], x.0[1]) == c).map(|x| x.1).sum::<f32>() / v.iter().map(|x| x.1).sum::<f32>() };
        // 均衡では AA だけが 0.3% の割合でコールし、実際の相手は KJo を含む 1 割の手でコールする
        h.ranges[4] = (0..169).map(|k| if k == aa { 0.6 } else { 0.0 }).collect();
        h.seen[4] = (0..169).map(|k| if k == kj { 0.9 } else { 0.08 }).collect();
        h.cards[4] = [0, 5];
        assert!(part(h, kj) > 0.05 && part(h, aa) < 0.6, "{} {}", part(h, kj), part(h, aa));
        // 均衡でもよくある行動なら、均衡の割合のまま
        h.ranges[4] = (0..169).map(|k| if k == aa { 0.6 } else { 0.05 }).collect();
        assert!(part(h, kj) < 0.02);
        // 自分の手は、ほかの人の傾向では変えない
        h.hero = 4;
        h.ranges[4] = (0..169).map(|k| if k == aa { 0.6 } else { 0.0 }).collect();
        assert!(part(h, kj) < 1e-6);
    }

    /// 自分の全額は、残っている相手のだれかに届く額まで出せる。先に参加した人の持ち分では頭打ちにならない
    #[test]
    fn hero_can_always_shove_the_whole_stack() {
        use rayon::prelude::*;
        let got: Vec<[usize; 3]> = (0..24u64)
            .into_par_iter()
            .map(|seed| {
                let r = Rules { opponent: "novice".into(), multiway: true, skip_easy: false, open: 1.0, stack: 25.0, raise: 2.5, ..rules(Format::Sng) };
                let mut s = Session::new(r, seed + 7).unwrap();
                s.time_scale = 0.0;
                let mut rng = Rng::new(seed);
                // 持ち分をばらばらにする
                for c in s.chips.iter_mut() {
                    *c = (*c * (0.3 + 1.4 * rng.f())).round();
                }
                let mut n = [0; 3];
                for _ in 0..12 {
                    if s.place.is_some() {
                        break;
                    }
                    let mut v = s.next_hand().unwrap();
                    while let Some(d) = v.decision.clone() {
                        if v.street != "preflop" || d.raise.is_none() {
                            v = s.act(0).unwrap();
                            continue;
                        }
                        let me = v.seats.iter().find(|x| x.hero).unwrap();
                        let whole = v.seats.iter().filter(|x| !x.hero && !x.folded).map(|x| x.start).fold(0.0, f32::max).min(me.start);
                        let (start, blind) = (me.start, me.start - me.stack - me.bet);
                        let high = d.raise.unwrap()[1];
                        assert!((high - whole).abs() < 0.02, "上限 {high} 全額 {whole} {d:?}");
                        assert!(d.actions.iter().all(|a| a.0 != "allin" || (a.1 - whole).abs() < 0.02), "全額 {whole} {:?}", d.actions);
                        n[0] += 1;
                        n[1] += (d.callers > 0) as usize;
                        // 半分は全額、残りは先に参加した人の全額を少し超える額
                        let foe = s.hand.as_ref().unwrap().opener.map_or(0.0, |o| s.hand.as_ref().unwrap().start[o.0]);
                        let to = if rng.f() < 0.5 || foe + 1.0 > whole { whole } else { (foe + whole) / 2.0 };
                        v = s.raise_to(to).unwrap();
                        let e = v.log.iter().find(|e| e.pos == s.hand.as_ref().unwrap().hero && ["raise", "allin"].contains(&e.action)).unwrap();
                        assert!((e.amount - to).abs() < 0.06 || whole - to < 0.5 && (e.amount - whole).abs() < 0.06, "{to} のはずが {e:?}");
                        let _ = (start, blind);
                        if foe > 0.0 && to > foe + 0.5 {
                            n[2] += 1;
                        }
                    }
                    // チップの合計は変わらない
                    let sum: f32 = v.seats.iter().map(|x| x.stack - x.start).sum();
                    assert!(sum.abs() < 0.05, "{sum}");
                }
                n
            })
            .collect();
        let sum = got.iter().fold([0; 3], |a, b| std::array::from_fn(|i| a[i] + b[i]));
        assert!(sum[0] > 60 && sum[1] > 15 && sum[2] > 5, "{sum:?}");
    }

    #[test]
    fn payouts_place_by_starting_stack() {
        assert_eq!(place_out(3, 10.0, &[]), 4, "1 人で飛んだ時");
        assert_eq!(place_out(3, 10.0, &[25.0]), 5, "多く持っていた人も一緒に飛んだら、その下");
        assert_eq!(place_out(3, 10.0, &[4.0]), 4, "少なかった人よりは上");
        assert_eq!(place_out(1, 8.0, &[20.0, 3.0, 0.0]), 3, "前から空いている席 (0) は数えない");
    }

    /// 総合評価 (S〜E) の境目を決めるための測定。強さの段階 TIER の打ち方で自分の席を打たせ、判断ごとの損 (ポット比) を出す。
    /// 同じ場面で、均衡・各段階・4 回に 1 回でたらめ・いつもでたらめ、の打ち方がそれぞれ何を選び、どれだけ失うかを並べる (運によるぶれを減らす)
    #[test]
    #[ignore]
    fn print_scores() {
        let env = |k: &str, d: &str| std::env::var(k).unwrap_or(d.into());
        let (tier, form, secs) = (env("TIER", "theory"), env("FORM", "ring"), env("SECS", "50").parse().unwrap());
        // 実践の初めの設定 (短期決戦トーナメント) と、100BB のリング
        let short = Rules { stack: 40.0, ante: 1.0, bb_ante: true, open: 1.0, raise: 2.5, entrants: 12, seats: 4, ..rules(Format::Mtt) };
        let r = Rules { target: 1.0, opponent: levels::ANY.into(), multiway: true, skip_easy: true, ..if form == "ring" { rules(Format::Ring) } else { short } };
        let mut rows: Vec<Vec<String>> = vec![vec![]; levels::tiers().len() + 3];
        let (begin, mut seed) = (Instant::now(), env("SEED", "1").parse::<u64>().unwrap());
        while begin.elapsed().as_secs() < secs {
            let mut s = Session::new(r.clone(), seed).unwrap();
            s.time_scale = 0.1;
            let mut rng = Rng::new(seed + 900);
            seed += 1000;
            let me = levels::draw(&tier, rng.f()).map_or(Traits::default(), |p| p.traits);
            for _ in 0..12 {
                if s.place.is_some() || begin.elapsed().as_secs() >= secs {
                    break;
                }
                let mut v = s.next_hand().unwrap();
                while v.decision.is_some() {
                    let (f, had) = (as_habit(&s, &me), v.records.len());
                    let mut each = vec![as_habit(&s, &Traits::default())];
                    each.extend(levels::tiers().iter().map(|t| as_habit(&s, &levels::draw(&t.id, rng.f()).unwrap().traits)));
                    let flat = vec![1.0 / f.len() as f32; f.len()];
                    each.push(each[0].iter().zip(&flat).map(|(a, b)| a * 0.75 + b * 0.25).collect());
                    each.push(flat);
                    v = s.act(rng.pick(&f)).unwrap();
                    let Some(r) = v.records.get(had).filter(|r| r.choices.len() == f.len()) else { continue };
                    let top = r.choices.iter().map(|c| c.ev).fold(f32::MIN, f32::max);
                    for (row, f) in rows.iter_mut().zip(&each) {
                        let c = &r.choices[rng.pick(f)];
                        let x = ((top - c.ev) / r.pot.max(1.0)).min(1.0);
                        // 誤差の中の差は数えない。小さくもない差は「保留」で、評価に入らない
                        row.push(if c.freq < explain::MIXED && top - c.ev >= r.facts.margin { format!("{x:.4}") } else if x < 0.02 { "0".into() } else { "-".into() });
                    }
                }
            }
        }
        println!("SCORE {tier} {form} {}", rows.iter().map(|x| x.join(",")).collect::<Vec<_>>().join(" "));
    }

    /// 自分の席が、癖 t どおりに打つ時の行動
    fn as_habit(s: &Session, t: &Traits) -> Vec<f32> {
        let h = s.hand.as_ref().unwrap();
        let (own, me) = (h.cards[h.hero], h.hero);
        let bits = |c: &[Card]| c.iter().fold(0u64, |m, c| m | 1 << c);
        let post = |i: &NodeInfo, crowd: bool| {
            let x = find_hand(i, own).unwrap();
            let top = h.bet.iter().copied().fold(0.0, f32::max);
            let call = top - h.bet[me];
            let sight = Sight { rank: x.strength, feel: feel(x.strength, bits(&own), bits(&h.board)) };
            (x.strategy.clone(), i.actions.iter().map(|a| kind_of(label(a).0)).collect::<Vec<_>>(), Setting::post(h.board.len() - 2, call / (pot_of(h) - call).max(0.01), h.lead(me), crowd), sight)
        };
        let (mut f, moves, scene, sight) = match h.turn.as_ref().unwrap() {
            Turn::Pre(c) => {
                let (c, k) = (&h.pre.charts[*c], class_of(own[0], own[1]));
                let moves: Vec<Move> = c.actions.iter().map(|a| kind_of(a)).collect();
                let call = c.actions.iter().position(|a| *a == "call").map_or(0.0, |a| c.amounts[a] - h.put[me]);
                let free = moves[0] != Move::Fold;
                ((0..moves.len()).map(|a| c.freq[a * 169 + k]).collect(), moves, Setting::pre(c.kind, me, h.cfg.players, free, call), Sight { rank: class_rank(k), feel: pre_feel(k) })
            }
            Turn::Post(i) => post(i, false),
            Turn::Multi(l) => post(&l.info, true),
        };
        // 自分の席の測定では、リンプしなかった場合だけを数える
        match (t.habit, moves[..] == [Move::Fold, Move::Aggressive] && scene.row <= 2) {
            (Some(x), true) => _ = x.opens(&scene, &moves, &mut f, sight),
            _ => bend(t, &scene, &moves, &mut f, sight),
        }
        f
    }

    /// 強さの段階ごとに、(1) 相手として打たせた時の統計、(2) その打ち方をした時に均衡と比べて失う量 (BB/100) を出す
    #[test]
    #[ignore]
    fn print_levels() {
        let env = |k: &str, d: usize| std::env::var(k).ok().and_then(|s| s.parse::<usize>().ok()).unwrap_or(d);
        let (tier, seed, secs) = (std::env::var("TIER").unwrap_or("novice".into()), env("SEED", 1), env("SECS", 50));
        let kinds = levels::tiers().iter().find(|t| t.id == tier).map(|t| t.kinds.clone()).unwrap_or_default();
        let begin = Instant::now();
        let mut s = Session::new(Rules { target: 1.0, opponent: tier.clone(), multiway: true, skip_easy: false, ..rules(Format::Ring) }, seed as u64).unwrap();
        s.time_scale = 0.05;
        let mut rng = Rng::new(seed as u64 + 900);
        // 参加、レイズ、リンプ | オープンへ: 降りる, コール, 3 ベット | フロップ: 打つ/機会 (攻めた側、先に打つ)、降りる/打たれた、ショーダウン/フロップ
        let mut n = [0usize; 20];
        // 失う量は、実際に選んだ手ではなく、その打ち方の割合で平均する (運によるぶれを減らす)。プリフロップとそれ以降を分ける
        let (mut hands, mut lost, mut made) = (0usize, [0.0f32; 2], 0usize);
        // 同じ場面で、どの段階の打ち方ならどれだけ失うか。均衡の打ち方で出る値 (計算の粗さの分) を引く。[プリフロップ, それ以降]
        let mut pair = vec![[0.0f32; 2]; levels::tiers().len()];
        let mut seen = [0usize; 2];
        while begin.elapsed().as_secs() < secs as u64 {
            let mut v = s.next_hand().unwrap();
            // 自分の席も、型を実際の割合で選んで同じ段階の打ち方をする
            let me = levels::draw(&tier, rng.f()).map_or(Traits::default(), |p| p.traits);
            while v.decision.is_some() {
                let (f, had) = (as_habit(&s, &me), v.records.len());
                let each: Vec<Vec<(f32, Vec<f32>)>> = levels::tiers().iter().map(|t| t.kinds.iter().map(|k| (k.share, as_habit(&s, &Traits { habit: Some(&k.habit), ..Default::default() }))).collect()).collect();
                v = s.act(rng.pick(&f)).unwrap();
                if v.records.len() == had {
                    continue;
                }
                let r = v.records.last().unwrap();
                let top = r.choices.iter().map(|c| c.ev).fold(f32::MIN, f32::max);
                let mean = if r.choices.len() == f.len() { r.choices.iter().zip(&f).map(|(c, p)| (top - c.ev) * p).sum::<f32>() / f.iter().sum::<f32>().max(1e-6) } else { r.loss };
                let at = (r.street != "preflop") as usize;
                if r.choices.len() == f.len() {
                    let cost = |f: &[f32]| r.choices.iter().zip(f).map(|(c, p)| (top - c.ev) * p).sum::<f32>() / f.iter().sum::<f32>().max(1e-6);
                    let base = cost(&r.choices.iter().map(|c| c.freq).collect::<Vec<_>>());
                    seen[at] += 1;
                    for (sum, kinds) in pair.iter_mut().zip(&each) {
                        sum[at] += kinds.iter().map(|(w, f)| w * (cost(f) - base)).sum::<f32>();
                    }
                }
                lost[at] += mean;
                made += 1;
            }
            hands += 1;
            let h = s.hand.as_ref().unwrap();
            let up = |e: &&Event| ["bet", "raise", "allin"].contains(&e.action);
            for seat in (0..6).filter(|&x| x != h.hero) {
                n[0] += 1;
                let mine: Vec<&Event> = h.log.iter().filter(|e| e.street == "preflop" && e.pos == seat).collect();
                n[1] += mine.iter().any(|e| ["call", "limp"].contains(&e.action) || up(e)) as usize;
                n[2] += mine.iter().any(up) as usize;
                let first = h.log.iter().position(|e| e.pos == seat);
                let Some(first) = first else { continue };
                let before: Vec<&Event> = h.log[..first].iter().filter(|e| e.action != "fold").collect();
                if before.is_empty() && seat != 5 {
                    n[3] += 1;
                    n[4] += (h.log[first].action == "limp") as usize;
                    n[5] += up(&&h.log[first]) as usize;
                } else if before.len() == 1 && up(&before[0]) {
                    n[6] += 1;
                    n[7] += (h.log[first].action == "fold") as usize;
                    n[8] += up(&&h.log[first]) as usize;
                }
                let flop: Vec<(usize, &Event)> = h.log.iter().enumerate().filter(|(_, e)| e.street == "flop").collect();
                let two = flop.iter().map(|e| e.1.pos).collect::<std::collections::HashSet<_>>().len() == 2;
                let pre = h.log.iter().rev().find(|e| e.street == "preflop" && up(e)).map(|e| e.pos);
                if let (true, Some(i)) = (two, flop.iter().position(|e| e.1.pos == seat)) {
                    let (e, faced) = (flop[i].1, flop[..i].iter().any(|x| up(&x.1)));
                    if faced {
                        n[9] += 1;
                        n[10] += (e.action == "fold") as usize;
                    } else if pre == Some(seat) {
                        n[11] += 1;
                        n[12] += up(&e) as usize;
                    } else if i == 0 && pre.is_some() {
                        n[13] += 1;
                        n[14] += up(&e) as usize;
                    }
                }
            }
        }
        let r = |a: usize, b: usize| n[a] as f32 / n[b].max(1) as f32 * 100.0;
        println!("LEVEL {tier} {hands} 損 {:.1}+{:.1}BB/100 判断 {made} | 参加 {:.1} レイズ {:.1} | 最初 {} リンプ {:.1} レイズ {:.1} | オープンへ {} 降 {:.1} 3B {:.1} | フロップ 打たれた {} 降 {:.1} 攻めた側 {} 打 {:.1} 先に {} 打 {:.1}", lost[0] / hands as f32 * 100.0, lost[1] / hands as f32 * 100.0, r(1, 0), r(2, 0), n[3], r(4, 3), r(5, 3), n[6], r(7, 6), r(8, 6), n[9], r(10, 9), n[11], r(12, 11), n[13], r(14, 13));
        println!("RAW {tier} {hands} {} {} {:?} {}", lost[0], lost[1], n, kinds.len());
        println!("PAIR {tier} {seen:?} {pair:?}");
    }

    /// どの強さの相手とも、各形式で最後まで打てる。相手の強さと型は、ハンドが終わるまで見えない
    #[test]
    fn levels_play_through_ring() {
        each_level(&[(Format::Ring, 6), (Format::Ring, 2)]);
    }
    #[test]
    fn levels_play_through_tournaments() {
        each_level(&[(Format::Sng, 6), (Format::Mtt, 6)]);
    }
    fn each_level(kinds: &[(Format, usize)]) {
        use rayon::prelude::*;
        let ids: Vec<&str> = levels::tiers().iter().map(|t| t.id.as_str()).chain([levels::ANY]).collect();
        let jobs: Vec<(usize, &str, Format, usize)> = ids.iter().enumerate().flat_map(|(i, id)| kinds.iter().enumerate().map(move |(j, k)| (i + 20 * j, *id, k.0, k.1))).collect();
        jobs.into_par_iter().for_each(|(seed, id, format, players)| {
            let mut r = rules(format);
            (r.opponent, r.players, r.skip_easy, r.multiway) = (id.into(), players, false, true);
            let (s, _) = drive(r, seed as u64, 3, seed % 2 == 0);
            assert!(s.foes.iter().all(|f| levels::find(f.persona.id).is_some() && f.persona.traits.habit.is_some()));
            // 保存データから、同じ相手で同じところまで再開できる
            let (save, past) = s.record().unwrap();
            let mut again = Session::restore(&save).unwrap();
            again.time_scale = 0.1;
            assert!(again.foes.iter().zip(&save.foes).all(|(f, x)| f.persona.id == x.0));
            let n = past.len();
            assert!(again.replay(past, None, 1).unwrap().log.len() >= n);
        });
    }

    /// 相手の参加・レイズ・降りる割合が、収録した統計の順に並ぶ
    #[test]
    fn levels_differ_as_measured() {
        let cfg = PreflopConfig::default();
        let pre = crate::preflop::solve(&cfg, 300).unwrap();
        // UTG と BTN の最初の行動と、BTN のレイズへの SB の対応を、型ごとの癖で直して割合を出す
        let rate = |kind: &str, seat: usize, t: &Traits| -> [f32; 3] {
            let c = pre.charts.iter().find(|c| c.kind == kind && c.seat == seat && (kind == "rfi" || c.versus == 3)).unwrap();
            let moves: Vec<Move> = c.actions.iter().map(|a| kind_of(a)).collect();
            let call = c.actions.iter().position(|a| *a == "call").map_or(0.0, |a| c.amounts[a]);
            let (mut out, mut all) = ([0.0f32; 3], 0.0);
            for k in 0..169 {
                let mut f: Vec<f32> = (0..moves.len()).map(|a| c.freq[a * 169 + k]).collect();
                let (scene, sight) = (Setting::pre(c.kind, seat, 6, moves[0] != Move::Fold, call), Sight { rank: class_rank(k), feel: pre_feel(k) });
                let w = crate::cards::class_combos(k) as f32;
                if kind == "rfi" {
                    let limp = t.habit.unwrap().opens(&scene, &moves, &mut f, sight);
                    f.iter_mut().for_each(|x| *x *= 1.0 - limp);
                    out[1] += limp * w;
                } else {
                    bend(t, &scene, &moves, &mut f, sight);
                }
                for (a, p) in c.actions.iter().zip(&f) {
                    out[match *a { "fold" => 0, "raise" | "allin" => 2, _ => 1 }] += p * w;
                }
                all += w;
            }
            out.map(|x| x / all * 100.0)
        };
        let mean = |i: usize, kind: &str, seat: usize| levels::tiers()[i].kinds.iter().fold([0.0; 3], |m, k| {
            let r = rate(kind, seat, &Traits { habit: Some(&k.habit), ..Default::default() });
            [0, 1, 2].map(|j| m[j] + r[j] * k.share)
        });
        let first: Vec<[f32; 3]> = (0..levels::tiers().len()).map(|i| mean(i, "rfi", 0)).collect();
        let late: Vec<[f32; 3]> = (0..levels::tiers().len()).map(|i| mean(i, "rfi", 3)).collect();
        let face: Vec<[f32; 3]> = (0..levels::tiers().len()).map(|i| mean(i, "vs_open", 4)).collect();
        println!("UTG {first:.1?}\nBTN {late:.1?}\nSB {face:.1?}");
        // 均衡どおりの相手に対して、最初の行動とオープンへの対応で失う量 (BB/100)。場面に来る割合で重み付けする
        let total = |c: &Chart, a: usize| (0..169).map(|k| c.freq[a * 169 + k] * crate::cards::class_combos(k)).sum::<f32>() / 1326.0;
        let find = |kind: &str, seat: usize, x: usize| pre.charts.iter().find(|c| c.kind == kind && c.seat == seat && c.versus == x).unwrap();
        let lost = |c: &Chart, t: &Traits| -> f32 {
            let moves: Vec<Move> = c.actions.iter().map(|a| kind_of(a)).collect();
            let call = c.actions.iter().position(|a| *a == "call").map_or(0.0, |a| c.amounts[a]);
            (0..169)
                .map(|k| {
                    let mut f: Vec<f32> = (0..moves.len()).map(|a| c.freq[a * 169 + k]).collect();
                    let (scene, sight) = (Setting::pre(c.kind, c.seat, 6, moves[0] != Move::Fold, call), Sight { rank: class_rank(k), feel: pre_feel(k) });
                    if c.kind == "rfi" {
                        // リンプの EV はこの表に無いので、降りた時と同じ 0 とみなす (損を小さめに数える)
                        let limp = t.habit.unwrap().opens(&scene, &moves, &mut f, sight);
                        f.iter_mut().for_each(|x| *x *= 1.0 - limp);
                        f[0] += limp;
                    } else {
                        bend(t, &scene, &moves, &mut f, sight);
                    }
                    let ev = |a: usize| c.ev[a * 169 + k];
                    let top = (0..moves.len()).map(ev).fold(f32::MIN, f32::max);
                    crate::cards::class_combos(k) / 1326.0 * f.iter().enumerate().map(|(a, p)| (top - ev(a)) * p).sum::<f32>()
                })
                .sum()
        };
        let loss: Vec<f32> = levels::tiers()
            .iter()
            .map(|t| {
                t.kinds
                    .iter()
                    .map(|k| {
                        let tr = Traits { habit: Some(&k.habit), ..Default::default() };
                        let (mut sum, mut reach) = (0.0, 1.0);
                        for x in 0..5 {
                            let c = find("rfi", x, x);
                            sum += reach * lost(c, &tr);
                            let mut open = reach * total(c, c.actions.iter().position(|a| *a == "raise").unwrap());
                            for s in x + 1..6 {
                                let v = find("vs_open", s, x);
                                sum += open * lost(v, &tr);
                                open *= total(v, 0);
                            }
                            reach *= total(c, 0);
                        }
                        sum / 6.0 * 100.0 * k.share
                    })
                    .sum()
            })
            .collect();
        println!("プリフロップで失う量 (BB/100) {loss:.1?}");
        assert!(loss.windows(2).all(|w| w[0] > w[1]), "強いほど損が小さい {loss:?}");
        for i in 0..3 {
            assert!(first[i][0] < first[i + 1][0], "強いほど参加を絞る {first:?}");
            assert!(face[i][0] < face[i + 1][0], "強いほどレイズに降りる {face:?}");
            assert!(first[i][0] - late[i][0] < first[i + 1][0] - late[i + 1][0], "強いほど席で広さを変える {first:?} {late:?}");
        }
    }

    /// 計算が粗い時に、誤差より小さい差を間違いと採点しない
    #[test]
    fn gaps_within_the_error_are_not_graded() {
        let mut s = Session::new(rules(Format::Ring), 5).unwrap();
        s.time_scale = 0.0;
        let mut rng = Rng::new(3);
        let (mut unsure, mut bad, mut n) = (0, 0, 0);
        while n < 60 {
            let mut v = s.next_hand().unwrap();
            while let Some(d) = v.decision {
                v = s.act(if d.actions.len() > 1 { rng.below(d.actions.len()) } else { 0 }).unwrap();
                let r = v.records.last().unwrap();
                let top = r.choices.iter().map(|c| c.ev).fold(f32::MIN, f32::max);
                let gap = top - r.choices[r.chosen].ev;
                n += 1;
                assert_eq!(r.grade == "unsure" && r.loss > 0.0, false);
                match r.grade {
                    "unsure" => unsure += 1,
                    "inaccuracy" | "mistake" | "blunder" => {
                        bad += 1;
                        assert!(gap >= r.facts.margin, "{} {} {gap} < {}", r.street, r.grade, r.facts.margin);
                    }
                    _ => {}
                }
            }
        }
        println!("判断 {n} 回、保留 {unsure}、間違い {bad}");
        assert!(unsure > 0 && bad > 0);
    }

    /// フロップから始める練習: 必ずフロップ以降の自分の番で始まり、プリフロップは採点に入らず、記録からも作り直せる
    #[test]
    fn flop_practice_starts_on_the_flop() {
        let mut s = Session::new(Rules { focus: Some("postflop".into()), skip_easy: true, ..rules(Format::Ring) }, 21).unwrap();
        s.time_scale = 0.01;
        for _ in 0..8 {
            let mut v = s.next_hand().unwrap();
            assert!(v.board.len() >= 3 && v.decision.is_some() && v.records.is_empty(), "{}", v.street);
            while v.decision.is_some() {
                v = s.act(s.likely_actions()[0]).unwrap();
            }
            assert!(v.records.iter().all(|r| r.street != "preflop") && !v.records.is_empty());
            let (save, past) = s.record().unwrap();
            let mut e = Session::restore(&save).unwrap();
            e.time_scale = 0.0;
            let w = e.replay(past, None, 1).unwrap();
            assert_eq!((w.records.len(), w.result.unwrap().net), (v.records.len(), v.result.unwrap().net));
        }
    }

    /// ヒントは、すすめる手を実際に打った時の採点と同じ数字になり、損にならず、局面も相手の型も漏らさない
    #[test]
    fn hints_match_the_grading() {
        let (mut n, mut none) = (0, 0);
        for (seed, format) in [(3, Format::Ring), (4, Format::Sng), (5, Format::Mtt)] {
            let mut s = Session::new(Rules { skip_easy: true, ..rules(format) }, seed).unwrap();
            s.time_scale = 0.01;
            for _ in 0..8 {
                let mut v = s.next_hand().unwrap();
                while v.decision.is_some() {
                    let (steps, before) = (s.steps(), v.records.len());
                    let hint = s.hint().unwrap();
                    assert_eq!(s.steps(), steps);
                    let Some(h) = hint else {
                        none += 1;
                        v = s.act(0).unwrap();
                        assert_eq!(v.records.len(), before);
                        continue;
                    };
                    assert!(h.foe.is_none() && h.exploit.is_none() && h.loss == 0.0, "{}", h.loss);
                    v = s.act(h.chosen).unwrap();
                    let r = &v.records[before];
                    let evs = |r: &Record| r.choices.iter().map(|c| (c.action, c.amount, c.ev, c.freq)).collect::<Vec<_>>();
                    assert_eq!((r.chosen, r.loss, r.grade, evs(r)), (h.chosen, h.loss, h.grade, evs(&h)));
                    n += 1;
                }
                if v.finished {
                    break;
                }
            }
        }
        assert!(n >= 20, "{n} {none}");
    }

    /// 自分が一度動いた後の場面の練習: 必ずその場面から始まり、そこまでの自動の行動は採点に入らず、記録からも作り直せる
    #[test]
    fn deep_preflop_practice_reaches_its_spot() {
        for (focus, open) in [("vs_3bet", 2.5), ("vs_4bet", 2.5), ("vs_iso", 1.0)] {
            let mut s = Session::new(Rules { focus: Some(focus.into()), skip_easy: true, open, raise: 2.5, ..rules(Format::Ring) }, 5).unwrap();
            s.time_scale = 0.0;
            for n in 1..=4 {
                let v = s.next_hand().unwrap();
                assert!(v.decision.is_some() && v.records.is_empty() && v.skipped == 0 && v.hand_no == n, "{focus}");
                let v = s.act(0).unwrap();
                assert_eq!((v.records.len(), v.records[0].situation.as_str()), (1, focus));
                let (save, past) = s.record().unwrap();
                let w = Session::restore(&save).unwrap().replay(past, None, 1).unwrap();
                assert_eq!((w.records.len(), w.records[0].situation.as_str(), w.result.unwrap().net), (1, focus, v.result.unwrap().net));
            }
        }
    }

    /// 分析に出す割合は合計が 1 で、数字の数も選択肢と合っていること
    fn facts_add_up(r: &Record) {
        let (f, n) = (&r.facts, r.choices.len());
        let one = |x: f32| assert!((x - 1.0).abs() < 0.02, "{x} {}", r.street);
        assert_eq!(f.evs.len(), n * 169);
        assert!(f.evs.iter().chain(&f.eqs).chain(&f.foe).all(|x| x.is_finite()));
        for x in &f.replies {
            assert!(x.action < n);
            one(x.mix.iter().map(|m| m.2).sum());
        }
        for c in &r.checks {
            assert!(!c.id.is_empty() && c.action.is_none_or(|a| a < n) && c.values.iter().all(|x| x.is_finite()), "{c:?}");
        }
        if r.street != "preflop" {
            for g in [&f.kinds, &f.bands] {
                one(g.iter().map(|x| x.mine).sum());
                one(g.iter().map(|x| x.foe).sum());
                assert_eq!(g.iter().filter(|x| x.own).count(), 1);
            }
            assert_eq!(f.kinds.iter().find(|x| x.own).map(|x| x.name.as_str()), f.kind);
            if !f.rivals.is_empty() {
                return; // 3 人以上で始まったポットは、ソルバーの画面では開けない
            }
            // ソルバーに渡す局面を開き直しても、同じ人の番で、同じ選択肢になる
            let spot: Spot = serde_json::from_str(&serde_json::to_string(r.spot.as_ref().unwrap()).unwrap()).unwrap();
            let g = spot.open().unwrap();
            let i = g.query(&spot.path).unwrap();
            assert_eq!(i.actions.iter().map(|a| label(a).0).collect::<Vec<_>>(), r.choices.iter().map(|c| c.action).collect::<Vec<_>>());
            assert!((i.pot - r.pot).abs() < 0.01 && i.hands[i.player].iter().any(|h| h.cards == r.cards || h.cards == [r.cards[1], r.cards[0]]));
        }
    }

    /// オープンがレイズだけの設定でも、BB と同額で参加できること
    #[test]
    fn hero_can_always_limp() {
        let mut s = Session::new(Rules { skip_easy: false, ..rules(Format::Ring) }, 12).unwrap();
        s.time_scale = 0.02;
        let mut seen = 0;
        for _ in 0..14 {
            let mut v = s.next_hand().unwrap();
            if v.decision.as_ref().is_some_and(|d| d.limp) {
                v = s.raise_to(1.0).unwrap();
                let r = &v.records[0];
                assert_eq!((r.choices[r.chosen].action, r.choices[r.chosen].amount), ("limp", 1.0));
                assert_eq!(r.usual.iter().map(|c| c.action).collect::<Vec<_>>(), ["fold", "raise"]);
                seen += 1;
            }
            while v.decision.is_some() {
                v = s.act(0).unwrap();
            }
            let (save, past) = s.record().unwrap();
            let mut e = Session::restore(&save).unwrap();
            e.time_scale = 0.0;
            assert_eq!(e.replay(past, None, 1).unwrap().result.unwrap().net, v.result.unwrap().net);
        }
        assert!(seen > 4, "{seen}");
    }

    /// 残りが 1BB に満たない BB や、浅いスタックでも、参加できる額が正しく、選んだとおりに進むこと
    #[test]
    fn odd_stacks_can_enter() {
        let (mut limps, mut raises) = (0, 0);
        for (k, me) in [1.6, 2.6, 6.0, 14.0].into_iter().enumerate() {
            for short in 1..6 {
                let mut s = Session::new(Rules { skip_easy: false, ..rules(Format::Sng) }, (k * 10 + short) as u64).unwrap();
                s.time_scale = 0.01;
                s.chips = vec![me, 12.0, 20.0, 25.0, 9.0, 30.0];
                s.chips[short] = 0.7;
                let sum = s.chips.iter().sum::<f32>();
                let v = s.next_hand().unwrap();
                let Some(d) = &v.decision else { continue };
                if v.log.iter().all(|e| e.action == "fold") && d.actions[0].0 == "fold" {
                    if let Some([low, high]) = d.raise {
                        assert!(low >= 2.0 - 1e-3 || (low - high).abs() < 1e-3, "{low} {high}");
                        let w = s.clone().raise_to(low).unwrap();
                        assert!(w.records[0].loss >= 0.0);
                        raises += 1;
                    }
                }
                if d.limp {
                    let mut w = s.raise_to(1.0).unwrap();
                    assert_eq!(w.log.iter().find(|e| e.pos == w.records[0].pos).unwrap().action, "limp");
                    while w.decision.is_some() {
                        w = s.act(0).unwrap();
                    }
                    assert!((s.chips.iter().sum::<f32>() - sum).abs() < 0.01);
                    limps += 1;
                }
            }
        }
        assert!(limps > 4 && raises > 4, "{limps} {raises}");
    }

    /// ブラインドに足りないほど短い席がいても、払い終えた席は降りず、出した額に見合う分しか受け取らないこと
    #[test]
    fn blind_sized_stacks_settle_by_the_rules() {
        let (mut shown, mut multi, mut own) = (0, 0, 0);
        for seed in 0..120u64 {
            let mut rng = Rng::new(seed + 77);
            let mut s = Session::new(Rules { skip_easy: false, multiway: seed % 2 == 0, target: 5.0, ..rules(Format::Sng) }, seed).unwrap();
            s.time_scale = 0.0;
            for c in s.chips.iter_mut() {
                *c = if rng.f() < 0.55 { [0.2, 0.4, 0.5, 0.6, 0.75, 0.9, 1.0, 1.3][rng.below(8)] } else { 2.0 + (rng.f() * 90.0).round() / 10.0 };
            }
            let sum = s.chips.iter().sum::<f32>();
            let mut v = s.next_hand().unwrap();
            while let Some(d) = &v.decision {
                v = s.act(rng.below(d.actions.len())).unwrap();
            }
            assert!((s.chips.iter().sum::<f32>() - sum).abs() < 0.01, "{seed}");
            let end: Vec<&Event> = v.log.iter().filter(|e| e.street == "end").collect();
            for a in &v.seats {
                // 受け取れるのは、ほかの人が出した額のうち、自分の全額までの分とアンティだけ
                let most = a.start + v.antes + v.seats.iter().filter(|o| o.pos != a.pos).map(|o| o.start.min(a.start)).sum::<f32>();
                assert!(a.stack <= most + 0.02, "{seed} {} {} {most} {:?}", a.pos, a.stack, v.log);
                let blind = [0.0, 0.0, 0.0, 0.0, 0.5, 1.0][a.pos];
                if a.start <= blind + 1e-3 {
                    assert!(v.log.iter().all(|e| e.pos != a.pos || e.action != "fold"), "{seed} {:?}", v.log);
                    own += (a.hero && !v.board.is_empty()) as usize;
                }
            }
            shown += (v.board.len() == 5) as usize;
            multi += (end.len() > 1) as usize;
        }
        println!("ショーダウン {shown}、受け取った人が 2 人以上 {multi}、自分が選ばずに勝負 {own}");
        assert!(shown > 40 && multi > 3 && own > 0);
    }

    /// 好きな額で上げても、その額のまま進み、採点・相手の対応・記録からの作り直しができること
    #[test]
    fn any_raise_size_plays_through() {
        let limp = |f| Rules { open: 1.0, raise: 2.5, skip_easy: false, ..rules(f) };
        let (mut pre, mut post, mut twice) = (0, 0, 0);
        for (r, seed) in [(limp(Format::Ring), 3), (rules(Format::Ring), 4), (limp(Format::Mtt), 6), (Rules { raise: 0.0, ..limp(Format::Sng) }, 7)] {
            let mut s = Session::new(r, seed).unwrap();
            s.time_scale = 0.02;
            let mut rng = Rng::new(seed);
            for _ in 0..6 {
                let before = total(&s);
                let mut v = s.next_hand().unwrap();
                let mut own = 0;
                while let Some(d) = &v.decision {
                    let n = v.records.len();
                    let top = v.seats.iter().map(|x| x.bet).fold(0.0, f32::max);
                    if let Some([low, high]) = d.raise.filter(|_| rng.f() < 0.75) {
                        assert!(low > top && high >= low - 1e-3, "{low} {high} {top}");
                        assert!(s.clone().raise_to(high + 1.0).is_err() && (d.limp || s.clone().raise_to(top).is_err()));
                        // 小さめの額を多く試す
                        let to = low + (high - low) * rng.f().powi(4);
                        let street = v.street;
                        v = s.raise_to(to).unwrap();
                        let rec = &v.records[n];
                        let c = &rec.choices[rec.chosen];
                        assert!((c.amount - to).abs() < 0.51 && ["bet", "raise", "allin"].contains(&c.action), "{to} {c:?}");
                        assert!(rec.choices.iter().any(|c| ["fold", "check"].contains(&c.action)));
                        assert!((rec.choices.iter().map(|c| c.freq).sum::<f32>() - 1.0).abs() < 1e-2);
                        assert!(rec.loss.is_finite() && rec.loss >= 0.0 && rec.prompt.contains("理由の検証") && !rec.prompt.contains("NaN"));
                        let me = v.seats.iter().find(|x| x.hero).unwrap().pos;
                        let e = v.log.iter().filter(|e| e.pos == me && e.street == street).find(|e| (e.amount - c.amount).abs() < 1e-3);
                        assert!(e.is_some(), "選んだ額で記録される");
                        if street == "preflop" { pre += 1 } else { post += 1 }
                        own += 1;
                    } else {
                        v = s.act(rng.below(d.actions.len()).max((d.actions.len() > 1) as usize)).unwrap();
                    }
                }
                twice += (own > 1) as u32;
                if s.rules.format != Format::Ring {
                    assert!((total(&s) - before).abs() < before * 1e-3);
                }
                let (save, past) = s.record().unwrap();
                let mut e = Session::restore(&save).unwrap();
                e.time_scale = 0.0;
                let w = e.replay(past.clone(), None, 1).unwrap();
                assert_eq!(w.result.as_ref().unwrap().net, v.result.as_ref().unwrap().net);
                assert!(w.log.len() == v.log.len() && w.log.iter().zip(&v.log).all(|(a, b)| a.action == b.action && (a.amount - b.amount).abs() < 0.03));
                if s.place.is_some() {
                    break;
                }
            }
        }
        println!("プリフロップ {pre} 回、フロップ以降 {post} 回、同じハンドで 2 回以上 {twice}");
        assert!(pre > 8 && post > 6 && twice > 3, "{pre} {post} {twice}");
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
        for k in levels::tiers().iter().flat_map(|t| &t.kinds) {
            assert!(!all.contains(&k.about), "{} が見えている", k.id);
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
                let (had, crowded) = (v.records.len(), d.callers > 0);
                v = s.act(a).unwrap();
                steps += 1;
                // 先にコールした人がいるプリフロップも、見積もりで採点する
                assert!(!crowded || v.records.len() == had + 1);
                let rec = v.records.last().unwrap();
                assert!(!crowded || rec.facts.party);
                assert!(rec.prompt.contains("理由の検証") && rec.checks.len() >= 2 && !rec.prompt.contains("NaN"));
                facts_add_up(rec);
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
                let start = 100.0 * s.rules.players as f32;
                assert!(sum <= start + 0.01 && sum > start - 5.0, "{sum}");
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
                let d = v.decision.as_ref().unwrap();
                // 1 つしか選べない時も、好きな額で打てるなら止まる
                assert!(d.actions.len() > 1 || d.raise.is_some());
                v = s.act(1.min(d.actions.len() - 1)).unwrap();
            }
            let sum: f32 = v.seats.iter().map(|x| x.stack).sum();
            assert!(sum <= 200.01 && sum > 195.0);
        }
    }

    /// 3ベットの後は、後ろの席が降りてから最初の人の番になる。主導権のない側は、フロップの先頭でも自分で選ぶ
    #[test]
    fn everyone_acts_in_turn() {
        let mut r = rules(Format::Ring);
        r.skip_easy = false;
        let (mut raised, mut first) = (0, 0);
        for seed in 0..12 {
            let mut s = Session::new(r.clone(), seed).unwrap();
            s.time_scale = 0.01;
            for _ in 0..12 {
                let mut v = s.next_hand().unwrap();
                while let Some(d) = &v.decision {
                    let me = v.seats.iter().find(|x| x.hero).unwrap().pos;
                    let ups: Vec<&Event> = v.log.iter().filter(|e| e.street == "preflop" && ["raise", "allin"].contains(&e.action)).collect();
                    if v.street == "preflop" && ups.len() == 2 && ups[0].pos == me {
                        assert!(v.seats.iter().filter(|x| x.pos != me && x.pos != ups[1].pos).all(|x| x.folded), "{:?}", v.log);
                        raised += 1;
                    }
                    if d.actions.len() == 1 {
                        assert_eq!((d.actions[0].0, d.raise.is_some(), v.street), ("check", true, "flop"));
                        first += 1;
                    }
                    let n = v.records.len();
                    let single = d.actions.len() == 1;
                    // 参加して、上げられたらコールする
                    let a = if v.log.iter().any(|e| e.pos == me) || single { 1.min(d.actions.len() - 1) } else { d.actions.len() - 1 };
                    v = s.act(a).unwrap();
                    assert_eq!(v.records.len(), n + !single as usize);
                }
            }
            if raised > 2 && first > 2 {
                break;
            }
        }
        assert!(raised > 2 && first > 2, "{raised} {first}");
        let p = |s: &str| -> Vec<Past> { s.split(' ').map(|e| { let (a, b) = e.split_at(1); Past { pos: a.parse().unwrap(), action: match b { "f" => "fold", "r" => "raise", "c" => "call", "k" => "check", _ => "bet" }.into(), amount: 0.0 } }).collect() };
        let show = |v: Vec<Past>| v.iter().map(|e| format!("{}{}", e.pos, match e.action.as_str() { "fold" => "f", "raise" => "r", "call" => "c", "check" => "k", _ => "b" })).collect::<Vec<_>>().join(" ");
        for (old, new) in [
            ("0f 1f 2r 3r 2c 4f 5f 2k 3b 2f", "0f 1f 2r 3r 4f 5f 2c 2k 3b 2f"),
            ("0f 1f 2r 3r 2f", "0f 1f 2r 3r 4f 5f 2f"),
            ("0f 1f 2r 3r 4f 5f 2c", "0f 1f 2r 3r 4f 5f 2c"),
            ("0f 1f 2r 3c 4f 5f 2b 3r 2f", "0f 1f 2r 3c 4f 5f 2b 3r 2f"),
            ("0f 1f 2r 3f 4f 5r 2r 5c", "0f 1f 2r 3f 4f 5r 2r 5c"),
        ] {
            assert_eq!(show(in_turn(p(old))), new);
        }
    }

    /// 広く参加する相手の卓では、自分の番より前にもコールで加わる人がいる。上げ返した後も、正しい順に全員が答える
    #[test]
    fn callers_join_before_the_hero() {
        let (mut seen, mut squeezed, mut kept_on, mut gone) = (0, 0, 0, 0);
        for seed in 0..10 {
            if seen > 25 && squeezed > 8 && kept_on > 2 {
                break;
            }
            let r = Rules { opponent: "novice".into(), multiway: true, skip_easy: false, target: 5.0, ..rules(Format::Ring) };
            let mut s = Session::new(r, seed).unwrap();
            s.time_scale = 0.0;
            let mut rng = Rng::new(seed + 50);
            for _ in 0..14 {
                let mut v = s.next_hand().unwrap();
                while let Some(d) = v.decision.clone() {
                    let crowd = v.street == "preflop" && d.callers > 0;
                    let me = v.seats.iter().find(|x| x.hero).unwrap().pos;
                    if crowd && v.log.iter().all(|e| e.pos != me) {
                        seen += 1;
                        let calls = v.log.iter().filter(|e| e.action == "call").count();
                        assert_eq!((calls, v.seats.iter().filter(|x| x.pos < me && !x.folded).count()), (d.callers, d.callers + 1), "{:?}", v.log);
                    }
                    // 先に加わった人がいれば、上げ返す・コール・降りるを同じくらい試す。フロップからはすぐ終わらせる
                    let last = d.actions.len() - 1;
                    let a = if v.street != "preflop" { 0 } else if crowd { rng.below(3).min(last) } else { 1.min(last) };
                    let up = crowd && ["raise", "allin"].contains(&d.actions[a].0);
                    let n = v.log.len();
                    v = s.act(a).unwrap();
                    if up {
                        squeezed += 1;
                        let after: Vec<&Event> = v.log[n + 1..].iter().filter(|e| e.street == "preflop").collect();
                        kept_on += after.iter().any(|e| e.action == "call") as u32;
                        gone += after.iter().all(|e| e.action == "fold") as u32;
                    }
                }
                // プリフロップの順番: まだ動いていないか、額が足りない人が、席順に動く
                let (mut bet, mut acted, mut out, mut at) = ([0.0, 0.0, 0.0, 0.0, 0.5, 1.0f32], [false; 6], [false; 6], 0);
                for e in v.log.iter().filter(|e| e.street == "preflop") {
                    let top = bet.iter().copied().fold(0.0, f32::max);
                    let next = (0..6).map(|i| (at + i) % 6).find(|&i| !out[i] && (!acted[i] || bet[i] < top - 1e-3)).unwrap();
                    assert_eq!(e.pos, next, "{:?}", v.log);
                    acted[next] = true;
                    match e.action {
                        "fold" => out[next] = true,
                        "check" => {}
                        _ => bet[next] = e.amount,
                    }
                    at = next + 1;
                }
                let sum: f32 = v.seats.iter().map(|x| x.stack).sum();
                assert!(sum <= 600.01 && sum > 595.0, "{sum}");
            }
        }
        println!("先にコール {seen} 回、上げ返し {squeezed} 回 (続けた人がいた {kept_on}、全員降りた {gone})");
        assert!(seen > 25 && squeezed > 8 && kept_on > 2);
    }

    /// BB がブラインドだけで全額になった時や、1BB より少ないオールインの時も、残った全員が同じ額 (足りなければ全額) を出している
    #[test]
    fn tiny_stacks_follow_the_rules() {
        use rayon::prelude::*;
        let seen: Vec<[usize; 4]> = (0..320u64)
            .into_par_iter()
            .map(|seed| {
                let opponent = ["novice", "upper", "mixed", "theory"][seed as usize % 4];
                let players = [2, 3, 6][seed as usize % 3];
                let r = Rules { opponent: opponent.into(), multiway: seed % 5 != 0, skip_easy: false, stack: 12.0, target: 5.0, players, ..rules(Format::Sng) };
                let mut s = Session::new(r, seed).unwrap();
                s.time_scale = 0.0;
                let mut rng = Rng::new(seed + 77);
                for i in 0..players {
                    if rng.below(2) == 0 {
                        s.chips[i] = 0.2 + 0.1 * rng.below(12) as f32;
                    }
                }
                let before = total(&s);
                let mut v = s.next_hand().unwrap();
                while let Some(d) = v.decision.clone() {
                    v = s.act(rng.below(d.actions.len())).unwrap();
                }
                assert!((total(&s) - before).abs() < before * 1e-3, "{before} -> {} {:?}", total(&s), v.log);
                let crowd = odds_are_complete(&v).is_some_and(|x| x.0 > 2);
                let h = s.hand.as_ref().unwrap();
                let (mut put, mut out): ([f32; 6], [bool; 6]) = (std::array::from_fn(|x| h.cfg.blind(x).min(h.begin[x])), std::array::from_fn(|x| x < h.cfg.first_seat()));
                let (short, mut opened) = (put[5] < 1.0 - 1e-4 || h.begin[5] <= 1.0, false);
                for e in h.log.iter().filter(|e| e.street == "preflop") {
                    match e.action {
                        "fold" => out[e.pos] = true,
                        "check" => {}
                        _ => {
                            assert!(e.amount >= put[e.pos] - 1e-3, "出した額が減った {:?}", h.log);
                            put[e.pos] = e.amount;
                            opened = true;
                        }
                    }
                }
                let live: Vec<usize> = (0..6).filter(|&x| !out[x]).collect();
                let top = live.iter().map(|&x| put[x]).fold(if opened { 1.0 } else { 0.0 }, f32::max);
                if live.len() > 1 {
                    // 残った相手の全額より多くは、出しても戻るので要らない
                    let need = |x: usize| live.iter().filter(|&&y| y != x).map(|&y| h.begin[y]).fold(0.0, f32::max).min(top).min(h.begin[x]);
                    assert!(live.iter().all(|&x| put[x] >= need(x) - 0.01), "額がそろっていない {seed} {put:?} {:?} {:?}", h.begin, h.log);
                    assert_eq!(h.board.len(), 5.min(h.board.len().max(3)), "見せ合いか、フロップまで進む {:?}", h.log);
                } else {
                    // 全額を出した人が残っているのに、見せ合わずに終わることはない
                    assert!(h.result.as_ref().is_some_and(|r| !r.showdown), "{:?}", h.log);
                }
                [(short && opened) as usize, (short && !opened && live.len() > 1) as usize, (top <= 1.0 && opened) as usize, crowd as usize]
            })
            .collect();
        let n: [usize; 4] = std::array::from_fn(|i| seen.iter().map(|x| x[i]).sum());
        println!("BB が全額で誰かが参加 {}、SB との見せ合い {}、1BB 以下の参加だけ {}、3 人以上の勝率 {}", n[0], n[1], n[2], n[3]);
        assert!(n.iter().all(|x| *x > 0), "{n:?}");
    }

    /// 残りのボードを開く時は、残っている全員の勝率が、開く枚数ごとにそろう。戻り値は (人数, 出した段の数)
    fn odds_are_complete(v: &View) -> Option<(usize, usize)> {
        let r = v.result.as_ref()?;
        let live: Vec<usize> = v.seats.iter().filter(|x| !x.folded).map(|x| x.pos).collect();
        if !r.showdown {
            assert!(v.odds.is_empty());
            return None;
        }
        // 最後の行動の時に開いていたカードの数。5 枚とも開いた後なら、勝率を出す場面はない
        let last = v.log.iter().rev().find(|e| e.street != "end").map_or("preflop", |e| e.street);
        if last == "river" || v.odds.is_empty() {
            assert!(v.odds.is_empty() && last == "river", "{:?}", v.log);
            return None;
        }
        for o in &v.odds {
            assert!(o.pos.len() == o.share.len() && (o.share.iter().sum::<f32>() - 1.0).abs() < 1e-4 && [0, 3, 4].contains(&o.board));
            let mut pos = o.pos.clone();
            pos.sort();
            let mut live = live.clone();
            live.sort();
            assert_eq!(pos, live);
        }
        assert!(v.odds.windows(2).all(|w| w[0].board < w[1].board) && v.odds.last().unwrap().board == 4);
        Some((live.len(), v.odds.len()))
    }

    /// 先にコールした人に対する勝率の目安が、その人たちが実際に持っていた手への勝率と、平均でそろう
    #[test]
    fn equity_guide_matches_what_callers_hold() {
        use rayon::prelude::*;
        for (level, slack) in [("novice", 0.04), ("upper", 0.05)] {
            let gaps: Vec<(f32, f32)> = (0..12u64)
                .into_par_iter()
                .flat_map(|seed| {
                    let mut s = Session::new(Rules { opponent: level.into(), multiway: true, skip_easy: false, ..rules(Format::Ring) }, seed + 300).unwrap();
                    s.time_scale = 0.0;
                    let mut out = vec![];
                    while out.len() < 10 {
                        let mut v = s.next_hand().unwrap();
                        if v.decision.as_ref().is_some_and(|d| d.callers > 0) {
                            let h = s.hand.as_ref().unwrap();
                            let foes: Vec<usize> = (0..6).filter(|&x| x != h.hero && !h.folded[x] && h.acted[x]).collect();
                            let real = Hand::share(h.cards[h.hero], foes.iter().map(|&x| vec![(h.cards[x], 1.0)]).collect()).unwrap();
                            out.push((h.share_against(&foes).unwrap(), real));
                        }
                        while v.decision.is_some() {
                            v = s.act(0).unwrap();
                        }
                    }
                    out
                })
                .collect();
            let n = gaps.len() as f32;
            let (a, b) = gaps.iter().fold((0.0, 0.0), |m, x| (m.0 + x.0 / n, m.1 + x.1 / n));
            println!("{level}: {n} 場面、目安 {a:.3}、実際の手に対して {b:.3}");
            assert!((a - b).abs() < slack, "{level} {a} {b}");
        }
    }

    /// 先にコールした人がいる場面を、どの形式でも採点する。採点は見積もりと食い違わず、すぐ終わる
    #[test]
    fn crowded_preflop_spots_are_graded() {
        use rayon::prelude::*;
        let (mut all, mut slow): (std::collections::BTreeMap<&str, usize>, u128) = Default::default();
        let got: Vec<Vec<(&str, u128)>> = (0..24u64)
            .into_par_iter()
            .map(|seed| {
                let format = [Format::Ring, Format::Sng, Format::Mtt][seed as usize % 3];
                let limp = seed % 2 == 0;
                let r = Rules { opponent: ["novice", "upper"][seed as usize / 2 % 2].into(), multiway: true, skip_easy: false, target: 5.0, open: if limp { 1.0 } else { 2.5 }, raise: 2.5, ..rules(format) };
                let mut s = Session::new(r, seed + 40).unwrap();
                s.time_scale = 0.0;
                let mut rng = Rng::new(seed);
                let mut out = vec![];
                for _ in 0..20 {
                    let mut v = s.next_hand().unwrap();
                    while let Some(d) = v.decision.clone() {
                        let crowd = v.street == "preflop" && d.callers > 0;
                        let a = if v.street == "preflop" { rng.below(d.actions.len()) } else { 0 };
                        if !crowd {
                            v = s.act(a).unwrap();
                            continue;
                        }
                        let h = s.hand.as_ref().unwrap();
                        let g = h.party.clone().expect("見積もれる");
                        let t = std::time::Instant::now();
                        let Some(Turn::Pre(ci)) = &h.turn else { panic!() };
                        std::hint::black_box(h.reckon(&h.pre, *ci));
                        let ms = t.elapsed().as_millis();
                        let k = class_of(h.cards[h.hero][0], h.cards[h.hero][1]);
                        assert!(g.ev.iter().chain(&g.err).all(|x| x.is_finite()) && g.equity.iter().all(|e| (0.0..=1.0).contains(e)));
                        let n = v.records.len();
                        v = s.act(a).unwrap();
                        let r = &v.records[n];
                        let best = g.best(k);
                        let gap = g.ev[best * 169 + k] - g.ev[r.chosen * 169 + k];
                        assert!(r.facts.party && (r.loss == 0.0 || (r.loss - gap).abs() < 1e-3 && gap >= g.margin(k, r.chosen, best)), "{} {gap}", r.loss);
                        assert!(r.prompt.contains("直接見積もった値") && r.checks.iter().any(|c| c.id == "clear_best"));
                        out.push((r.grade, ms));
                    }
                    if v.finished {
                        break;
                    }
                }
                out
            })
            .collect();
        for (g, ms) in got.into_iter().flatten() {
            *all.entry(g).or_default() += 1;
            slow = slow.max(ms);
        }
        println!("{all:?} 一番長い計算 {slow}ms");
        assert!(all.values().sum::<usize>() > 60);
    }

    /// 短いスタックで、先にコールした人が全額になっていても、チップの総量が保たれて最後まで進む
    #[test]
    fn short_early_callers_settle() {
        use rayon::prelude::*;
        let all: usize = (0..64u64)
            .into_par_iter()
            .map(|seed| {
                let r = Rules { opponent: "novice".into(), multiway: true, skip_easy: false, stack: 20.0, target: 5.0, ..rules(Format::Sng) };
                let mut s = Session::new(r, seed).unwrap();
                s.time_scale = 0.0;
                // 半分の席は、レイズにコールするだけで全額になる
                (1..6).filter(|i| (i + seed as usize) % 2 == 0).for_each(|i| s.chips[i] = 1.6 + 0.2 * (seed % 5) as f32);
                let mut rng = Rng::new(seed + 5);
                let before = total(&s);
                let mut v = s.next_hand().unwrap();
                let mut out = 0;
                while let Some(d) = v.decision.clone() {
                    let left = v.seats.iter().filter(|x| !x.hero && !x.folded && x.stack < 0.02).count();
                    out += (d.callers > 0 && left > 0) as usize;
                    v = s.act(rng.below(d.actions.len())).unwrap();
                }
                assert!((total(&s) - before).abs() < before * 1e-3, "{before} -> {} {:?}", total(&s), v.log);
                assert!(v.seats.iter().all(|x| x.stack >= -1e-3));
                out
            })
            .sum();
        println!("先に全額でコールした人がいた場面 {all}");
        assert!(all > 0);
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
        let (mut merged, mut sb, mut fresh) = (false, false, false);
        // 早く負けると 1 卓になる所まで行かない。両方を通るまで、試合を変えて続ける
        for seed in 1..=10 {
            if merged && sb && fresh && seed > 2 {
                break;
            }
            let mut s = Session::new(r.clone(), seed).unwrap();
            s.time_scale = 0.01;
            assert_eq!((s.chips.len(), s.others, s.paid()), (4, 8, 6));
            // 番号ごとの観察したハンド数と、いなくなった番号
            let (mut known, mut gone) = (std::collections::BTreeMap::new(), std::collections::BTreeSet::<usize>::new());
            for hand in 0..40 {
                let mut v = s.next_hand().unwrap();
                while v.result.is_none() {
                    let a = s.likely_actions()[0];
                    v = s.act(a).unwrap();
                }
                assert!((s.chips.iter().sum::<f32>() + s.others_chips - 480.0).abs() < 0.5, "チップの総量");
                // 番号は 1 人に 1 つで、飛んだ人の番号は二度と出ない
                let now: std::collections::BTreeMap<usize, u32> = v.seats.iter().filter(|x| !x.hero).map(|x| (x.player, x.stats.hands)).collect();
                assert!(now.len() == v.seats.len() - 1 && v.seats.iter().all(|x| x.hero == (x.player == 0)), "番号が重なった");
                gone.extend(known.keys().filter(|k| !now.contains_key(k)));
                assert!(now.iter().all(|(k, n)| !gone.contains(k) && known.get(k).is_none_or(|old| n >= old)), "{known:?} の次が {now:?}");
                fresh |= now.keys().any(|k| !known.contains_key(k)) && !gone.is_empty();
                known = now;
                // 記録からやり直しても同じ結果になる
                if hand % 4 == 0 {
                    let (save, past) = s.record().unwrap();
                    let save: Save = serde_json::from_str(&serde_json::to_string(&save).unwrap()).unwrap();
                    let mut e = Session::restore(&save).unwrap();
                    e.time_scale = 0.0;
                    let w = e.replay(past, None, 1).unwrap();
                    assert_eq!((w.result.unwrap().net, w.blinds, &e.chips), (v.result.as_ref().unwrap().net, v.blinds, &s.chips));
                    assert!(w.seats.iter().zip(&v.seats).all(|(a, b)| (a.player, a.stats.hands) == (b.player, b.stats.hands)), "やり直すと番号が変わった");
                    assert_eq!(e.newest, s.newest);
                    // 番号のない、前の版の記録も開ける
                    let mut old = serde_json::to_value(&save).unwrap();
                    old.as_object_mut().unwrap().retain(|k, _| k != "numbers" && k != "newest");
                    let e = Session::restore(&serde_json::from_value(old).unwrap()).unwrap();
                    assert_eq!((e.foes.iter().map(|f| f.number).collect::<Vec<_>>(), e.newest), ((0..6).collect(), save.chips.len() - 1));
                }
                assert!(s.remaining() > 6 && s.chips.len() == 4 || s.others == 0, "残り {} 卓 {} 他卓 {}", s.remaining(), s.chips.len(), s.others);
                merged |= s.chips.len() > 4;
                sb |= (v.blinds[0] - 2.0 / 3.0).abs() < 1e-3;
                if s.place.is_some() {
                    break;
                }
            }
        }
        assert!(merged && sb && fresh, "まとまった {merged}、2/3 の SB {sb}、入れ替わり {fresh}");
    }

    /// オープン 1BB (リンプ)。BB は降りず、ほかの席はレイズか降りる。チップの総量も合う
    #[test]
    fn limped_pots_play_through() {
        let r = Rules { open: 1.0, skip_easy: false, opponent: "theory".into(), ..rules(Format::Ring) };
        let mut s = Session::new(r, 5).unwrap();
        s.time_scale = 0.01;
        let (mut limps, mut checks, mut over) = (0, 0, 0);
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
                        assert_eq!(names.contains(&"call"), me != 5, "{names:?}");
                        if me != 5 && over < 6 {
                            // リンプにコールして、フロップへ進む
                            over += 1;
                            v = s.act(names.iter().position(|n| *n == "call").unwrap()).unwrap();
                            let bb: Vec<_> = v.log.iter().filter(|e| e.pos == 5).map(|e| (e.street, e.action)).collect();
                            assert_eq!(bb[..2], [("preflop", "check"), ("flop", "fold")], "{:?}", v.log);
                            assert!(v.board.len() >= 3);
                            continue;
                        }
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
        assert!(limps > 5 && checks > 1 && over > 2, "{limps} {checks} {over}");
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

    /// 3 人以上のポットを、サイドポットと 2 人に減った後の計算まで含めて最後まで打つ
    #[test]
    fn multiway_pots_play_through() {
        let (mut seen, mut down, mut to_two, mut folds, mut points, mut graded) = (0, 0, 0, 0, 0, 0);
        for (format, seed) in [(Format::Ring, 4), (Format::Ring, 9), (Format::Sng, 6), (Format::Mtt, 7)] {
            let ring = format == Format::Ring;
            // リンプが基本の形にすると、BB まで残るポットが多い
            let r = Rules { multiway: true, open: 1.0, raise: 2.5, opponent: "station".into(), skip_easy: false, target: 5.0, ..rules(format) };
            let mut s = Session::new(r, seed).unwrap();
            s.time_scale = 0.0;
            let mut rng = Rng::new(seed);
            for hand in 0..28 {
                let mut v = s.next_hand().unwrap();
                let mut was = false;
                let before: f32 = v.seats.iter().map(|x| x.start).sum::<f32>() + v.antes;
                while let Some(d) = &v.decision {
                    let multi = matches!(s.hand.as_ref().unwrap().turn, Some(Turn::Multi(_)));
                    if multi {
                        // 判断の前でも、根拠のデータを出せる
                        let e = s.explain(None).unwrap();
                        assert!(e.facts.rivals.len() == v.seats.iter().filter(|x| !x.folded).count() - 1);
                        assert!((0.0..=1.0).contains(&e.facts.equity.unwrap()) && !e.checks.is_empty());
                    }
                    was |= multi;
                    let own = d.raise.filter(|_| multi && rng.f() < 0.3).map(|[a, b]| a + rng.f() * (b - a));
                    let had = v.records.len();
                    let now = match own {
                        Some(x) => s.raise_to(x).unwrap(),
                        // プリフロップは参加し、その後は適当に選ぶ。初めから 2 人のポットは、時間がかかるのですぐ終わらせる
                        None => s.act(if v.board.is_empty() || !multi && was { 1.min(d.actions.len() - 1) } else if multi { rng.below(d.actions.len()) } else { 0 }).unwrap(),
                    };
                    v = now;
                    if multi && v.records.len() > had {
                        graded += 1;
                        let r = &v.records[had];
                        assert!(r.loss >= 0.0 && r.choices.len() > 1 && (r.choices.iter().map(|c| c.freq).sum::<f32>() - 1.0).abs() < 1e-3);
                        assert!(r.choices.iter().all(|c| c.ev.is_finite() && (c.action != "fold" || c.ev.abs() < 1e-3)), "{:?}", r.choices);
                        assert!(r.usual.is_empty() || own.is_some());
                    }
                }
                odds_are_complete(&v);
                let end: Vec<&Event> = v.log.iter().filter(|e| e.street == "end").collect();
                let won: f32 = end.iter().map(|e| e.amount).sum();
                let after: f32 = v.seats.iter().map(|x| x.stack).sum();
                let rake = before - after;
                assert!(rake > -0.01 && rake < if ring { 3.01 } else { 0.05 }, "{rake}");
                assert!((v.pot - won).abs() < 0.01);
                // 払う額が無いのに降りる人はいない
                let mut bet = 0.0;
                let mut street = "preflop";
                for e in v.log.iter().filter(|e| e.street != "preflop" && e.street != "end") {
                    if e.street != street {
                        (street, bet) = (e.street, 0.0);
                    }
                    assert!(e.action != "fold" || bet > 0.0, "{:?}", v.log);
                    bet = f32::max(bet, e.amount);
                    folds += (e.action == "fold") as u32;
                }
                if was {
                    seen += 1;
                    down += (v.result.as_ref().unwrap().showdown && v.seats.iter().filter(|x| !x.folded).count() > 2) as u32;
                    to_two += v.records.iter().any(|r| r.street != "preflop" && r.facts.rivals.is_empty()) as u32;
                    if hand % 3 == 0 {
                        let (save, past) = s.record().unwrap();
                        let save: Save = serde_json::from_str(&serde_json::to_string(&save).unwrap()).unwrap();
                        let mut e = Session::restore(&save).unwrap();
                        e.time_scale = 0.0;
                        let w = e.replay(past.clone(), None, 1).unwrap();
                        assert_eq!((w.result.as_ref().unwrap().net, &w.board, &e.chips), (v.result.as_ref().unwrap().net, &v.board, &s.chips));
                        let cut = rng.below(past.len());
                        let mut m = Session::restore(&save).unwrap();
                        m.time_scale = 0.0;
                        let w = m.replay(past[..cut].to_vec(), Some((0, 5)), 1).unwrap();
                        assert!(w.log.len() >= cut);
                        points += 1;
                    }
                }
                if s.place.is_some() {
                    break;
                }
            }
        }
        println!("3 人以上 {seen}、うち開いた {down}、2 人に減った {to_two}、フォールド {folds}、作り直し {points}、採点 {graded}");
        assert!(seen > 12 && down > 0 && to_two > 2 && points > 3 && graded > 20);
    }

    /// 収録した答えが対戦でどれくらい使われるか (フロップの判断のうち、収録の誤差で採点された割合)
    #[test]
    #[ignore]
    fn print_library_hits() {
        let names: Vec<_> = crate::library::books().iter().map(|b| (b.head.name.clone(), b.head.accuracy)).collect();
        println!("{names:?}");
        let r: Rules = serde_json::from_str(r#"{"format":"ring","players":6,"stack":100,"open":2.5,"ante":0,"rake":0.05,"rake_cap":3,"entrants":100,"level_hands":10,"stage":"start","opponent":"mixed","target":1.5,"limit":3,"two_sizes":false,"skip_easy":true,"multiway":true}"#).unwrap();
        let mut s = Session::new(r, 5).unwrap();
        let t = Instant::now();
        let (mut flops, mut hits, mut waits) = (0, 0, [vec![], vec![]]);
        let (mut known, mut line) = (0, 0);
        while t.elapsed().as_secs() < 40 {
            let mut v = s.next_hand().unwrap();
            while v.decision.is_some() {
                let a = s.likely_actions()[0];
                let (n, b) = (Instant::now(), v.board.len());
                v = s.act(a).unwrap();
                let post = s.hand.as_ref().and_then(|h| h.post.as_ref());
                if b == 0 && v.board.len() == 3 && post.is_some() {
                    let Solved::Sheet(sheet) = &*post.unwrap().game else { continue };
                    let hit = sheet.stored;
                    known += sheet.known() as u32;
                    if s.view().log.iter().filter(|e| e.street == "preflop" && e.action != "fold").map(|e| (e.pos, e.action)).eq([(3, "raise"), (5, "call")]) {
                        line += 1;
                    }
                    flops += 1;
                    hits += hit as u32;
                    waits[hit as usize].push(n.elapsed().as_secs_f32());
                }
            }
        }
        let mean = |v: &Vec<f32>| v.iter().sum::<f32>() / v.len().max(1) as f32;
        println!("収録と同じ条件 {known} (BTN 対 BB は {line})。2 人のフロップ {flops}、収録を使った {hits}。待ち時間の平均: 計算 {:.2}s、収録 {:.2}s (相手の番の計算も含む)", mean(&waits[0]), mean(&waits[1]));
    }

    /// 3 人以上のポットの待ち時間と説明文を見る
    #[test]
    #[ignore]
    fn print_multi() {
        let r = Rules { multiway: true, open: 1.0, raise: 2.5, opponent: "station".into(), skip_easy: false, ..rules(Format::Ring) };
        let mut s = Session::new(r, 11).unwrap();
        let mut shown = 0;
        for _ in 0..30 {
            s.time_scale = 0.0;
            let mut v = s.next_hand().unwrap();
            while let Some(d) = &v.decision {
                let t = Instant::now();
                let multi = v.seats.iter().filter(|x| !x.folded).count() > 2 && !v.board.is_empty();
                s.time_scale = if multi || v.board.is_empty() { 1.0 } else { 0.0 };
                let had = v.records.len();
                let k = 1.min(d.actions.len() - 1);
                v = s.act(k).unwrap();
                let h = s.hand.as_ref().unwrap();
                if let Some(m) = &h.multi {
                    println!("{} {:.2}s 誤差 {:?}", v.street, t.elapsed().as_secs_f32(), m.answer.as_ref().map(|a| a.accuracy));
                }
                if multi && v.records.len() > had {
                    let r = &v.records[had];
                    println!("  {:?} {} 損 {:.2} {:?}", r.choices.iter().map(|c| format!("{} {:.1} {:.2} {:.0}%", c.action, c.amount, c.ev, c.freq * 100.0)).collect::<Vec<_>>(), r.grade, r.loss, r.facts.rivals);
                    shown += 1;
                    if shown == 3 {
                        println!("{}", r.prompt);
                    }
                }
            }
            if shown > 12 {
                break;
            }
        }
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
