/* ボードの読み方。自分の手が、どんな手に負けているかを、カードから数え上げて言葉にする */
import { tr, trc } from './i18n.js';
const MARK = [tr('クラブ'), tr('ダイヤ'), tr('ハート'), tr('スペード')], FACE = '23456789TJQKA';
const face = (r) => (r === 8 ? '10' : FACE[r]);

/** 5〜7 枚の強さ。大きいほど強い。上の桁が役 (8 ストレートフラッシュ … 0 役なし) */
export function rank(cards) {
  const n = Array(13).fill(0), suits = [0, 0, 0, 0];
  for (const c of cards) { n[c >> 2]++; suits[c & 3] |= 1 << (c >> 2); }
  const run = (m) => { for (let t = 12; t >= 3; t--) { const need = t === 3 ? 0b1000000001111 : 0b11111 << (t - 4); if ((m & need) === need) return t; } return -1; };
  const out = (kind, ...k) => [...k, 0, 0, 0, 0, 0].slice(0, 5).reduce((s, x) => s * 16 + x, kind);
  const bits = (m) => { const v = []; for (let r = 12; r >= 0 && v.length < 5; r--) if (m >> r & 1) v.push(r); return v; };
  const f = suits.findIndex((m) => cards.length >= 5 && m.toString(2).replaceAll('0', '').length >= 5);
  if (f >= 0 && run(suits[f]) >= 0) return out(8, run(suits[f]));
  const by = (k, not = -1) => { const v = []; for (let r = 12; r >= 0; r--) if (n[r] >= k && r !== not) v.push(r); return v; };
  const four = by(4)[0], three = by(3), all = by(1);
  if (four !== undefined) return out(7, four, all.find((r) => r !== four));
  if (three.length) { const p = by(2, three[0])[0]; if (p !== undefined) return out(6, three[0], p); }
  if (f >= 0) return out(5, ...bits(suits[f]));
  const s = run(n.reduce((m, x, r) => (x ? m | 1 << r : m), 0));
  if (s >= 0) return out(4, s);
  if (three.length) return out(3, three[0], ...all.filter((r) => r !== three[0]).slice(0, 2));
  const two = by(2);
  if (two.length > 1) return out(2, two[0], two[1], all.find((r) => r !== two[0] && r !== two[1]));
  if (two.length) return out(1, two[0], ...all.filter((r) => r !== two[0]).slice(0, 3));
  return out(0, ...all.slice(0, 5));
}
const kindOf = (v) => Math.floor(v / 16 ** 5);

/** 自分の手に勝つ手の中で、ボードを見れば気づける物を、わかりやすい順に最大 2 つ。
    shares = 相手の手の内訳 [[名前, 割合]]。実際にほとんど持っていない種類は書かない */
export function danger(cards, board, shares = null) {
  if (board.length < 3) return [];
  const mine = rank([...cards, ...board]), me = kindOf(mine), used = new Set([...cards, ...board]), out = [];
  const has = (...names) => !shares || shares.filter(([n]) => names.some((x) => n.includes(x))).reduce((s, q) => s + q[1], 0) >= 0.1;
  const beats = (...own) => own.every((c) => !used.has(c)) && rank([...own, ...board]) > mine;
  const free = []; for (let c = 0; c < 52; c++) if (!used.has(c)) free.push(c);
  const win = [0, 0, 0, 0, 0, 0, 0, 0, 0]; // 役ごとの、自分に勝つ組の数
  for (let i = 0; i < free.length; i++) for (let j = 0; j < i; j++) { const v = rank([free[i], free[j], ...board]); if (v > mine) win[kindOf(v)]++; }

  const s = [0, 1, 2, 3].find((q) => board.filter((c) => (c & 3) === q).length >= 3);
  if (s !== undefined && win[5] && has('フラッシュ')) {
    const k = board.filter((c) => (c & 3) === s).length;
    if (me === 5) out.push(tr`同じフラッシュでも、もっと高い${MARK[s]}を持つ相手には負けています`);
    else out.push(k >= 4 ? tr`ボードに${MARK[s]}が ${k} 枚あるので、${MARK[s]}を 1 枚持っている相手はフラッシュです` : tr`ボードに${MARK[s]}が 3 枚あるので、${MARK[s]}を 2 枚持っている相手はフラッシュです`);
  }
  if (me <= 4 && win[4] && has('ストレート')) {
    // その 1 枚だけでストレートになる数字。札の種類によらず成り立つ時だけ数える
    const kinds = [...Array(13).keys()], own = (r) => free.filter((c) => c >> 2 === r);
    const solo = kinds.filter((r) => own(r).length && own(r).every((c) => kindOf(rank([c, ...board])) >= 4 && rank([c, ...board]) > mine));
    if (solo.length) out.push(tr`ボードの並びから、${solo.reverse().map(face).join(tr(' か '))} を 1 枚持っている相手は${me === 4 ? tr('もっと高い') : ''}ストレートです`);
    else {
      const duo = kinds.flatMap((a) => kinds.filter((b) => b < a).map((b) => [a, b])).filter(([a, b]) => own(a).some((c) => own(b).some((d) => c % 4 !== d % 4 && kindOf(rank([c, d, ...board])) === 4 && beats(c, d))));
      if (duo.length && duo.length <= 3) out.push(tr`ボードの並びから、${duo.reverse().slice(0, 2).map(([a, b]) => tr`${face(a)} と ${face(b)}`).join(trc('、', 'どれか'))} を持っている相手は${me === 4 ? tr('もっと高い') : ''}ストレートです`);
    }
  }
  const pair = [...new Set(board.map((c) => c >> 2))].filter((r) => board.filter((c) => c >> 2 === r).length === 2).sort((a, b) => b - a)[0];
  if (pair !== undefined && me < 6 && out.length < 2) {
    if (me < 3 && win[3] && has('トリップス')) out.push(tr`ボードに ${face(pair)} が 2 枚あるので、${face(pair)} を 1 枚持っている相手はスリーカードです`);
    else if (me >= 3 && win[6] && has('フルハウス')) out.push(tr`ボードに ${face(pair)} が 2 枚あるので、フルハウスになっている相手には負けています`);
  }
  // 1 つのペアしかない時は、それより高い札がボードにあるか
  if (me === 1 && !out.length && win[1]) {
    const p = Math.floor(mine / 16 ** 4) % 16, over = [...new Set(board.map((c) => c >> 2))].filter((r) => r > p).sort((a, b) => b - a);
    if (over.length && has('トップペア', 'それ以外のペア')) out.push(tr`${face(p)} のペアは、ボードの ${over.map(face).join(trc('・', '並び'))} より低いので、${over.length > 1 ? tr('そのどれか') : tr('それ')}を 1 枚持っている相手に負けています`);
  }
  return out.slice(0, 2);
}
