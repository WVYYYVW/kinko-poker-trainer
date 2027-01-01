/* 実力テスト: 前もって時間をかけて解いておいた 40 問を、採点を伏せたまま続けて解く。
   毎回の対戦と違って全員が同じ難しさの問題を解くので、前の自分と比べられる。問題は scripts/exam.py が作る */
import { tr, trn } from './i18n.js';
import { el, pc, high, store, STREET, SEATS, GRADE, actionLabel, num, pct, two, fail } from './common.js';
import { buildFrames } from './replay.js';
import { Stage } from './stage.js';
import { story, useKeys } from './drill.js';
import { recordView } from './study.js';
import { gradeOf, share, mean } from './measure.js';
import { withTerms } from './terms.js';

/** 問題の版。exam.json を作り直したら増やす (前の版で受けた答えを、今の問題で採点しないため) */
const FORMS = 5, SET = 2;
export const current = (x) => (x.set || 1) === SET;
const PARTS = { pre: tr('プリフロップ'), flop: tr('フロップ'), turn: tr('ターン'), river: tr('リバー') };
const partOf = (x) => (x.r.street === 'preflop' ? 'pre' : x.r.street);
let pool = null;
const load = async () => { pool ||= await (await fetch('exam.json')).json(); return pool; };

export const results = () => store.get('exams', []);
/** 解いている途中のテスト { form, picks } */
export const unfinished = () => { const x = store.get('exam_now', null); return x && current(x) ? x : null; };
const nextForm = () => { const v = results(); return v.length && current(v.at(-1)) ? (v.at(-1).form + 1) % FORMS : 0; };

const minus = (x) => `${x < -0.5 ? '−' : ''}${Math.abs(x).toFixed(0)}`, points = (x) => tr`${minus(x)} 点`;
const best = (r) => Math.max(...r.choices.map((c) => c.ev));
/** 均衡で 1 割以上使う手は、対戦の採点と同じく損に数えない */
const lossOf = (r, i) => (r.choices[i].freq >= 0.1 ? 0 : share(best(r) - r.choices[i].ev, r.pot));
/** でたらめに選んだ時の平均の損 */
const wild = (r) => mean(r.choices.map((_, i) => lossOf(r, i)));
/** 0 = でたらめに選んだ時、100 = 1 度も損をしなかった時 */
const scoreOf = (v) => { const w = v.reduce((s, x) => s + x.wild, 0); return w ? 100 * (1 - v.reduce((s, x) => s + x.loss, 0) / w) : 0; };

/** 点数と、同じ力でもう一度受けた時に収まる幅 (真ん中の 8 割) */
function mark(items, picks) {
  const v = items.map((x, i) => ({ part: partOf(x), loss: lossOf(x.r, picks[i]), wild: wild(x.r) }));
  let seed = 11;
  const pick = () => (seed = (seed * 48271) % 2147483647) % v.length;
  const tries = Array.from({ length: 500 }, () => scoreOf(v.map(() => v[pick()]))).sort((a, b) => a - b);
  return { score: scoreOf(v), low: tries[50], high: tries[449], by: Object.fromEntries(Object.keys(PARTS).map((p) => [p, scoreOf(v.filter((x) => x.part === p))])) };
}
/** 決まった打ち方をした時の点。自分の点の目安にする */
const always = (items, order) => scoreOf(items.map((x) => { const i = order.map((a) => x.r.choices.findIndex((c) => c.action === a)).find((k) => k >= 0) ?? 0; return { loss: lossOf(x.r, i), wild: wild(x.r) }; }));

/** 前回と比べて言えること。2 つの点の差が、両方の幅を合わせた大きさを超えた時だけ、変わったと言う */
function change(now, old) {
  if (!old) return tr('次に受けると、今回との差が分かります。5 組の問題を順に使うので、覚えた答えで点が上がることは当分ありません。');
  const d = now.score - old.score, w = Math.hypot(now.high - now.low, old.high - old.low) / 2;
  return Math.abs(d) <= w ? tr`前回 (${old.score.toFixed(0)} 点) との差は ${d >= 0 ? '+' : '−'}${Math.abs(d).toFixed(0)} 点。偶然でも起きる大きさなので、上達とも後退とも言えません。`
    : d > 0 ? tr`前回 (${old.score.toFixed(0)} 点) より ${d.toFixed(0)} 点上がりました。偶然では起きにくい差です。` : tr`前回 (${old.score.toFixed(0)} 点) より ${(-d).toFixed(0)} 点下がりました。偶然では起きにくい差です。`;
}

/** 点数の帯。0〜100 の中に、自分の点と幅を置く */
function scale(m) {
  const at = (x) => `${Math.max(0, Math.min(100, x))}%`;
  return el('div.scale', { role: 'img', 'aria-label': tr`${m.score.toFixed(0)} 点。幅は ${m.low.toFixed(0)} から ${m.high.toFixed(0)}` },
    el('div.band', { style: `left:${at(m.low)};width:${Math.max(1, Math.min(100, m.high) - Math.max(0, m.low))}%` }), el('div.dot', { style: `left:${at(m.score)}` }),
    el('small.lo', null, '0'), el('small.hi', null, '100'));
}

/** テストを始める (途中のものがあれば続きから)。back = 終わった後に戻る先 */
export async function startExam(root, back) {
  root.replaceChildren(el('p.dim', null, tr('問題を読んでいます…')));
  let forms;
  try { forms = await load(); } catch (e) { fail(tr('問題を読めませんでした')); return back(); }
  const now = unfinished() || { form: nextForm(), set: SET, picks: [] };
  const items = forms[now.form], stage = new Stage(), box = el('div.scene', null, stage.box);
  const ask = () => {
    const n = now.picks.length;
    if (n >= items.length) return finish();
    const { r, view: v } = items[n], me = v.seats.find((s) => s.hero), foe = r.situation === 'rfi' ? null : v.seats.find((s) => s.pos === r.versus && !s.hero);
    const buttons = r.choices.map((c, i) => el('button.a-' + c.action, { onclick: () => { buttons.forEach((b) => { b.disabled = true; }); now.picks.push(i); store.set('exam_now', now); ask(); } }, actionLabel(c.action, c.amount), el('kbd', null, i + 1)));
    const side = el('div.panel', null, el('h2', null, tr('どうしますか？')), el('p', null, trn`${me.name} の席、手札 ${high(r.cards).map((c) => pc(c))}。${foe ? tr`相手は ${foe.name}。` : ''}`), el('p', null, withTerms(tr`ポットは${foe && foe.bet > me.bet ? tr('、出ているベットを含めて') : ''} ${num(r.pot)}BB。${foe && foe.bet > me.bet ? tr`コールするには、あと ${num(Math.min(foe.bet - me.bet, me.stack))}BB 必要です。` : ''}`)),
      el('p.dim', null, tr('答え合わせは、40 問が終わってからまとめて出ます。数字キーでも選べます。')));
    root.replaceChildren(el('div.row', { style: 'justify-content:space-between;margin-bottom:12px' }, el('h1', { style: 'margin:0' }, tr`実力テスト　${n + 1} / ${items.length}`), el('button', { onclick: back }, tr('いったん中断する'))),
      el('div.progressline', { role: 'progressbar', 'aria-valuenow': n, 'aria-valuemin': 0, 'aria-valuemax': items.length }, el('i', { style: `width:${(n / items.length) * 100}%` })),
      el('div.split.drill', null, el('div', null, box, story(v, v.log.length), el('div.acts', null, buttons)), side));
    stage.setup(v);
    stage.paint(buildFrames(v).at(-1));
    stage.turn(me.pos);
    useKeys(side, buttons);
    root.scrollTop = 0;
  };
  const finish = () => {
    const m = mark(items, now.picks), list = results(), old = list.at(-1);
    store.set('exams', [...list, { t: Date.now(), form: now.form, set: SET, picks: now.picks, score: m.score, low: m.low, high: m.high, by: m.by }]);
    store.set('exam_now', null);
    report(root, back, items, now.picks, m, old);
  };
  if (!now.picks.length) store.set('exam_now', now);
  ask();
}

/** 前に受けたテストの結果を開き直す */
export async function openExam(root, k, back) {
  const v = results(), x = v[k];
  try { const forms = await load(); report(root, back, forms[x.form], x.picks, mark(forms[x.form], x.picks), v[k - 1]); } catch (e) { fail(e); }
}

function report(root, back, items, picks, m, old) {
  const rows = items.map((x, i) => { const loss = lossOf(x.r, picks[i]), bb = x.r.choices[picks[i]].freq >= 0.1 ? 0 : best(x.r) - x.r.choices[picks[i]].ev; return { x, i, pick: picks[i], loss, r: { ...x.r, chosen: picks[i], loss: bb, usual: [], grade: gradeOf(bb, x.r.choices[picks[i]].freq, x.r.pot) } }; });
  const miss = rows.filter((q) => !['best', 'good'].includes(q.r.grade)).sort((a, b) => b.loss - a.loss);
  const low = Object.keys(PARTS).sort((a, b) => m.by[a] - m.by[b])[0], detail = el('div'), list = el('div.missing');
  let now = null;
  const draw = () => {
    list.replaceChildren(...miss.map((q) => el('button', { 'aria-pressed': String(now === q), onclick: () => { now = now === q ? null : q; draw(); if (now) detail.scrollIntoView({ block: 'nearest' }); } }, el('b.' + q.r.grade, null, GRADE[q.r.grade]), el('span', null, tr`問 ${q.i + 1}　${STREET[q.r.street]}`), el('span', null, high(q.r.cards).map((c) => pc(c))),
      el('span.dim', null, tr`あなた: ${actionLabel(q.r.choices[q.pick].action, q.r.choices[q.pick].amount)}`), el('b', null, tr`損 ${two(q.r.loss)}BB`))));
    detail.replaceChildren(...(now ? [el('h2', null, tr`問 ${now.i + 1} の分析`), story(now.x.view, now.x.view.log.length), recordView(now.r)] : [el('p.dim', null, miss.length ? tr('左の問題を選ぶと、なぜそうなるかを見られます。') : '')]));
  };
  draw();
  root.replaceChildren(el('div.row', { style: 'justify-content:space-between' }, el('h1', { style: 'margin:0' }, tr('実力テストの結果')), el('button', { onclick: back }, tr('戻る'))),
    el('div.panel.examsum', null, el('p', null, el('b.figure', null, points(m.score)), tr`　同じ力でもう一度受けると、10 回に 8 回は ${minus(m.low)}〜${points(Math.min(100, m.high))}に入ります。`),
      scale(m), el('p', null, change(m, old)),
      el('p', null, tr`目安: 考えずに「チェックかコール」だけを続けると ${points(always(items, ['check', 'call', 'fold']))}、「チェックかフォールド」だけだと ${points(always(items, ['check', 'fold']))}です。`),
      el('p.dim', null, withTerms(tr('でたらめに選んだ時を 0 点、損をした判断が 1 つもない時を 100 点としています。1 問ごとの損は、ポットに対する割合で数えます。マイナスになることもあります。')))),
    el('div.panel', { style: 'margin-top:16px' }, el('h2', null, tr('場面別')), el('div.examby', null, Object.entries(PARTS).map(([p, t]) => el('div', null, el('span', null, t), el('span.track', null, el('i', { style: `width:${Math.max(0, m.by[p])}%` })), el('b', null, points(m.by[p]))))),
      el('p.dim', null, tr`1 つの場面は 6〜16 問だけなので、点の差は大まかな目安です。${m.by[low] < 80 ? tr`次に練習するなら、点の低かった「${PARTS[low]}」からが良さそうです。` : ''}`)),
    el('div.panel', { style: 'margin-top:16px' }, el('h2', null, miss.length ? tr`損をした問題 (${miss.length} 問)` : tr('損をした問題はありませんでした')), el('div.review.open', null, list, detail)));
  root.scrollTop = 0;
}
