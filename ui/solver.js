import { tr, trn } from './i18n.js';
import { two, invoke, el, pc, cardText, num, pct, RANKS, SEATS, STREET, actionLabel, fail, cls, className, parseRange, rangeText, rangeShare, store, askClaude } from './common.js';
import { charts } from './preflop.js';
import { bandChart, explorer, fold, kindTable, mixBar, reasons, replyView } from './study.js';
import { labView } from './lab.js';
import { flopReport } from './flops.js';
import { withTerms } from './terms.js';

const DEF = { board: [46, 23, 0], pot: 5.5, stack: 97.5, rake: 5, cap: 3, target: 0.5, donk: false,
  sizes: { flop: { bet: '50', raise: '60' }, turn: { bet: '75', raise: '60' }, river: { bet: '75', raise: '60' } }, oop: null, ip: null };
const WHO = [tr('先に行動 (OOP)'), tr('後に行動 (IP)')], SHORT = ['OOP', 'IP'];
let s, root, timer, st = {}, path = [], labels = [], node = null, cell = null, why = null, side = 0, mode = 'edit', seq = 0, moving = false;
/** 対戦の記録から渡された局面。{ r: 判断 } */
let from = null;
/** 次のカードの一覧。局面ごとに覚えておく */
let runs = null, colour = 'act';

export async function initSolver(r) {
  root = r;
  if (from) return;
  s = { ...structuredClone(DEF), ...store.get('solver', {}) };
  if (!s.oop) {
    root.replaceChildren(el('p.dim', null, tr('準備しています…')));
    try { await preset(3, 5, 'srp'); } catch (e) { return fail(e); }
  }
  if (!from) edit();
}

/** 対戦や復習の判断を、同じ条件で計算し直して、その場面から見る */
export async function openSpot(r) {
  clearTimeout(timer);
  from = { r };
  s ||= { ...structuredClone(DEF), ...store.get('solver', {}) };
  root ||= document.getElementById('solver');
  mode = 'view'; node = null; cell = cls(...r.cards); why = null; path = []; labels = []; runs = null;
  root.replaceChildren(el('h1', null, tr('ソルバー')), el('p.dim', null, tr('対戦の場面を用意しています…')));
  try {
    await invoke('solver_start', { req: { spot: r.spot, target: 0.2 } });
    st = { running: true };
    for (const step of r.spot.path) {
      const q = await invoke('solver_query', { path });
      const a = q.info.actions[step.action];
      labels.push(step.action === undefined ? cardText(step.card) : `${SHORT[q.info.player]} ${actionLabel(a.type, a.amount || 0)}`);
      path.push(step);
    }
    await load();
    poll();
  } catch (e) { from = null; fail(e); edit(); }
}

/** 渡された局面を、条件を入れる画面の形に直す。レンジはハンドの種類ごとの平均になる */
function toForm({ r }) {
  const c = r.spot.config, D = '0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz-_', st0 = r.board.length - 3;
  const range = (t) => { const w = new Array(169).fill(0), n = new Array(169).fill(0); let i = 0; for (let a = 0; a < 52; a++) for (let b = 0; b < a; b++, i += 2) { if (r.board.includes(a) || r.board.includes(b)) continue; const k = cls(a, b); w[k] += (D.indexOf(t[i]) * 64 + D.indexOf(t[i + 1])) / 4095; n[k] += 1; } return w.map((x, k) => (n[k] ? +(x / n[k]).toFixed(3) : 0)); };
  const size = (k) => { const z = c.streets[Math.max(k, st0)][0]; return { bet: z.bets.join(', '), raise: z.raises.join(', ') }; };
  Object.assign(s, { board: [...r.board], pot: c.pot, stack: +c.stack.toFixed(2), rake: +(c.rake * 100).toFixed(2), cap: c.rake_cap, donk: c.donk, aggressor: c.aggressor, oop: range(r.spot.hands[0]), ip: range(r.spot.hands[1]), sizes: { flop: size(0), turn: size(1), river: size(2) } });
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
  if (type === '3bet' ? !three || raise < 0 : call < 0) throw tr('この条件の組み合わせは表にありません');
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
    pot: +s.pot, stack: +s.stack, streets: [z('flop'), z('turn'), z('river')], max_bets: s.board.length <= 3 ? 2 : 3, allin_threshold: 0.67,
    donk: s.donk, aggressor: s.aggressor ?? null, rake: s.rake / 100, rake_cap: +s.cap } };
}

/** レンジの塗り。マウスを離した時に 1 回だけ、文字の欄と見積もりを更新する */
let painting = null;
window.addEventListener('mouseup', () => { const done = painting; painting = null; done?.(); });

function edit() {
  clearTimeout(timer);
  mode = 'edit';
  const range = side ? s.ip : s.oop;
  const err = el('p.err');
  const mem = el('span.dim');
  const id = ++seq;
  const estimate = () => invoke('solver_estimate', { req: request() }).then((b) => {
    if (id !== seq) return;
    mem.textContent = tr`必要メモリ 約 ${b > 1e9 ? (b / 1e9).toFixed(1) + 'GB' : Math.ceil(b / 1e6) + 'MB'}`;
    err.textContent = b > 6e9 ? tr('メモリをかなり使います。ベットサイズかレンジを減らすことをおすすめします。') : '';
  }, (e) => { if (id === seq) { mem.textContent = ''; err.textContent = e; } });
  const n = (label, key, props = {}) => el('label', null, el('span', null, withTerms(label)), el('input', { type: 'number', value: s[key], ...props, onchange: (e) => { s[key] = +e.target.value; estimate(); } }));
  const size = (k, t) => ['bet', 'raise'].map((w) => el('label', null, el('span', null, tr`${t}の${w === 'bet' ? tr('ベット') : tr('レイズ')} (%)`), el('input', { value: s.sizes[k][w], placeholder: tr('なし'), onchange: (e) => { s.sizes[k][w] = e.target.value; estimate(); } })));
  let paint = null;
  const share = el('span', null, pct(rangeShare(range)));
  const text = el('textarea', { rows: 3, style: 'width:100%;max-width:560px', value: rangeText(range), onchange: (e) => { try { const w = parseRange(e.target.value); s[side ? 'ip' : 'oop'] = w; edit(); } catch (x) { fail(x); } } });
  const look = (d, v) => { d.className = v > 0.6 ? 'in' : v > 0 ? 'pale' : ''; d.style.background = v > 0 ? `linear-gradient(0deg, var(--call) ${v * 100}%, var(--cell) ${v * 100}%)` : ''; };
  const set = (d, c) => { range[c] = paint; look(d, paint); share.textContent = pct(rangeShare(range)); };
  const grid = el('div.grid', null, Array.from({ length: 169 }, (_, c) => {
    const d = el('div', { style: 'cursor:pointer', onmousedown: (e) => { e.preventDefault(); paint = range[c] > 0 ? 0 : 1; painting = () => { paint = null; text.value = rangeText(range); estimate(); }; set(d, c); }, onmouseenter: (e) => { if (paint !== null && e.buttons) set(d, c); } }, className(c));
    look(d, range[c]);
    return d;
  }));
  const pick = { x: 3, y: 5, t: 'srp' };
  const seat = (k, a) => el('select', { onchange: (e) => { pick[k] = +e.target.value; } }, a.map((i) => el('option', { value: i, selected: i === pick[k] }, SEATS[i])));
  const all = (v) => { s[side ? 'ip' : 'oop'] = new Array(169).fill(v); edit(); };
  const start = el('button.main', { onclick: async () => {
    start.disabled = true; start.textContent = tr('準備中…');
    try { store.set('solver', s); await invoke('solver_start', { req: request() }); from = null; path = []; labels = []; cell = why = runs = null; mode = 'view'; st = { running: true }; await load(); poll(); }
    catch (e) { err.textContent = e; start.disabled = false; start.textContent = tr('計算を始める'); }
  } }, tr('計算を始める'));
  // 同じ条件で、代表的なフロップをまとめて解く。誤差は 1% までにして、待ち時間を短くする
  const many = (keep = false) => {
    mode = 'flops'; seq++;
    store.set('solver', s);
    flopReport(root, { request: { ...request(), board: [], target: Math.max(1, +s.target) }, keep, back: edit, open: async (b) => {
      s.board = [...b].sort((p, q) => q - p); from = null; path = []; labels = []; cell = why = runs = null; mode = 'view'; st = { running: true };
      try { await invoke('solver_start', { req: request() }); await load(); poll(); } catch (e) { fail(e); edit(); }
    } });
  };
  root.replaceChildren(el('h1', null, tr('ソルバー')), el('p.dim', null, withTerms(tr('ボードと両者のレンジを決めると、お互いに最善を尽くした時の打ち方を計算します。対戦や復習の分析にある「ソルバーで続きを調べる」からも開けます。'))), el('div.split', null,
    el('section', null, el('h2', null, tr`ボード (3〜5 枚)`), el('div.row', { style: 'margin-bottom:8px' }, s.board.map((c) => pc(c, true))),
      deck((c) => { const i = s.board.indexOf(c); if (i >= 0) s.board.splice(i, 1); else if (s.board.length < 5) s.board.push(c); edit(); }, s.board),
      el('h2', null, withTerms(tr('レンジ'))),
      el('div.row', null, WHO.map((t, i) => el('button', { 'aria-pressed': String(i === side), onclick: () => { side = i; edit(); } }, t)), share, el('button', { onclick: () => all(0) }, tr('全部消す')), el('button', { onclick: () => all(1) }, tr('全部入れる'))),
      el('p.dim', null, tr('クリックやドラッグで塗るか、下の欄に「22+, A5s+, T9o:0.5」のように入力します。')), grid, text),
    el('section.panel', null, el('h2', null, tr('プリフロップ表から読み込む')),
      el('div.row', null, trn`${seat('x', [0, 1, 2, 3, 4])}のオープンに${seat('y', [1, 2, 3, 4, 5])}が`,
        el('select', { onchange: (e) => { pick.t = e.target.value; } }, el('option', { value: 'srp' }, tr('コール')), el('option', { value: '3bet' }, tr('3ベットしてコールされる'))),
        el('button', { onclick: async () => { if (pick.y <= pick.x) return fail(tr('後ろの席を選んでください')); try { await preset(pick.x, pick.y, pick.t); edit(); } catch (e) { fail(e); } } }, tr('読み込む'))),
      el('div.form', { style: 'grid-template-columns:1fr 1fr' }, n(tr('ポット (BB)'), 'pot', { step: 0.5 }), n(tr('残りスタック (BB)'), 'stack', { step: 0.5 }), n(tr('レーキ (%)'), 'rake', { step: 0.5 }), n(tr('レーキ上限 (BB)'), 'cap', { step: 0.5 }),
        size('flop', tr('フロップ')), size('turn', tr('ターン')), size('river', tr('リバー')), n(tr('目標の誤差 (ポットの %)'), 'target', { step: 0.1, min: 0.05 }),
        el('label.check', null, el('input', { type: 'checkbox', checked: s.donk, onchange: (e) => { s.donk = e.target.checked; estimate(); } }), tr('主導権のない側の先打ちを含める'))),
      el('div.row', null, start, mem), err,
      el('hr'), el('h2', null, tr('フロップをまとめて比べる')), el('p.dim', null, tr('ボードは使わず、代表的な 24 種類のフロップを続けて解きます。どんなフロップで攻めるのかを、1 つの表で見比べられます。')), el('button', { onclick: () => many(true) }, tr('24 種類のフロップで計算する')))));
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
    if (!st.running) { runs = null; await load(true); return; }
    if (Math.floor(st.iterations / 40) !== Math.floor(before / 40)) await load(true);
  } catch (e) { fail(e); }
  timer = setTimeout(poll, 500);
}
const progress = () => tr`${st.running ? tr('計算中') : tr('計算終了')}　${st.iterations || 0} 回・${num(st.seconds || 0)} 秒　誤差 ${st.exploitability == null ? tr('測定中') : tr`ポットの ${st.exploitability.toFixed(2)}%`}${st.running && (st.exploitability == null || st.exploitability > 2) ? tr('　まだ途中の答えです。数字は大きく動きます') : ''}`;

async function load(quiet) {
  const id = ++seq;
  const at = [...path];
  const n = await invoke('solver_query', { path: at });
  // 理由まで開いていたら、計算が進んだ分だけ新しくする
  const w = why && n.info.kind === 'action' ? await invoke('solver_explain', { path: at, cards: why.cards, history: labels.slice(0, at.length) }).catch(() => null) : null;
  if (id !== seq || mode !== 'view') return;
  // 選べる行動が 1 つしかない場面 (先打ちなしのチェックなど) は、自動で先へ進む
  if (!quiet && n.info.kind === 'action' && n.info.actions.length === 1) {
    const a = n.info.actions[0];
    path.push({ action: 0 }); labels.push(`${SHORT[n.info.player]} ${actionLabel(a.type, a.amount || 0)}`);
    return load();
  }
  // 表示中の局面と手順を必ず組にして持つ
  node = { ...n, path: at, labels: labels.slice(0, at.length) };
  if (why) why = w && { ...w, cards: why.cards };
  // 触っている最中の表を描き直さないよう、裏での更新は、操作していない時だけ反映する
  if (quiet && root.matches(':hover') && root.querySelector('.explore .grid:hover')) { stale = true; return; }
  show();
}
let stale = false;
document.addEventListener('mouseover', (e) => { if (stale && mode === 'view' && !e.target.closest?.('.explore .grid')) { stale = false; show(); } });

const go = (step, label) => { if (moving) return; moving = true; path.push(step); labels.push(label); cell = why = null; root.querySelectorAll('button').forEach((b) => { b.disabled = true; }); load().catch((e) => { path.pop(); labels.pop(); fail(e); show(); }).finally(() => { moving = false; }); };

/** 実ハンドの値を、重みを付けて 13×13 に平均する */
function byClass(hands, f) {
  const a = new Array(169).fill(0), b = new Array(169).fill(0);
  for (const h of hands) { const c = cls(...h.cards), w = h.weight * h.matchups; a[c] += w * f(h); b[c] += w; }
  return a.map((x, c) => (b[c] > 1e-9 ? x / b[c] : 0));
}
function weightOf(hands) {
  const a = new Array(169).fill(0), n = new Array(169).fill(0);
  for (const h of hands) { const c = cls(...h.cards); a[c] += h.weight; n[c] += 1; }
  return a.map((x, c) => (n[c] ? x / n[c] : 0));
}

function show() {
  const i = node.info;
  const acts = i.actions.map((a) => [a.type, a.amount || 0]);
  const avg = (p, f) => { let a = 0, b = 0; for (const h of i.hands[p]) { const w = h.weight * h.matchups; a += w * f(h); b += w; } return b ? a / b : 0; };
  // 計算の初めは EV が大きく外れるので、落ち着くまで数字を出さない
  const rough = !!st.running && (st.exploitability == null || st.exploitability > 5), ev = (x) => (rough ? '…' : two(x));
  const names = acts.map((a) => a[0]), choices = acts.map(([action, amount]) => ({ action, amount })), me = i.player;
  let body;
  if (i.kind === 'action') {
    const evs = names.flatMap((_, a) => byClass(i.hands[me], (h) => h.action_ev[a])), hs = i.hands[me].filter((h) => cls(...h.cards) === cell), err = ((st.exploitability ?? 5) / 100) * (st.pot || node.info.pot);
    const each = names.map((_, a) => avg(me, (h) => h.action_ev[a]));
    const explain = async (h) => { try { why = { ...(await invoke('solver_explain', { path: node.path, cards: h.cards, history: node.labels })), cards: h.cards }; show(); } catch (e) { fail(e); } };
    body = el('div.split.wide', null, el('section', null,
      el('h2', null, tr`${WHO[me]}の番`), el('div.acts', { style: 'justify-content:flex-start;margin:4px 0 10px' }, acts.map(([a, x], k) => el(`button.a-${a}`, { title: tr('この行動の後を見る'), onclick: () => go({ action: k }, `${SHORT[me]} ${actionLabel(a, x)}`) }, actionLabel(a, x)))),
      explorer({ names, amounts: acts.map((a) => a[1]), grid: node.grid, range: node.range, evs: rough ? [] : evs, eqs: byClass(i.hands[me], (h) => h.equity), foe: weightOf(i.hands[1 - me]), selected: cell, onpick: (c) => { cell = c; why = null; show(); } }),
      fold('s-kinds', tr('手の種類ごとの打ち方'), () => kindTable(node.kinds, choices, [SHORT[me], SHORT[1 - me]])), fold('s-bands', tr('両者の強さの分布'), () => bandChart(node.bands, [SHORT[me], SHORT[1 - me]])),
      fold('s-lab', tr('相手に癖がある時の打ち方'), () => labView({ path: node.path, info: i, grid: node.grid, range: node.range, iterations: st.running ? Math.floor((st.iterations || 0) / 200) : 'done', error: err, names: [SHORT[me], SHORT[1 - me]], selected: cell, onpick: (c) => { cell = c; why = null; show(); } })),
      fold('s-each', tr('全部の手で同じ行動をとったら'), () => [el('table', null, acts.map(([a, x], k) => el('tr', null, el('td', null, actionLabel(a, x)), el('td', null, `${each[k].toFixed(2)}BB`)))), el('p.dim', null, withTerms(tr`レンジ全体で 1 つの行動だけを選んだ場合の平均 EV です。均衡どおりに混ぜると ${avg(me, (h) => h.ev).toFixed(2)}BB。1 つに決めても損が小さければ、覚えやすい簡単な打ち方で済みます。計算誤差 (約 ${err.toFixed(2)}BB) より小さい差は、差とみなさないでください。`))])),
    el('section.panel', null, cell === null ? el('p.dim', null, tr('表のハンドを選ぶと、組み合わせごとの戦略と EV、理由の検証を見られます。')) : [
      el('h2', { style: 'margin-top:0' }, className(cell)), hs.length ? el('div.scroll', null, el('table', null, el('tr', null, ['', tr('勝率'), 'EV', ...acts.map(([a, x]) => actionLabel(a, x)), ''].map((x) => el('th', null, x))),
        hs.map((h) => el('tr' + (why && cls(...why.cards) === cell && why.cards.every((c) => h.cards.includes(c)) ? '.chosen' : ''), null, el('td', null, h.cards.map((c) => pc(c))), el('td', null, pct(h.equity, 0)), el('td', null, ev(h.ev)), h.strategy.map((f, a) => el('td', { title: `EV ${two(h.action_ev[a])}` }, pct(f, 0), el('small.dim', { style: 'display:block' }, ev(h.action_ev[a])))),
          el('td', null, el('button', { onclick: () => explain(h) }, tr('理由'))))))) : el('p.dim', null, tr('レンジに含まれていません。')),
      hs.length > 0 && el('p.dim', null, tr('割合の下の数字は、その行動の EV (BB) です。')),
      why && whyView(why, choices, hs)]));
  } else if (i.kind === 'chance') body = runoutView(i);
  else body = el('p', null, i.kind === 'fold' ? tr('フォールドで終了しました。') : tr('ショーダウンです。'));
  root.replaceChildren(el('div.row', { style: 'justify-content:space-between' }, el('h1', null, tr('ソルバー')),
    el('div.row', null, el('span', { id: 'progress' }, progress()), st.running && el('button', { onclick: () => invoke('solver_stop') }, tr('止める')), el('button', { onclick: () => { invoke('solver_stop'); if (from) { toForm(from); from = null; } edit(); } }, tr('条件を変える')))),
  ...(from ? [el('p.note', null, tr`対戦の場面 (${STREET[from.r.street]}、${SEATS[from.r.pos]} 対 ${SEATS[from.r.versus]}) を、同じ条件で計算し直しています。別に計算するので、数字は記録とわずかに変わります。`)] : []),
  el('div.row.crumbs', { style: 'margin-bottom:10px' }, [[tr('最初'), 0], ...labels.map((l, k) => [l, k + 1])].map(([t, k]) => el('button', { onclick: () => { path.length = labels.length = k; cell = why = null; load().catch(fail); } }, t))),
  el('div.row', { style: 'margin-bottom:12px' }, i.board.map((c) => pc(c, true)), el('b', null, tr`ポット ${num(i.pot)}BB`), ...[0, 1].map((p) => el('span.dim', null, tr`${SHORT[p]}: 勝率 ${pct(avg(p, (h) => h.equity))}・EV ${ev(avg(p, (h) => h.ev))}・残り ${num(i.stacks[p])}`))),
  body);
}

function whyView(w, choices, hs) {
  const h = hs.find((x) => w.cards.every((c) => x.cards.includes(c)));
  const best = h ? h.action_ev.indexOf(Math.max(...h.action_ev)) : 0;
  return el('div.study', null, el('h2', null, trn`${w.cards.map((c) => pc(c))} はなぜこう打つのか`), reasons(w.checks, choices, { best, others: true }), w.facts.replies.length > 0 && [el('h2', null, tr('相手はどう応じるか')), replyView(w.facts, choices, { best })],
    fold('claude', tr('Claude に解説してもらう'), () => askClaude(w.prompt)));
}

/** 次のカードを選ぶ。カードごとに、その後の打ち方と有利不利の変わり方を先に見せる */
function runoutView(i) {
  const box = el('section'), key = JSON.stringify(path);
  const draw = () => {
    const v = runs?.key === key ? runs.list : null, avg = (p, f) => { let a = 0, b = 0; for (const h of i.hands[p]) { const w = h.weight * h.matchups; a += w * f(h); b += w; } return b ? a / b : 0; };
    if (!v) { box.replaceChildren(el('h2', null, tr('次のカードを選ぶ')), deck((c) => go({ card: c }, cardText(c)), [], i.board), el('p.dim', null, tr('カードごとの打ち方をまとめています…'))); return; }
    const base = avg(0, (h) => h.equity), first = v[0].player, attack = (r) => r.mix.filter((m) => ['bet', 'raise', 'allin'].includes(m[0])).reduce((x, m) => x + m[2], 0);
    const by = new Map(v.map((r) => [r.card, r])), read = el('p.read', null, tr('カードにカーソルを置くと詳しい数字、押すとそのカードの先へ進みます。'));
    const tell = (r) => read.replaceChildren(pc(r.card), tr` ${SHORT[r.player]} は ${r.mix.filter((m) => m[2] > 0.005).map(([a, x, w]) => `${actionLabel(a, x)} ${pct(w, 0)}`).join(tr('、')) || tr('行動なし')}。勝率 OOP ${pct(r.equity[0], 0)} / IP ${pct(r.equity[1], 0)}、EV OOP ${two(r.ev[0])} / IP ${two(r.ev[1])}`);
    const tile = (c) => {
      const r = by.get(c);
      if (!r) return el('div.none', null, cardText(c));
      const d = r.equity[0] - base, a = attack(r), [rgb, k] = colour === 'act' ? ['236,159,69', a] : [d >= 0 ? '42,120,214' : '216,98,47', Math.min(1, Math.abs(d) / 0.12)];
      return el('button', { style: `background:linear-gradient(rgba(${rgb},${(0.06 + 0.8 * k).toFixed(2)}),rgba(${rgb},${(0.06 + 0.8 * k).toFixed(2)})), var(--panel)`, onclick: () => go({ card: c }, cardText(c)), onmouseenter: () => tell(r), onfocus: () => tell(r) }, el('b.s' + (c & 3), null, cardText(c)), el('small', null, colour === 'act' ? pct(a, 0) : `${d >= 0 ? '+' : '−'}${Math.abs(d * 100).toFixed(0)}`));
    };
    box.replaceChildren(el('h2', null, tr('次のカードを選ぶ')),
      el('div.row', null, [['act', tr`${SHORT[first]} が攻める割合`], ['eq', tr('OOP の勝率の変わり方')]].map(([k, t]) => el('button', { 'aria-pressed': String(k === colour), onclick: () => { colour = k; draw(); } }, t))),
      el('div.runouts', null, [3, 2, 1, 0].flatMap((u) => [...RANKS].map((_, n) => tile((12 - n) * 4 + u)))), read,
      el('p.dim', null, colour === 'act' ? tr`数字は、そのカードが開いた後に ${SHORT[first]} がベットする割合です。濃いほど攻めるカードです。` : tr`数字は、OOP の勝率が今 (${pct(base, 0)}) から何ポイント動くかです。青は OOP に、橙は IP に有利なカードです。`),
      ...(st.running ? [el('p.dim', null, tr('計算の途中なので、数字はまだ動きます。'))] : []), el('p', null, tr('全部のカードの平均')), mixBar(v[0].mix.map(([a, x], k) => [a, x, v.reduce((q, r) => q + (r.mix[k]?.[2] || 0), 0) / v.length])));
  };
  draw();
  if (runs?.key !== key) invoke('solver_runouts', { path: [...path] }).then((list) => { if (JSON.stringify(path) === key) { runs = { key, list }; draw(); } }, fail);
  return box;
}
