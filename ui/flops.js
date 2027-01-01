/* フロップの一括分析: 代表的な 24 種類のフロップを同じ条件で続けて解き、並べて比べる。
   1 枚ずつ見ていると気づきにくい「どんなフロップなら攻めるのか」を、まとめてつかむための画面 */
import { tr, trc } from './i18n.js';
import { el, invoke, pc, pct, two, num, fail } from './common.js';
import { mixBar } from './study.js';
import { withTerms } from './terms.js';

/** 24 種類のフロップと、それぞれが代表する割合。1755 種類の形を、勝率の動き方が近いもの同士にまとめて選んだ */
const FLOPS = [[[36, 49, 50], 0.0640], [[28, 33, 50], 0.0595], [[0, 29, 38], 0.0587], [[20, 25, 40], 0.0566], [[8, 13, 46], 0.0543], [[16, 25, 44], 0.0510], [[0, 17, 22], 0.0500], [[0, 5, 42], 0.0483], [[4, 12, 29], 0.0475], [[4, 17, 37], 0.0472], [[8, 17, 41], 0.0449], [[0, 8, 33], 0.0448], [[32, 41, 46], 0.0433], [[4, 24, 49], 0.0394], [[4, 13, 33], 0.0384], [[8, 25, 29], 0.0370], [[8, 21, 44], 0.0366], [[12, 13, 24], 0.0342], [[16, 20, 33], 0.0303], [[0, 12, 48], 0.0239], [[28, 40, 44], 0.0230], [[20, 21, 48], 0.0229], [[20, 36, 48], 0.0224], [[36, 40, 45], 0.0219]];
const SHORT = ['OOP', 'IP'];
const attack = (r) => r.mix.filter((m) => ['bet', 'allin'].includes(m[0])).reduce((s, m) => s + m[2], 0);
const rank = (c) => c >> 2;
/** 形の分け方。1 つのフロップが、分け方ごとに 1 つの組に入る */
const GROUPS = [
  [tr('一番高いカード'), (b) => { const h = Math.max(...b.map(rank)); return h === 12 ? 'A' : h >= 10 ? tr('K か Q') : h >= 7 ? tr('J〜9') : tr('8 以下'); }, ['A', tr('K か Q'), tr('J〜9'), tr('8 以下')]],
  [tr('スート'), (b) => ['', tr('1 種類 (全部同じ)'), trc('2 種類', 'スート'), tr('3 種類 (全部違う)')][new Set(b.map((c) => c & 3)).size], [tr('3 種類 (全部違う)'), trc('2 種類', 'スート'), tr('1 種類 (全部同じ)')]],
  [tr('ペア'), (b) => (new Set(b.map(rank)).size < 3 ? tr('ペアあり') : tr('ペアなし')), [tr('ペアなし'), tr('ペアあり')]],
];
const SORT = { weight: [tr('出やすさ'), (r) => r.weight], attack: [tr('攻める割合'), attack], equity: [tr('勝率'), (r) => r.equity[r.player]], ev: ['EV', (r) => r.ev[r.player]] };
let sort = 'attack', last = null;

const mean = (rows, f) => { const w = rows.reduce((s, r) => s + r.weight, 0); return w ? rows.reduce((s, r) => s + r.weight * f(r), 0) / w : 0; };
/** 行動ごとの割合を、出やすさで重み付けして平均する */
function blend(rows) {
  const keys = new Map();
  for (const r of rows) for (const [a, x] of r.mix) keys.set(`${a}:${x.toFixed(2)}`, [a, x]);
  return [...keys].map(([k, [a, x]]) => [a, x, mean(rows, (r) => r.mix.find((m) => `${m[0]}:${m[1].toFixed(2)}` === k)?.[2] || 0)]);
}

/** request = ソルバーの条件 (ボード以外)、open(board) = そのフロップを 1 つだけ解く画面へ、back = 条件の画面へ */
export function flopReport(root, { request, open, back, keep }) {
  let timer = 0, alive = true;
  const began = performance.now();
  /** 残り時間の見積もり。1 つあたりにかかった時間から出す */
  const left = (n, done) => { const s = ((performance.now() - began) / 1000 / done) * n; return s < 50 ? tr`${Math.max(5, Math.ceil(s / 10) * 10)} 秒` : tr`${Math.ceil(s / 60)} 分`; };
  const key = JSON.stringify({ ...request, board: 0 });
  const stop = () => { alive = false; clearTimeout(timer); };
  const leave = (f) => () => { stop(); invoke('report_stop'); f(); };
  const body = el('div'), state = el('p.dim', null, tr('準備しています…')), halt = el('button', { onclick: () => { invoke('report_stop').then(tick); } }, tr('止める'));
  root.replaceChildren(el('div.row', { style: 'justify-content:space-between' }, el('h1', { style: 'margin:0' }, tr('フロップの一括分析')), el('div.row', null, halt, el('button', { onclick: leave(back) }, tr('条件に戻る')))),
    el('p.dim', null, withTerms(tr('同じレンジ・ポット・ベットサイズのまま、代表的な 24 種類のフロップを順に解きます。フロップごとの違いと、全体の平均が分かります。'))), state, body);
  const draw = (st) => {
    const rows = st.rows, done = !st.running;
    halt.hidden = done;
    state.replaceChildren(done ? tr`${rows.length} 種類のフロップを計算しました。計算の誤差は、平均でポットの ${rows.length ? mean(rows, (r) => r.accuracy).toFixed(2) : '—'}% です。` : tr`${rows.length} / ${st.total} 種類が終わりました。${rows.length ? tr`残りはおよそ ${left(st.total - rows.length, rows.length)}です。` : ''}`, st.error ? tr` 途中で止まりました: ${st.error}` : '');
    if (!rows.length) return;
    const who = rows[0].player, me = SHORT[who];
    const line = (name, v, cls = '') => el('tr' + cls, null, el('td', null, name), el('td', null, v.length), el('td.wide', null, mixBar(blend(v))), el('td', null, pct(mean(v, attack), 0)), el('td', null, pct(mean(v, (r) => r.equity[who]), 0)), el('td', null, two(mean(v, (r) => r.ev[who]))));
    const by = SORT[sort][1], list = [...rows].sort((a, b) => by(b) - by(a));
    body.replaceChildren(
      el('section.panel', null, el('h2', null, tr`${me} の打ち方のまとめ`), el('p.dim', null, withTerms(tr`${who ? tr('OOP がチェックした後の') : tr('最初に行動する')} ${me} の、レンジ全体での割合です。フロップの出やすさで重み付けして平均しています。`)),
        el('div.scroll', null, el('table.flops', null, el('tr', null, ['', tr('数'), tr('打ち方'), tr('攻める'), tr('勝率'), 'EV (BB)'].map((t) => el('th', null, t))), line(tr('全体'), rows, '.chosen'),
          GROUPS.map(([t, f, order]) => [el('tr.part', null, el('td', { colSpan: 6 }, t)), order.map((g) => [g, rows.filter((r) => f(r.board) === g)]).filter(([, v]) => v.length).map(([g, v]) => line(g, v))]))),
        el('p.dim', null, tr('数が 1〜3 の組は、たまたま選ばれたフロップの影響が大きいので、大まかな傾向として見てください。'))),
      el('section.panel', { style: 'margin-top:16px' }, el('div.row', { style: 'justify-content:space-between' }, el('h2', { style: 'margin:0' }, tr('フロップごと')), el('div.row', null, el('span.dim', null, tr('並べ替え')), Object.entries(SORT).map(([k, [t]]) => el('button', { 'aria-pressed': String(k === sort), onclick: () => { sort = k; draw(st); } }, t)))),
        el('div.scroll', null, el('table.flops', null, el('tr', null, [tr('フロップ'), tr('出やすさ'), tr('打ち方'), tr('攻める'), tr('勝率'), 'EV (BB)', tr('相手が降りる割合'), ''].map((t) => el('th', null, t))),
          list.map((r) => el('tr', null, el('td', null, [...r.board].sort((a, b) => b - a).map((c) => pc(c))), el('td', null, pct(r.weight, 0)), el('td.wide', null, mixBar(r.mix)), el('td', null, pct(attack(r), 0)), el('td', null, pct(r.equity[who], 0)), el('td', null, two(r.ev[who])),
            el('td', null, r.fold == null ? '—' : pct(r.fold, 0)), el('td', null, el('button', { onclick: leave(() => open(r.board)) }, tr('詳しく見る'))))))),
        el('p.dim', null, withTerms(tr`「相手が降りる割合」は、${me} が一番よく使うベットに対するものです。「詳しく見る」を押すと、そのフロップだけを解き直して、手ごとの打ち方まで見られます。`))));
  };
  const tick = async () => {
    clearTimeout(timer);
    if (!alive) return;
    try {
      const st = await invoke('report_status');
      if (!alive) return;
      if (!state.isConnected) { stop(); return invoke('report_stop'); }
      if (!st.running) last = { key, st };
      draw(st);
      if (st.running) timer = setTimeout(tick, 600);
    } catch (e) { fail(e); }
  };
  if (last?.key === key && keep) return draw(last.st);
  const { board, ...req } = request;
  invoke('report_start', { req: { ...req, board: FLOPS[0][0] }, boards: FLOPS }).then(tick, (e) => { stop(); fail(e); back(); });
}
