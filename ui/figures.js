/* レッスンの図。数はすべて、その場で計算するか、エンジンの答えを使う。 */
import { tr, trn } from './i18n.js';
import { el, invoke, pc, pct, num, combos, className, SEATS } from './common.js';

const c = (s) => s.split(' ').map((x) => '23456789TJQKA'.indexOf(x[0]) * 4 + 'cdhs'.indexOf(x[1]));
const S = (tag, at, ...kids) => {
  const e = document.createElementNS('http://www.w3.org/2000/svg', tag);
  for (const k in at) e.setAttribute(k, at[k]);
  e.append(...kids);
  return e;
};
const figure = (title, ...kids) => el('figure.fig', null, el('figcaption', null, title), kids);

/** カードを並べて見せる。rows = [[見出し, 'As Kd', 添え書き]] */
export const cardRows = (title, rows) => () => figure(title, el('div.cardrows', null, rows.map(([t, v, note]) => el('div', null, el('b', null, t), el('span', null, c(v).map((x) => pc(x))), el('small', null, note)))));

/** 行動の順番。フロップの前と後で変わる */
export const orderFig = () => figure(tr('行動する順番 (左から右へ)'), el('div.order', null, [[tr('プリフロップ'), ['UTG', 'HJ', 'CO', 'BTN', 'SB', 'BB']], [tr('フロップ以降'), ['SB', 'BB', 'UTG', 'HJ', 'CO', 'BTN']]].map(([t, v]) =>
  el('div', null, el('small', null, t), el('div', null, v.map((s, i) => el('span' + (i === 5 ? '.last' : ''), null, s)))))), el('p.dim', null, tr('色の付いた席が、その区切りで最後に行動します。')));

/** ポットの内訳と必要勝率。つまみでベットの大きさを変えられる */
export function oddsFig() {
  const bar = el('div.potbar'), text = el('p', { 'aria-live': 'polite' });
  const input = el('input', { type: 'range', min: 10, max: 200, step: 5, value: 50, 'aria-label': tr('ベットの大きさ (ポットの何 %)') });
  const draw = () => {
    const b = input.value / 10, need = b / (10 + 2 * b);
    bar.replaceChildren(...[[tr('ポット'), 10, 'part0'], [tr('相手のベット'), b, 'part1'], [tr('あなたのコール'), b, 'part2']].map(([t, x, k]) => el('i.' + k, { style: `flex:${x} 0 0`, title: `${t} ${num(x)}` }, el('span', null, x / (10 + 2 * b) > 0.13 ? `${t} ${num(x)}` : num(x)))));
    text.replaceChildren(...trn`ポット 10 に ${num(b)} のベット (${input.value}%)。必要勝率は ${num(b)} ÷ ${num(10 + 2 * b)} = ${el('b', null, pct(need))}。これは、帯の中の「あなたのコール」が占める割合と同じです。`);
  };
  input.addEventListener('input', draw);
  draw();
  return figure(tr('つまみを動かして、ベットの大きさと必要勝率を見比べる'), bar, input, text);
}

/** ブラフに必要な成功率。oddsFig と対になる図 */
export const bluffFig = () => figure(tr('ベットの大きさと、必要な成功率・必要勝率'), el('table', null, el('tr', null, [tr('ベット (ポット比)'), tr('ブラフに必要な成功率'), tr('コールに必要な勝率')].map((x) => el('th', null, x))),
  [[1 / 3, '1/3'], [0.5, '1/2'], [2 / 3, '2/3'], [1, tr('同額')], [1.5, tr('1.5 倍')], [2, tr('2 倍')]].map(([b, t]) => el('tr', null, el('td', null, t), el('td', null, pct(b / (1 + b), 0)), el('td', null, pct(b / (1 + 2 * b), 0))))),
el('p.dim', null, tr('攻める側と受ける側では、同じベットでも境目が違います。混同しやすい所です。')));

/** 残りの枚数と、完成する割合 (目安と正確な値) */
export const outsFig = () => figure(tr('あと 1 枚で完成する手の、残りの枚数と完成率'), el('table', null, el('tr', null, [tr('形'), tr('枚数'), tr('次の 1 枚で'), tr('残り 2 枚で'), tr('目安 (×2 / ×4)')].map((x) => el('th', null, x))),
  [[tr('真ん中を待つストレート'), 4], [tr('大きい 2 枚のどちらか'), 6], [tr('両面で待つストレート'), 8], [tr('フラッシュ'), 9], [tr('フラッシュと両面ストレート'), 15]].map(([t, n]) => el('tr', null, el('td', null, t), el('td', null, tr`${n} 枚`), el('td', null, pct(n / 47)), el('td', null, pct(1 - ((47 - n) * (46 - n)) / (47 * 46))), el('td', null, `${n * 2}% / ${n * 4}%`)))),
el('p.dim', null, tr('フロップで自分の 2 枚と場の 3 枚を見ている時の値です。枚数が多い時は、4 倍の目安だと高めに出ます。')));

/** 見えているカードで組み合わせが減る様子 */
export function comboFig() {
  const box = el('div'), on = { board: true, hand: false };
  const draw = () => {
    const seen = (on.board ? c('As') : []).concat(on.hand ? c('Ah') : []), left = (r) => [0, 1, 2, 3].map((s) => r * 4 + s).filter((x) => !seen.includes(x));
    const a = left(12), k = left(11), aa = (a.length * (a.length - 1)) / 2, ak = a.length * k.length;
    box.replaceChildren(el('div.row', null, [['board', tr('場に A が 1 枚')], ['hand', tr('自分も A を 1 枚')]].map(([id, t]) => el('button', { 'aria-pressed': String(on[id]), onclick: () => { on[id] = !on[id]; draw(); } }, t))),
      el('div.combos', null, el('div', null, el('b', null, tr`AK: ${ak} 通り`), el('div.dots', null, [0, 1, 2, 3].flatMap((x) => [0, 1, 2, 3].map((y) => { const dead = seen.includes(48 + x) || seen.includes(44 + y); return el('i' + (dead ? '.dead' : ''), null, pc(48 + x), pc(44 + y)); })))),
        el('div', null, el('b', null, tr`AA: ${aa} 通り`), el('div.dots', null, [[0, 1], [0, 2], [0, 3], [1, 2], [1, 3], [2, 3]].map(([x, y]) => el('i' + (seen.includes(48 + x) || seen.includes(48 + y) ? '.dead' : ''), null, pc(48 + x), pc(48 + y)))))));
  };
  draw();
  return figure(tr('見えているカードを切り替えて、残る組み合わせを数える'), box);
}

/** 席ごとの参加の広さ。プリフロップの計算結果をそのまま縮めて並べる */
export function openFig() {
  const box = el('div.minis', null, el('p.dim', null, tr('計算しています…')));
  invoke('preflop_solve', { config: { players: 6, stack: 100, ante: 0, open: 2.5, open_sb: 3, raise: 0, rake: 0.05, rake_cap: 3 } }).then((data) => {
    box.replaceChildren(...data.charts.filter((s) => s.kind === 'rfi').map((s) => {
      const fold = s.actions.indexOf('fold'), play = (k) => 1 - s.freq[fold * 169 + k];
      let w = 0; for (let k = 0; k < 169; k++) w += play(k) * combos(k);
      return el('div', null, el('b', null, SEATS[s.seat]), el('div.mini', { role: 'img', 'aria-label': tr`${SEATS[s.seat]} の参加するハンド` }, Array.from({ length: 169 }, (_, k) => el('i', { title: `${className(k)} ${pct(play(k), 0)}`, style: `opacity:${0.08 + 0.92 * play(k)}` }))), el('small', null, tr`${pct(w / 1326, 0)} のハンドで参加`));
    }));
  }, () => box.replaceChildren(el('p.dim', null, tr('図を作れませんでした。「プリフロップ表」のページで、席ごとの表を見られます。'))));
  return figure(tr('席ごとの、レイズで参加するハンド (6 人、100BB)。濃いほど多く参加'), box);
}

/** BB が、オープンした席ごとにどれだけ続けるか */
export function defendFig() {
  const box = el('div.bars', null, el('p.dim', null, tr('計算しています…')));
  invoke('preflop_solve', { config: { players: 6, stack: 100, ante: 0, open: 2.5, open_sb: 3, raise: 0, rake: 0.05, rake_cap: 3 } }).then((data) => {
    box.replaceChildren(...data.charts.filter((s) => s.kind === 'vs_open' && s.seat === 5).flatMap((s) => {
      const part = (a) => { const i = s.actions.indexOf(a); let w = 0; if (i >= 0) for (let k = 0; k < 169; k++) w += s.freq[i * 169 + k] * combos(k); return w / 1326; };
      const call = part('call'), up = part('raise');
      return [el('div', null, el('span', null, tr`${SEATS[s.versus]} のオープンに`), el('span.stack', null, el('i.part0', { style: `width:${call * 100}%`, title: tr`コール ${pct(call, 0)}` }), el('i.part2', { style: `width:${up * 100}%`, title: tr`3ベット ${pct(up, 0)}` })), el('b', null, tr`続ける ${pct(call + up, 0)}`))];
    }));
  }, () => box.replaceChildren(el('p.dim', null, tr('図を作れませんでした。「プリフロップ表」のページで見られます。'))));
  return figure(tr('BB で続ける割合 (6 人、100BB、オープン 2.5BB か SB は 3BB)'), box, el('p.dim', null, tr('左がコール、右が 3ベットです。前の席の強いオープンには、BB でも大半のハンドを降ります。')));
}

/** 運のぶれ。勝率の決まった勝負を何度もした時の、合計の動き方 */
export function luckFig() {
  const box = el('div'), W = 620, H = 220, L = 46, N = 200, R = 24, E = 26;
  let p = 0.6;
  const draw = () => {
    const mean = (n) => n * (20 * p - 10), sd = (n) => 20 * Math.sqrt(n * p * (1 - p)), top = Math.max(200, mean(N) + 2.6 * sd(N)), low = Math.min(-120, mean(N) - 2.6 * sd(N), ...[10, 30, 60].map((n) => mean(n) - 2.6 * sd(n)));
    const X = (n) => L + (n / N) * (W - L - E), Y = (v) => 10 + ((top - Math.max(low, Math.min(top, v))) / (top - low)) * (H - 36);
    const svg = S('svg', { viewBox: `0 0 ${W} ${H}`, role: 'img', 'aria-label': tr`勝率 ${pct(p, 0)} の勝負を ${N} 回続けた時の合計。${R} 本の例` });
    const step = [50, 100, 200, 500, 1000].find((s) => (top - low) / s < 7);
    for (let v = Math.ceil(low / step) * step; v <= top; v += step) svg.append(S('line', { x1: L, x2: W - E, y1: Y(v), y2: Y(v), class: v === 0 ? 'rule zero' : 'rule' }), S('text', { x: L - 6, y: Y(v) + 4, 'text-anchor': 'end' }, String(v)));
    for (const n of [50, 100, 150, 200]) svg.append(S('text', { x: X(n), y: H - 8, 'text-anchor': 'middle' }, tr`${n} 回`));
    let lost = 0, early = 0;
    for (let k = 0; k < R; k++) {
      let s = 0; const pts = [`${X(0)},${Y(0)}`];
      for (let n = 1; n <= N; n++) { s += Math.random() < p ? 10 : -10; if (n === 20 && s < 0) early++; if (n % 2 === 0) pts.push(`${X(n).toFixed(1)},${Y(s).toFixed(1)}`); }
      if (s < 0) lost++;
      svg.append(S('polyline', { points: pts.join(' '), class: 'line thin' }));
    }
    svg.append(S('line', { x1: X(0), y1: Y(0), x2: X(N), y2: Y(mean(N)), class: 'line avg' }));
    box.replaceChildren(el('div.row', null, el('span', null, tr('勝率')), [0.5, 0.55, 0.6, 0.8].map((v) => el('button', { 'aria-pressed': String(v === p), onclick: () => { p = v; draw(); } }, pct(v, 0))), el('button', { onclick: draw }, tr('もう一度ためす'))), svg,
      el('p', null, tr`10BB の勝負を ${N} 回続けた、${R} 人ぶんの合計です。太い線が平均 (EV)。20 回目でマイナスだったのは ${early} 人、${N} 回目でマイナスだったのは ${lost} 人でした。`),
      el('p.dim', null, tr('全員がまったく同じ、正しい判断をしています。差は運だけです。')));
  };
  draw();
  return figure(tr('同じ判断を続けても、結果はこれだけ散らばる'), box);
}

/** チップが 2 倍になっても、賞金の期待値は 2 倍にならない */
export function icmFig() {
  // 3 人が同じ量で、2 位まで入賞 (65% と 35%)。3 人とも同じチップなら 1/3 ずつ。1 人が飛んで自分が 2 倍なら、1 位になる割合は 2/3
  const now = 1 / 3, twice = (2 / 3) * 0.65 + (1 / 3) * 0.35, bar = (t, v, k) => el('div', null, el('span', null, t), el('i.' + k, { style: `width:${v * 100}%` }), el('b', null, pct(v)));
  return figure(tr('3 人が同じチップ、賞金は 1 位 65%・2 位 35% の時の、賞金の期待値'), el('div.bars', null, bar(tr('今'), now, 'part0'), bar(tr('チップが 2 倍になったら'), twice, 'part2'), bar(tr('もし比例して 2 倍なら'), now * 2, 'ghost')),
    el('p', null, trn`勝って増える分は ${pct(twice - now)}、負けて失う分は ${pct(now)}。だから全額の勝負には、${pct(now)} ÷ ${pct(twice)} = ${el('b', null, pct(now / twice))} の勝率が要ります。`));
}
