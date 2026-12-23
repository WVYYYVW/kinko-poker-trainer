import { invoke, el, SEATS, strategyGrid, legend, combos, className, actionLabel, pct, num, store, fail } from './common.js';

const KIND = { rfi: '最初に参加する', vs_open: 'オープンされた', vs_limp: 'リンプされた', vs_iso: 'リンプにレイズされた', vs_jam: 'オールインされた', vs_3bet: '3ベットされた', vs_4bet: '4ベットされた', vs_5bet: '5ベットされた' };
let cfg = { players: 6, stack: 100, ante: 0, open: 2.5, open_sb: 3, rake: 0.05, rake_cap: 3 };
let data = null, kind = 'rfi', pair = '', hand = 0, root;

/** 直近に計算した表 (ソルバーのレンジ読み込みで使う) */
export async function charts() {
  if (!data) data = await invoke('preflop_solve', { config: cfg });
  return data;
}

export async function initPreflop(r) {
  root = r;
  root.replaceChildren(el('h1', null, 'プリフロップ表'), el('p.dim', null, '計算しています…'));
  try { await charts(); render(); } catch (e) { fail(e); }
}

function render() {
  const f = (label, key, props = {}, k = 1) => el('label', null, el('span', null, label), el('input', { type: 'number', value: +(cfg[key] * k).toFixed(3), ...props, onchange: (e) => { cfg[key] = e.target.value / k; } }));
  const go = el('button.main', { onclick: async () => {
    go.disabled = true; go.textContent = '計算中…';
    try { data = await invoke('preflop_solve', { config: cfg }); } catch (e) { fail(e); }
    render();
  } }, 'この条件で計算');
  const kinds = Object.keys(KIND).filter((k) => data.charts.some((c) => c.kind === k));
  if (!kinds.includes(kind)) kind = kinds[0];
  const list = data.charts.filter((c) => c.kind === kind);
  const id = (c) => `${c.seat}-${c.versus}`;
  const c = list.find((x) => id(x) === pair) || list[0];
  pair = id(c);
  const n = c.actions.length;
  const totals = c.actions.map((_, a) => { let s = 0; for (let i = 0; i < 169; i++) s += c.freq[a * 169 + i] * combos(i); return s / 1326; });
  const best = Math.max(...c.actions.map((_, a) => c.ev[a * 169 + hand]));
  root.replaceChildren(el('h1', null, 'プリフロップ表'),
    el('div.form', { style: 'grid-template-columns:repeat(auto-fill,minmax(130px,1fr))' }, f('人数', 'players', { min: 2, max: 6 }), f('スタック (BB)', 'stack', { min: 1, max: 500 }), f('アンティ (BB)', 'ante', { min: 0, max: 1, step: 0.025 }),
      f('オープン (BB)', 'open', { min: 1, max: 5, step: 0.1 }), f('SB のオープン', 'open_sb', { min: 1, max: 5, step: 0.1 }), f('レーキ (%)', 'rake', { min: 0, max: 10, step: 0.5 }, 100), f('レーキ上限 (BB)', 'rake_cap', { min: 0, max: 20, step: 0.5 })),
    go,
    el('p.dim', null, 'このアプリ独自の簡略モデルで計算した近似です。参加者は 2 人まで、フロップ以降の価値は、代表的な局面を解いた結果に当てはめた式で見積もっています。境界付近のハンドは目安として見てください。オープンを 1 にすると、リンプ (BB と同額で参加) の表になります。'),
    el('div.row', { style: 'margin:12px 0' }, kinds.map((k) => el('button', { 'aria-pressed': String(k === kind), onclick: () => { kind = k; pair = ''; render(); } }, KIND[k]))),
    el('div.row', null, list.map((x) => el('button', { 'aria-pressed': String(x === c), onclick: () => { pair = id(x); render(); } }, SEATS[x.seat] + (x.seat === x.versus ? '' : ` 対 ${SEATS[x.versus]}`)))),
    el('div.split', { style: 'margin-top:14px' },
      el('div', null, legend(c.actions, c.amounts, totals), strategyGrid(c.actions, c.freq, null, { selected: hand, onpick: (i) => { hand = i; render(); } }),
        kind !== 'rfi' && el('p.dim', null, '割合は全ハンドに対するものです。直前までのレンジに含まれないハンドも表示しています。')),
      el('div.panel', null, el('h2', null, className(hand)), el('table', null, el('tr', null, ['アクション', 'EV (BB)', '差', '頻度'].map((x) => el('th', null, x))),
        Array.from({ length: n }, (_, a) => el('tr', null, el('td', null, actionLabel(c.actions[a], c.amounts[a])), el('td', null, c.ev[a * 169 + hand].toFixed(2)), el('td', null, (c.ev[a * 169 + hand] - best).toFixed(2)), el('td', null, pct(c.freq[a * 169 + hand], 0))))),
        el('p.dim', null, `EV はフォールドを 0 とした値。スタック ${num(data.config.stack)}BB で計算。`))));
}
