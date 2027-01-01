/* レンジ塗り: 席ごとに参加するハンドを自分で塗り、計算の表と重ねて答え合わせする。
   1 手ずつの練習では気づきにくい「全体の広さ」と「境目の形」のずれを見るためのもの */
import { tr, trn } from './i18n.js';
import { el, SEATS, className, combos, pct, two } from './common.js';
import { withTerms } from './terms.js';

/** EV の差がこれより小さい手は、どちらに塗っても正解にする */
const NEAR = 0.05;
const KINDS = { rfi: tr('最初に参加する'), vs_open: tr('オープンされた') };
let kind = 'rfi', pair = '';

window.addEventListener('mouseup', () => { drop?.(); });
let drop = null;

/** data = 計算済みの表、back = 表に戻る */
export function paintQuiz(root, data, back) {
  const kinds = Object.keys(KINDS).filter((k) => data.charts.some((c) => c.kind === k));
  if (!kinds.includes(kind)) kind = kinds[0];
  const list = data.charts.filter((c) => c.kind === kind), id = (c) => `${c.seat}-${c.versus}`;
  const c = list.find((x) => id(x) === pair) || list[0];
  pair = id(c);
  const fold = c.actions.indexOf('fold'), mine = new Array(169).fill(false);
  // 降りる以外で一番良い手の EV と、降りた時の EV の差
  const gain = Array.from({ length: 169 }, (_, h) => Math.max(...c.actions.map((_, a) => (a === fold ? -Infinity : c.ev[a * 169 + h]))) - (fold < 0 ? 0 : c.ev[fold * 169 + h]));
  const stays = Array.from({ length: 169 }, (_, h) => 1 - (fold < 0 ? 0 : c.freq[fold * 169 + h]));
  const wide = (f) => { let s = 0; for (let h = 0; h < 169; h++) s += f(h) * combos(h); return s / 1326; };
  let brush = null, done = false;
  const share = el('b'), side = el('div.panel');
  const cells = Array.from({ length: 169 }, (_, h) => el('div', { role: 'checkbox', tabIndex: -1, 'aria-checked': 'false', onmousedown: (e) => { e.preventDefault(); if (done) return; brush = !mine[h]; drop = () => { brush = null; }; set(h); }, onmouseenter: (e) => { if (brush !== null && e.buttons) set(h); } }, className(h)));
  const set = (h) => { mine[h] = brush; cells[h].className = brush ? 'in' : ''; cells[h].setAttribute('aria-checked', String(brush)); share.textContent = pct(wide((x) => +mine[x]), 0); };
  const again = () => paintQuiz(root, data, back);
  const check = () => {
    done = true;
    let right = 0, all = 0, loss = 0;
    const over = [], under = [];
    cells.forEach((d, h) => {
      const either = Math.abs(gain[h]) < NEAR, yes = gain[h] > 0, ok = either || yes === mine[h];
      // 誰でも降りる手まで数えると、何も塗らなくても高い点になる。参加する手と、塗った手だけで数える
      if (!either && (yes || mine[h])) { all += combos(h); right += ok ? combos(h) : 0; }
      if (!ok) { loss += Math.abs(gain[h]) * combos(h); (mine[h] ? over : under).push(h); }
      d.className = `${mine[h] ? 'in' : ''} ${ok ? (either ? 'either' : 'ok') : mine[h] ? 'over' : 'under'}`;
      d.title = tr`${className(h)}: 参加の EV は降りるより ${gain[h] >= 0 ? '+' : '−'}${two(Math.abs(gain[h]))}BB。計算では ${pct(stays[h], 0)} の割合で参加`;
    });
    const you = wide((h) => +mine[h]), book = wide((h) => stays[h]), big = (v) => v.sort((a, b) => Math.abs(gain[b]) - Math.abs(gain[a])).slice(0, 8).map((h) => `${className(h)} (${two(Math.abs(gain[h]))})`).join(tr('、'));
    side.replaceChildren(...[el('h2', null, tr`一致 ${pct(all ? right / all : 1, 0)}`),
      el('p', null, tr`あなたの広さは ${pct(you, 0)}、計算の表は ${pct(book, 0)} です。`, Math.abs(you - book) < 0.03 ? tr('全体の広さは、よく合っています。') : you > book ? tr('計算より広く参加しています。') : tr('計算より狭めです。')),
      el('p', null, withTerms(tr`違っていた分の損は、配られた 1 ハンドあたり${loss / 1326 < 0.005 ? tr('0.01BB 未満') : tr`平均 ${two(loss / 1326)}BB`}です。`)),
      over.length > 0 && [el('h2', null, tr`参加しすぎ (${over.length} 種類)`), el('p', null, big(over), over.length > 8 ? tr(' など') : '')],
      under.length > 0 && [el('h2', null, tr`降りすぎ (${under.length} 種類)`), el('p', null, big(under), under.length > 8 ? tr(' など') : '')],
      !over.length && !under.length && el('p', null, tr('はっきり間違えたハンドはありません。')),
      el('p.dim', null, tr`かっこの中は、1 回あたりの損 (BB) です。参加しても降りても差が ${NEAR}BB 未満のハンドは、どちらに塗っても正解にしています。`),
      el('div.row', { style: 'margin-top:14px' }, el('button.main', { onclick: again }, tr('もう一度塗る')), el('button', { onclick: () => { const i = list.indexOf(c); pair = id(list[(i + 1) % list.length]); again(); } }, tr('次の席へ')))].flat().filter(Boolean));
    key.replaceChildren(...[['ok in', tr('合っている参加')], ['over in', tr('参加しすぎ')], ['under', tr('降りすぎ')], ['either', tr('どちらでもよい')]].map(([k, t]) => el('span', null, el('i.' + k.replace(' ', '.')), t)));
  };
  const key = el('div.keyline');
  const all = (v) => { if (!done) cells.forEach((_, h) => { brush = v; set(h); }); brush = null; };
  side.append(el('h2', null, tr('塗り終えたら、答え合わせ')), el('p', null, trn`今の広さ: ${share}`), el('p.dim', null, tr('覚えていなくても構いません。先に自分で決めてから表と比べると、どこを勘違いしていたかが残ります。')),
    el('div.row', null, el('button.main', { onclick: check }, tr('答え合わせ')), el('button', { onclick: () => all(false) }, tr('全部消す'))));
  share.textContent = '0%';
  const spot = (x) => SEATS[x.seat] + (x.seat === x.versus ? '' : tr` 対 ${SEATS[x.versus]}`);
  root.replaceChildren(el('div.row', { style: 'justify-content:space-between' }, el('h1', { style: 'margin:0' }, tr('レンジを塗って確かめる')), el('button', { onclick: back }, tr('表に戻る'))),
    el('div.row', { style: 'margin:12px 0' }, kinds.map((k) => el('button', { 'aria-pressed': String(k === kind), onclick: () => { kind = k; pair = ''; again(); } }, KINDS[k]))),
    el('div.row', null, list.map((x) => el('button', { 'aria-pressed': String(x === c), onclick: () => { pair = id(x); again(); } }, spot(x)))),
    el('div.split', { style: 'margin-top:14px' }, el('div', null,
      el('p.ask', null, c.kind === 'rfi' ? tr`${SEATS[c.seat]} で、前の人が全員降りました。参加するハンドを全部塗ってください。` : tr`${SEATS[c.versus]} のオープンに、${SEATS[c.seat]} で続ける (コールか 3ベットする) ハンドを全部塗ってください。`),
      el('p.dim', null, tr('クリックかドラッグで塗れます。右上が同じスート (s)、左下が違うスート (o) です。')), el('div.grid.paint', null, cells), key), side));
  root.scrollTop = 0;
}
