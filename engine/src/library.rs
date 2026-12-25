//! よくあるフロップの答えを収めたデータ。KINKO の正確なソルバーで前もって解き、対戦では計算の代わりに読む。
//!
//! 1 つのファイルに、1 つの組み合わせ (誰と誰が、いくらのポットで、どのレンジで) の全 1755 通りのフロップが入る。
//! スートを入れ替えると同じになるフロップと手札は、1 つだけを収めて、読む時に戻す。
use crate::cards::*;
use crate::game::{expand, Game, Hands, Step};
use crate::solved::Sheet;
use crate::tree::{Kind, Tree, TreeConfig};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::OnceLock;

const MAGIC: &[u8; 4] = b"KFL1";
/// 割合の刻みと、EV の刻み (ポットの何分の 1 か)
const SHARE: f32 = 63.0;
const FINE: f32 = 500.0;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Head {
    pub name: String,
    pub config: TreeConfig,
    /// OOP, IP のレンジ (169 種、最大 1)
    pub ranges: [Vec<f32>; 2],
    /// 計算誤差 (ポット比 %)。フロップごとの平均と、一番大きいもの
    pub accuracy: [f32; 2],
    /// フロップごとの計算誤差 (ポットの 10 万分の 1 単位)
    pub errors: Vec<u16>,
}

// ---- スートの入れ替え
fn perms() -> &'static [[u8; 4]; 24] {
    static P: OnceLock<[[u8; 4]; 24]> = OnceLock::new();
    P.get_or_init(|| {
        let mut v = vec![];
        for a in 0..4u8 {
            for b in (0..4).filter(|b| *b != a) {
                for c in (0..4).filter(|c| *c != a && *c != b) {
                    v.push([a, b, c, 6 - a - b - c]);
                }
            }
        }
        v.try_into().unwrap()
    })
}
fn turn(c: Card, p: &[u8; 4]) -> Card {
    c - c % 4 + p[(c % 4) as usize]
}
fn sorted<const N: usize>(mut c: [Card; N]) -> [Card; N] {
    c.sort_unstable();
    c
}

/// 代表のフロップと、そこへ直すスートの入れ替え
pub fn canonical(board: [Card; 3]) -> ([Card; 3], [u8; 4]) {
    perms().iter().map(|p| (sorted(board.map(|c| turn(c, p))), *p)).min().unwrap()
}

/// 代表のフロップの一覧と、それぞれが何通りのフロップを代表するか
pub fn flops() -> &'static [([Card; 3], u32)] {
    static F: OnceLock<Vec<([Card; 3], u32)>> = OnceLock::new();
    F.get_or_init(|| {
        let mut m = std::collections::BTreeMap::new();
        for a in 0..52u8 {
            for b in 0..a {
                for c in 0..b {
                    *m.entry(canonical([a, b, c]).0).or_insert(0) += 1;
                }
            }
        }
        m.into_iter().collect()
    })
}

/// 収める手札の並び (同じ種類をまとめて並べる) と、手札 → 並びの番号
struct Slots {
    list: Vec<[Card; 2]>,
    at: HashMap<[Card; 2], usize>,
}
fn slots(hands: &Hands, board: [Card; 3]) -> Slots {
    let same: Vec<&[u8; 4]> = perms().iter().filter(|p| sorted(board.map(|c| turn(c, p))) == board).collect();
    let rep = |h: [Card; 2]| same.iter().map(|p| sorted(h.map(|c| turn(c, p)))).min().unwrap();
    let mut list: Vec<[Card; 2]> = hands.iter().map(|h| rep(h.0)).collect();
    list.sort_unstable_by_key(|h| (class_of(h[0], h[1]), *h));
    list.dedup();
    let index: HashMap<[Card; 2], usize> = list.iter().enumerate().map(|(i, h)| (*h, i)).collect();
    Slots { at: hands.iter().map(|h| (sorted(h.0), index[&rep(h.0)])).collect(), list }
}

// ---- 数の列を詰める (0 と 1 の出やすさを学びながら符号にする)
/// 場面の種類ごとの、1 が出る割合 (16 ビット)
#[derive(Clone)]
struct Model(Vec<u16>);
/// 割合の符号: 32 通りの文脈 × 64。差の符号: 8 通りの文脈 × (桁数 24 + 上の桁 24 × 4)
const SHARES: usize = 32 * 64;
const DIFFS: usize = 8 * 24 * 5;
impl Model {
    fn new() -> Model {
        Model(vec![1 << 15; SHARES + DIFFS])
    }
}

trait Coder {
    /// 1 ビットを書く、または読む (読む時は bit を無視する)
    fn bit(&mut self, p: &mut u16, bit: bool) -> bool;
    /// 出やすさを学ばない 1 ビット
    fn flat(&mut self, bit: bool) -> bool {
        self.bit(&mut (1 << 15), bit)
    }
}
struct Range32 {
    low: u32,
    high: u32,
}
impl Range32 {
    fn mid(&self, p: u16) -> u32 {
        self.low + (((self.high - self.low) as u64 * p as u64) >> 16) as u32
    }
    /// 上の桁が揃ったら、その分を送り出す
    fn shift(&mut self, bit: bool, mid: u32) -> u32 {
        if bit { self.high = mid } else { self.low = mid + 1 }
        let mut n = 0;
        while (self.low ^ self.high) >> 24 == 0 {
            (self.low, self.high) = (self.low << 8, self.high << 8 | 255);
            n += 1;
        }
        n
    }
}
fn learn(p: &mut u16, bit: bool) {
    let x = *p as i32;
    *p = (x + ((if bit { 65535 } else { 0 }) - x) / 24).clamp(96, 65440) as u16;
}
struct Writer {
    r: Range32,
    out: Vec<u8>,
}
impl Coder for Writer {
    fn bit(&mut self, p: &mut u16, bit: bool) -> bool {
        let (mid, high) = (self.r.mid(*p), [self.r.low, self.r.high]);
        let top = if bit { [high[0], mid] } else { [mid + 1, high[1]] };
        let n = self.r.shift(bit, mid);
        for k in 0..n {
            self.out.push((top[0] >> (24 - 8 * k)) as u8);
        }
        learn(p, bit);
        bit
    }
}
struct Reader<'a> {
    r: Range32,
    code: u32,
    from: &'a [u8],
}
impl<'a> Reader<'a> {
    fn new(from: &'a [u8]) -> Self {
        let mut r = Reader { r: Range32 { low: 0, high: u32::MAX }, code: 0, from };
        (0..4).for_each(|_| r.next());
        r
    }
    fn next(&mut self) {
        let (b, rest) = self.from.split_first().map_or((0, self.from), |(b, r)| (*b, r));
        self.code = self.code << 8 | b as u32;
        self.from = rest;
    }
}
impl Coder for Reader<'_> {
    fn bit(&mut self, p: &mut u16, _: bool) -> bool {
        let mid = self.r.mid(*p);
        let bit = self.code <= mid;
        (0..self.r.shift(bit, mid)).for_each(|_| self.next());
        learn(p, bit);
        bit
    }
}

fn share(c: &mut impl Coder, m: &mut Model, ctx: usize, v: u32) -> u32 {
    let mut node = 1;
    for k in (0..6).rev() {
        node = node << 1 | c.bit(&mut m.0[ctx * 64 + node], v >> k & 1 == 1) as usize;
    }
    node as u32 - 64
}
/// 符号付きの差。桁数を先に書き、上の 2 桁までは出やすさを学ぶ
fn diff(c: &mut impl Coder, m: &mut Model, ctx: usize, v: i32) -> i32 {
    let z = ((v << 1) ^ (v >> 31)) as u32 + 1;
    let len = 31 - z.leading_zeros();
    let base = SHARES + ctx * 24 * 5;
    let mut n = 0;
    while n < 22 && c.bit(&mut m.0[base + n as usize], n < len) {
        n += 1;
    }
    let mut x = 1u32;
    for k in (0..n).rev() {
        let bit = z >> k & 1 == 1;
        let done = n - 1 - k;
        x = x << 1 | if done < 2 { c.bit(&mut m.0[base + 24 + n as usize * 4 + if done == 0 { 0 } else { 1 + (x & 1) as usize }], bit) } else { c.flat(bit) } as u32;
    }
    let z = x - 1;
    (z >> 1) as i32 ^ -((z & 1) as i32)
}

/// 1 つの場面。並びは [手 * 行動の数 + 行動]。割合は最後の行動まで足すと SHARE、EV は FINE 分の 1 ポット
type Page = (Vec<u32>, Vec<i32>);

/// 場面の値を書く、または読む。fold = 最初の行動が降りる場面 (EV は 0 と決まっている)
fn page(c: &mut impl Coder, m: &mut Model, kinds: &[usize], na: usize, fold: bool, page: &mut Page) {
    for h in 0..kinds.len() {
        let same = h > 0 && kinds[h] == kinds[h - 1];
        let prev = |v: usize| if h > 0 { Some((h - 1) * na + v) } else { None };
        let mut left = SHARE as u32;
        for a in 1..na {
            let near = prev(a).map_or(2, |i| match page.0[i] { 0 => 0, 1..=20 => 1, 21..=42 => 2, 43..=62 => 3, _ => 4 });
            let ctx = near + 5 * same as usize + 10 * (a - 1).min(2);
            let v = share(c, m, ctx, page.0[h * na + a]);
            page.0[h * na + a] = v;
            left = left.saturating_sub(v);
        }
        page.0[h * na] = left;
        for a in fold as usize..na {
            // 隣の手との差から見当を付ける。2 つ目からは、直前の行動の差も足す
            let first = a == fold as usize;
            let at = h * na + a;
            let guess = prev(a).map_or(0, |i| page.1[i] + if first { 0 } else { page.1[at - 1] - page.1[i - 1] });
            page.1[at] = guess + diff(c, m, same as usize + 2 * first as usize + 4 * fold as usize, page.1[at] - guess);
        }
    }
}

/// 今のストリートの判断の場面 (節の番号, 動く側, 行動の数, 降りられるか) と、そこまでの手順
fn pages(t: &Tree) -> Vec<(usize, usize, usize, bool, Vec<Step>)> {
    fn go(t: &Tree, id: usize, path: &mut Vec<Step>, out: &mut Vec<(usize, usize, usize, bool, Vec<Step>)>) {
        if let Kind::Action { player, actions, children, .. } = &t.nodes[id].kind {
            out.push((id, *player, actions.len(), actions[0] == crate::tree::Action::Fold, path.clone()));
            for (a, c) in children.iter().enumerate() {
                path.push(Step::Action(a));
                go(t, *c, path, out);
                path.pop();
            }
        }
    }
    let mut out = vec![];
    go(t, 0, &mut vec![], &mut out);
    out
}

/// 解いたフロップから、収める値を取り出す
pub struct Cut(Vec<Page>);
pub fn cut(g: &Game, hands: &[Hands; 2], board: [Card; 3]) -> Result<Cut, String> {
    let s = [0, 1].map(|p: usize| slots(&hands[p], board));
    let pot = g.tree.cfg.pot;
    pages(&g.tree)
        .iter()
        .map(|(_, p, na, _, path)| {
            let q = g.query(path)?;
            let mut page = (vec![0u32; s[*p].list.len() * na], vec![0i32; s[*p].list.len() * na]);
            for h in &q.hands[*p] {
                let i = s[*p].at[&sorted(h.cards)];
                if s[*p].list[i] != sorted(h.cards) {
                    continue;
                }
                // 丸めた後の合計が合うように、大きい順に余りを配る
                let raw: Vec<f32> = h.strategy.iter().map(|x| x * SHARE).collect();
                let mut v: Vec<u32> = raw.iter().map(|x| *x as u32).collect();
                let mut order: Vec<usize> = (0..*na).collect();
                order.sort_by(|a, b| raw[*b].fract().total_cmp(&raw[*a].fract()));
                let lack = SHARE as u32 - v.iter().sum::<u32>().min(SHARE as u32);
                order.iter().cycle().take(lack as usize).for_each(|a| v[*a] += 1);
                for a in 0..*na {
                    page.0[i * na + a] = v[a];
                    page.1[i * na + a] = (h.action_ev[a] / pot * FINE).round().clamp(-1e5, 1e5) as i32;
                }
            }
            Ok(page)
        })
        .collect::<Result<_, String>>()
        .map(Cut)
}

impl Cut {
    /// 作業中の保存用
    pub fn save(&self) -> Vec<u8> {
        let mut out = vec![];
        for (s, e) in &self.0 {
            out.extend((s.len() as u32).to_le_bytes());
            s.iter().for_each(|x| out.push(*x as u8));
            e.iter().for_each(|x| out.extend(x.to_le_bytes()));
        }
        out
    }
    pub fn load(mut d: &[u8]) -> Option<Cut> {
        let mut v = vec![];
        while !d.is_empty() {
            let n = u32::from_le_bytes(d.get(..4)?.try_into().ok()?) as usize;
            let (s, e) = (d.get(4..4 + n)?, d.get(4 + n..4 + 5 * n)?);
            v.push((s.iter().map(|x| *x as u32).collect(), e.chunks(4).map(|x| i32::from_le_bytes(x.try_into().unwrap())).collect()));
            d = &d[4 + 5 * n..];
        }
        Some(Cut(v))
    }
}

/// 1 つのファイルにまとめる。並びは flops() の順で、まだ解いていないフロップは None
pub fn pack(head: &Head, all: &[Option<Cut>]) -> Result<Vec<u8>, String> {
    let list = flops();
    if all.len() != list.len() {
        return Err("フロップの数が合いません".into());
    }
    // 出やすさを一通り学んでから、それを初めの状態として全部を書く
    let mut m = Model::new();
    let mut body = vec![];
    for round in 0..2 {
        let first = m.clone();
        body.clear();
        for (cut, (board, _)) in all.iter().zip(list) {
            let Some(cut) = cut else {
                body.push(vec![]);
                continue;
            };
            if round == 1 {
                m = first.clone();
            }
            let hands = [0, 1].map(|p: usize| expand(&head.ranges[p], board).unwrap());
            let s = [0, 1].map(|p: usize| slots(&hands[p], *board).list.iter().map(|h| class_of(h[0], h[1])).collect::<Vec<_>>());
            let t = Tree::build(&head.config, 0, [hands[0].len(), hands[1].len()])?;
            let mut w = Writer { r: Range32 { low: 0, high: u32::MAX }, out: vec![] };
            for ((_, p, na, fold, _), x) in pages(&t).iter().zip(&cut.0) {
                page(&mut w, &mut m, &s[*p], *na, *fold, &mut x.clone());
            }
            let low = w.r.low;
            w.out.extend(low.to_be_bytes());
            while w.out.last() == Some(&0) {
                w.out.pop();
            }
            body.push(w.out);
        }
        if round == 1 {
            m = first;
        }
    }
    let head = serde_json::to_vec(head).map_err(|e| e.to_string())?;
    let mut out = MAGIC.to_vec();
    out.extend((head.len() as u32).to_le_bytes());
    out.extend(head);
    m.0.iter().for_each(|x| out.extend(x.to_le_bytes()));
    let mut at = 0u32;
    for b in &body {
        out.extend(at.to_le_bytes());
        at += b.len() as u32;
    }
    out.extend(at.to_le_bytes());
    body.iter().for_each(|b| out.extend(b));
    Ok(out)
}

/// 開いたファイル
pub struct Book {
    pub head: Head,
    model: Model,
    index: Vec<u32>,
    body: &'static [u8],
}

impl Book {
    pub fn open(data: &'static [u8]) -> Option<Book> {
        let word = |at: usize| Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?));
        if data.get(..4)? != MAGIC {
            return None;
        }
        let mut at = 8 + word(4)? as usize;
        let head = serde_json::from_slice(data.get(8..at)?).ok()?;
        let model = Model(data.get(at..at + 2 * (SHARES + DIFFS))?.chunks(2).map(|x| u16::from_le_bytes([x[0], x[1]])).collect());
        at += 2 * (SHARES + DIFFS);
        let index = (0..=flops().len()).map(|i| word(at + 4 * i)).collect::<Option<Vec<u32>>>()?;
        Some(Book { head, model, index, body: data.get(at + 4 * (flops().len() + 1)..)? })
    }

    /// 同じ条件の場面か。レンジは、機種による計算のわずかな違いだけを許す
    pub(crate) fn fits(&self, hands: &[Hands; 2], cfg: &TreeConfig) -> bool {
        // 広く許すと、浅いスタックで選択肢の数が違う場面まで同じとみなしてしまう
        let close = |a: f32, b: f32| (a - b).abs() < 2e-5 * a.abs().max(1.0);
        let c = &self.head.config;
        let plain = |c: &TreeConfig| serde_json::to_string(&TreeConfig { pot: 1.0, stack: 1.0, rake: 0.0, rake_cap: 0.0, ..c.clone() }).unwrap_or_default();
        close(c.pot, cfg.pot) && close(c.stack, cfg.stack) && close(c.rake, cfg.rake) && close(c.rake_cap, cfg.rake_cap) && plain(c) == plain(cfg)
            && (0..2).all(|p| {
                let r = &self.head.ranges[p];
                let mut seen = [false; 169];
                hands[p].iter().all(|(h, w)| {
                    let k = class_of(h[0], h[1]);
                    seen[k] = true;
                    // 配られている手は、計算上ほとんど無い手でも 0.02 として残してある
                    r[k] > 0.0 && ((r[k] - w).abs() < 0.012 || *w < 0.021 && r[k] < 0.03)
                }) && (0..169).all(|k| seen[k] || r[k] < 0.03)
            })
    }

    fn read(&self, hands: [Hands; 2], board: [Card; 3], cfg: &TreeConfig) -> Option<Sheet> {
        let (key, perm) = canonical(board);
        let i = flops().binary_search_by(|x| x.0.cmp(&key)).ok()?;
        let own = [0, 1].map(|p: usize| expand(&self.head.ranges[p], &key).unwrap_or_default());
        let s = [0, 1].map(|p: usize| slots(&own[p], key));
        let kinds = [0, 1].map(|p: usize| s[p].list.iter().map(|h| class_of(h[0], h[1])).collect::<Vec<_>>());
        let tree = Tree::build(cfg, 0, [hands[0].len(), hands[1].len()]).ok()?;
        let mut m = self.model.clone();
        let mut r = Reader::new(self.body.get(self.index[i] as usize..self.index[i + 1] as usize).filter(|x| !x.is_empty())?);
        let mut nodes = HashMap::new();
        for (id, p, na, fold, _) in pages(&tree) {
            let k = s[p].list.len();
            let mut v = (vec![0u32; k * na], vec![0i32; k * na]);
            page(&mut r, &mut m, &kinds[p], na, fold, &mut v);
            let n = hands[p].len();
            let (mut share, mut ev) = (vec![0.0; n * na], vec![0.0; n * na]);
            for (h, (c, _)) in hands[p].iter().enumerate() {
                let i = *s[p].at.get(&sorted(c.map(|c| turn(c, &perm))))?;
                for a in 0..na {
                    share[a * n + h] = v.0[i * na + a] as f32 / SHARE;
                    ev[a * n + h] = v.1[i * na + a] as f32 / FINE * cfg.pot;
                }
            }
            nodes.insert(id, (share, ev));
        }
        Some(Sheet::ready(tree, &board, hands, nodes))
    }
}

/// 収めてある組み合わせ
pub fn books() -> &'static [Book] {
    static B: OnceLock<Vec<Book>> = OnceLock::new();
    B.get_or_init(|| include!("../data/flops/list.rs").iter().filter_map(|d: &&'static [u8]| Book::open(d)).collect())
}

/// 同じ条件のフロップが収めてあれば、その答えと計算誤差 (ポット比 %)
pub fn find(hands: &[Hands; 2], board: &[Card], cfg: &TreeConfig) -> Option<(Sheet, f32)> {
    let board: [Card; 3] = board.try_into().ok()?;
    let b = books().iter().find(|b| b.fits(hands, cfg))?;
    let i = flops().binary_search_by(|x| x.0.cmp(&canonical(board).0)).ok()?;
    let e = b.head.errors.get(i).map_or(b.head.accuracy[1], |x| *x as f32 / 1000.0);
    Some((b.read(hands.clone(), board, cfg)?, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_survive_packing() {
        let mut rng = crate::play::Rng::new(5);
        let kinds: Vec<usize> = (0..300).map(|i| i / 5).collect();
        for (na, fold) in [(2, false), (3, true)] {
            let mut want: Page = (vec![], vec![]);
            for i in 0..kinds.len() {
                let a = (rng.f() * 64.0) as u32;
                let b = if na == 3 { (rng.f() * (64 - a) as f32) as u32 } else { 0 };
                want.0.extend(if na == 3 { vec![63 - a.min(63) - b.min(63 - a.min(63)), a.min(63), b.min(63 - a.min(63))] } else { vec![63 - a.min(63), a.min(63)] });
                want.1.extend((0..na).map(|k| if k == 0 && fold { 0 } else { ((rng.f() - 0.5) * if i % 50 == 0 { 2e5 } else { 900.0 }) as i32 }));
            }
            let mut w = Writer { r: Range32 { low: 0, high: u32::MAX }, out: vec![] };
            let mut m = Model::new();
            (0..3).for_each(|_| page(&mut w, &mut m, &kinds, na, fold, &mut want.clone()));
            w.out.extend(w.r.low.to_be_bytes());
            let mut r = Reader::new(&w.out);
            let mut m = Model::new();
            for _ in 0..3 {
                let mut got = (vec![0; want.0.len()], vec![0; want.1.len()]);
                page(&mut r, &mut m, &kinds, na, fold, &mut got);
                assert!(got == want);
            }
        }
    }

    /// 収めて読み戻した答えが、スートを入れ替えたフロップでも、正確に解いた答えと合う
    #[test]
    fn bundled_answers_match_the_solver() {
        assert_eq!(flops().len(), 1755);
        assert_eq!(flops().iter().map(|x| x.1).sum::<u32>(), 22100);
        let top = |from: usize| (0..169).map(|c| if c >= from && c % 4 != 1 { 1.0 - (c % 5) as f32 * 0.2 } else { 0.0 }).collect::<Vec<f32>>();
        let head = Head { name: "t".into(), config: crate::play::street_tree(0, false, 5.5, 20.0, Some(1), [0.05, 3.0]), ranges: [top(60), top(80)], accuracy: [0.2, 0.3], errors: vec![] };
        let mut all: Vec<Option<Cut>> = (0..1755).map(|_| None).collect();
        let boards = ["Kh7d2h", "9s9c4d", "QcJc8c"].map(|b| parse_cards(b).unwrap());
        for b in &boards {
            let (key, _) = canonical([b[0], b[1], b[2]]);
            let hands = [0, 1].map(|p: usize| expand(&head.ranges[p], &key).unwrap());
            let mut g = Game::from_hands(hands.clone(), &key, &head.config).unwrap();
            (0..15).for_each(|_| g.step());
            let c = cut(&g, &hands, key).unwrap();
            all[flops().binary_search_by(|x| x.0.cmp(&key)).unwrap()] = Cut::load(&c.save());
        }
        let data = pack(&head, &all).unwrap();
        println!("{} バイト", data.len());
        let book = Book::open(Box::leak(data.into_boxed_slice())).unwrap();
        for b in &boards {
            // 代表ではない、元のスートのまま解いて比べる
            let hands = [0, 1].map(|p: usize| expand(&head.ranges[p], b).unwrap());
            assert!(book.fits(&hands, &head.config));
            let mut g = Game::from_hands(hands.clone(), b, &head.config).unwrap();
            (0..15).for_each(|_| g.step());
            let s = crate::solved::Solved::Sheet(book.read(hands.clone(), [b[0], b[1], b[2]], &head.config).unwrap());
            for (_, p, na, _, path) in pages(&g.tree) {
                let (x, y) = (g.query(&path).unwrap(), s.query(&path).unwrap());
                for (h, k) in x.hands[p].iter().zip(&y.hands[p]) {
                    assert_eq!(h.cards, k.cards);
                    for a in 0..na {
                        assert!((h.strategy[a] - k.strategy[a]).abs() < 0.03, "{path:?} {:?} {:?} {:?}", h.cards, h.strategy, k.strategy);
                        assert!((h.action_ev[a] - k.action_ev[a]).abs() < 0.02 + 0.002 * h.action_ev[a].abs(), "{path:?} {:?} {:?} {:?}", h.cards, h.action_ev, k.action_ev);
                    }
                }
            }
        }
        // 別の額や別のレンジでは使わない
        let hands = [0, 1].map(|p: usize| expand(&head.ranges[p], &boards[0]).unwrap());
        assert!(!book.fits(&hands, &TreeConfig { stack: 21.0, ..head.config.clone() }));
        assert!(!book.fits(&[hands[1].clone(), hands[0].clone()], &head.config));
    }
}
