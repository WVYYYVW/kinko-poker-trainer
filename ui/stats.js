import { el, store, pct, pc, STREET, GRADE, SEATS } from './common.js';
import { recordView } from './play.js';

const FORMAT = { ring: 'リング', sng: 'S&G', mtt: 'MTT' };
let filter = 'all', opened = null;

/** ハンド終了時に各判断を記録する。詳細はミスだけ直近 60 件。redo = 巻き戻して打ち直したハンド */
export function save(v, rules, hinted, redo) {
  const rows = store.get('stats', []);
  const review = store.get('review', []);
  v.records.forEach((r, i) => {
    const hint = hinted.has(`${v.hand_no}:${i}`);
    rows.push({ f: rules.format, s: r.street, g: r.grade, l: +r.loss.toFixed(3), p: +r.pot.toFixed(1), o: r.pos, h: hint, k: r.situation, ...(redo && { r: 1 }) });
    if (redo) return;
    if (['inaccuracy', 'mistake', 'blunder'].includes(r.grade)) review.unshift({ ...r, format: rules.format, time: Date.now(), grid: r.grid.map((x) => +x.toFixed(2)), range: r.range.map((x) => +x.toFixed(2)) });
  });
  store.set('stats', rows.slice(-20000));
  let n = 60;
  while (n > 5 && !store.set('review', review.slice(0, n))) n -= 10;
}

function table(title, rows, by, names) {
  const g = {};
  for (const r of rows) (g[by(r)] ||= []).push(r);
  return el('section', null, el('h2', null, title), el('table', null,
    el('tr', null, ['', '判断数', '最善・良い', '平均 EV ロス (BB)', 'ポット比'].map((x) => el('th', null, x))),
    Object.keys(names).filter((k) => g[k]).map((k) => {
      const v = g[k];
      const avg = (f) => v.reduce((s, r) => s + f(r), 0) / v.length;
      return el('tr', null, el('td', null, names[k]), el('td', null, v.length), el('td', null, pct(avg((r) => r.g === 'best' || r.g === 'good'), 0)),
        el('td', null, avg((r) => r.l).toFixed(2)), el('td', null, pct(avg((r) => r.l / Math.max(1, r.p)))));
    })));
}

export function initStats(root) {
  const all = store.get('stats', []);
  const review = store.get('review', []);
  const ok = (f) => filter === 'all' || f === filter;
  // ヒントを見た判断と、巻き戻して打ち直した判断は、実力の集計に含めない
  const rows = all.filter((r) => ok(r.f) && !r.h && !r.r);
  const hints = all.filter((r) => ok(r.f) && r.h).length;
  const redos = all.filter((r) => ok(r.f) && r.r).length;
  const list = review.filter((r) => ok(r.format));
  const kinds = { rfi: 'オープンの判断', vs_open: 'オープンに対して', vs_limp: 'リンプに対して', vs_iso: 'リンプした後のレイズに対して', vs_jam: 'オールインに対して', vs_3bet: '3ベットに対して', vs_4bet: '4ベットに対して', vs_5bet: '5ベットに対して', first: 'フロップ以降: 先にベットするか', facing: 'フロップ以降: ベットに対して' };
  root.replaceChildren(el('h1', null, '成績と復習'),
    el('div.row', null, Object.entries({ all: 'すべて', ...FORMAT }).map(([k, t]) => el('button', { 'aria-pressed': String(k === filter), onclick: () => { filter = k; opened = null; initStats(root); } }, t))),
    !all.length ? el('p.dim', null, '対戦すると、判断ごとの成績がここに集まります。') : el('div.split', { style: 'margin-top:16px' },
      el('div.panel', null,
        table('ストリート別', rows, (r) => r.s, STREET), table('場面別', rows, (r) => r.k, kinds), table('席別', rows, (r) => r.o, SEATS),
        el('p.dim', null, `${hints ? `ヒントを見た ${hints} 件は除いています。` : ''}${redos ? `巻き戻して打ち直した ${redos} 件も除いています。` : ''}判断数が少ないうちは偶然の偏りが大きいので、目安として見てください。`)),
      el('div.panel', null, el('h2', null, `復習するミス (直近 ${list.length} 件)`),
        opened ? el('div', null, el('button', { onclick: () => { opened = null; initStats(root); } }, '一覧に戻る'), recordView(opened))
          : list.length ? el('div', null, list.map((r) => el('button', { style: 'display:flex;gap:8px;width:100%;margin:4px 0;align-items:center', onclick: () => { opened = r; initStats(root); } },
            el('span.' + r.grade, null, GRADE[r.grade]), STREET[r.street], el('span', null, r.cards.map((c) => pc(c))), el('span.dim', { style: 'margin-left:auto' }, `-${r.loss.toFixed(2)}BB`))))
            : el('p.dim', null, 'まだミスの記録はありません。'))));
}
