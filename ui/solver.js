import { invoke, el, pc, cardText, num, pct, SEATS, actionLabel, strategyGrid, legend, checkList, askClaude, fail, cls, className, parseRange, rangeText, rangeShare, store } from './common.js';
import { charts } from './preflop.js';

const DEF = { board: [46, 23, 0], pot: 5.5, stack: 97.5, rake: 5, cap: 3, target: 0.5, donk: false,
  sizes: { flop: { bet: '50', raise: '60' }, turn: { bet: '75', raise: '60' }, river: { bet: '75', raise: '60' } }, oop: null, ip: null };
let s, root, timer, st = {}, path = [], labels = [], node = null, cell = null, why = null, side = 0, mode = 'edit', seq = 0, moving = false;

export async function initSolver(r) {
  root = r;
  s = { ...structuredClone(DEF), ...store.get('solver', {}) };
  if (!s.oop) {
    root.replaceChildren(el('p.dim', null, '準備しています…'));
    try { await preset(3, 5, 'srp'); } catch (e) { return fail(e); }
  }
  edit();
}

/** プリフロップ表からレンジとポットを読み込む */
async function preset(x, y, type) {
  const d = await charts();
  const get = (k, a, b) => d.charts.find((c) => c.kind === k && c.seat === a && c.versus === b);
  const act = (c, a) => c.freq.slice(a * 169, a * 169 + 169);
  const mul = (a, b) => a.map((v, i) => v * b[i]);
  const open = act(get('rfi', x, x), 1);
  const resp = get('vs_open', y, x) || get('vs_limp', y, x);
  const three = get(resp?.kind === 'vs_limp' ? 'vs_iso' : 'vs_3bet', x, y);
  const call = resp ? resp.actions.findIndex((a) => a === 'call' || a === 'check') : -1;
  const raise = resp ? resp.actions.indexOf('raise') : -1;
  if (type === '3bet' ? !three || raise < 0 : call < 0) throw 'この条件の組み合わせは表にありません';
  let [rx, ry, put] = [open, act(resp, call), resp.amounts[call]];
  if (type === '3bet') [rx, ry, put] = [mul(open, act(three, 1)), act(resp, raise), resp.amounts[raise]];
  const blind = (p) => (p === 4 ? 0.5 : p === 5 ? 1 : 0);
  const xip = d.config.players === 2 ? x === 4 : y >= 4 && x < 4;
  const clean = (r) => { const m = Math.max(...r, 1e-6); return r.map((v) => (v / m > 0.02 ? +(v / m).toFixed(3) : 0)); };
  [s.oop, s.ip] = xip ? [clean(ry), clean(rx)] : [clean(rx), clean(ry)];
  s.pot = +(1.5 + d.config.ante * d.config.players - blind(x) - blind(y) + 2 * put).toFixed(2);
  s.stack = +(d.config.stack - d.config.ante - put).toFixed(2);
  s.aggressor = (type === '3bet') === xip ? 0 : 1;
}

function request() {
  const list = (t) => String(t).split(/[\s,、]+/).filter(Boolean).map(Number);
  const z = (k) => { const o = { bets: list(s.sizes[k].bet), raises: list(s.sizes[k].raise), allin: false }; return [o, o]; };
  return { oop: s.oop, ip: s.ip, board: s.board, target: +s.target, config: {
    pot: +s.pot, stack: +s.stack, streets: [z('flop'), z('turn'), z('river')], max_bets: s.board.length === 3 ? 2 : 3, allin_threshold: 0.67,
    donk: s.donk, aggressor: s.aggressor ?? null, rake: s.rake / 100, rake_cap: +s.cap } };
}

function edit() {
  clearTimeout(timer);
  mode = 'edit';
  const range = side ? s.ip : s.oop;
  const err = el('p.err');
  const mem = el('span.dim');
  const id = ++seq;
  const estimate = () => invoke('solver_estimate', { req: request() }).then((b) => {
    if (id !== seq) return;
    mem.textContent = `必要メモリ 約 ${b > 1e9 ? (b / 1e9).toFixed(1) + 'GB' : Math.ceil(b / 1e6) + 'MB'}`;
    err.textContent = b > 6e9 ? 'メモリをかなり使います。ベットサイズかレンジを減らすことをおすすめします。' : '';
  }, (e) => { if (id === seq) { mem.textContent = ''; err.textContent = e; } });
  const n = (label, key, props = {}) => el('label', null, el('span', null, label), el('input', { type: 'number', value: s[key], ...props, onchange: (e) => { s[key] = +e.target.value; estimate(); } }));
  const size = (k, t) => ['bet', 'raise'].map((w) => el('label', null, el('span', null, `${t}の${w === 'bet' ? 'ベット' : 'レイズ'} (%)`), el('input', { value: s.sizes[k][w], placeholder: 'なし', onchange: (e) => { s.sizes[k][w] = e.target.value; estimate(); } })));
  let paint = null;
  const share = el('span', null, pct(rangeShare(range)));
  const text = el('textarea', { rows: 3, style: 'width:100%;max-width:560px', value: rangeText(range), onchange: (e) => { try { const w = parseRange(e.target.value); s[side ? 'ip' : 'oop'] = w; edit(); } catch (x) { fail(x); } } });
  const look = (d, v) => { d.className = v > 0 ? 'in' : ''; d.style.background = v > 0 ? `linear-gradient(0deg, var(--call) ${v * 100}%, var(--cell) ${v * 100}%)` : ''; };
  const set = (d, c) => { range[c] = paint; look(d, paint); share.textContent = pct(rangeShare(range)); };
  const grid = el('div.grid', null, Array.from({ length: 169 }, (_, c) => {
    const d = el('div', { style: 'cursor:pointer', onmousedown: (e) => { e.preventDefault(); paint = range[c] > 0 ? 0 : 1; set(d, c); }, onmouseenter: (e) => { if (paint !== null && e.buttons) set(d, c); } }, className(c));
    look(d, range[c]);
    return d;
  }));
  window.onmouseup = () => { if (paint !== null) { paint = null; text.value = rangeText(range); estimate(); } };
  const from = { x: 3, y: 5, t: 'srp' };
  const seat = (k, a) => el('select', { onchange: (e) => { from[k] = +e.target.value; } }, a.map((i) => el('option', { value: i, selected: i === from[k] }, SEATS[i])));
  const go = el('button.main', { onclick: async () => {
    go.disabled = true; go.textContent = '準備中…';
    try { store.set('solver', s); await invoke('solver_start', { req: request() }); path = []; labels = []; cell = why = null; mode = 'view'; st = { running: true }; await load(); poll(); }
    catch (e) { err.textContent = e; go.disabled = false; go.textContent = '計算を始める'; }
  } }, '計算を始める');
  root.replaceChildren(el('h1', null, 'ソルバー'), el('div.split', null,
    el('section', null, el('h2', null, `ボード (3〜5 枚)`), el('div.row', { style: 'margin-bottom:8px' }, s.board.map((c) => pc(c, true))),
      deck((c) => { const i = s.board.indexOf(c); if (i >= 0) s.board.splice(i, 1); else if (s.board.length < 5) s.board.push(c); edit(); }, s.board),
      el('h2', null, 'レンジ'),
      el('div.row', null, ['先に行動 (OOP)', '後に行動 (IP)'].map((t, i) => el('button', { 'aria-pressed': String(i === side), onclick: () => { side = i; edit(); } }, t)), share),
      el('p.dim', null, 'クリックやドラッグで塗るか、下の欄に「22+, A5s+, T9o:0.5」のように入力します。'), grid, text),
    el('section.panel', null, el('h2', null, 'プリフロップ表から読み込む'),
      el('div.row', null, seat('x', [0, 1, 2, 3, 4]), 'のオープンに', seat('y', [1, 2, 3, 4, 5]), 'が',
        el('select', { onchange: (e) => { from.t = e.target.value; } }, el('option', { value: 'srp' }, 'コール'), el('option', { value: '3bet' }, '3ベットしてコールされる')),
        el('button', { onclick: async () => { if (from.y <= from.x) return fail('後ろの席を選んでください'); try { await preset(from.x, from.y, from.t); edit(); } catch (e) { fail(e); } } }, '読み込む')),
      el('div.form', { style: 'grid-template-columns:1fr 1fr' }, n('ポット (BB)', 'pot', { step: 0.5 }), n('残りスタック (BB)', 'stack', { step: 0.5 }), n('レーキ (%)', 'rake', { step: 0.5 }), n('レーキ上限 (BB)', 'cap', { step: 0.5 }),
        size('flop', 'フロップ'), size('turn', 'ターン'), size('river', 'リバー'), n('目標の誤差 (ポット比 %)', 'target', { step: 0.1, min: 0.05 }),
        el('label.check', null, el('input', { type: 'checkbox', checked: s.donk, onchange: (e) => { s.donk = e.target.checked; estimate(); } }), '主導権のない側の先打ちを含める')),
      el('div.row', null, go, mem), err)));
  estimate();
}

const deck = (pick, on = [], off = []) => el('div.deck', null, [3, 2, 1, 0].flatMap((u) => Array.from({ length: 13 }, (_, i) => {
  const c = (12 - i) * 4 + u;
  return el('button.s' + u, { 'aria-pressed': String(on.includes(c)), 'aria-label': cardText(c), disabled: off.includes(c), onclick: () => pick(c) }, cardText(c));
})));

async function poll() {
  if (mode !== 'view') return;
  try {
    const before = st.iterations || 0;
    st = await invoke('solver_status');
    const p = root.querySelector('#progress');
    if (p) p.textContent = progress();
    if (moving) { timer = setTimeout(poll, 300); return; }
    // 進んだら表示中の局面も更新する (最後は必ず)
    if (!st.running) { await load(); return; }
    if (Math.floor(st.iterations / 40) !== Math.floor(before / 40)) await load();
  } catch (e) { fail(e); }
  timer = setTimeout(poll, 500);
}
const progress = () => `${st.running ? '計算中' : '計算終了'}　${st.iterations || 0} 回・${num(st.seconds || 0)} 秒　誤差 ${st.exploitability == null ? '—' : st.exploitability.toFixed(2) + '%'}`;

async function load() {
  const id = ++seq;
  const at = [...path];
  const n = await invoke('solver_query', { path: at });
  if (id !== seq || mode !== 'view') return;
  // 表示中の局面と手順を必ず組にして持つ
  node = { ...n, path: at, labels: labels.slice(0, at.length) };
  show();
}

const go = (step, label) => { if (moving) return; moving = true; path.push(step); labels.push(label); cell = why = null; root.querySelectorAll('button').forEach((b) => { b.disabled = true; }); load().catch((e) => { path.pop(); labels.pop(); fail(e); show(); }).finally(() => { moving = false; }); };

function show() {
  const i = node.info;
  const acts = i.actions.map((a) => [a.type, a.amount || 0]);
  const avg = (p, f) => { let a = 0, b = 0; for (const h of i.hands[p]) { const w = h.weight * h.matchups; a += w * f(h); b += w; } return b ? a / b : 0; };
  const who = ['OOP', 'IP'];
  const names = acts.map((a) => a[0]);
  const totals = names.map((_, a) => { let x = 0, w = 0; for (const h of i.hands[i.player]) { x += h.weight * h.strategy[a]; w += h.weight; } return w ? x / w : 0; });
  let body;
  if (i.kind === 'action') {
    const hs = i.hands[i.player].filter((h) => cls(...h.cards) === cell);
    body = el('div.split', null, el('section', null, el('h2', null, `${who[i.player]} の戦略`), legend(names, acts.map((a) => a[1]), totals),
      strategyGrid(names, node.grid, node.range, { selected: cell, onpick: (c) => { cell = c; why = null; show(); } }),
      el('div.acts', { style: 'justify-content:flex-start;margin-top:12px' }, acts.map(([a, x], k) => el(`button.a-${a}`, { onclick: () => go({ action: k }, `${who[i.player]} ${actionLabel(a, x)}`) }, actionLabel(a, x))))),
    el('section.panel', null, cell === null ? el('p.dim', null, '表のハンドを選ぶと、組み合わせごとの戦略と EV、理由の検証を見られます。') : [
      el('h2', null, className(cell)), hs.length ? el('div.scroll', null, el('table', null, el('tr', null, ['', '勝率', 'EV', ...acts.map(([a, x]) => actionLabel(a, x)), ''].map((x) => el('th', null, x))),
        hs.map((h) => el('tr', null, el('td', null, h.cards.map((c) => pc(c))), el('td', null, pct(h.equity, 0)), el('td', null, h.ev.toFixed(2)), h.strategy.map((f, a) => el('td', { title: `EV ${h.action_ev[a].toFixed(2)}` }, pct(f, 0))),
          el('td', null, el('button', { onclick: async () => { try { why = await invoke('solver_explain', { path: node.path, cards: h.cards, history: node.labels }); show(); } catch (e) { fail(e); } } }, '理由')))))) : el('p.dim', null, 'レンジに含まれていません。'),
      why && [el('h2', null, '理由の検証'), checkList(why.checks), el('h2', null, 'Claude に解説してもらう'), askClaude(why.prompt)]]));
  } else if (i.kind === 'chance') body = el('section', null, el('h2', null, '次のカードを選ぶ'), deck((c) => go({ card: c }, cardText(c)), [], i.board));
  else body = el('p', null, i.kind === 'fold' ? 'フォールドで終了しました。' : 'ショーダウンです。');
  root.replaceChildren(el('div.row', { style: 'justify-content:space-between' }, el('h1', null, 'ソルバー'),
    el('div.row', null, el('span', { id: 'progress' }, progress()), st.running && el('button', { onclick: () => invoke('solver_stop') }, '止める'), el('button', { onclick: () => { invoke('solver_stop'); edit(); } }, '条件を変える'))),
  el('div.row.crumbs', { style: 'margin-bottom:10px' }, [['最初', 0], ...labels.map((l, k) => [l, k + 1])].map(([t, k]) => el('button', { onclick: () => { path.length = labels.length = k; cell = why = null; load().catch(fail); } }, t))),
  el('div.row', { style: 'margin-bottom:12px' }, i.board.map((c) => pc(c, true)), `ポット ${num(i.pot)}BB`, ...[0, 1].map((p) => el('span.dim', null, `${who[p]}: 勝率 ${pct(avg(p, (h) => h.equity))}・EV ${avg(p, (h) => h.ev).toFixed(2)}・残り ${num(i.stacks[p])}`))),
  body);
}
