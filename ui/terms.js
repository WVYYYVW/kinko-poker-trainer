import { tr, show, formsOf } from './i18n.js';
import { el, pc } from './common.js';
import { GROUPS, TERMS } from './glossary.js';

const index = new Map();
for (const t of TERMS) if (!t.only) for (const n of [t.n, ...t.a, ...formsOf(t.n)]) index.set(n.toLowerCase(), t);
// 長い語を優先。英字の語は、別の単語の一部には反応させない。訳の terms の「*」は、用語を含む別の言葉で、点線を付けずに読み飛ばす
const words = [...index.keys(), ...formsOf('*')].sort((a, b) => b.length - a.length).map((w) => (/^[a-z]/.test(w) ? `(?<![A-Za-z0-9.])${w}(?![A-Za-z])` : w));
const RE = new RegExp(words.join('|'), 'gi'), HAND = '(?<![A-Za-z0-9])[AKQJT2-9]{2}[so](?![A-Za-z])', BOTH = new RegExp(`${HAND}|${words.join('|')}`, 'gi');

/** 文中の用語を、押すと説明が出るボタンにする (同じ語は最初の 1 回だけ)。hands = 「98s」のような手の書き方にも付ける */
export function withTerms(from, hands) {
  const text = show(from), out = [], seen = new Set();
  let at = 0;
  for (const m of text.matchAll(hands ? BOTH : RE)) {
    const t = index.get(m[0].toLowerCase()) ?? index.get(tr('ハンドの書き方').toLowerCase());
    if (seen.has(t) || (!index.has(m[0].toLowerCase()) && !/^[AKQJT2-9]{2}[so]$/.test(m[0]))) continue;
    seen.add(t);
    const open = (e) => { e.preventDefault(); e.stopPropagation(); tip(e.currentTarget, t); };
    out.push(text.slice(at, m.index), el('span.term', { role: 'button', tabindex: 0, onclick: open, onkeydown: (e) => { if (e.key === 'Enter' || e.key === ' ') open(e); } }, m[0]));
    at = m.index + m[0].length;
  }
  out.push(text.slice(at));
  return out;
}

const c = (s) => s.split(' ').map((x) => '23456789TJQKA'.indexOf(x[0]) * 4 + 'cdhs'.indexOf(x[1]));
/** [As] のような書き方をカードの絵にする */
const rich = (text) => text.split(/\[([2-9TJQKA][cdhs])\]/).map((x, i) => (i % 2 ? pc(c(x)[0]) : x));

let from = null;
function tip(b, t) {
  const box = document.getElementById('tip');
  if (from === b) return close();
  from = b;
  box.replaceChildren(el('b', null, t.n), el('p', null, rich(t.say)), el('p', null, el('small', null, tr('例')), rich(t.ex[0])),
    el('button', { onclick: () => { close(); document.dispatchEvent(new CustomEvent('goto', { detail: 'terms' })); find(t); } }, tr('もっと詳しく')));
  box.hidden = false;
  const r = b.getBoundingClientRect(), h = box.offsetHeight;
  box.style.left = Math.max(8, Math.min(r.left, innerWidth - 376)) + 'px';
  box.style.top = (r.bottom + h + 12 > innerHeight ? Math.max(8, r.top - h - 6) : r.bottom + 6) + 'px';
}
const close = () => { from = null; document.getElementById('tip').hidden = true; };
document.addEventListener('click', (e) => { if (!e.target.closest('#tip')) close(); });
document.addEventListener('keydown', (e) => { if (e.key === 'Escape') close(); });
document.addEventListener('scroll', close, true);

const HANDS = [[tr('ストレートフラッシュ'), '9h 8h 7h 6h 5h', tr('同じスートで数字が 5 つ続く')], [tr('フォーカード'), 'Qs Qh Qd Qc 7s', tr('同じ数字が 4 枚')], [tr('フルハウス'), 'Ks Kh Kd 4c 4s', tr('同じ数字 3 枚と 2 枚')], [tr('フラッシュ'), 'As Js 8s 6s 3s', tr('同じスートが 5 枚')],
  [tr('ストレート'), 'Ts 9d 8h 7c 6s', tr('数字が 5 つ続く')], [tr('スリーカード'), '8s 8h 8d Kc 2s', tr('同じ数字が 3 枚')], [tr('ツーペア'), 'As Ah 7d 7c Ks', tr('ペアが 2 組')], [tr('ワンペア'), 'Js Jh 9d 5c 2s', tr('同じ数字が 2 枚')], [tr('ハイカード'), 'As Qh 9d 6c 3s', tr('役がない時は高い数字で比べる')]];
const POS = [['UTG', tr('最初に行動する。後ろに人が多いので、強いハンドだけで参加します')], ['HJ / CO', tr('後ろの人が減るにつれ、参加できるハンドが増えます')], ['BTN', tr('フロップ以降で最後に行動できる、一番有利な席です')], ['SB', tr('0.5BB を強制的に払う席。フロップ以降は先に行動するので不利です')], ['BB', tr('1BB を強制的に払う席。安くコールできるので、守るハンドは広くなります')]];
const FLOW = [[tr('プリフロップ'), tr('2 枚ずつ配られ、参加するかを決める')], [tr('フロップ'), tr('場に 3 枚開く')], [tr('ターン'), tr('4 枚目が開く')], [tr('リバー'), tr('5 枚目が開く。最後のベット')], [tr('ショーダウン'), tr('自分の 2 枚と場の 5 枚から、一番強い 5 枚で勝負')]];

const entry = (t) => el('article.panel.word', null, el('h3', null, t.n, t.a.length > 0 && el('small', null, t.a.join(tr('、')))), el('p', null, rich(t.say)),
  [[tr('例'), ...t.ex], [tr('使いどころ'), t.use], t.miss && [tr('注意'), t.miss]].filter(Boolean).map(([k, ...v]) => el('div', null, el('small', null, k), el('div', null, v.map((x) => el('p', null, rich(x)))))));

/** 用語ページを開いて、その語まで進む */
let find = () => {};

export function initTerms(root) {
  const list = el('div'), basics = el('div'), box = el('input', { type: 'search', placeholder: tr('用語を検索'), 'aria-label': tr('用語を検索'), style: 'width:320px', oninput: (e) => draw(e.target.value) });
  const draw = (q) => {
    const k = q.trim().toLowerCase();
    const hit = TERMS.filter((t) => !k || [t.n, ...t.a, t.say, ...t.ex, t.use, t.miss || ''].some((x) => x.toLowerCase().includes(k)))
      // 名前に含むものを先に出す
      .sort((a, b) => (k ? [b, a].map((t) => [t.n, ...t.a].some((x) => x.toLowerCase().includes(k))).reduce((x, y) => x - y) : 0));
    list.replaceChildren(...(k ? [[tr('見つかった用語'), hit]] : GROUPS.map((g) => [g, hit.filter((t) => t.g === g)])).filter(([, v]) => v.length).map(([g, v]) =>
      el('section', null, el('h2', { style: 'margin-top:26px' }, g), el('div.words', null, v.map(entry)))));
    basics.hidden = !!k; // 探している間は、結果が画面の外に出ないよう基本の表をしまう
    if (!hit.length) list.append(el('p.dim', null, tr('見つかりませんでした。別の言葉で試してください。')));
  };
  find = (t) => {
    box.value = ''; draw('');
    const e = [...list.querySelectorAll('.word')].find((x) => x.querySelector('h3').firstChild.textContent === t.n);
    e?.scrollIntoView({ block: 'center' });
    e?.classList.add('found');
  };
  const rows = (v) => el('dl', null, v.map(([a, b]) => el('div', null, el('dt', null, a), el('dd', null, b))));
  basics.append(el('div.cols', { style: 'margin-top:28px' },
      el('section', null, el('h2', null, tr('ハンドの流れ')), rows(FLOW)),
      el('section', null, el('h2', null, tr('席の名前')), rows(POS))),
    el('h2', { style: 'margin-top:28px' }, tr('役の強さ (上ほど強い)')),
    el('table', { style: 'max-width:720px' }, HANDS.map(([n, h, d]) => el('tr', null, el('td', null, el('b', null, n)), el('td', { style: 'text-align:left' }, c(h).map((x) => pc(x))), el('td', { style: 'text-align:left' }, d)))));
  root.replaceChildren(el('h1', null, tr('用語と基本')),
    el('p', null, tr('本文の点線が付いた言葉は、押すと短い説明が出ます。ここではすべての用語を、具体例つきでまとめています。')),
    box, basics, list);
  draw('');
}
