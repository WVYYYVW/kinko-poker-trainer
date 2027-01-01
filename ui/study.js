/* 1 判断の分析。プレイ中の分析欄・対戦の分析・復習・ソルバーで共通に使う。
   採点と正解 → なぜ → 次は → 選択肢の比較、までを開いた時に見せ、数字の確認はすべて「もっと詳しく」に畳む。
   正解・理由・次の一言は because.js だけが決める。ここでは別の答えを作らない */
import { tr, trc, trn, show as said } from './i18n.js';
import { el, pc, num, pct, two, high, foe, GRADE, SEATS, STREET, actionLabel, bestOf, optionsOf, checkList, askClaude, cls, className, colors, combos, kindName, store } from './common.js';
import { withTerms } from './terms.js';
import { answer, apart, blurred, brief, right, ofPot } from './because.js';

const p0 = (x) => pct(x, 0);
const bb = (x) => `${x < 0 ? '−' : ''}${Math.abs(x).toFixed(2)}BB`;
const same = (a, b) => a === b || (a.action === b.action && Math.abs(a.amount - b.amount) < 0.005);

/** 開け閉めを覚えておく折りたたみ。中身は開いた時に作る */
const opened = new Set();
export function fold(id, title, build) {
  const box = el('div.inner');
  const d = el('details.fold', { open: opened.has(id), ontoggle: () => { if (d.open) { opened.add(id); if (!box.firstChild) box.append(...[build()].flat(3).filter(Boolean)); } else opened.delete(id); } }, el('summary', null, title), box);
  if (d.open) box.append(...[build()].flat(3).filter(Boolean));
  return d;
}

// ---- 結論
/** 相手の答え方の帯。縦線は、降ろすだけで得になる境目 */
const answers = (show, name) => el('div.answers', null, el('small', null, tr`${apart(name)}への${show.seat != null ? tr` ${SEATS[show.seat]} の` : tr('相手の')}答え方`), mixBar(show.mix, show.need), show.need != null && el('small', null, tr`縦線 (${p0(show.need)}) を超えて降りれば、手の強さに関係なく得`));
/** 行動する前のヒント。r = 一番良い手を採点と同じ形にまとめたもの。理由は、行動した後の分析と同じ文になる。
    良し悪しを決められない場面 (r がない、または保留) では、計算の目安だけを出す */
export function hintView(r, { checks, choices, f = num, many = 1, rough = false }) {
  if (!r || r.grade === 'unsure' || blurred(r).length) return adviceView(checks, choices, f, many, rough, r?.facts?.party);
  const say = brief(r, f), ok = right(r), top = bestOf(r).ev, rest = r.choices.filter((c) => !ok.some((q) => same(q, c))).map((c) => c.ev);
  const show = say.show != null && r.facts.replies.find((y) => y.action === say.show), name = (a) => actionLabel(r.choices[a].action, r.choices[a].amount, f);
  return el('div.study', null, el('div.verdictline.best', null, el('div', null, el('span.badge', null, tr('おすすめ')), el('b.fix', null, said(ok.slice(0, 3).map((c) => actionLabel(c.action, c.amount, f)).join(tr(' か '))))),
    el('p', null, ok.length > 1 ? tr('価値はほぼ同じで、どれを選んでも損はありません。') : tr`次に良い手より、平均で ${bb(top - Math.max(...rest))} 良くなります。`)),
  say.why.length > 0 && [el('h2', null, tr('なぜ')), say.why.map((t) => el('p', null, withTerms(t)))], show && answers(show, name(say.show)));
}
/** 良し悪しを決めない場面での目安と、理由 1 つ */
function adviceView(checks, choices, f, many, rough, crowd) {
  const top = checks.find((c) => c.id === 'clear_best');
  if (!top || top.action == null) return null;
  const name = (a) => actionLabel(choices[a].action, choices[a].amount, f), near = top.verdict === 'supported' ? [] : top.values.slice(2).filter((a) => a !== top.action);
  const own = checks.find((c) => c.action === top.action && c.verdict === 'supported' && c.id !== 'clear_best' && c.id !== 'blocker');
  // 降りる・チェックが良い時は、ほかの手が成り立たないことが理由になる。一緒にすすめている手の悪い所は、理由にしない
  const why = own || ['odds_trap', 'odds', 'value_none', 'value', 'fold_only', 'all_fold'].map((id) => checks.find((c) => c.id === id && c.action !== top.action && !near.includes(c.action) && c.verdict === 'refuted')).find(Boolean);
  // rough = 先にコールした人を計算に入れていないので、おすすめとは言わない
  return el('div.verdictline.' + (rough ? 'unsure' : 'best'), null, el('div', null, el('span.badge', null, rough ? tr('2 人なら') : tr('おすすめ')), el('b.fix', null, said((near.length ? [top.action, ...near] : [top.action]).slice(0, 2).map(name).join(tr(' か '))))),
    el('p', null, near.length ? (top.values[0] < 0.02 || !crowd ? tr('価値はほぼ同じで、どちらを選んでも損はありません。') : tr`見積もりでは ${name(top.action)} が ${bb(top.values[0])} 上ですが、誤差 (${bb(top.values[1])}) より小さい差なので、どちらが良いとは言い切れません。`) : tr`次に良い手より、平均で ${bb(top.values[0])} 良くなります。`), (why || !near.length) && el('p', null, why ? withTerms(say(why, name, many)[1]) : tr('1 つに絞れる理由は、数字では見つかりませんでした。')));
}

// ---- 選択肢の比較
/** 差の大きさを、採点と同じ区切りの言葉にする */
const gradeOf = (x) => (x < 0.02 ? 'good' : x < 0.06 ? 'inaccuracy' : x < 0.15 ? 'mistake' : 'blunder');
/** 選択肢ごとの損。棒の目盛りはどの場面でも同じ (右端がポットの 20%) なので、別の判断とも長さで比べられる */
function compare(r, f) {
  const b = bestOf(r), list = optionsOf(r), own = list !== r.choices, ok = right(r), pot = Math.max(1, r.pot), haze = blurred(r);
  const rough = list.some((c) => ok.includes(c) && b.ev - c.ev >= 0.05), all = list.map((c, i) => ({ c, me: own ? c.own : i === r.chosen, good: ok.includes(c) || (r.loss < 0.005 && r.grade !== 'unsure' && (own ? c.own : i === r.chosen)) }));
  // 棒は、いつもの目盛り (右端がポットの 20%) に入りきらない時だけ、一番大きい損に合わせて縮める
  const full = Math.max(0.2, ...all.filter((q) => !q.good).map(({ c, me }) => (me && r.loss >= 0.005 ? r.loss : b.ev - c.ev) / pot));
  return el('div.compare', null, all.map(({ c, me, good }) => {
    const gap = me && r.loss >= 0.005 ? r.loss : b.ev - c.ev, x = gap / pot, g = gradeOf(x);
    return el('div' + (me ? '.me' : ''), null, el('span', null, actionLabel(c.action, c.amount, f), me && el('em', null, tr('あなた'))),
      r.grade === 'unsure' ? [el('span', null, el('u', { style: `width:${Math.min(1, x / full) * 100}%` })), el('b', null, gap < 0.005 ? '' : `−${two(gap)}BB`), el('span')]
        : good ? [el('span'), el('b', null, ''), el('b.good', null, tr('正解'))]
        : !me && gap < (r.facts?.margin ?? 0) && x < 0.02 ? [el('span'), el('b', null, `−${gap < 0.01 ? '0.01' : two(gap)}BB`), el('span.dim', { title: tr`計算の誤差 (${two(r.facts.margin)}BB) より小さい差なので、正解との優劣は決められません` }, tr('ほぼ同じ'))]
        : haze.includes(c) && x >= 0.02 ? [el('span', null, el('u', { style: `width:${Math.min(1, x / full) * 100}%` })), el('b', null, `−${two(gap)}BB`), el('span.dim', { title: tr`見積もりの誤差 (${two(r.facts.margin)}BB) より小さい差なので、間違いとは言えません` }, tr('誤差の内'))]
        : [el('span.' + g, null, el('u', { style: `width:${Math.max(0.02, Math.min(1, x / full)) * 100}%` })), el('b', null, `−${gap < 0.01 ? '0.01' : two(gap)}BB`), el('span.' + g, { title: tr`損は、行動する前のポットの ${pct(x)}` }, GRADE[g], el('small', null, ofPot(x)))]);
  }), el('p.dim', null, r.grade !== 'unsure' && all.some((q) => !q.good) && tr`右端は、損が${r.street === 'preflop' ? tr('行動する前の') : ''}ポットの何 %${all.some(({ c, good }) => !good && (b.ev - c.ev) / pot >= 0.995) ? tr(' (または何倍)') : ''} かです。採点はこれで決まります (2% 未満は良い、6% 未満は不正確、15% 未満はミス、それ以上は大きなミス)。`,
    own ? tr`「あなた」の行だけは、あなたが決めた額で計算し直した結果です。ほかの行との ${two(Math.max(0.02, r.facts?.margin ?? 0))}BB くらいまでの差には、意味がありません。` : rough && tr('均衡で混ぜて使う手は、どれも正解とします。計算に残った小さな差は、損に数えていません。')));
}

// ---- 理由
const MARK = { supported: tr('はい'), refuted: tr('いいえ'), unclear: tr('微妙') };
/** 残っている相手の人数。3 人以上のポットの記録だけが rivals を持つ */
export const foesOf = (facts) => facts?.rivals?.length || 1;
/** 検証 1 件を、題と 1〜2 文にする。判定 (v) ごとに言い切ってよい範囲が違う。many = 残っている相手の人数 */
function say(c, name, many = 1) {
  const [x, y, z] = c.values, n = c.action == null ? '' : name(c.action), pick = (s, r, u) => ({ supported: s, refuted: r, unclear: u })[c.verdict];
  const pt = (d) => tr`${Math.abs(d * 100).toFixed(1)} ポイント`;
  switch (c.id) {
    case 'clear_best': return c.verdict === 'supported' ? [tr('ほかの手との差'), tr`次に良い手より ${bb(x)} 高く、計算の誤差 (${bb(y)}) を超えています。`]
      : [tr('ほかの手との差'), tr`${c.values.slice(2).map((a) => name(a)).join(tr('・'))} は、計算の誤差より小さい差で並んでいます。どれを選んでも、損得は変わりません。`];
    case 'odds': return [tr('コールに必要な勝率'), tr`必要なのは ${pct(y)}、${many > 1 ? tr`このハンドが、残っている ${many} 人全員に勝つ割合` : tr('このハンドの勝率')}は ${pct(x)}。${pick(tr('足りています。'), tr('足りません。'), tr('ほぼ同じで、勝率だけでは決められません。'))}`];
    case 'odds_trap': return [tr('勝率だけで決めてよいか'), tr`勝率は足りていますが、コールの EV は ${bb(x)} で、降りるより損です。この先のベットや後ろの人の動きまで考えると、勝率どおりにはポットを取れません。`];
    case 'value': return [tr('コールされても勝てるか'), tr`${many > 1 ? tr`だれか 1 人が ${n} にコールした時、その手に対する勝率は` : tr`${n} にコールしてくる手に対する勝率は`} ${pct(x)}。${pick(tr('半分を超えるので、弱い手からチップを取るバリューになります。'), tr('半分に届かないので、バリューにはなりません。'), tr('半分に近く、どちらとも言えません。'))}`];
    case 'value_none': return [tr('コールされても勝てるか'), tr`${n} には、均衡の${many > 1 ? tr('相手はだれも、') : tr('相手は')}ほとんどコールしません。弱い手からチップを取るバリューにはなりません。`];
    case 'fold_only': return [tr('降ろすだけで得か'), tr`${n} に相手が降りる割合は ${pct(x)}、それだけで得になる境目は ${pct(y)}。${pick(tr('超えています。'), tr('届きません。コールされた後の強さも要ります。'), tr('境目に近く、決められません。'))}`];
    case 'all_fold': return [tr('全員が降りるだけで得か'), tr`${n} に全員が降りる割合は ${pct(x)}、それだけで得になる境目は ${pct(y)}。${pick(tr('超えています。'), tr('届かないので、参加された後の強さも要ります。'), tr('境目に近く、決められません。'))}`];
    case 'bluff': return [tr('ブラフになっているか'), tr`${n} で相手が降りる手は、今のあなたの手に平均で ${pct(x)} 勝っています。${pick(tr('今は負けている手を降ろせています。'), tr('勝っている手ばかり降ろしていて、ブラフとしては働いていません。'), tr('どちらとも言えません。'))}`];
    case 'denial': return [tr('逆転の目を消せるか'), tr`${n} で相手が降りる手には、平均で ${pct(x)} の割合で逆転される目があります。${pick(tr('逆転される分を、その場で消せています。'), tr('元々ほとんど逆転されないので、降ろす意味は小さい手です。'), tr('消せる分は、わずかです。'))}`];
    case 'limp_quiet': return [tr('リンプで安く見られるか'), tr`リンプした後、だれにもレイズされない割合は ${pct(x)}。${pick(tr('たいてい 1BB のままフロップを見られます。'), tr('レイズされることのほうが多いので、安く見られるとは限りません。'), tr('半々に近い割合です。'))}`];
    case 'blocker': return [tr('持っているカードの影響'), tr`この手札だと相手が ${n} に降りる割合は ${pct(x)}、同じくらいの勝率のほかの手では ${pct(y)}。${pick(tr`${pt(x - y)}だけ降りやすくなっています。`, tr`${pt(x - y)}だけ降りにくくなっています。`, tr('違いは小さく、影響があるとは言えません。'))}`];
    case 'blocker_range': return [tr('レンジ全体でのブロッカー'), tr`相手を降りやすくする手札ほど攻めている、という関係の強さは ${x.toFixed(2)} (1 に近いほど強く、0 なら無関係)。${pick(tr('関係が見られます。'), tr('逆の関係です。'), tr('はっきりした関係はありません。'))}`];
    case 'range_adv': return [tr('レンジ全体の有利'), tr`レンジ全体の勝率は、あなた ${pct(x)}、相手 ${pct(y)}。${pick(tr('あなたの側が有利です。'), tr('相手の側が有利です。'), tr('ほぼ互角です。'))}`];
    case 'range_many': return [tr('レンジ全体の有利'), tr`あなたのレンジ全体が、残っている全員に勝つ割合は ${pct(x)}。${many + 1} 人の力が互角なら 1 人 ${pct(y)} なので、${pick(tr('あなたの側が有利です。'), tr('あなたの側が不利です。'), tr('ほぼ互角です。'))}`];
    case 'nut_adv': return [tr('とても強い手の多さ'), tr`勝率 80% を超える手の割合は、あなた ${pct(x)}、相手 ${pct(y)}。${pick(tr('あなたのほうが多く持っています。'), tr('相手のほうが多く持っています。'), tr('差はわずかです。'))}`];
    default: return [c.claim, c.detail];
  }
}
const reason = (c, name, many) => { const [t, s] = say(c, name, many), m = MARK[c.verdict]; return el('li.' + c.verdict, null, el('b', null, t), el('i', null, m), el('p', null, withTerms(s))); };

/** 数字で確かめたこと。選んだ手 → 一番良い手 → 全体の順。ほかの手は others が真の時だけ畳んで出す */
export function reasons(checks, choices, { best, chosen, others = false, f = num, many = 1 } = {}) {
  if (!checks.length || !checks[0].id) return checkList(checks); // 前の版で記録した判断
  const name = (a) => actionLabel(choices[a].action, choices[a].amount, f), rest = checks.filter((c) => !['blocker_range', 'clear_best'].includes(c.id));
  const about = (a) => rest.filter((c) => c.action === a);
  const wide = rest.filter((c) => c.action == null), other = choices.map((_, a) => a).filter((a) => a !== best && a !== chosen && about(a).length);
  const part = (title, list) => list.length > 0 && el('section', null, el('h3', null, title), el('ul.reasons', null, list.map((c) => reason(c, name, many))));
  const deep = checks.find((c) => c.id === 'blocker_range');
  return el('div', null,
    chosen != null && chosen !== best && part(tr`${name(chosen)} (あなたの手) について`, about(chosen)),
    part(tr`${name(best)}${chosen === best ? tr(' (あなたの手)') : ''} について`, about(best)),
    others && other.map((a) => part(tr`${name(a)} について`, about(a))),
    part(tr('手全体の強さについて'), wide),
    deep && fold('deep', tr('ブロッカーの影響を、手全体で確かめる'), () => [el('ul.reasons', null, reason(deep, name)), el('p.dim', null, tr('1 つの手の例だけで「ブロッカーが理由」と決めないための確認です。勝率が近い手どうしで比べています。関係があっても、それが原因とは限りません。'))]),
    el('p.dim', null, tr('「はい」は、その問いが数字で成り立つという意味です。手の良し悪しではありません。良い手にも「いいえ」は付きます。')));
}

// ---- 相手の応じ方
const SHOW = { fold: trc('降りる', '帯'), check: tr('チェック'), call: tr('コール'), limp: tr('リンプ'), bet: tr('ベット'), raise: tr('レイズ'), allin: tr('オールイン') };
/** 割合の帯。mark = 境目の線 */
export function mixBar(mix, mark) {
  const col = colors(mix.map((m) => m[0]));
  return el('div.mix', null, el('div.strip', null, mix.map(([a, , w], i) => w > 0.004 && el('i', { style: `flex:${w} 0 0;background:${col[i]}`, title: `${SHOW[a]} ${p0(w)}` })), mark > 0 && mark < 1 && el('u', { style: `left:${mark * 100}%`, title: tr('降りるだけで得になる境目') })),
    el('small', null, mix.filter((m) => m[2] > 0.004).map(([a, x, w], i, v) => `${SHOW[a]}${x > 0 && v.filter((q) => q[0] === a).length > 1 ? ` ${num(x)}` : ''} ${p0(w)}`).join(trc('　', '帯の内訳'))));
}
const partList = (v, n = 6) => v.slice().sort((a, b) => b[1] - a[1]).slice(0, n).map(([k, w]) => `${kindName(k)} ${p0(w)}`).join(tr('、'));

export function replyView(facts, choices, { best, chosen, versus, f = num } = {}) {
  const name = (a) => actionLabel(choices[a].action, choices[a].amount, f);
  const many = foesOf(facts), of = (x) => facts.replies.filter((y) => y.action === x.action);
  // 3 人以上のポットでは、1 人ずつではなく、全員が降りる割合を境目と比べる
  const all = (x) => el('p', null, withTerms(tr`前の人が全員降りた時の割合です。全員が降りる割合は ${p0(of(x).reduce((p, y) => p * y.mix[0][2], 1))} で、${p0(x.need)} を超えれば、手の強さに関係なく得です。`));
  const one = (x) => el('div.reply', null, el('b', null, x.seat != null && of(x).length > 1 ? `${name(x.action)} → ${SEATS[x.seat]}` : name(x.action)),
    mixBar(x.mix, many > 1 ? null : x.need), many > 1 && x.called != null && el('p', null, tr`この人が受けた時の勝率は ${p0(x.called)}。`), many > 1 && x.need != null && all(x),
    many < 2 && x.need != null && el('p', null, withTerms(tr`境目の線 (${p0(x.need)}) より多く降りるなら、手の強さに関係なく得です。${x.called == null ? '' : tr`受けられた時の勝率は ${p0(x.called)}。`}`)),
    many < 2 && x.need == null && x.called != null && el('p', null, tr`参加された時の勝率は ${p0(x.called)}。`),
    x.callers.length > 0 && el('p', null, el('small', null, tr('受ける手')), partList(x.callers)), x.folders.length > 0 && el('p', null, el('small', null, tr('降りる手')), partList(x.folders)));
  const first = facts.replies.filter((x) => x.action === best || x.action === chosen).sort((a, b) => (b.action === best) - (a.action === best)), rest = facts.replies.filter((x) => !first.includes(x));
  return el('div', null, facts.foe_parts.length > 0 && el('p', null, el('small', null, tr`${many > 1 ? (versus == null ? trc('主な相手の ', '席なし') : tr('主な相手の ')) : ''}${versus == null ? tr('相手') : SEATS[versus]}が持っていそうな手`), partList(facts.foe_parts)),
    first.map(one), rest.length > 0 && (first.length ? fold('others', tr('ほかの選択肢への応じ方'), () => rest.map(one)) : rest.map(one)),
    el('p.dim', null, tr('均衡どおりに打つ相手の場合です。あなたの手札にあるカードは、相手の手から除いて数えています。')));
}

// ---- レンジ
let mode = 'play', only = null;
/** 13×13 の表。戦略・EV・勝率・相手のレンジを切り替え、行動で絞り込める。
    o = { names, amounts, grid, range, evs, eqs, foe, selected, onpick, f } */
export function explorer(o) {
  const { names, amounts, grid, range, evs = [], eqs = [], foe = [], f = num } = o, col = colors(names), na = names.length;
  const box = el('div.explore'), top = Math.max(...range, 1e-6), topFoe = Math.max(...foe, 1e-6);
  const has = (c) => range[c] / top > 0.005, ev = (c) => { let s = 0; for (let a = 0; a < na; a++) s += grid[a * 169 + c] * (evs[a * 169 + c] || 0); return s; };
  const tabs = [['play', tr('戦略')], evs.length && ['ev', 'EV'], eqs.length && ['eq', tr('勝率')], foe.length && ['foe', tr('相手のレンジ')]].filter(Boolean);
  const totals = names.map((_, a) => { let s = 0, w = 0; for (let c = 0; c < 169; c++) { const k = range[c] * combos(c); s += k * grid[a * 169 + c]; w += k; } return w ? s / w : 0; });
  const read = el('p.read', { 'aria-live': 'polite' });
  const tell = (c) => {
    if (c == null) { read.replaceChildren(tr('マスにカーソルを置くと、そのハンドの数字が出ます。')); return; }
    const v = [`${names.map((n, a) => [actionLabel(n, amounts[a], f), grid[a * 169 + c], evs[a * 169 + c]]).filter((x) => x[1] > 0.005).sort((x, y) => y[1] - x[1]).map(([n, w, e]) => `${n} ${p0(w)}${e == null ? '' : ` (EV ${two(e)})`}`).join(tr('、'))}`];
    if (eqs.length) v.push(tr`勝率 ${p0(eqs[c])}`);
    if (foe.length && mode === 'foe') v.push(tr`相手が持つ割合 ${p0(foe[c])}`);
    read.replaceChildren(el('b', null, className(c)), c === o.selected && o.mine !== false ? tr(' (あなたの手)　') : tr('　'), has(c) || mode === 'foe' ? v.join(trc('。', '並び')) : tr('この場面までには、ほとんど持っていないハンドです'));
  };
  const draw = () => {
    const m = tabs.some((t) => t[0] === mode) ? mode : 'play', best = Math.max(0.01, ...Array.from({ length: 169 }, (_, c) => (has(c) && evs.length ? Math.abs(ev(c)) : 0)));
    if (only !== null && only >= na) only = null;
    const cells = Array.from({ length: 169 }, (_, c) => {
      const d = el('div', { 'aria-label': className(c) }, className(c)), fill = (rgb, a) => { d.style.background = `linear-gradient(rgba(${rgb},${a}),rgba(${rgb},${a})), var(--cell)`; d.className = a > 0.42 ? 'in' : 'pale'; };
      if (m === 'foe') { const w = foe[c] / topFoe; if (w > 0.005) { d.style.background = `linear-gradient(var(--series1),var(--series1)) bottom / 100% ${Math.max(12, w * 100)}% no-repeat, var(--cell)`; d.className = w > 0.6 ? 'in' : 'pale'; } }
      else if (has(c)) {
        if (m === 'ev') { const x = ev(c); fill(x < 0 ? '216,98,47' : '42,120,214', 0.1 + 0.85 * Math.min(1, Math.abs(x) / best)); }
        else if (m === 'eq') { const x = eqs[c]; fill(x < 0.5 ? '216,98,47' : '42,120,214', 0.06 + 0.9 * Math.min(1, Math.abs(x - 0.5) * 2)); }
        else {
          let at = 0;
          const stops = names.map((_, a) => { const w = grid[a * 169 + c] * 100, s = `${only === null || only === a ? col[a] : 'transparent'} ${at}% ${at + w}%`; at += w; return s; });
          d.style.background = `linear-gradient(90deg, ${stops.join(',')}) bottom / 100% ${Math.max(12, (range[c] / top) * 100)}% no-repeat, var(--cell)`;
          // 色が文字の高さに届かないマスは、地の色の上でも読める文字にする
          d.className = range[c] / top > 0.6 && (only === null || grid[only * 169 + c] > 0.35) ? 'in' : 'pale';
        }
      }
      if (c === o.selected) d.classList.add('sel');
      return d;
    });
    const g = el('div.grid', null, cells), at = (e) => { const k = cells.indexOf(e.target); return k < 0 ? null : k; };
    g.addEventListener('mouseover', (e) => { const c = at(e); if (c !== null) tell(c); });
    g.addEventListener('mouseleave', () => tell(o.selected));
    g.addEventListener('click', (e) => { const c = at(e); if (c === null) return; tell(c); o.onpick?.(c); });
    if (o.onpick) g.style.cursor = 'pointer';
    box.replaceChildren(...[
      tabs.length > 1 && el('div.tabs', null, tabs.map(([k, t]) => el('button', { 'aria-pressed': String(k === m), onclick: () => { mode = k; draw(); } }, t))),
      m === 'play' && el('div.legend.pick', null, names.map((n, a) => el('button', { 'aria-pressed': String(only === a), title: tr('押すと、この行動だけを表示します'), onclick: () => { only = only === a ? null : a; draw(); } }, el('i', { style: `background:${col[a]}` }), `${actionLabel(n, amounts[a], f)} ${pct(totals[a])}`))),
      g, m === 'ev' ? heat(`−${two(best)}BB`, '0', `+${two(best)}BB`) : m === 'eq' && heat('0%', '50%', '100%'), read,
      el('p.dim', null, withTerms({ play: tr`色が行動、色の高さがその手をここまで持っている割合です。${o.selected != null && o.mine !== false ? tr('枠が付いたマスが、あなたの手です。') : ''}${eqs.length ? tr('同じマスでもスートで打ち方が変わる手は、平均を出しています。') : ''}`, ev: tr`濃いほど EV が高い手です (最も高い手で ${best.toFixed(1)}BB)。橙は 0 より低い手です。`, eq: tr('青は勝率が半分より上、橙は下の手です。濃いほど半分から離れています。'), foe: tr('均衡どおりに打つ相手が、この場面まで持っている手です。高さが割合を表します。') }[m]))].filter(Boolean));
    tell(o.selected ?? null);
  };
  draw();
  return box;
}

/** 色の濃さが表す範囲 */
const heat = (low, mid, high) => el('div.heat', null, el('small', null, low), el('i'), el('small', null, high), el('small.mid', null, mid));

/** 手の種類ごとの打ち方と、両者の割合 */
export function kindTable(kinds, choices, who = [tr('あなた'), trc('相手', '狭い列')]) {
  const names = choices.map((c) => c.action);
  return el('div', null, el('div.kinds', null, el('div.head', null, [tr('手の種類'), ...who, tr`${who[0]} の側の打ち方`].map((x) => el('span', null, x))),
    kinds.map((g) => el('div' + (g.own ? '.me' : g.mine < 0.01 ? '.few' : ''), null, el('span', null, kindName(g.name)), el('span', null, p0(g.mine)), el('span', null, p0(g.foe)), g.mine < 0.001 ? el('span.dim', null, '—') : mixBar(g.play.map((w, a) => [names[a], choices[a].amount, w]))))),
    el('p.dim', null, tr('割合は、それぞれのレンジ全体に占める分です。薄い行は 1% に満たない種類で、打ち方の数字は参考程度に見てください。')));
}

/** 勝率の分布。両者の手が、強い側と弱い側のどちらに寄っているか */
export function bandChart(bands, who = [tr('あなた'), tr('相手')], many = 1) {
  const top = Math.max(...bands.flatMap((b) => [b.mine, b.foe]), 0.01), at = [0, 1, 2, 3, 4].map((i) => bands.find((b) => b.name.startsWith(`${i * 20}〜`)) || { name: tr`${i * 20}〜${i * 20 + 20}%`, mine: 0, foe: 0 });
  return el('div', null, el('div.legend', null, el('span', null, el('i', { style: 'background:var(--series1)' }), who[0]), el('span', null, el('i', { style: 'background:var(--series2)' }), who[1])),
    el('div.bands', null, at.map((b) => el('div' + (b.own ? '.me' : ''), null, el('div.pair', null, [['mine', 1], ['foe', 2]].map(([k, s]) => el('i', { title: `${who[s - 1]} ${p0(b[k])}`, style: `height:${Math.max(1, (b[k] / top) * 100)}%;background:var(--series${s})` }, el('span', null, p0(b[k]))))), el('small', null, b.name)))),
    el('p.dim', null, withTerms(tr`横は${many > 1 ? tr('ほかの全員に勝つ割合') : tr('勝率')}、高さはその${many > 1 ? tr('区切り') : tr('勝率')}の手がレンジに占める割合です。右に寄っている側ほど、強い手を多く持っています。` + (bands.some((b) => b.own) ? tr('太字の区切りに、あなたの手が入っています。') : ''))));
}

// ---- 理由を先に自分で考える
/** 数字で成り立つか成り立たないかがはっきりした検証だけを、○✕ の問題にする。決められないものは出さない */
const ASK = {
  odds: () => tr('このハンドの勝率は、コールに必要な勝率に足りている'),
  value: (n) => tr`${n} にコールしてくる手に、半分を超えて勝てる`,
  fold_only: (n) => tr`${n} は、相手が降りる分だけで得になる`,
  all_fold: (n) => tr`${n} は、全員が降りる分だけで得になる`,
  bluff: (n) => tr`${n} で、今は負けている手を降ろせる`,
  denial: (n) => tr`${n} で降りる手には、逆転の目がまだかなりある`,
  limp_quiet: () => tr('リンプすれば、たいてい 1BB のままフロップを見られる'),
  blocker: (n) => tr`この手札を持っていると、相手は ${n} に降りやすくなる`,
  range_adv: () => tr('レンジ全体の勝率では、あなたの側が有利'),
  range_many: () => tr('レンジ全体で、1 人ぶんの取り分より多く勝てる'),
  nut_adv: () => tr('とても強い手 (勝率 80% 超) は、あなたの側のほうが多い'),
};
const tried = new WeakMap();
/** 問題。答えるか「答えを見る」を押したら done を呼ぶ */
function guess(r, name, done) {
  const best = r.choices.reduce((b, c, i) => (c.ev > r.choices[b].ev ? i : b), 0);
  const list = r.checks.filter((c) => ASK[c.id] && c.verdict !== 'unclear').sort((a, b) => rank(a) - rank(b)).slice(0, 4);
  function rank(c) { return c.action === best ? 0 : c.action === r.chosen ? 1 : c.action == null ? 2 : 3; }
  if (!list.length) return null;
  const picked = new Array(list.length).fill(null);
  const go = el('button.main', { disabled: true, onclick: () => {
    const right = list.filter((c, i) => picked[i] === (c.verdict === 'supported')).length, sum = store.get('guessed', { right: 0, all: 0 });
    store.set('guessed', { right: sum.right + right, all: sum.all + list.length });
    tried.set(r, { list, picked, right });
    done();
  } }, tr('答え合わせ'));
  return el('div.guess', null, el('p', null, tr('数字を見る前に考えてみましょう。この場面で、次のことは成り立つでしょうか？')),
    list.map((c, i) => {
      const b = [[tr('○ 成り立つ'), true], [tr('✕ 成り立たない'), false]].map(([t, v]) => el('button', { 'aria-pressed': 'false', onclick: () => { picked[i] = v; b.forEach((x, k) => x.setAttribute('aria-pressed', String((k === 0) === v))); go.disabled = picked.includes(null); } }, t));
      return el('div.ask', null, el('span', null, withTerms(ASK[c.id](c.action == null ? '' : name(c.action)))), el('span.row', null, b));
    }),
    el('div.row', null, go, el('button', { onclick: () => { tried.set(r, {}); done(); } }, tr('答えを見る'))));
}
function guessed(r) {
  const t = tried.get(r), sum = store.get('guessed', { right: 0, all: 0 });
  if (!t?.list) return null;
  return el('p.note', null, tr`${t.list.length} 問中 ${t.right} 問正解。`, t.list.map((c, i) => (picked(t, i) ? null : tr`「${ASK[c.id](c.action == null ? '' : actionLabel(r.choices[c.action].action, r.choices[c.action].amount))}」は${c.verdict === 'supported' ? tr('成り立ちます') : tr('成り立ちません')}。`)), tr`数字は下のとおりです。通算では ${sum.all} 問中 ${sum.right} 問 (${p0(sum.right / Math.max(1, sum.all))})。`);
}
const picked = (t, i) => t.picked[i] === (t.list[i].verdict === 'supported');

const LESSON = { rfi: ['open', tr('参加するハンドを選ぶ')], vs_open: ['defend', tr('オープンされた時の対応')], vs_jam: ['push', tr('短いスタックの戦い方')], facing: ['odds', tr('コールに必要な勝率')], first: ['bluff', tr('ベットの目的と損益分岐')] };
/** 場面に合うレッスンを開くボタン */
export const lessonButton = (situation) => LESSON[situation] && el('button', { onclick: () => document.dispatchEvent(new CustomEvent('lesson', { detail: LESSON[situation][0] })) }, tr`レッスン「${LESSON[situation][1]}」`);

/** 採点しなかった判断の、目安の数字 */
export function looseTable(x, f = num, unit = 'BB') {
  const need = x.to_call > 0 ? x.to_call / (x.pot + x.to_call) : null;
  return el('table.loose', null, [[tr('参加している人数 (あなたと、もう行動した人)'), tr`${x.players} 人`], [tr('ポット'), `${f(x.pot)}${unit}`],
    x.equity != null && [tr('残り全員に勝つ割合の目安'), pct(x.equity, 0)], need !== null && [tr`コール (${f(x.to_call)}${unit}) に必要な勝率`, pct(need, 0)]].filter(Boolean).map(([t, v]) => el('tr', null, el('td', null, withTerms(t)), el('td', null, v))));
}
/** 1 判断の分析 */
export function recordView(r, f = num, seats = []) {
  const rival = seats.find((x) => x.pos === r.versus);
  const x = r.facts, many = foesOf(x), names = r.choices.map((c) => c.action), say = brief(r, f), c169 = cls(...r.cards);
  const best = r.choices.reduce((b, c, i) => (c.ev > r.choices[b].ev ? i : b), 0), wrong = ['inaccuracy', 'mistake', 'blunder'].includes(r.grade);
  const name = (a) => actionLabel(r.choices[a].action, r.choices[a].amount, f), who = many > 1 ? [tr('あなた'), SEATS[r.versus]] : undefined;
  const askable = r.checks.some((c) => ASK[c.id] && c.verdict !== 'unclear') && r.grade !== 'unsure';
  const switcher = askable && el('label.check.think', { title: tr('答えを読む前に、理由を自分で選んでから答え合わせをします') }, el('input', { type: 'checkbox', checked: store.get('guess', false), onchange: (e) => { store.set('guess', e.target.checked); draw(); } }), tr('先に自分で考える'));
  const why = el('div'), show = say.show != null && x?.replies.find((y) => y.action === say.show);
  const draw = () => {
    const q = askable && store.get('guess', false) && !tried.has(r) ? guess(r, name, draw) : null;
    why.replaceChildren(...[(say.why.length > 0 || q) && el('div.row.between', null, el('h2', null, tr('なぜ')), switcher), q, !q && guessed(r),
      ...(q ? [] : [say.why.map((t) => el('p', null, withTerms(t))), show && answers(show, name(say.show)),
        say.next.length > 0 && [el('h2', null, tr('次は')), el('p.memo', null, withTerms(say.next.join(''), true))]])].flat(3).filter(Boolean));
  };
  draw();
  const deep = [
    r.checks.length > 0 && fold('checks', tr('理由を数字で確かめる'), () => reasons(r.checks, r.choices, { best, chosen: r.chosen, f, many })),
    x?.replies.length > 0 && fold('replies', tr('相手はどう応じるか'), () => replyView(x, r.choices, { best, chosen: r.chosen, versus: r.street === 'preflop' && r.situation === 'rfi' ? null : r.versus, f })),
    fold('range', tr`ほかの手ではどう打つか (${SEATS[r.pos]} の全部の手)`, () => [x?.party && el('p.memo', null, tr('見積もりなので、手ごとに一番良い行動を 1 つだけ塗っています。境目の近くの手は、隣の行動でも損はほとんどありません。')), r.usual?.length > 0 && el('p.memo', null, tr`この表は、上げる額を「${actionLabel(r.choices[r.chosen].action, r.choices[r.chosen].amount, f)}」の 1 つだけにして解いた答えです。普段の額なら別の打ち方をする強い手も、ここではこの額で打つことになっています。`), explorer({ names, amounts: r.choices.map((c) => c.amount), grid: r.grid, range: r.range, evs: x?.evs, eqs: x?.eqs, foe: x?.foe, selected: c169, f }),
      x?.kinds.length > 0 && [el('h3', null, tr('手の種類ごとの打ち方')), kindTable(x.kinds, r.choices, who)], x?.bands.length > 0 && [el('h3', null, withTerms(tr('両者の強さの分布'))), bandChart(x.bands, who, many)]]),
    r.exploit && fold('foe', tr`この相手に合わせた打ち方 (${rival ? foe(rival, true) : SEATS[r.versus]} の打ち方の型が分かります)`, () => foeView(r, f)),
    fold('sure', tr('EV の数字と、計算の確かさ'), () => sureView(r, f, many)),
    r.prompt && fold('claude', tr('Claude に解説してもらう'), () => [el('p.dim', null, tr('計算結果と、数字で確かめた理由をまとめて渡します。')), askClaude(r.prompt)])];
  return el('div.study', null,
    el('div.where', null, el('b', null, SEATS[r.pos]), el('span', null, high(r.cards).map((c) => pc(c))), r.board.length > 0 && el('span', null, r.board.map((c) => pc(c))), el('span.dim', null, tr`${STREET[r.street]}・行動する前のポット ${f(r.pot)}${f === num ? 'BB' : ''}${many > 1 ? tr`・相手 ${many} 人` : ''}`)),
    el('div.verdictline.' + r.grade, null, el('div', null, el('span.badge', null, GRADE[r.grade], wrong && el('small', null, ` −${two(r.loss)}BB`)), el('b.fix', null, say.head)), say.cost && el('p', null, withTerms(say.cost))),
    why, el('h2', null, tr('選択肢をくらべる')), compare(r, f),
    el('h2', null, tr('もっと詳しく')), deep,
    (r.spot || (wrong && LESSON[r.situation])) && el('div.row', { style: 'margin-top:14px' }, wrong && lessonButton(r.situation), r.spot && el('button', { title: tr('同じ場面を計算し直して、この先のカードや別の手も自由にたどれます'), onclick: () => document.dispatchEvent(new CustomEvent('solver', { detail: r })) }, tr('ソルバーで続きを調べる'))));
}

/** EV の表と、計算の誤差・採点の決まり */
function sureView(r, f, many) {
  const x = r.facts, list = optionsOf(r), own = list !== r.choices, crowd = x?.party;
  return [el('table', null, el('tr', null, [tr('選択肢'), 'EV (BB)', !crowd && tr('均衡で、この手が使う割合')].filter(Boolean).map((t) => el('th', null, withTerms(t)))), list.map((c, i) => el('tr' + ((own ? c.own : i === r.chosen) ? '.chosen' : ''), null, el('td', null, actionLabel(c.action, c.amount, f)), el('td', null, two(c.ev)), !crowd && el('td', null, c.freq == null ? tr('別に計算') : p0(c.freq))))),
    el('p.dim', null, withTerms(tr`EV は、ここで降りた場合を 0 とした、この先の平均の損得です。${f === num ? '' : tr`ブラインドが変わっても比べられるように、BB で表します (このハンドは 1BB = ${f(1).split(' ')[0]})。`}`)), x?.equity != null && el('p.dim', null, withTerms(tr`${many > 1 ? tr`残っている ${many} 人全員に勝つ割合` : tr('相手のレンジに対する勝率')}は ${pct(x.equity)}${x.kind ? tr`、今の手の種類は「${kindName(x.kind)}」` : ''} です。`)),
    own && el('p.dim', null, tr('あなたが決めた額は、その額だけを使う形で別に計算しています。ほかの行は、アプリが普段使う額で解いた結果です。別の計算どうしなので、わずかな差は損に数えず、割合も比べません。')),
    el('h3', null, tr('計算の確かさ')),
    el('p', null, withTerms(crowd ? tr`先にコールした人がいるので、2 人用の表は使わず、残っている ${many} 人の手の幅から直接見積もりました。フロップ以降にどれだけ取れるかは、3〜6 人のポットを実際に解いた結果に式を当てはめて補っています。見積もりの誤差は約 ${two(x.margin)}BB で、これより小さい差は損に数えません。相手は、この計算の戦略どおりに続けると仮定しています。`
      : r.accuracy == null ? tr('プリフロップは、参加者を最大 2 人とみなす簡略モデルの近似です。境目に近いハンドは、目安として見てください。')
      : tr`この場面の計算誤差は、ポットの約 ${r.accuracy < 0.1 ? r.accuracy.toFixed(2) : r.accuracy.toFixed(1)}% (約 ${((r.accuracy * r.pot) / 100).toFixed(2)}BB) です。これに近い小さな差は、差として扱っていません。${r.stored ? tr('よくある場面なので、前もって解いておいた答えを使っています。') : ''}`)),
    many > 1 && !crowd && el('p', null, withTerms(tr('3 人以上のポットでは、均衡は 1 つに決まりません。どの打ち方が良いかは、残りの全員がこの計算どおりに打つことが前提です。2 人の時のような「均衡どおりなら損をしない」という保証はなく、先のストリートも似た手をまとめて計算しているので、2 人の時より粗い採点です。'))),
    r.prize && el('p', null, withTerms(tr`このハンドは、チップの増減ではなく賞金の期待額 (ICM) で採点しています。場にある全チップ ${num(r.prize, 0)}BB を賞金総額とみなして BB に直しているので、1BB は賞金総額の約 ${pct(1 / r.prize, 2)} です。飛ぶと賞金の望みがなくなるぶん、チップを失う痛みのほうが、同じ量を得る喜びより大きく出ます。`)),
    el('h3', null, tr('採点の決まり')),
    el('p', null, tr('損がポットに占める割合で決めます。2% 未満は「良い」、6% 未満は「不正確」、15% 未満は「ミス」、それ以上は「大きなミス」です。均衡で 1 割以上使う手は、損に数えません。差が計算の誤差を超えない時は「保留」とし、採点しません。'))];
}

/** 相手の性格と、それに合わせた打ち方。ハンドが終わった後の、合わせ方を計算できた記録にだけ入っている */
function foeView(r, f) {
  const x = r.exploit, b = r.choices[x.best];
  return [el('p', null, el('b', null, r.foe.kind), '　', r.foe.tilted ? tr`${r.foe.about}。このハンドでは荒れていました` : r.foe.about),
    x.gain < 0.05 ? el('p', null, tr('この場面では、均衡の最善手のままで十分です。'))
      : el('p', null, trn`${el('b', null, actionLabel(b.action, b.amount, f))}に変えると、均衡の最善手より ${two(x.gain)}BB 得です。`),
    el('p.dim', null, tr`相手に合わせた EV: ${r.choices.map((c, i) => `${actionLabel(c.action, c.amount, f)} ${two(x.ev[i])}`).join(tr('、'))}`),
    el('p.dim', null, tr('相手がこの型のまま打ち続ける前提の計算です。プレイ中に確信できる情報ではなく、読みが外れると損になります。'))];
}
