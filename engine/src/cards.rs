//! カード表現と役判定。カード = rank * 4 + suit (rank: 0=2 .. 12=A)。

pub type Card = u8;

const RANKS: &[u8; 13] = b"23456789TJQKA";
const SUITS: &[u8; 4] = b"cdhs";

pub fn parse_card(s: &str) -> Option<Card> {
    let b = s.as_bytes();
    if b.len() != 2 {
        return None;
    }
    let r = RANKS.iter().position(|&x| x == b[0].to_ascii_uppercase())?;
    let s = SUITS.iter().position(|&x| x == b[1].to_ascii_lowercase())?;
    Some((r * 4 + s) as Card)
}

pub fn parse_cards(s: &str) -> Option<Vec<Card>> {
    let t: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    if !t.is_ascii() || t.len() % 2 != 0 {
        return None;
    }
    (0..t.len() / 2).map(|i| parse_card(&t[i * 2..i * 2 + 2])).collect()
}

pub fn card_str(c: Card) -> String {
    format!("{}{}", RANKS[(c / 4) as usize] as char, SUITS[(c % 4) as usize] as char)
}

/// 13x13 表の番号。行 = 上から A..2、対角より右上がスーテッド。
pub fn class_of(a: Card, b: Card) -> usize {
    let (hi, lo) = if a / 4 >= b / 4 { (a, b) } else { (b, a) };
    let (x, y) = (12 - (hi / 4) as usize, 12 - (lo / 4) as usize);
    if a % 4 == b % 4 {
        x * 13 + y
    } else {
        y * 13 + x
    }
}

pub fn class_name(c: usize) -> String {
    let (r, k) = (c / 13, c % 13);
    let ch = |i: usize| RANKS[12 - i] as char;
    if r == k {
        format!("{}{}", ch(r), ch(r))
    } else if r < k {
        format!("{}{}s", ch(r), ch(k))
    } else {
        format!("{}{}o", ch(k), ch(r))
    }
}

pub fn class_combos(c: usize) -> f32 {
    let (r, k) = (c / 13, c % 13);
    if r == k {
        6.0
    } else if r < k {
        4.0
    } else {
        12.0
    }
}

#[inline]
fn top(m: u32) -> u32 {
    31 - m.leading_zeros()
}

/// 上位 n ビットだけ残す
#[inline]
fn keep_top(mut m: u32, n: u32) -> u32 {
    while m.count_ones() > n {
        m &= m - 1;
    }
    m
}

/// ストレートの最高位 (なければ 0)。5 ハイは rank 3。
#[inline]
fn straight(m: u32) -> u32 {
    let x = (m << 1) | (m >> 12 & 1);
    let s = x & (x >> 1) & (x >> 2) & (x >> 3) & (x >> 4);
    if s == 0 {
        0
    } else {
        top(s) + 3
    }
}

/// evaluate の値から役の名前
pub fn hand_name(v: u32) -> &'static str {
    ["ハイカード", "ワンペア", "ツーペア", "スリーカード", "ストレート", "フラッシュ", "フルハウス", "フォーカード", "ストレートフラッシュ"][(v >> 26) as usize]
}

/// 5〜7 枚でできる最も強い役の値と、その 5 枚
fn best_five(cards: &[Card]) -> (u32, Vec<Card>) {
    let mut best = (0, 0u32);
    for m in 0u32..1 << cards.len() {
        if m.count_ones() == 5 {
            let v = evaluate((0..cards.len()).filter(|i| m >> i & 1 == 1).fold(0u64, |x, i| x | 1 << cards[i]));
            if v > best.0 || best.1 == 0 {
                best = (v, m);
            }
        }
    }
    (best.0, (0..cards.len()).filter(|i| best.1 >> i & 1 == 1).map(|i| cards[i]).collect())
}

/// 同じ名前の役どうしで勝負がついた時に、何の差で決まったか。win と lose は 7 枚ずつ
pub fn decider(win: &[Card], lose: &[Card]) -> Option<String> {
    let ((v, a), (w, b)) = (best_five(win), best_five(lose));
    let kind = v >> 26;
    if v == w || kind != w >> 26 {
        return None;
    }
    let mark = |r: u8| ["2", "3", "4", "5", "6", "7", "8", "9", "10", "J", "Q", "K", "A"][r as usize];
    // (枚数, 数字) を、比べる順に並べる
    let parts = |five: &[Card]| {
        let mut n = [0u8; 13];
        five.iter().for_each(|c| n[(c / 4) as usize] += 1);
        let mut p: Vec<(u8, u8)> = (0..13u8).filter(|&r| n[r as usize] > 0).map(|r| (n[r as usize], r)).collect();
        p.sort_by(|x, y| y.cmp(x));
        // A を 1 として使うストレートは、5 が一番上
        if matches!(kind, 4 | 8) && p[0].1 == 12 && p[1].1 == 3 {
            p.rotate_left(1);
        }
        p
    };
    let (n, x, y) = parts(&a).into_iter().zip(parts(&b)).find(|(x, y)| x.1 != y.1).map(|(x, y)| (x.0, mark(x.1), mark(y.1)))?;
    Some(match (kind, n) {
        (4 | 8, _) => format!("一番上の数字が {x} で、{y} より高い"),
        (_, 1) if kind == 5 || kind == 0 => format!("高い札から比べて、{x} が {y} より強い"),
        (_, 1) => format!("残りの札 (キッカー) の {x} が、{y} より強い"),
        (_, 2) => format!("{x} のペアが、{y} のペアより強い"),
        _ => format!("{x} が {n} 枚で、{y} の {n} 枚より強い"),
    })
}

/// 5〜7 枚でできる最も強い役と、その役を作っているカード (キッカーは除く)
pub fn made(cards: &[Card]) -> (u32, Vec<Card>) {
    let best = best_five(cards);
    let five = best.1;
    let top = five.iter().map(|c| c / 4).max();
    let core = five
        .iter()
        .copied()
        .filter(|c| match best.0 >> 26 {
            0 => Some(c / 4) == top,
            1 | 2 | 3 | 7 => five.iter().filter(|d| *d / 4 == c / 4).count() > 1,
            _ => true,
        })
        .collect();
    (best.0, core)
}

/// 今の役の呼び名。ボードだけでできているペアと、まだ完成していないフラッシュ・ストレートも書く
pub fn describe(hole: [Card; 2], board: &[Card]) -> String {
    let all = [&hole[..], board].concat();
    let (v, core) = made(&all);
    let mut name = if v >> 26 == 1 && !core.iter().any(|c| hole.contains(c)) { "ボードのペア".to_string() } else { hand_name(v).to_string() };
    if board.len() < 3 || board.len() > 4 || v >> 26 >= 5 {
        return name;
    }
    for s in 0..4 {
        if all.iter().filter(|c| *c % 4 == s).count() == 4 && hole.iter().any(|c| c % 4 == s) {
            // ボードに無い一番高いカードを自分が持っていれば、完成した時に一番強い
            let top = (0..13).rev().map(|r| r * 4 + s).find(|c| !board.contains(c));
            name += if top.is_some_and(|c| hole.contains(&c)) { " + ナッツフラッシュドロー" } else { " + フラッシュドロー" };
        }
    }
    if v >> 26 < 4 {
        let straight = |c: &[Card], r: u8| {
            // スートをずらして、フラッシュと数えられないようにする
            let m = c.iter().map(|x| x / 4).chain([r]).fold([0u8; 13], |mut a, x| { a[x as usize] = 1; a });
            let run = |hi: i32| (0..5).all(|k| m[((hi - k + 13) % 13) as usize] == 1);
            (3..13).rev().find(|&hi| run(hi))
        };
        let outs = (0..13u8).filter(|&r| !all.iter().any(|c| c / 4 == r) && straight(&all, r).is_some_and(|hi| straight(board, r) != Some(hi))).count();
        name += match outs {
            0 => "",
            1 => " + ガットショット",
            _ => " + ストレートドロー",
        };
    }
    name
}

/// 残りのボードをすべて調べた、a の b に対する勝率 (引き分けは半分)
pub fn share(board: &[Card], a: [Card; 2], b: [Card; 2]) -> f32 {
    win_shares(board, &[a, b])[0]
}

/// 残りのボードをすべて調べた、それぞれが一番強い手になる割合。引き分けは人数で分ける (6 人まで)
pub fn win_shares(board: &[Card], hands: &[[Card; 2]]) -> Vec<f32> {
    use rayon::prelude::*;
    const ONE: u64 = 60; // 1〜6 のどれでも割り切れる
    let mask = |c: &[Card]| c.iter().fold(0u64, |m, &x| m | 1 << x);
    let bd = mask(board);
    let held: Vec<u64> = hands.iter().map(|h| mask(h)).collect();
    let used = held.iter().fold(bd, |m, h| m | h);
    let free: Vec<u64> = (0..52).map(|c| 1u64 << c).filter(|c| used & c == 0).collect();
    fn go(free: &[u64], need: usize, bd: u64, held: &[u64], won: &mut [u64; 6]) {
        if need == 0 {
            let mut v = [0; 6];
            for (v, h) in v.iter_mut().zip(held) {
                *v = evaluate(bd | h);
            }
            let v = &v[..held.len()];
            let best = v.iter().copied().max().unwrap_or(0);
            let each = ONE / v.iter().filter(|x| **x == best).count().max(1) as u64;
            for (w, x) in won.iter_mut().zip(v) {
                *w += if *x == best { each } else { 0 };
            }
            return;
        }
        for i in 0..free.len() {
            go(&free[i + 1..], need - 1, bd | free[i], held, won);
        }
    }
    let need = 5 - board.len().min(5);
    let won = if need < 2 {
        let mut w = [0; 6];
        go(&free, need, bd, &held, &mut w);
        w
    } else {
        let part = |i: usize| {
            let mut w = [0; 6];
            go(&free[i + 1..], need - 1, bd | free[i], &held, &mut w);
            w
        };
        (0..free.len()).into_par_iter().map(part).reduce(|| [0; 6], |a, b| std::array::from_fn(|i| a[i] + b[i]))
    };
    let all = won.iter().sum::<u64>().max(1) as f64;
    won[..held.len()].iter().map(|w| (*w as f64 / all) as f32).collect()
}

/// 5〜7 枚の役の強さ。大きいほど強く、同値は引き分け。
pub fn evaluate(mask: u64) -> u32 {
    let mut s = [0u32; 4];
    let mut m = mask;
    while m != 0 {
        let c = m.trailing_zeros();
        s[(c & 3) as usize] |= 1 << (c >> 2);
        m &= m - 1;
    }
    let all = s[0] | s[1] | s[2] | s[3];
    let flush = s.iter().copied().find(|x| x.count_ones() >= 5).unwrap_or(0);
    if flush != 0 {
        let st = straight(flush);
        if st != 0 {
            return 8 << 26 | st;
        }
    }
    let (o01, a01, o23, a23) = (s[0] | s[1], s[0] & s[1], s[2] | s[3], s[2] & s[3]);
    let quads = a01 & a23;
    let trips = (a01 & o23) | (a23 & o01);
    let pairs = a01 | a23 | (o01 & o23);
    if quads != 0 {
        let q = top(quads);
        return 7 << 26 | q << 13 | keep_top(all & !(1 << q), 1);
    }
    if trips != 0 {
        let t = top(trips);
        let rest = pairs & !(1 << t);
        if rest != 0 {
            return 6 << 26 | t << 13 | top(rest);
        }
    }
    if flush != 0 {
        return 5 << 26 | keep_top(flush, 5);
    }
    let st = straight(all);
    if st != 0 {
        return 4 << 26 | st;
    }
    if trips != 0 {
        let t = top(trips);
        return 3 << 26 | t << 13 | keep_top(all & !(1 << t), 2);
    }
    if pairs != 0 {
        if pairs.count_ones() >= 2 {
            let p = keep_top(pairs, 2);
            return 2 << 26 | p << 13 | keep_top(all & !p, 1);
        }
        return 1 << 26 | pairs << 13 | keep_top(all & !pairs, 3);
    }
    keep_top(all, 5)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(s: &str) -> u32 {
        evaluate(parse_cards(s).unwrap().iter().fold(0, |m, &c| m | 1u64 << c))
    }

    #[test]
    fn deciders_name_the_difference() {
        let c = |s: &str| parse_cards(s).unwrap();
        let why = |a: &str, b: &str, board: &str| decider(&c(&format!("{a}{board}")), &c(&format!("{b}{board}")));
        assert_eq!(why("AhKd", "7s7c", "2c5d9hJsAc"), Some("A のペアが、7 のペアより強い".into()));
        assert_eq!(why("AhKd", "AsQc", "2c5d9hJsAc"), Some("残りの札 (キッカー) の K が、Q より強い".into()));
        assert_eq!(why("7h7d", "2s2c", "2d7cAcAdKs"), Some("7 が 3 枚で、2 の 3 枚より強い".into()));
        assert_eq!(why("6h7d", "As2c", "3c4d5hKsKc"), Some("一番上の数字が 7 で、5 より高い".into()));
        assert_eq!(why("KhQh", "Jh9h", "2h5h8hAsAc"), Some("高い札から比べて、K が J より強い".into()));
        assert_eq!(why("AhKd", "AsKc", "2c5d9hJsQc"), None);
        assert_eq!(why("AhAd", "KsQc", "2c5d9hJsAc"), None);
    }

    #[test]
    fn five_card_frequencies_match_known_counts() {
        let mut n = [0u64; 9];
        for a in 0..52u64 {
            for b in 0..a {
                for c in 0..b {
                    for d in 0..c {
                        for e in 0..d {
                            n[(evaluate(1 << a | 1 << b | 1 << c | 1 << d | 1 << e) >> 26) as usize] += 1;
                        }
                    }
                }
            }
        }
        assert_eq!(n, [1302540, 1098240, 123552, 54912, 10200, 5108, 3744, 624, 40]);
    }

    /// 7 枚の判定が「5 枚の全組合せの最大」と一致すること
    #[test]
    fn seven_card_equals_best_five() {
        let mut x = 88172645463325252u64;
        for _ in 0..300_000 {
            let mut cards = vec![];
            while cards.len() < 7 {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                let c = (x >> 20) % 52;
                if !cards.contains(&c) {
                    cards.push(c);
                }
            }
            let full = cards.iter().fold(0u64, |m, &c| m | 1 << c);
            let mut best = 0;
            for i in 0..7 {
                for j in 0..i {
                    best = best.max(evaluate(full & !(1 << cards[i]) & !(1 << cards[j])));
                }
            }
            assert_eq!(evaluate(full), best);
        }
    }

    #[test]
    fn ordering_and_classes() {
        assert!(ev("Ah2c3d4s5h") < ev("2c3d4s5h6h"));
        assert!(ev("AhAdKcKd2s3s4h") > ev("AhAdQcQdKs3s4h"));
        assert_eq!(ev("AhKdQcJsTh2c3c"), ev("AsKcQhJdTd2d3h"));
        assert_eq!(class_name(class_of(parse_card("As").unwrap(), parse_card("Ks").unwrap())), "AKs");
        assert_eq!(class_name(class_of(parse_card("2s").unwrap(), parse_card("7d").unwrap())), "72o");
        assert_eq!(class_name(168), "22");
    }

    #[test]
    fn made_hands_and_all_in_shares() {
        let c = |s: &str| parse_cards(s).unwrap();
        let check = |s: &str, name: &str, core: &str| {
            let (v, mut k) = made(&c(s));
            let mut e = c(core);
            k.sort_unstable();
            e.sort_unstable();
            assert_eq!((hand_name(v), k), (name, e), "{s}");
        };
        check("6s9cKs9h5s", "ワンペア", "9c9h");
        check("AhKd7c5s2h", "ハイカード", "Ah");
        check("QcQsJhJdJc2s3s", "フルハウス", "QcQsJhJdJc");
        check("AhKhQh7h2hJcTd", "フラッシュ", "AhKhQh7h2h");
        let two = |s: &str| <[Card; 2]>::try_from(c(s)).unwrap();
        for (h, b, name) in [
            ("Ac4c", "Kc7c2d", "ハイカード + ナッツフラッシュドロー"),
            ("Qc4c", "Kc7c2d", "ハイカード + フラッシュドロー"),
            ("QcJd", "Tc9h2d", "ハイカード + ストレートドロー"),
            ("Ah5d", "3c4h9d", "ハイカード + ガットショット"),
            ("AhKd", "7c7d2s", "ボードのペア"),
            ("7hKd", "7c8d2s", "ワンペア"),
            ("AhKd", "QcJdTs", "ストレート"),
            ("2h2d", "9cTdJsQh", "ワンペア"),
            ("AcAd", "Kc7c2c9d", "ワンペア + ナッツフラッシュドロー"),
            ("Ac4c", "Kc7c2d9s3h", "ハイカード"),
        ] {
            assert_eq!(describe(two(h), &c(b)), name, "{h} {b}");
        }
        // AA 対 KK (スートの重なりなし) は約 81〜82%
        let e = share(&[], two("AhAd"), two("KcKs"));
        assert!((0.80..0.83).contains(&e), "{e}");
        assert!((e + share(&[], two("KcKs"), two("AhAd")) - 1.0).abs() < 1e-5);
        // フラッシュになる 9 枚のうち、2h と 3h は相手がフルハウスになるので 7 枚 / 44 枚
        assert!((share(&c("Ah7h2c3s"), two("KhQh"), two("AcAs")) - 7.0 / 44.0).abs() < 1e-6);
        assert_eq!(share(&c("Ah7h2c3s9d"), two("KhQh"), two("AcAs")), 0.0);
        // 3 人以上でも、合計は 1 で、並べる順番によらない
        let three = [two("AhAd"), two("KcKs"), two("7h6h")];
        let e = win_shares(&[], &three);
        assert!((e.iter().sum::<f32>() - 1.0).abs() < 1e-5 && e[0] > e[2] && e[2] > e[1], "{e:?}");
        let r = win_shares(&[], &[three[2], three[0], three[1]]);
        assert!((r[0] - e[2]).abs() < 1e-6 && (r[1] - e[0]).abs() < 1e-6);
        // ターンまで開いた後は、残り 42 枚を数えれば分かる。7-6 は 9 と 4 の 8 枚、A-A は A の 2 枚で勝つ
        let e = win_shares(&c("Kh8s5d2c"), &three);
        assert!((e[2] - 8.0 / 42.0).abs() < 1e-6 && (e[0] - 2.0 / 42.0).abs() < 1e-6, "{e:?}");
        // ボードが一番強い手なら、残っている全員で分ける
        assert!(win_shares(&c("AsKsQsJsTs"), &[two("2c2d"), two("3c3d"), two("4c4d")]).iter().all(|x| (x - 1.0 / 3.0).abs() < 1e-6));
    }
}
