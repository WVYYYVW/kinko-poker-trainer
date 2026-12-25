/* 上げる額を選ぶ操作。1 回で打てる額のボタンと、好きな額を決めるつまみ。
   額はすべて BB で持ち、表示だけを選んだ単位 (BB かチップ) に合わせる。 */
import { el, num, pct, toast, ACTION } from './common.js';

/** この局面で上げられる額の一覧。決まったサイズ (i = 行動の番号) と、1 回で打てる額を小さい順に並べる */
export function sizesOf(view) {
  const d = view.decision;
  const fixed = d.actions.map(([a, x], i) => ({ a, x, i })).filter(({ a }) => ['bet', 'raise', 'allin'].includes(a));
  const verb = topOf(view) > 0 ? 'raise' : 'bet';
  const high = d.raise?.[1];
  const list = [...fixed.filter((s) => s.a !== 'allin'), ...d.quick.map((x) => ({ a: verb, x }))].sort((p, q) => p.x - q.x);
  // 全額は、決まったサイズに無くても必ず最後に置く
  const all = fixed.find((s) => s.a === 'allin') || (high && !list.some((s) => s.x >= high - 0.01) ? { a: 'allin', x: high } : null);
  return all ? [...list, all] : list;
}
export const topOf = (view) => Math.max(...view.seats.map((s) => s.bet));

/** 額の大きさを「何倍か」「ポットの何割か」で書く */
export function ratio(view, x) {
  const top = topOf(view);
  if (top > 0) return `×${num(x / top, x / top < 10 ? 1 : 0)}`;
  const p = x / view.pot;
  const third = [[1 / 3, '1/3 ポット'], [0.5, '1/2 ポット'], [2 / 3, '2/3 ポット'], [1, 'ポット']].find(([k]) => Math.abs(p - k) < 0.02);
  return third ? third[1] : pct(p, 0);
}

let memo = { key: null, to: 0, touched: false };
/** つまみで選んでいる額 (動かしていなければ null)。Enter で打つ時に使う */
export const chosen = (view) => (memo.touched && memo.key === keyOf(view) ? memo.to : null);
const keyOf = (view) => `${view.hand_no}:${view.log.length}:${view.records.length}`;
export function nudge(view, dir) {
  const input = document.querySelector('.pad .slide input[type=range]');
  if (!input) return;
  input.value = Number(input.value) + dir * 12;
  input.dispatchEvent(new Event('input'));
}

/** 上げる操作の部品。money = 額の書き方、unit = 1BB がいくつか (BB 表示なら 1)、go({i}) / go({to}) = 打つ */
export function raisePad({ view, money, unit, go, armed }) {
  const d = view.decision, list = sizesOf(view);
  if (!list.length) return [];
  const verb = topOf(view) > 0 ? 'raise' : 'bet';
  const row = el('div.sizes', null, list.map((s, n) =>
    el('button.size.a-' + (s.a === 'allin' ? 'allin' + (armed ? '.armed' : '') : 'raise'), { onclick: () => go(s), title: `${ACTION[s.a]} ${money(s.x)}` },
      el('small', null, s.a === 'allin' ? (armed ? 'もう 1 回で' : 'オールイン') : ratio(view, s.x)), el('b', null, s.a === 'allin' && armed ? '確定' : money(s.x)), el('kbd', null, s.a === 'allin' ? 'A' : n + 1))));
  if (armed) return [el('p.sure', { role: 'status' }, 'オールインでよければ、もう一度押してください (A)。やめる時は、ほかのボタンを選びます。'), row];
  if (!d.raise || d.raise[1] - d.raise[0] < 0.6) return [row];

  const [low, high] = d.raise, K = 400;
  const step = (x) => (x < 10 ? 0.1 : x < 40 ? 0.5 : 1);
  const tidy = (x) => { const s = step(x); return x >= high - 0.5 ? high : Math.max(low, Math.min(high, Math.round(x / s) * s)); };
  const key = keyOf(view);
  if (memo.key !== key) {
    const first = list.find((s) => s.i !== undefined && s.a !== 'allin') || list.find((s) => s.a !== 'allin') || { x: low };
    memo = { key, to: Math.max(low, Math.min(high, first.x)), touched: false };
  }
  // 小さい額ほど細かく選べるように、目盛りは比率で刻む
  const slider = el('input', { type: 'range', min: 0, max: K, 'aria-label': '上げる額' });
  const field = el('input', { type: 'text', inputMode: 'decimal', 'aria-label': '上げる額を数字で入れる' });
  const mult = el('span.mult');
  const shoot = el('button.go.fire', { onclick: () => fire() });
  const place = () => { slider.value = Math.round((Math.log(memo.to / low) / Math.log(high / low)) * K); };
  const show = (typing) => {
    const all = memo.to >= high - 0.01;
    mult.textContent = ratio(view, memo.to);
    if (!typing) field.value = unit === 1 ? String(+memo.to.toFixed(2)) : String(Math.round(memo.to * unit));
    slider.setAttribute('aria-valuetext', `${money(memo.to)}、${ratio(view, memo.to)}`);
    shoot.className = 'go fire a-' + (all ? 'allin' : 'raise');
    shoot.replaceChildren(el('b', null, all ? 'オールイン' : ACTION[verb]), ...(memo.touched ? [el('kbd', null, 'Enter')] : []));
  };
  const fire = () => go({ a: memo.to >= high - 0.01 ? 'allin' : verb, x: memo.to, sure: true });
  slider.addEventListener('input', () => { memo.to = tidy(low * (high / low) ** (slider.value / K)); memo.touched = true; show(); });
  field.addEventListener('input', () => {
    const text = field.value.replace(/[,，\s]/g, ''), x = Number(text) / unit;
    if (!text || Number.isNaN(x)) return;
    memo.to = Math.max(low, Math.min(high, x)); memo.touched = true; place(); show(true);
  });
  field.addEventListener('focus', () => field.select());
  field.addEventListener('blur', () => {
    const x = Number(field.value.replace(/[,，\s]/g, '')) / unit;
    if (x > 0 && x < low - 0.005) toast(`ここで上げられる一番小さい額は ${money(low)} なので、${money(low)} にしました`);
    else if (x > high + 0.005) toast(`持っているチップは ${money(high)} までなので、全額にしました`);
    show();
  });
  field.addEventListener('keydown', (e) => { if (e.key === 'Enter' && !e.isComposing) { e.preventDefault(); e.stopPropagation(); fire(); } });
  place(); show();
  return [el('div.slide', null, slider, mult, field, shoot), row];
}
