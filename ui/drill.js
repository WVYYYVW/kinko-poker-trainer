/* 復習ドリル: 自分が損をした場面を、答えを伏せてもう一度解く。間をあけて出し直す。
   採点は記録に残っている計算結果で行うので、計算し直しは要らない */
import { tr, trn } from './i18n.js';
import { el, pc, high, store, STREET, ACTION, GRADE, SEATS, actionLabel, num, optionsOf as options } from './common.js';
import { buildFrames, momentsOf, judged } from './replay.js';
import { Stage } from './stage.js';
import { recordView } from './study.js';
import { withTerms } from './terms.js';
import { gradeOf } from './measure.js';

/** 正解するたびに、次に出すまでの日数を延ばす。最後まで正解したら卒業 */
const DAYS = [1, 3, 7, 16];
const SET = 10;
const book = () => store.get('drill', {});
const day = (n = 0) => { const d = new Date(); d.setHours(0, 0, 0, 0); d.setDate(d.getDate() + n); return d.getTime(); };

/** 出題してよい判断か。計算誤差と区別できない小さな損は、覚え直す意味がないので出さない */
const worth = ({ r }) => r.loss / Math.max(1, r.pot) >= Math.max(0.02, r.accuracy == null ? 0.03 : (2 * r.accuracy) / 100);

/** 今日出すカードと、全体の数 */
export function dueCards(list) {
  const b = book(), cards = list.filter(worth);
  const size = (x) => x.r.loss / Math.max(1, x.r.pot);
  return { all: cards.length, done: cards.filter((x) => b[x.key]?.done).length, due: cards.filter((x) => !b[x.key]?.done && !(b[x.key]?.due > day())).sort((x, y) => (b[y.key] ? 1 : 0) - (b[x.key] ? 1 : 0) || size(y) - size(x)) };
}
function note(key, right) {
  const b = book(), c = b[key] || { step: 0 };
  if (!right) b[key] = { step: 0, due: day(1) };
  else if (c.step >= DAYS.length) b[key] = { step: c.step, done: true };
  else b[key] = { step: c.step + 1, due: day(DAYS[c.step]) };
  store.set('drill', b);
  return b[key];
}

/** ここまでの流れを 1 行ずつ */
export function story(v, upto) {
  const rows = [];
  let st = '';
  v.log.slice(0, upto).forEach((e) => {
    if (e.street === 'end') return;
    if (e.street !== st) { st = e.street; rows.push(el('p', null, el('b', null, tr`${STREET[st]}　`))); }
    const me = v.seats.find((s) => s.pos === e.pos);
    rows.at(-1).append(el('span' + (e.action === 'fold' ? '.dim' : ''), null, `${me?.hero ? tr('あなた') : me?.name || SEATS[e.pos]} ${ACTION[e.action]}${e.amount > 0 ? ` ${num(e.amount)}` : ''}`), tr('　'));
  });
  return el('div.story', null, rows);
}

let keys = null;
document.addEventListener('keydown', (e) => {
  if (!keys || !keys.node.isConnected || keys.node.closest('main')?.hidden || e.ctrlKey || e.altKey || e.metaKey || /INPUT|TEXTAREA|SELECT/.test(e.target.tagName)) return;
  const b = /^[1-9]$/.test(e.key) ? keys.choices[Number(e.key) - 1] : (e.key === 'Enter' || e.key === ' ') && e.target.tagName !== 'BUTTON' ? keys.next : null;
  if (b && !b.disabled) { e.preventDefault(); b.click(); }
});
/** 数字キーで選び、Enter か Space で次へ進めるようにする */
export const useKeys = (node, choices, next = null) => { keys = { node, choices, next }; };

/** ドリルを始める。back = 終わった後に戻る先、name = そのボタンの名前 */
export function startDrill(root, list, back, name = tr('成績と復習に戻る')) {
  const queue = dueCards(list).due.slice(0, SET).map((x) => ({ x }));
  const total = queue.length;
  let right = 0, at = 0;
  const stage = new Stage(), box = el('div.scene', null, stage.box);
  const finish = () => {
    const left = dueCards(list).due.length;
    root.replaceChildren(el('div.lesson', null, el('h1', null, tr`復習ドリル: ${total} 問中 ${right} 問正解`),
      el('p', null, right === total ? tr('全部、前より良い手を選べました。日をあけて同じ問題を出すので、忘れた頃にもう一度確かめられます。') : tr('間違えた問題は、明日もう一度出します。正解した問題は、1 日・3 日・7 日・16 日と間をあけて出し直します。')),
      el('p.dim', null, tr('ドリルの正解数は、同じ問題をもう一度解いた結果です。初めての場面での強さとは別なので、成績には入れていません。')),
      el('div.row', { style: 'margin-top:20px' }, left > 0 && el('button.main', { onclick: () => startDrill(root, list, back, name) }, tr`続けて解く (残り ${left} 問)`), el('button' + (left ? '' : '.main'), { onclick: back }, name))));
    root.scrollTop = 0;
  };
  const ask = () => {
    if (at >= queue.length) return finish();
    const { x, again } = queue[at], { r, view: v } = x, me = v.seats.find((s) => s.hero), foe = v.seats.find((s) => s.pos === r.versus && !s.hero);
    const frames = buildFrames(v), k = Math.max(0, momentsOf(v, frames)[x.i] ?? 0);
    const list_ = options(r), best = list_.reduce((b, c) => (c.ev > b.ev ? c : b)), side = el('div.panel');
    // 相手の手札や後のカードは描かない。観察の数字も、その時点のものではないので出さない
    const buttons = list_.map((c, i) => el('button.a-' + c.action, { onclick: () => answer(i) }, actionLabel(c.action, c.amount), el('kbd', null, i + 1)));
    const answer = (i) => {
      const c = list_[i], loss = Math.max(0, best.ev - c.ev), fine = r.facts?.party && loss < r.facts.margin, g = gradeOf(fine || c.freq >= 0.1 ? 0 : loss, fine ? 1 : c.freq ?? (loss < 0.005 ? 1 : 0), r.pot), ok = g === 'best' || g === 'good';
      if (ok && !again) right += 1;
      buttons.forEach((b) => { b.disabled = true; });
      buttons[i].classList.add('picked');
      const s = again ? null : note(x.key, ok);
      if (!ok && !again) queue.push({ x, again: true });
      const next = el('button.main', { onclick: () => { at += 1; ask(); } }, at + 1 < queue.length ? tr('次の問題へ') : tr('結果を見る'), el('kbd', null, 'Space'));
      const before = r.choices[r.chosen], repeat = c.action === before.action && Math.abs(c.amount - before.amount) < 0.005;
      side.replaceChildren(el('h2', null, el('span.' + (ok ? 'good' : 'mistake'), null, ok ? tr('正解') : tr('不正解')), tr`　${actionLabel(c.action, c.amount)} は「${GRADE[g]}」`),
        el('p', null, ok && repeat ? tr('前回と同じ手ですが、均衡でも使う手です。') : ok ? tr`前回は ${actionLabel(before.action, before.amount)} を選び、${r.loss.toFixed(2)}BB 損をしていました。` : repeat ? tr`前回と同じ間違いです。${loss.toFixed(2)}BB の損になります。` : tr`前回は ${actionLabel(before.action, before.amount)}。今回の手も ${loss.toFixed(2)}BB の損になります。`),
        el('p.dim', null, again ? tr('さっき間違えた問題の解き直しなので、正解数には数えません。') : s.done ? tr('間をあけて 5 回続けて正解したので、この問題は卒業です。') : ok ? tr`次は ${DAYS[s.step - 1]} 日後に出します。` : tr('この回の最後と、明日もう一度出します。')),
        el('div.row', null, next, el('button', { onclick: () => document.dispatchEvent(new CustomEvent('review', { detail: { match: x.match, seq: x.seq, at: x.i, records: true, mode: x.rules.mode } })) }, tr('このハンドを卓で見る'))),
        el('hr'), recordView(r));
      useKeys(side, [], next);
      side.scrollIntoView({ block: 'nearest' });
    };
    side.append(el('h2', null, tr('あなたの番です。どうしますか？')),
      el('p', null, trn`${me.name} の席、手札 ${high(r.cards).map((c) => pc(c))}。${foe ? tr`相手は ${foe.name}。` : ''}`),
      el('p.dim', null, withTerms(tr`ポット ${num(r.pot)}BB。前に「${GRADE[r.grade]}」と採点された場面です。`)),
      el('p.dim', null, tr('数字キーでも選べます。')));
    root.replaceChildren(el('div.row', { style: 'justify-content:space-between;margin-bottom:12px' }, el('h1', { style: 'margin:0' }, tr`復習ドリル　${again ? tr('解き直し') : `${at + 1} / ${total}`}`), el('button', { onclick: back }, tr('やめる'))),
      el('div.split.drill', null, el('div', null, box, story(v, judged(v)[x.i] ?? 0), el('div.acts', null, buttons)), side));
    stage.setup({ ...v, seats: v.seats.map((s) => ({ ...s, stats: undefined })) });
    stage.paint(frames[k]);
    stage.turn(me.pos);
    useKeys(side, buttons);
    root.scrollTop = 0;
  };
  ask();
}
