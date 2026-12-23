/* 1 判断の分析。プレイ中の分析欄・対戦の分析・復習・ソルバーで共通に使う。
   結論 → 選択肢の比較 → 理由 → 相手の応じ方 → レンジ → 計算の確かさ、の順に、上ほどやさしく並べる。
   文は、計算側が数値で判定した結果からだけ作る。判定が無いことは書かない */
import { el, pc, num, pct, two, high, GRADE, SEATS, STREET, actionLabel, bestOf, optionsOf, checkList, askClaude, cls, className, colors, combos, store } from './common.js';
import { withTerms } from './terms.js';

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
/** 一番上に置く文。3 つまで。どの場合も、採点に使った数字と同じ値で書く */
export function verdictText(r, f = num) {
  const c = r.choices[r.chosen], b = bestOf(r), me = actionLabel(c.action, c.amount, f), top = actionLabel(b.action, b.amount, f);
  if (r.grade === 'unsure') {
    const gap = b.ev - c.ev, off = `${r.accuracy >= 1 ? r.accuracy.toFixed(0) : r.accuracy?.toFixed(1)}%`;
    if (r.accuracy > 5) return ['この判断は採点していません。', `計算が時間内にまとまらず、誤差がポットの約 ${off} 残っています。下の数字は大まかな目安です。成績にも入れません。`];
    if (gap >= r.facts.margin || c.freq >= 0.1) return ['この判断は採点していません。', `${r.usual?.length ? '額を変えて別々に解いた結果の差' : `均衡では ${me} も ${p0(c.freq)} 使うのに、${top} との EV の差`} が ${two(gap)}BB 残っています。この手についての計算がまとまりきっていないので、良し悪しを決めません。成績にも入れません。`];
    return ['この判断は採点していません。', `${top}との差は ${two(gap)}BB ですが、計算の誤差 (約 ${r.facts.margin.toFixed(2)}BB) を超えないので、良し悪しを決められません。成績にも入れません。`];
  }
  if (r.loss < 0.005) {
    // 額を自分で決めた時は、普段の額だけで解いた結果との比べ方で書く。割合は別の計算なので使わない
    if (r.usual?.length) return same(b, c) || b.ev - c.ev < 0.005 ? [`${me}は、一番良い手と同じ EV です。`] : [`${me}は、一番良い ${top} と計算の誤差の範囲で同じです。`, `差は ${(b.ev - c.ev).toFixed(2)}BB で、損には数えません。`];
    if (same(b, c)) return [`${me}が、一番良い手です。`];
    if (c.freq >= 0.1) return [`${me}は、均衡でも ${p0(c.freq)} の割合で使う手です。`, `${top}と混ぜて使うので、どちらを選んでも損には数えません。`];
    return [`${me}は、一番良い ${top} とほとんど同じ EV です。`];
  }
  const share = r.loss / Math.max(1, r.pot);
  // トーナメントの賞金期待値は、全チップを賞金総額とみなして BB に直した値
  const often = r.prize ? `賞金に直すと、賞金総額の約 ${pct(r.loss / r.prize, r.loss / r.prize < 0.001 ? 2 : 1)} にあたります。` : `同じ選択を 100 回続けると、平均で約 ${num(r.loss * 100, 0)}BB の差になります。`;
  return [`一番良い手は ${top} でした。${me}を選んだ損は、平均で ${two(r.loss)}BB (ポットの ${share < 0.01 ? pct(share) : p0(share)}) です。`,
    { best: '気にしなくてよい差です。', good: '気にしなくてよい、小さな差です。', inaccuracy: '小さな損ですが、よく出る場面なら積み重なります。', mistake: 'はっきりした損です。', blunder: '大きな損です。最優先で見直す価値があります。' }[r.grade] + (r.grade === 'good' || r.grade === 'best' ? '' : often)];
}

/** 行動する前のヒントの一番上に置く、おすすめと理由 1 つ */
export function adviceView(checks, choices, f = num) {
  const top = checks.find((c) => c.id === 'clear_best');
  if (!top || top.action == null) return null;
  const name = (a) => actionLabel(choices[a].action, choices[a].amount, f), near = top.verdict === 'supported' ? [] : top.values.slice(2).filter((a) => a !== top.action);
  const own = checks.find((c) => c.action === top.action && c.verdict === 'supported' && c.id !== 'clear_best' && c.id !== 'blocker');
  // 降りる・チェックが良い時は、ほかの手が成り立たないことが理由になる
  const why = own || ['odds_trap', 'odds', 'value_none', 'value', 'fold_only', 'all_fold'].map((id) => checks.find((c) => c.id === id && c.action !== top.action && c.verdict === 'refuted')).find(Boolean);
  return el('div.verdictline.best', null, el('span.badge', null, 'おすすめ'), el('div', null,
    el('p', null, el('b', null, near.length ? `${[top.action, ...near].map(name).join(' か ')}。差は計算の誤差より小さく、どちらでも構いません。` : `${name(top.action)}。次に良い手より、EV が ${bb(top.values[0])} 高くなります。`)),
    why ? el('p', null, withTerms(say(why, name)[1])) : el('p', null, 'これ 1 つで説明できる理由は、数字では見つかりませんでした。下の検証を合わせて見てください。')));
}

// ---- 選択肢の比較
function compare(r, f) {
  const b = bestOf(r), list = optionsOf(r), own = list !== r.choices, all = list.map((c, i) => ({ ...c, me: own ? c.own : i === r.chosen }));
  const far = Math.max(...all.map((c) => b.ev - c.ev), 0.01), col = colors(all.map((c) => c.action)), mixed = !own && r.loss < 0.005 && r.grade !== 'unsure';
  return el('div.compare', null, el('div.head', null, el('span', null, '選択肢'), el('span', null, '一番良い手との差'), el('span', null, withTerms('均衡で使う割合'))),
    all.map((c, i) => {
      const gap = b.ev - c.ev, top = same(c, b);
      return el('div' + (c.me ? '.me' : ''), null, el('span', null, el('i', { style: `background:${col[i]}` }), actionLabel(c.action, c.amount, f), c.me && el('em', null, own ? 'あなた (別計算)' : 'あなた')),
        el('span.gap', null, top ? el('b.good', null, '最善') : [el('u', { style: `width:${Math.max(2, (gap / far) * 100)}%` }), el('b', null, gap < 0.005 ? '同じ' : `−${two(gap)}`)]),
        el('span', null, c.freq == null ? '—' : p0(c.freq)));
    }),
    mixed && r.choices[r.chosen].freq >= 0.1 && b.ev - r.choices[r.chosen].ev >= 0.05 && el('p.dim', null, '均衡で 1 割以上使う行動どうしの EV は、本来同じです。表に残った差は計算の粗さとみて、損に数えていません。'),
    own && el('p.dim', null, 'あなたが決めた額は、その額だけを使う形で別に計算しています。ほかの行は、アプリが普段使う額で解いた結果です。別の計算どうしなので、わずかな差は損に数えず、割合も比べません。'));
}

// ---- 理由
const MARK = { supported: ['○', '成り立つ'], refuted: ['✕', '成り立たない'], unclear: ['△', '決められない'] };
/** 検証 1 件を、題と 1〜2 文にする。判定 (v) ごとに言い切ってよい範囲が違う */
function say(c, name) {
  const [x, y, z] = c.values, n = c.action == null ? '' : name(c.action), pick = (s, r, u) => ({ supported: s, refuted: r, unclear: u })[c.verdict];
  const pt = (d) => `${Math.abs(d * 100).toFixed(1)} ポイント`;
  switch (c.id) {
    case 'clear_best': return c.verdict === 'supported' ? ['ほかの手との差', `次に良い手より ${bb(x)} 高く、計算の誤差 (${bb(y)}) を超えています。`]
      : ['ほかの手との差', `${c.values.slice(2).map((a) => name(a)).join('・')} は、計算の誤差より小さい差で並んでいます。どれを選んでも、損得は変わりません。`];
    case 'odds': return ['コールに必要な勝率', `必要なのは ${pct(y)}、このハンドの勝率は ${pct(x)}。${pick('足りています。', '足りません。', 'ほぼ同じで、勝率だけでは決められません。')}`];
    case 'odds_trap': return ['勝率だけで決めてよいか', `勝率は足りていますが、コールの EV は ${bb(x)} で、降りるより損です。この先のベットや後ろの人の動きまで考えると、勝率どおりにはポットを取れません。`];
    case 'value': return ['コールされても勝てるか', `${n} にコールしてくる手に対する勝率は ${pct(x)}。${pick('半分を超えるので、弱い手からチップを取るバリューになります。', '半分に届かないので、バリューにはなりません。', '半分に近く、どちらとも言えません。')}`];
    case 'value_none': return ['コールされても勝てるか', `${n} には、均衡の相手はほとんどコールしません。弱い手からチップを取るバリューにはなりません。`];
    case 'fold_only': return ['降ろすだけで得か', `${n} に相手が降りる割合は ${pct(x)}、それだけで得になる境目は ${pct(y)}。${pick('超えています。', '届きません。コールされた後の強さも要ります。', '境目に近く、決められません。')}`];
    case 'all_fold': return ['全員が降りるだけで得か', `${n} に全員が降りる割合は ${pct(x)}、それだけで得になる境目は ${pct(y)}。${pick('超えています。', '届かないので、参加された後の強さも要ります。', '境目に近く、決められません。')}`];
    case 'bluff': return ['ブラフになっているか', `${n} で降りる手は、平均で ${pct(x)} の勝率を持っています。${pick('今は負けている手を降ろせています。', '勝っている手ばかり降ろしていて、ブラフとしては働いていません。', 'どちらとも言えません。')}`];
    case 'denial': return ['逆転の目を消せるか', `${n} で降りる手は、平均で ${pct(x)} の勝率を持っています。${pick('逆転される分を、その場で消せています。', '元々ほとんど逆転されないので、降ろす意味は小さい手です。', '消せる分は、わずかです。')}`];
    case 'limp_quiet': return ['リンプで安く見られるか', `リンプした後、だれにもレイズされない割合は ${pct(x)}。${pick('たいてい 1BB のままフロップを見られます。', 'レイズされることのほうが多いので、安く見られるとは限りません。', '半々に近い割合です。')}`];
    case 'blocker': return ['持っているカードの影響', `この手札だと相手が ${n} に降りる割合は ${pct(x)}、同じくらいの勝率のほかの手では ${pct(y)}。${pick(`${pt(x - y)}だけ降りやすくなっています。`, `${pt(x - y)}だけ降りにくくなっています。`, '違いは小さく、影響があるとは言えません。')}`];
    case 'blocker_range': return ['レンジ全体でのブロッカー', `相手を降りやすくする手札ほど攻めている、という関係の強さは ${x.toFixed(2)} (1 に近いほど強く、0 なら無関係)。${pick('関係が見られます。', '逆の関係です。', 'はっきりした関係はありません。')}`];
    case 'range_adv': return ['レンジ全体の有利', `レンジ全体の勝率は、あなた ${pct(x)}、相手 ${pct(y)}。${pick('あなたの側が有利です。', '相手の側が有利です。', 'ほぼ互角です。')}`];
    case 'nut_adv': return ['とても強い手の多さ', `勝率 80% を超える手の割合は、あなた ${pct(x)}、相手 ${pct(y)}。${pick('あなたのほうが多く持っています。', '相手のほうが多く持っています。', '差はわずかです。')}`];
    default: return [c.claim, c.detail];
  }
}
const reason = (c, name) => { const [t, s] = say(c, name), [m, w] = MARK[c.verdict]; return el('li.' + c.verdict, null, el('i', { title: w, 'aria-label': w }, m), el('b', null, t), el('p', null, withTerms(s))); };

/** 理由の検証。何についての話かで分け、一番良い手 → 選んだ手 → 全体の順に並べる */
export function reasons(checks, choices, { best, chosen, beaten, f = num } = {}) {
  if (!checks.length || !checks[0].id) return checkList(checks); // 前の版で記録した判断
  const name = (a) => actionLabel(choices[a].action, choices[a].amount, f), rest = checks.filter((c) => c.id !== 'blocker_range');
  const about = (a) => rest.filter((c) => c.action === a);
  const wide = rest.filter((c) => c.action == null), other = choices.map((_, a) => a).filter((a) => a !== best && a !== chosen);
  const part = (title, list) => list.length > 0 && el('section', null, el('h3', null, title), el('ul.reasons', null, list.map((c) => reason(c, name))));
  const deep = checks.find((c) => c.id === 'blocker_range');
  return el('div', null,
    part(`${name(best)}${chosen === best ? ' (あなたの手)' : beaten ? ` (${beaten} の次に良い手)` : ' (一番良い手)'} について`, about(best)),
    chosen != null && chosen !== best && part(`${name(chosen)} (あなたの手) について`, about(chosen)),
    other.map((a) => part(`${name(a)} について`, about(a))),
    part('レンジ全体について', wide),
    deep && fold('deep', 'ブロッカーの影響を、レンジ全体で確かめる', () => [el('ul.reasons', null, reason(deep, name)), el('p.dim', null, '1 つの手の例だけで「ブロッカーが理由」と決めないための確認です。勝率が近い手どうしで比べています。関係があっても、それが原因とは限りません。')]),
    el('p.dim', null, '○ 成り立つ　✕ 成り立たない　△ 差が小さくて決められない。ここにあるのは数字で確かめられたことだけで、EV の差のすべてを説明するものではありません。'));
}

// ---- 相手の応じ方
const SHOW = { fold: '降りる', check: 'チェック', call: 'コール', limp: 'リンプ', bet: 'ベット', raise: 'レイズ', allin: 'オールイン' };
/** 割合の帯。mark = 境目の線 */
export function mixBar(mix, mark) {
  const col = colors(mix.map((m) => m[0]));
  return el('div.mix', null, el('div.strip', null, mix.map(([a, , w], i) => w > 0.004 && el('i', { style: `flex:${w} 0 0;background:${col[i]}`, title: `${SHOW[a]} ${p0(w)}` })), mark > 0 && mark < 1 && el('u', { style: `left:${mark * 100}%`, title: '降りるだけで得になる境目' })),
    el('small', null, mix.filter((m) => m[2] > 0.004).map(([a, x, w], i, v) => `${SHOW[a]}${x > 0 && v.filter((q) => q[0] === a).length > 1 ? ` ${num(x)}` : ''} ${p0(w)}`).join('　')));
}
const partList = (v, n = 6) => v.slice().sort((a, b) => b[1] - a[1]).slice(0, n).map(([k, w]) => `${k} ${p0(w)}`).join('、');

export function replyView(facts, choices, { best, chosen, versus, f = num } = {}) {
  const name = (a) => actionLabel(choices[a].action, choices[a].amount, f);
  const one = (x) => el('div.reply', null, el('b', null, x.seat != null && facts.replies.filter((y) => y.action === x.action).length > 1 ? `${name(x.action)} → ${SEATS[x.seat]}` : name(x.action)),
    mixBar(x.mix, x.need), x.need != null && el('p', null, withTerms(`境目の線 (${p0(x.need)}) より多く降りるなら、手の強さに関係なく得です。${x.called == null ? '' : `受けられた時の勝率は ${p0(x.called)}。`}`)),
    x.need == null && x.called != null && el('p', null, `参加された時の勝率は ${p0(x.called)}。`),
    x.callers.length > 0 && el('p', null, el('small', null, '受ける手'), partList(x.callers)), x.folders.length > 0 && el('p', null, el('small', null, '降りる手'), partList(x.folders)));
  const first = facts.replies.filter((x) => x.action === best || x.action === chosen).sort((a, b) => (b.action === best) - (a.action === best)), rest = facts.replies.filter((x) => !first.includes(x));
  return el('div', null, facts.foe_parts.length > 0 && el('p', null, el('small', null, `${versus == null ? '相手' : SEATS[versus]} が持っていそうな手`), partList(facts.foe_parts)),
    first.map(one), rest.length > 0 && (first.length ? fold('others', 'ほかの選択肢への応じ方', () => rest.map(one)) : rest.map(one)),
    el('p.dim', null, '均衡どおりに打つ相手の場合です。あなたの手札にあるカードは、相手の手から除いて数えています。'));
}

// ---- レンジ
let mode = 'play', only = null;
/** 13×13 の表。戦略・EV・勝率・相手のレンジを切り替え、行動で絞り込める。
    o = { names, amounts, grid, range, evs, eqs, foe, selected, onpick, f } */
export function explorer(o) {
  const { names, amounts, grid, range, evs = [], eqs = [], foe = [], f = num } = o, col = colors(names), na = names.length;
  const box = el('div.explore'), top = Math.max(...range, 1e-6), topFoe = Math.max(...foe, 1e-6);
  const has = (c) => range[c] / top > 0.005, ev = (c) => { let s = 0; for (let a = 0; a < na; a++) s += grid[a * 169 + c] * (evs[a * 169 + c] || 0); return s; };
  const tabs = [['play', '戦略'], evs.length && ['ev', 'EV'], eqs.length && ['eq', '勝率'], foe.length && ['foe', '相手のレンジ']].filter(Boolean);
  const totals = names.map((_, a) => { let s = 0, w = 0; for (let c = 0; c < 169; c++) { const k = range[c] * combos(c); s += k * grid[a * 169 + c]; w += k; } return w ? s / w : 0; });
  const read = el('p.read', { 'aria-live': 'polite' });
  const tell = (c) => {
    if (c == null) { read.replaceChildren('マスにカーソルを置くと、そのハンドの数字が出ます。'); return; }
    const v = [`${names.map((n, a) => [actionLabel(n, amounts[a], f), grid[a * 169 + c], evs[a * 169 + c]]).filter((x) => x[1] > 0.005).sort((x, y) => y[1] - x[1]).map(([n, w, e]) => `${n} ${p0(w)}${e == null ? '' : ` (EV ${two(e)})`}`).join('、')}`];
    if (eqs.length) v.push(`勝率 ${p0(eqs[c])}`);
    if (foe.length && mode === 'foe') v.push(`相手が持つ割合 ${p0(foe[c])}`);
    read.replaceChildren(el('b', null, className(c)), c === o.selected && o.mine !== false ? ' (あなたの手)　' : '　', has(c) || mode === 'foe' ? v.join('。') : 'この場面までには、ほとんど持っていないハンドです');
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
      m === 'play' && el('div.legend.pick', null, names.map((n, a) => el('button', { 'aria-pressed': String(only === a), title: '押すと、この行動だけを表示します', onclick: () => { only = only === a ? null : a; draw(); } }, el('i', { style: `background:${col[a]}` }), `${actionLabel(n, amounts[a], f)} ${pct(totals[a])}`))),
      g, m === 'ev' ? heat(`−${two(best)}BB`, '0', `+${two(best)}BB`) : m === 'eq' && heat('0%', '50%', '100%'), read,
      el('p.dim', null, withTerms({ play: `色が行動、色の高さがその手をここまで持っている割合です。${o.selected != null && o.mine !== false ? '枠が付いたマスが、あなたの手です。' : ''}${eqs.length ? '同じマスでもスートで打ち方が変わる手は、平均を出しています。' : ''}`, ev: `濃いほど EV が高い手です (最も高い手で ${best.toFixed(1)}BB)。橙は 0 より低い手です。`, eq: '青は勝率が半分より上、橙は下の手です。濃いほど半分から離れています。', foe: '均衡どおりに打つ相手が、この場面まで持っている手です。高さが割合を表します。' }[m]))].filter(Boolean));
    tell(o.selected ?? null);
  };
  draw();
  return box;
}

/** 色の濃さが表す範囲 */
const heat = (low, mid, high) => el('div.heat', null, el('small', null, low), el('i'), el('small', null, high), el('small.mid', null, mid));

/** 手の種類ごとの打ち方と、両者の割合 */
export function kindTable(kinds, choices, who = ['あなた', '相手']) {
  const names = choices.map((c) => c.action);
  return el('div', null, el('div.kinds', null, el('div.head', null, ['手の種類', ...who, `${who[0]} の側の打ち方`].map((x) => el('span', null, x))),
    kinds.map((g) => el('div' + (g.own ? '.me' : g.mine < 0.01 ? '.few' : ''), null, el('span', null, g.name), el('span', null, p0(g.mine)), el('span', null, p0(g.foe)), g.mine < 0.001 ? el('span.dim', null, '—') : mixBar(g.play.map((w, a) => [names[a], choices[a].amount, w]))))),
    el('p.dim', null, '割合は、それぞれのレンジ全体に占める分です。薄い行は 1% に満たない種類で、打ち方の数字は参考程度に見てください。'));
}

/** 勝率の分布。両者の手が、強い側と弱い側のどちらに寄っているか */
export function bandChart(bands, who = ['あなた', '相手']) {
  const top = Math.max(...bands.flatMap((b) => [b.mine, b.foe]), 0.01), at = [0, 1, 2, 3, 4].map((i) => bands.find((b) => b.name.startsWith(`${i * 20}〜`)) || { name: `${i * 20}〜${i * 20 + 20}%`, mine: 0, foe: 0 });
  return el('div', null, el('div.legend', null, el('span', null, el('i', { style: 'background:var(--series1)' }), who[0]), el('span', null, el('i', { style: 'background:var(--series2)' }), who[1])),
    el('div.bands', null, at.map((b) => el('div' + (b.own ? '.me' : ''), null, el('div.pair', null, [['mine', 1], ['foe', 2]].map(([k, s]) => el('i', { title: `${who[s - 1]} ${p0(b[k])}`, style: `height:${Math.max(1, (b[k] / top) * 100)}%;background:var(--series${s})` }, el('span', null, p0(b[k]))))), el('small', null, b.name)))),
    el('p.dim', null, withTerms('横は勝率、高さはその勝率の手がレンジに占める割合です。右に寄っている側ほど、強い手を多く持っています。' + (bands.some((b) => b.own) ? '太字の区切りに、あなたの手が入っています。' : ''))));
}

// ---- 理由を先に自分で考える
/** 数字で成り立つか成り立たないかがはっきりした検証だけを、○✕ の問題にする。決められないものは出さない */
const ASK = {
  odds: () => 'このハンドの勝率は、コールに必要な勝率に足りている',
  value: (n) => `${n} にコールしてくる手に、半分を超えて勝てる`,
  fold_only: (n) => `${n} は、相手が降りる分だけで得になる`,
  all_fold: (n) => `${n} は、全員が降りる分だけで得になる`,
  bluff: (n) => `${n} で、今は負けている手を降ろせる`,
  denial: (n) => `${n} で降りる手には、逆転の目がまだかなりある`,
  limp_quiet: () => 'リンプすれば、たいてい 1BB のままフロップを見られる',
  blocker: (n) => `この手札を持っていると、相手は ${n} に降りやすくなる`,
  range_adv: () => 'レンジ全体の勝率では、あなたの側が有利',
  nut_adv: () => 'とても強い手 (勝率 80% 超) は、あなたの側のほうが多い',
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
  } }, '答え合わせ');
  return el('div.guess', null, el('p', null, '数字を見る前に考えてみましょう。この場面で、次のことは成り立つでしょうか？'),
    list.map((c, i) => {
      const b = [['○ 成り立つ', true], ['✕ 成り立たない', false]].map(([t, v]) => el('button', { 'aria-pressed': 'false', onclick: () => { picked[i] = v; b.forEach((x, k) => x.setAttribute('aria-pressed', String((k === 0) === v))); go.disabled = picked.includes(null); } }, t));
      return el('div.ask', null, el('span', null, withTerms(ASK[c.id](c.action == null ? '' : name(c.action)))), el('span.row', null, b));
    }),
    el('div.row', null, go, el('button', { onclick: () => { tried.set(r, {}); done(); } }, '答えを見る')));
}
function guessed(r) {
  const t = tried.get(r), sum = store.get('guessed', { right: 0, all: 0 });
  if (!t?.list) return null;
  return el('p.note', null, `${t.list.length} 問中 ${t.right} 問正解。`, t.list.map((c, i) => (picked(t, i) ? null : `「${ASK[c.id](c.action == null ? '' : actionLabel(r.choices[c.action].action, r.choices[c.action].amount))}」は${c.verdict === 'supported' ? '成り立ちます' : '成り立ちません'}。`)), `数字は下のとおりです。通算では ${sum.all} 問中 ${sum.right} 問 (${p0(sum.right / Math.max(1, sum.all))})。`);
}
const picked = (t, i) => t.picked[i] === (t.list[i].verdict === 'supported');

// ---- 覚えておくこと
/** この場面を次に生かすための 1〜2 文。同じ種類の手の打ち方か、参加する範囲を、計算結果の数字だけで書く */
function takeaway(r, f) {
  const na = r.choices.length, name = (a) => actionLabel(r.choices[a].action, r.choices[a].amount, f);
  if (r.grade === 'unsure' || r.accuracy > 5) return null;
  if (r.street === 'preflop') {
    let sum = 0, stay = 0;
    const fold_ = r.choices.findIndex((c) => c.action === 'fold');
    if (fold_ < 0) return null;
    for (let c = 0; c < 169; c++) { const k = r.range[c] * combos(c); sum += k; stay += k * (1 - r.grid[fold_ * 169 + c]); }
    if (!sum) return null;
    const c = cls(...r.cards), now = 1 - r.grid[fold_ * 169 + c], what = { rfi: '参加する', vs_open: '降りずに続ける', vs_jam: 'オールインを受ける' }[r.situation] || '降りずに続ける';
    return `${SEATS[r.pos]} のこの場面で${what}のは、${r.situation === 'rfi' ? '全部の手' : 'ここまで残っている手'}のうち約 ${p0(stay / sum)}。${className(c)} は${now > 0.9 ? 'その中に入ります' : now < 0.1 ? '入りません' : `境目にあり、${p0(now)} の割合で${what === '参加する' ? '参加します' : '続けます'}`}。`;
  }
  const g = r.facts?.kinds.find((x) => x.own);
  if (!g || g.mine < 0.01) return null;
  const v = g.play.map((w, a) => [w, a]).sort((a, b) => b[0] - a[0]), [w, a] = v[0], others = v.slice(1).filter((x) => x[0] >= 0.05);
  const best = r.choices.reduce((b, c, i) => (c.ev > r.choices[b].ev ? i : b), 0), odd = r.choices[a].freq < 0.1 && a !== best;
  return `この場面の「${g.name}」は、${w >= 0.75 ? `${name(a).replace(/\d$/, '$& ')}が基本です (${p0(w)})` : `${[v[0], ...others].map(([x, i]) => `${name(i)} ${p0(x)}`).join('、')} と使い分けます`}。${odd ? 'ただし、今の手はその例外です。' : ''}`;
}

/** 手 1 つの話を、同じ種類の手に広げて見る */
function wider(r) {
  const g = r.facts?.kinds.find((x) => x.own);
  if (!g || g.mine < 0.01) return null;
  const v = g.play.map((w, a) => [actionLabel(r.choices[a].action, r.choices[a].amount), w]).filter((x) => x[1] >= 0.05).sort((a, b) => b[1] - a[1]);
  return el('p.wider', null, withTerms(`同じ種類の手 (${g.name}) 全体では、${v.map(([n, w]) => `${n} ${p0(w)}`).join('、')} の割合で打ちます。`));
}

const LESSON = { rfi: ['open', '参加するハンドを選ぶ'], vs_open: ['defend', 'オープンされた時の対応'], vs_jam: ['push', '短いスタックの戦い方'], facing: ['odds', 'コールに必要な勝率'], first: ['bluff', 'ベットの目的と損益分岐'] };

/** 1 判断の詳しい分析 */
export function recordView(r, f = num) {
  const x = r.facts, best = r.choices.reduce((b, c, i) => (c.ev > r.choices[b].ev ? i : b), 0), names = r.choices.map((c) => c.action), [line, more] = verdictText(r, f);
  const lesson = ['inaccuracy', 'mistake', 'blunder'].includes(r.grade) && LESSON[r.situation], go = (type, detail) => document.dispatchEvent(new CustomEvent(type, { detail }));
  const name = (a) => actionLabel(r.choices[a].action, r.choices[a].amount, f), memo = takeaway(r, f);
  const askable = r.checks.some((c) => ASK[c.id] && c.verdict !== 'unclear');
  const switcher = el('label.check.think', { title: '数字を見る前に、成り立つ理由を自分で選んでから答え合わせをします' }, el('input', { type: 'checkbox', checked: store.get('guess', false), onchange: (e) => { store.set('guess', e.target.checked); draw(); } }), '先に自分で考える');
  const rest = el('div');
  const draw = () => {
    const q = askable && store.get('guess', false) && !tried.has(r) ? guess(r, name, draw) : null;
    rest.replaceChildren(...[el('div.row.between', null, el('h2', null, 'なぜそうなるか'), askable && switcher), q, !q && guessed(r), ...(q ? [] : detail())].flat(3).filter(Boolean));
  };
  const detail = () => [reasons(r.checks, r.choices, { best, chosen: r.chosen, beaten: r.choices.every((c) => !same(c, bestOf(r))) && actionLabel(bestOf(r).action, bestOf(r).amount, f), f }), !memo && wider(r),
    x?.replies.length > 0 && [el('h2', null, '相手はどう応じるか'), replyView(x, r.choices, { best, chosen: r.chosen, versus: r.street === 'preflop' && r.situation === 'rfi' ? null : r.versus, f })],
    el('h2', null, withTerms('レンジ全体で見る')), explorer({ names, amounts: r.choices.map((c) => c.amount), grid: r.grid, range: r.range, evs: x?.evs, eqs: x?.eqs, foe: x?.foe, selected: cls(...r.cards), f }),
    x?.kinds.length > 0 && fold('kinds', '手の種類ごとの打ち方', () => kindTable(x.kinds, r.choices)),
    x?.bands.length > 0 && fold('bands', '両者の強さの分布', () => bandChart(x.bands))];
  draw();
  return el('div.study', null,
    el('div.where', null, el('b', null, SEATS[r.pos]), el('span', null, high(r.cards).map((c) => pc(c))), r.board.length > 0 && el('span', null, r.board.map((c) => pc(c))), el('span.dim', null, `${STREET[r.street]}　ポット ${f(r.pot)}${f === num ? 'BB' : ''}`)),
    el('div.verdictline.' + r.grade, null, el('span.badge', null, GRADE[r.grade]), el('div', null, el('p', null, el('b', null, withTerms(line))), more && el('p', null, withTerms(more)))),
    compare(r, f),
    memo && el('p.memo', null, el('b', null, '覚えておくこと'), withTerms(memo)),
    fold('numbers', 'EV を数字で見る', () => [el('table', null, el('tr', null, ['選択肢', 'EV (BB)', '割合'].map((t) => el('th', null, withTerms(t)))), optionsOf(r).map((c, i) => el('tr' + ((optionsOf(r) === r.choices ? i === r.chosen : c.own) ? '.chosen' : ''), null, el('td', null, actionLabel(c.action, c.amount, f) + (c.own ? ' (別計算)' : '')), el('td', null, two(c.ev)), el('td', null, c.freq == null ? '—' : p0(c.freq))))),
      el('p.dim', null, withTerms(`EV は、ここで降りた場合を 0 とした、この先の平均の損得です。${f === num ? '' : `ブラインドが変わっても比べられるように、BB で表します (このハンドは 1BB = ${f(1).split(' ')[0]})。`}`)), x?.equity != null && el('p.dim', null, withTerms(`相手のレンジに対する勝率は ${pct(x.equity)}${x.kind ? `、今の手の種類は「${x.kind}」` : ''} です。`))]),
    rest,
    r.foe && foeView(r, f),
    fold('sure', '計算の確かさと採点の決まり', () => [
      el('p', null, withTerms(r.accuracy == null ? 'プリフロップは、参加者を最大 2 人とみなす簡略モデルの近似です。境目に近いハンドは、目安として見てください。'
        : `この場面の計算誤差は、ポットの約 ${r.accuracy < 0.1 ? r.accuracy.toFixed(2) : r.accuracy.toFixed(1)}% (約 ${((r.accuracy * r.pot) / 100).toFixed(2)}BB) です。これに近い小さな差は、差として扱っていません。`)),
      r.prize && el('p', null, withTerms(`このハンドは、チップの増減ではなく賞金の期待額 (ICM) で採点しています。場にある全チップ ${num(r.prize, 0)}BB を賞金総額とみなして BB に直しているので、1BB は賞金総額の約 ${pct(1 / r.prize, 2)} です。飛ぶと賞金の望みがなくなるぶん、チップを失う痛みのほうが、同じ量を得る喜びより大きく出ます。`)),
      el('p', null, '採点は、損がポットに占める割合で決めます。2% 未満は「良い」、6% 未満は「不正確」、15% 未満は「ミス」、それ以上は「大きなミス」です。均衡で 1 割以上使う手は、損に数えません。差が計算の誤差を超えない時は「保留」とし、採点しません。')]),
    el('h2', null, 'さらに調べる'),
    el('div.row', null, r.spot && el('button', { onclick: () => go('solver', r) }, 'ソルバーで続きを調べる'), lesson && el('button', { onclick: () => go('lesson', lesson[0]) }, `レッスン「${lesson[1]}」`)),
    r.spot && el('p.dim', null, 'ソルバーでは、同じ場面を計算し直して、この先のカードや別の手も自由にたどれます。'),
    r.prompt && fold('claude', 'Claude に解説してもらう', () => [el('p.dim', null, '計算結果と、数字で確かめた理由をまとめて渡します。'), askClaude(r.prompt)]));
}

/** 相手の性格と、それに合わせた打ち方。ハンド終了後の記録にだけ入っている */
function foeView(r, f) {
  const x = r.exploit, b = x && r.choices[x.best];
  return el('details.secret', null, el('summary', null, `この相手に合わせた打ち方 (${SEATS[r.versus]} の性格が分かります)`),
    el('p', null, el('b', null, r.foe.kind), `　${r.foe.about}${r.foe.tilted ? '。このハンドでは荒れていました' : ''}`),
    !x ? el('p.dim', null, r.street === 'preflop' ? '合わせた打ち方の計算は、フロップ以降だけに対応しています。' : '癖のない相手なので、均衡の打ち方がそのまま最善です。')
      : [x.gain < 0.05 ? el('p', null, 'この場面では、均衡の最善手のままで十分です。')
        : el('p', null, el('b', null, actionLabel(b.action, b.amount, f)), `に変えると、均衡の最善手より ${two(x.gain)}BB 得です。`),
        el('p.dim', null, `相手に合わせた EV: ${r.choices.map((c, i) => `${actionLabel(c.action, c.amount, f)} ${two(x.ev[i])}`).join('、')}`),
        el('p.dim', null, '相手がこの性格のまま打ち続ける前提の計算です。プレイ中に確信できる情報ではなく、読みが外れると損になります。')]);
}
