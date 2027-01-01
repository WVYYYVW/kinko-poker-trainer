import { tr } from './i18n.js';
import { two, invoke, el, SEATS, combos, className, actionLabel, pct, num, store, fail } from './common.js';
import { preflopDrill, reach } from './predrill.js';
import { paintQuiz } from './paint.js';
import { explorer } from './study.js';
import { withTerms } from './terms.js';
import { tableRules } from './play.js';

const KIND = { rfi: tr('最初に参加する'), vs_open: tr('オープンされた'), vs_limp: tr('リンプされた'), vs_iso: tr('リンプにレイズされた'), vs_jam: tr('オールインされた'), vs_3bet: tr('3ベットされた'), vs_4bet: tr('4ベットされた'), vs_5bet: tr('5ベットされた') };
let cfg = { players: 6, stack: 100, ante: 0, open: 2.5, open_sb: 3, raise: 0, rake: 0.05, rake_cap: 3 };
let data = null, kind = 'rfi', pair = '', hand = 0, root;

/** 直近に計算した表 (ソルバーのレンジ読み込みで使う) */
export async function charts() {
  if (!data) data = await invoke('preflop_solve', { config: cfg });
  return data;
}

export async function initPreflop(r) {
  root = r;
  root.replaceChildren(el('h1', null, tr('プリフロップ表')), el('p.dim', null, tr('計算しています…')));
  try { await charts(); render(); } catch (e) { fail(e); }
}

/** 今の対戦の条件を、この表の形に直す。席ごとに違うスタックは使わず、開始時の深さで計算する */
function fromTable() {
  const r = tableRules();
  if (!r) return;
  const n = Math.min(6, r.seats || r.players);
  cfg = { players: n, stack: r.stack, ante: r.ante, bb_ante: !!r.bb_ante, open: r.open, open_sb: r.open === 1 ? 1 : Math.min(5, r.open + 0.5), raise: r.open === 1 ? r.raise || 0 : 0, rake: r.format === 'ring' ? r.rake : 0, rake_cap: r.rake_cap };
  solve();
}
let solving = false;
async function solve() {
  solving = true; render();
  try { data = await invoke('preflop_solve', { config: cfg }); } catch (e) { fail(e); }
  solving = false; render();
}

/** 全体の割合を 1 文で読む */
function reading(c, totals, w) {
  const all = w.reduce((s, x, i) => s + x * combos(i), 0), part = c.actions.map((_, a) => c.freq.slice(a * 169, a * 169 + 169).reduce((s, x, i) => s + x * w[i] * combos(i), 0) / all);
  const out = part[c.actions.indexOf('fold')] || 0;
  if (c.kind === 'rfi') return tr`${SEATS[c.seat]} は、配られたハンドの ${pct(1 - out, 0)} で参加します。${c.seat < 3 ? tr('後ろに残る人が多い席ほど、参加するハンドを絞ります。') : ''}`;
  return tr`ここまで来たハンドのうち、降りるのは ${pct(out, 0)}、続けるのは ${pct(1 - out, 0)} です。`;
}

function render() {
  const f = (label, key, props = {}, k = 1) => el('label', null, el('span', null, withTerms(label)), el('input', { type: 'number', value: +(cfg[key] * k).toFixed(3), ...props, onchange: (e) => { cfg[key] = e.target.value / k; } }));
  const go = el('button.main', { disabled: solving, onclick: solve }, solving ? tr('計算中…') : tr('この条件で計算'));
  const kinds = Object.keys(KIND).filter((k) => data.charts.some((c) => c.kind === k));
  if (!kinds.includes(kind)) kind = kinds[0];
  const list = data.charts.filter((c) => c.kind === kind);
  const id = (c) => `${c.seat}-${c.versus}`;
  const c = list.find((x) => id(x) === pair) || list[0];
  pair = id(c);
  const n = c.actions.length, d = data.config;
  const totals = c.actions.map((_, a) => { let s = 0; for (let i = 0; i < 169; i++) s += c.freq[a * 169 + i] * combos(i); return s / 1326; });
  const evs = c.actions.map((_, a) => c.ev[a * 169 + hand]), best = Math.max(...evs), near = [...evs].sort((a, b) => b - a), w = reach(data.charts, c);
  root.replaceChildren(el('div.row', { style: 'justify-content:space-between' }, el('h1', { style: 'margin:0' }, tr('プリフロップ表')), el('div.row', null, el('button', { onclick: () => paintQuiz(root, data, render) }, tr('レンジを塗って確かめる')), el('button.main', { onclick: () => preflopDrill(root, data, KIND, render) }, tr('この表で練習する')))),
    el('p.dim', null, tr`${d.players} 人、${num(d.stack)}BB${d.ante > 0 ? tr`、アンティ ${num(d.ante)}BB${d.bb_ante ? tr(' (BB の席だけ)') : ''}` : ''}、${d.open === 1 ? tr`リンプ${d.raise > 0 ? tr`か ${num(d.raise)}BB のレイズ` : ''}` : tr`オープン ${num(d.open)}BB`}、レーキ ${pct(d.rake)} の表です。`),
    el('details.fold', { open: solving || conditions, ontoggle: (e) => { conditions = e.target.open; } }, el('summary', null, tr('条件を変えて計算する')), el('div.inner', null,
      el('div.form', { style: 'grid-template-columns:repeat(auto-fill,minmax(130px,1fr))' }, f(tr('人数'), 'players', { min: 2, max: 6 }), f(tr('スタック (BB)'), 'stack', { min: 1, max: 500 }), f(tr('アンティ (BB)'), 'ante', { min: 0, max: 1, step: 0.025 }),
        f(tr('オープン (BB)'), 'open', { min: 1, max: 5, step: 0.1 }), f(tr('SB のオープン'), 'open_sb', { min: 1, max: 5, step: 0.1 }), f(tr('リンプと並べるレイズ'), 'raise', { min: 0, max: 5, step: 0.1 }), f(tr('レーキ (%)'), 'rake', { min: 0, max: 10, step: 0.5 }, 100), f(tr('レーキ上限 (BB)'), 'rake_cap', { min: 0, max: 20, step: 0.5 })),
      el('div.row', null, go, tableRules() && el('button', { disabled: solving, onclick: fromTable }, tr('対戦の設定と同じ条件にする'))),
      el('p.dim', null, tr('オープンを 1 にすると、リンプ (BB と同額で参加) の表になります。その時に「リンプと並べるレイズ」を 2 以上にすると、レイズも選べる表になります (0 ならリンプだけ)。')))),
    el('div.row', { style: 'margin:12px 0' }, kinds.map((k) => el('button', { 'aria-pressed': String(k === kind), onclick: () => { kind = k; pair = ''; render(); } }, KIND[k]))),
    el('div.row', null, list.map((x) => el('button', { 'aria-pressed': String(x === c), onclick: () => { pair = id(x); render(); } }, SEATS[x.seat] + (x.seat === x.versus ? '' : tr` 対 ${SEATS[x.versus]}`)))),
    el('div.split', { style: 'margin-top:14px' },
      el('div', null, el('p', null, reading(c, totals, w)), explorer({ names: c.actions, amounts: c.amounts, grid: c.freq, range: w, mine: false, evs: c.ev, selected: hand, onpick: (i) => { hand = i; render(); } }),
        kind !== 'rfi' && el('p.dim', null, tr('薄いマスは、ここまでの打ち方だとあまり残っていないハンドです。'))),
      el('div.panel', null, el('h2', null, className(hand)),
        el('p', null, best - near[1] < 0.05 && n > 1 ? tr`上位の 2 つの手の EV は、差が ${(best - near[1]).toFixed(2)}BB しかありません。境目のハンドなので、どちらを選んでも大きな差は出ません。` : tr`一番良い手は ${actionLabel(c.actions[evs.indexOf(best)], c.amounts[evs.indexOf(best)])} です。次に良い手より、EV が ${(best - near[1]).toFixed(2)}BB 高くなります。`),
        el('table', null, el('tr', null, [tr('アクション'), 'EV (BB)', tr('差'), tr('頻度')].map((x) => el('th', null, withTerms(x)))),
          Array.from({ length: n }, (_, a) => el('tr' + (evs[a] === best ? '.chosen' : ''), null, el('td', null, actionLabel(c.actions[a], c.amounts[a])), el('td', null, two(evs[a])), el('td', null, (evs[a] - best).toFixed(2)), el('td', null, pct(c.freq[a * 169 + hand], 0))))),
        el('p.dim', null, tr('EV は、フォールドを 0 とした値です。')),
        el('p.dim', null, withTerms(tr('このアプリ独自の簡略モデルで計算した近似です。参加者は 2 人まで、フロップ以降の価値は、代表的な局面を解いた結果に当てはめた式で見積もっています。EV の差が 0.05BB より小さい境目のハンドは、どちらでもよい目安として見てください。'))))));
}
let conditions = false;
