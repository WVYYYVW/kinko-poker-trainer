/* プリフロップ練習: 表の判断を 1 問ずつ速く繰り返す。問題も採点も、表に出ている計算結果から作る */
import { tr } from './i18n.js';
import { two, el, pc, store, SEATS, className, combos, strategyGrid, legend, actionLabel, pct, num } from './common.js';
import { useKeys } from './drill.js';
import { gradeOf } from './measure.js';
import { withTerms } from './terms.js';

const SET = 20;
/** EV の差がこれより小さければ、簡略モデルでは区別できない */
const NEAR = 0.05;
let picked = null, seat = -1;

/** 相手の行動の説明。call があれば、その額まで上げられている */
function scene(c) {
  const me = SEATS[c.seat], foe = SEATS[c.versus], to = c.actions.includes('call') ? c.amounts[c.actions.indexOf('call')] : 0, x = to > 0 ? `${num(to)}BB` : '';
  return {
    rfi: c.seat === 0 ? tr`最初の番です。あなたは ${me}。` : tr`前の人は全員降りました。あなたは ${me}。`,
    vs_open: tr`${foe} が ${x} にレイズして参加しました。あなたは ${me}。`, vs_limp: tr`${foe} が 1BB だけ出して参加しました (リンプ)。あなたは ${me}。`,
    vs_iso: tr`あなた (${me}) のリンプに、${foe} が ${x} へレイズしました。`, vs_jam: tr`${foe} が全額 (${x}) を出しました。あなたは ${me}。`,
    vs_3bet: tr`あなた (${me}) のレイズに、${foe} が ${x} へ再レイズしました (3ベット)。`, vs_4bet: tr`あなた (${me}) の 3ベットに、${foe} が ${x} へさらにレイズしました (4ベット)。`, vs_5bet: tr`あなた (${me}) の 4ベットに、${foe} が ${x} へさらにレイズしました (5ベット)。`,
  }[c.kind];
}

/** その場面に、各ハンドでたどり着く割合。オープンしない手で「3ベットされた」場面は出さない */
export function reach(charts, c) {
  const find = (k, s, v) => charts.find((x) => x.kind === k && x.seat === s && x.versus === v);
  const did = (t, names) => (t ? Array.from({ length: 169 }, (_, h) => t.actions.reduce((s, a, i) => s + (names.includes(a) ? t.freq[i * 169 + h] : 0), 0)) : null);
  const times = (a, b) => (a && b ? a.map((x, i) => x * b[i]) : a || b);
  const up = ['raise'], open = find('rfi', c.seat, c.seat), vs = find('vs_open', c.seat, c.versus), limp = find('vs_limp', c.seat, c.versus);
  const w = {
    vs_iso: () => did(open, ['limp']),
    // 後の席なら、オープンに対して上げた側。リンプから始まる形は、相手のレイズに上げ返した側
    vs_3bet: () => (c.seat < c.versus ? did(open, up) : did(limp, up)),
    vs_4bet: () => (c.seat > c.versus ? did(vs, up) : times(did(open, ['limp']), did(find('vs_iso', c.seat, c.versus), up))),
    vs_5bet: () => (c.seat < c.versus ? times(did(open, up), did(find('vs_3bet', c.seat, c.versus), up)) : times(did(limp, up), did(find('vs_3bet', c.seat, c.versus), up))),
  }[c.kind]?.();
  return w && w.some((x) => x > 0.01) ? w : new Array(169).fill(1);
}

const evs = (c, h) => c.actions.map((_, a) => c.ev[a * 169 + h]);
const missKey = (c, h) => `${c.kind}:${c.seat}:${c.versus}:${h}`;

/** 出す割合。迷いやすい境目の手と、前に間違えた手を多めにする */
function weights(charts, c, miss) {
  const r = reach(charts, c);
  return r.map((w, h) => {
    const [a, b] = evs(c, h).sort((x, y) => y - x);
    return combos(h) * w * (0.06 + Math.exp(-(a - b) / 0.3)) * (miss[missKey(c, h)] ? 5 : 1);
  });
}
const draw = (w) => { let x = Math.random() * w.reduce((s, q) => s + q, 0); for (let i = 0; i < w.length; i++) if ((x -= w[i]) <= 0) return i; return w.length - 1; };
/** 169 種類の番号から、実際の 2 枚を 1 組選ぶ */
function deal(h) {
  const [r, k] = [Math.floor(h / 13), h % 13], [hi, lo] = [12 - Math.min(r, k), 12 - Math.max(r, k)], s = Math.floor(Math.random() * 4);
  return [hi * 4 + s, lo * 4 + (r < k ? s : (s + 1 + Math.floor(Math.random() * 3)) % 4)];
}

/** 練習の画面。data = 計算済みの表、names = 場面の名前、back = 表に戻る */
export function preflopDrill(root, data, names, back) {
  const kinds = Object.keys(names).filter((k) => data.charts.some((c) => c.kind === k));
  picked = (picked || ['rfi', 'vs_open', 'vs_limp']).filter((k) => kinds.includes(k));
  if (!picked.length) picked = [kinds[0]];
  const seats = [...new Set(data.charts.map((c) => c.seat))].sort((a, b) => a - b);
  if (seat >= 0 && !seats.includes(seat)) seat = -1;
  const pool = () => data.charts.filter((c) => picked.includes(c.kind) && (seat < 0 || c.seat === seat));
  const log = [];
  const top = el('div'), body = el('div');
  const toggle = (k) => { picked = picked.includes(k) ? (picked.length > 1 ? picked.filter((x) => x !== k) : picked) : [...picked, k]; menu(); ask(); };
  const menu = () => top.replaceChildren(el('div.row', { style: 'justify-content:space-between' }, el('h1', { style: 'margin:0' }, tr('プリフロップ練習')), el('button', { onclick: back }, tr('表に戻る'))),
    el('p.dim', null, tr`${data.config.players} 人、${num(data.config.stack)}BB、${data.config.open === 1 ? tr('リンプ') : tr`オープン ${num(data.config.open)}BB`} の表から出します。迷いやすい境目のハンドと、前に間違えたハンドを多めに出します。`),
    el('div.row', { style: 'margin:10px 0' }, el('span.dim', null, tr('出す場面')), kinds.map((k) => el('button', { 'aria-pressed': String(picked.includes(k)), onclick: () => toggle(k) }, names[k]))),
    el('div.row', { style: 'margin:0 0 16px' }, el('span.dim', null, tr('席')), [-1, ...seats].map((s) => el('button', { 'aria-pressed': String(s === seat), onclick: () => { seat = s; menu(); ask(); } }, s < 0 ? tr('すべて') : SEATS[s]))));

  function ask() {
    const list = pool();
    if (!list.length) return body.replaceChildren(el('p', null, tr('この席では、選んだ場面が起こりません。席か場面を変えてください。')));
    const miss = store.get('premiss', {}), c = list[Math.floor(Math.random() * list.length)], h = draw(weights(data.charts, c, miss)), cards = deal(h);
    const side = el('div.panel'), n = log.length + 1;
    const buttons = c.actions.map((a, i) => el('button.a-' + a, { onclick: () => answer(i) }, actionLabel(a, c.amounts[i]), el('kbd', null, i + 1)));
    const answer = (i) => {
      const v = evs(c, h), best = Math.max(...v), loss = best - v[i], f = c.freq[i * 169 + h], near = loss < NEAR;
      const g = near ? 'best' : gradeOf(f >= 0.1 ? 0 : loss, f, 2.5), ok = near || f >= 0.1 || g === 'good' || g === 'best';
      log.push({ c, h, ok, loss });
      const m = store.get('premiss', {}), key = missKey(c, h);
      if (ok) { if (m[key] > 1) m[key] -= 1; else delete m[key]; } else m[key] = 2;
      store.set('premiss', m);
      buttons.forEach((b) => { b.disabled = true; });
      buttons[i].classList.add('picked');
      // EV が区別できない手が並ぶ時は、そのうち均衡で一番よく使う手を代表にする
      const tied = c.actions.map((_, k) => k).filter((k) => best - v[k] < NEAR).sort((x, y) => c.freq[y * 169 + h] - c.freq[x * 169 + h]);
      const top_ = tied[0], sorted = [...v].sort((x, y) => y - x), edge = sorted[0] - (sorted[1] ?? sorted[0]), label = (k) => actionLabel(c.actions[k], c.amounts[k]);
      const next = el('button.main', { onclick: () => (log.length % SET ? ask() : result()) }, log.length % SET ? tr('次へ') : tr('結果を見る'), el('kbd', null, 'Space'));
      side.replaceChildren(el('h2', null, el('span.' + (ok ? 'good' : 'mistake'), null, ok ? tr('正解') : tr('不正解')), tr`　${className(h)} は ${tied.length > 1 ? tr`${tied.map(label).join(tr(' でも '))} でもよい` : label(top_)}`),
        el('p', null, withTerms(ok && i !== top_ ? (near ? tr`一番良い手との EV の差は ${two(loss)}BB だけで、この計算では区別できません。どちらでも正解にしています。` : tr('均衡でも混ぜて使う手なので、正解にしています。'))
          : ok ? (edge < NEAR ? tr('次に良い手との差はごくわずかです。境目のハンドなので、どちらを選んでも大きな差は出ません。') : tr`次に良い手より EV が ${edge.toFixed(2)}BB 高い手です。`)
            : tr`${actionLabel(c.actions[i], c.amounts[i])} は、一番良い手より EV が ${two(loss)}BB 低くなります。`)),
        el('table', null, el('tr', null, [tr('アクション'), 'EV (BB)', tr('頻度')].map((x) => el('th', null, withTerms(x)))), c.actions.map((a, k) => el('tr' + (k === i ? '.chosen' : ''), null, el('td', null, actionLabel(a, c.amounts[k]) + (k === i ? tr(' ← 選択') : '')), el('td', null, v[k].toFixed(2)), el('td', null, pct(c.freq[k * 169 + h], 0))))),
        el('div.row', { style: 'margin:14px 0' }, next),
        el('h2', null, tr('この場面の表')), legend(c.actions, c.amounts), strategyGrid(c.actions, c.freq, c.kind === 'rfi' ? null : reach(data.charts, c), { selected: h }),
        el('p.dim', null, tr`枠が付いたマスが ${className(h)} です。周りのハンドと、色の境目がどこにあるかを見てください。`));
      useKeys(side, [], next);
    };
    side.append(el('h2', null, tr`問題 ${((n - 1) % SET) + 1} / ${SET}`), el('p.dim', null, tr('数字キーでも選べます。答えると、この場面の表がここに出ます。')), ...(log.length > 0 ? [recent()] : []));
    body.replaceChildren(el('div.split.drill', null, el('div', null, el('p.ask', null, withTerms(scene(c))), el('div.two', null, cards.map((x) => pc(x, true))), el('div.acts', null, buttons)), side));
    useKeys(side, buttons);
  }
  /** 直近の正誤。30 問未満では正解率を出さない */
  const recent = () => { const v = log.slice(-SET); return el('p.marks', { 'aria-label': tr`直近 ${v.length} 問中 ${v.filter((x) => x.ok).length} 問正解` }, v.map((x) => el('i.' + (x.ok ? 'ok' : 'ng'), null, x.ok ? '○' : '×'))); };
  function result() {
    const v = log.slice(-SET), bad = v.filter((x) => !x.ok), all = log.length;
    const next = el('button.main', { onclick: ask }, tr('もう 20 問'), el('kbd', null, 'Space'));
    body.replaceChildren(el('div.panel', { style: 'max-width:760px' }, el('h2', null, tr`${SET} 問中 ${v.length - bad.length} 問正解`),
      el('p.dim', null, all >= 30 ? tr`この練習を始めてからの正解率は ${pct(log.filter((x) => x.ok).length / all, 0)} (${all} 問) です。迷いやすい手を多く出しているので、実戦より低く出ます。` : tr('20 問では偶然の偏りが大きいので、正解率はまだ出しません。')),
      bad.length ? [el('h2', null, tr('間違えたハンド')), el('table', null, el('tr', null, [tr('場面'), tr('ハンド'), tr('一番良い手'), tr('損 (BB)')].map((t) => el('th', null, t))), bad.map(({ c, h, loss }) => { const e = evs(c, h), t = e.indexOf(Math.max(...e)); return el('tr', null, el('td', null, `${names[c.kind]}: ${SEATS[c.seat]}${c.seat === c.versus ? '' : tr` 対 ${SEATS[c.versus]}`}`), el('td', null, className(h)), el('td', null, actionLabel(c.actions[t], c.amounts[t])), el('td', null, two(loss))); })),
        el('p', null, tr('次の 20 問では、この手を多めに出します。'))] : el('p', null, tr('全問正解です。場面を増やすか、スタックの深さを変えると、別の境目を練習できます。')),
      el('div.row', { style: 'margin-top:16px' }, next, el('button', { onclick: back }, tr('表に戻る')))));
    useKeys(body.firstChild, [], next);
  }
  menu();
  root.replaceChildren(top, body);
  root.scrollTop = 0;
  ask();
}
