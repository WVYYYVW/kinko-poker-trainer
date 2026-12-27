/* 対戦 1 回ぶんの分析。記録した全ハンドから作る。評価 → 次に直すこと → 全ハンドの振り返り、の順に見せ、集計は畳む。
   数字から言えることだけを書き、少ない回数の偏りを癖と呼ばないよう、均衡どおりに打った時の偶然の幅と比べる。 */
import { el, pc, num, pct, high, total, two, STREET, ACTION, GRADE, SEATS, cardText, className, cls, actionLabel, askClaude, bestOf as best } from './common.js';
import { withTerms } from './terms.js';
import { fold, lessonButton, looseTable, recordView } from './study.js';
import { answer, brief, kindOf, right } from './because.js';
import { getMatch } from './record.js';
import { decisions, whyLoose } from './replay.js';
import { KINDS, drillFor, spotTable } from './stats.js';
import { FEW, share as portion, spots } from './measure.js';
import { foeName, opponents, reveal } from './reads.js';

const FORMAT = { ring: 'リングゲーム', sng: 'S&G', mtt: 'MTT' };
const signed = (x) => `${x >= 0 ? '+' : '−'}${num(Math.abs(x))}`;
const attacks = (a) => ['bet', 'raise', 'allin'].includes(a);

/** 傾向として調べること。of = 対象にする場面、hit = 数える行動 */
const HABITS = [
  { id: 'fold', name: 'ベットやレイズを受けて降りる', of: (r) => r.situation !== 'rfi' && r.choices.some((c) => c.action === 'fold'), hit: (a) => a === 'fold', more: '多すぎます (降りすぎ)', less: '少なすぎます (受けすぎ)' },
  { id: 'attack', name: '自分からベットやレイズをする', of: (r) => r.situation !== 'rfi' && r.choices.some((c) => attacks(c.action)), hit: attacks, more: '多すぎます (攻めすぎ)', less: '少なすぎます (消極的)' },
  { id: 'enter', name: 'プリフロップで最初に参加する', of: (r) => r.situation === 'rfi', hit: (a) => a !== 'fold', more: '多すぎます (参加しすぎ)', less: '少なすぎます (絞りすぎ)' },
];
const NEED = 8;

/** 均衡なら何回その行動をするはずかを、場面ごとの頻度から足し上げて比べる。
    場面ごとに独立な「頻度 p の抽選」とみなすと、回数のばらつきは √Σp(1−p) になる */
export function habit(h, rows) {
  // 先にコールした人がいるプリフロップは見積もりで、混ぜる割合を持たないので、比べる相手にならない
  const at = rows.filter(({ r }) => h.of(r) && !r.facts?.party);
  // 額を自分で決めた判断では、普段の額だけで解いた割合を使う
  const p = at.map(({ r }) => Math.min(1, (r.usual?.length ? r.usual : r.choices).reduce((s, c) => s + (h.hit(c.action) ? c.freq : 0), 0)));
  const want = p.reduce((s, x) => s + x, 0), sd = Math.sqrt(p.reduce((s, x) => s + x * (1 - x), 0));
  const did = at.filter(({ r }) => h.hit(r.choices[r.chosen].action)).length, gap = did - want;
  // 3 項目を同時に調べるので、よくある 2 倍ではなく 2.5 倍を境にする。差が 3 回未満なら癖とは呼ばない
  const sure = Math.abs(gap) >= 3 && Math.abs(gap) >= 2.5 * sd;
  return { ...h, n: at.length, did, want, sd, verdict: at.length < NEED ? 'few' : !sure ? 'chance' : gap > 0 ? 'more' : 'less' };
}
const says = (h) => ({ few: `まだ言えません (${NEED} 回以上で判定)`, chance: '偶然で起こる範囲', more: h.more, less: h.less })[h.verdict];

/** 評価の境目。1 判断あたりの EV ロス (ポット比) の平均で決める */
export const RANKS = [
  { id: 'S', max: 0.003, about: 'ほとんど損のない打ち方' },
  { id: 'A', max: 0.01, about: '小さな損はあるが、大きく崩れていない打ち方' },
  { id: 'B', max: 0.02, about: '損の大きい判断が、たまにある打ち方' },
  { id: 'C', max: 0.04, about: '損の大きい判断が、ところどころにある打ち方' },
  { id: 'D', max: 0.08, about: '損の大きい判断が目立つ打ち方' },
  { id: 'E', max: Infinity, about: '多くの判断で、大きく損をしている打ち方' },
];
/** これより少ない判断で付けた評価は「参考」とする。FEWEST に届かなければ、まだ評価したとは言わない */
const ENOUGH = 30, FEWEST = 10;
const share = (r) => portion(r.loss, r.pot);
const rankOf = (x) => RANKS.find((k) => x < k.max);
/** 打った判断から同じ回数だけ引き直すことを繰り返し、評価がどれくらい動きうるかを見る (真ん中の 8 割) */
function rank(rows) {
  if (!rows.length) return null;
  const x = rows.map(({ r }) => share(r)), n = x.length, mean = x.reduce((s, q) => s + q, 0) / n;
  let seed = 7;
  const pick = () => (seed = (seed * 48271) % 2147483647) % n;
  const m = Array.from({ length: 400 }, () => { let s = 0; for (let i = 0; i < n; i++) s += x[pick()]; return s / n; }).sort((a, b) => a - b);
  return { ...rankOf(mean), mean, low: rankOf(m[40]).id, high: rankOf(m[359]).id, few: n < ENOUGH, early: n < FEWEST };
}

/** 記録から、画面と Claude 用の文章に使う数字をまとめる */
export function analyze({ match, hands }) {
  const real = hands.filter((h) => !h.redo && !h.cut);
  const loose = real.flatMap((h) => (h.view.loose || []).filter((x) => x.why !== 'only').map((x) => ({ x, hand: h.hand, seq: h.seq, all: x.action === 'allin' })));
  const all = real.flatMap((h) => h.view.records.map((r, i) => ({ r, i, hand: h.hand, seq: h.seq, hint: (h.hints || []).includes(i) })));
  const seen = all.filter((x) => !x.hint), rows = seen.filter((x) => x.r.grade !== 'unsure');
  const loss = total(rows.map((x) => x.r.loss));
  const ratio = rows.length ? rows.reduce((s, x) => s + share(x.r), 0) / rows.length : 0;
  const worst = rows.filter(({ r }) => ['inaccuracy', 'mistake', 'blunder'].includes(r.grade)).sort((a, b) => b.r.loss - a.r.loss).slice(0, 6);
  const ring = match.rules.format === 'ring', last = real.at(-1)?.view;
  let sum = 0;
  const line = real.map((h) => {
    const me = h.view.seats.find((s) => s.hero), out = (i) => (h.hints || []).includes(i), lost = total(h.view.records.map((r, i) => (out(i) ? 0 : r.loss))), order = ['unsure', 'best', 'good', 'inaccuracy', 'mistake', 'blunder'];
    const grade = order[h.view.records.reduce((b, r, i) => (out(i) ? b : Math.max(b, order.indexOf(r.grade))), -1)];
    sum += h.net + (ring ? h.view.skipped_net || 0 : 0);
    return { seq: h.seq, hand: h.hand, net: h.net, lost, value: ring ? sum : me.stack, bad: ['mistake', 'blunder'].includes(grade), cards: me.cards, grade };
  });
  const mean = sum / (real.length || 1);
  const spread = real.length > 1 ? Math.sqrt(real.reduce((s, h) => s + (h.net - mean) ** 2, 0) / (real.length - 1)) * Math.sqrt(real.length) : 0;
  return {
    match, ring, real, rows, loose, worst, line, rank: rank(rows), loss, ratio, sum, spread, last, hints: all.length - seen.length, vague: seen.length - rows.length, redo: hands.length - real.length,
    idle: real.reduce((s, h) => s - Math.min(0, h.view.skipped_net || 0), 0), skipped: real.reduce((s, h) => s + (h.view.skipped || 0), 0), good: rows.filter(({ r }) => ['best', 'good'].includes(r.grade)).length,
    habits: HABITS.map((h) => habit(h, rows)),
  };
}

const kind = (m) => `${m.title || FORMAT[m.rules.format]}　${m.rules.format === 'mtt' ? `${m.rules.entrants} 人` : `${m.rules.players} 人`}・${m.rules.stack}BB`;

/** 結果の一行 */
function outcome(a) {
  const t = a.last?.tourney;
  if (a.last?.finished && t?.place) return `${t.entrants} 人中 ${t.place} 位${t.prize > 0 ? ` (賞金総額の ${pct(t.prize)})` : ' (入賞なし)'}`;
  if (t) return `途中 (残り ${t.remaining}/${t.entrants} 人)`;
  return `合計 ${signed(a.sum)}BB`;
}
function luck(a) {
  const own = a.loss < 0.005 ? '採点した判断では、損をしていません。' : `運と関係なく、自分の判断で失った分は合計 ${two(a.loss)}BB です。こちらは打ち方を変えれば減らせます。`;
  if (!a.ring) return `トーナメント 1 回の順位は、オールインの勝ち負けで大きく動きます。${own}`;
  if (a.real.length < 30) return `まだ ${a.real.length} ハンドなので、勝ち負けの合計 ${signed(a.sum)}BB から実力は読み取れません。同じ打ち方でも、配られた札しだいで大きく変わります。${own}`;
  return `1 ハンドごとの損益のばらつきから見ると、同じ打ち方でも ${a.real.length} ハンドの合計は ±${a.spread.toFixed(0)}BB ほど動きます (3 回に 1 回は、それより大きく動きます)。`
    + (Math.abs(a.sum) <= 2 * a.spread ? '今回の合計は、運だけでも十分に起こる大きさです。' : '今回の合計は運だけでは出にくい大きさですが、1 回の対戦だけで実力とは決められません。') + own;
}

/** Claude に渡す文章 */
export function prompt(a) {
  const s = ['# お願い', 'ポーカーの対戦 1 回を振り返る解説をお願いします。初心者にも分かる言葉で、次の順に書いてください。', '1. 一番損が大きかった判断について、なぜ損なのかを、下の数字を根拠に説明する', '2. 複数の判断に共通する考え違いがあれば、根拠になる判断の番号を挙げて指摘する。共通点が見えなければ「見えない」と書く', '3. 次の対戦で意識することを 1 つか 2 つに絞る',
    '', '# 守ってほしいこと', '- 下の数字にない事実 (相手の心理や手札など) を根拠にしない。推測は推測と書く。', '- 勝ち負けの結果から判断の良し悪しを決めない。評価は EV ロスで行う。', '- 「偶然で起こる範囲」「まだ言えない」とした項目を、癖として扱わない。', '- EV の差が計算誤差より小さい行動どうしに、優劣を付けない。',
    '', '# 対戦', `- 形式: ${kind(a.match).replace('　', ' ')}、オープンサイズ ${a.match.rules.open}BB、アンティ ${a.match.rules.ante}BB`, `- 結果: ${outcome(a)}`, `- 記録したハンド: ${a.real.length} (ほかに、明らかなフォールド ${a.skipped} 回を省略)`, `- 採点した判断: ${a.rows.length} 回、うち最善か良い ${a.good} 回`, `- EV ロスの合計 ${two(a.loss)}BB、1 判断の平均はポットの ${pct(a.ratio)}`,
    ...(a.rank ? [`- 総合評価: ${a.rank.id} (${RANKS.map((r) => r.id).join('・')} の ${RANKS.length} 段階。EV ロスだけで決め、勝ち負けは含まない)${a.rank.few ? '。判断が少ないので参考' : ''}`] : []),
    '', '# 場面ごとの EV ロス', '| 場面 | 判断数 | EV ロス合計 (BB) |', '|---|---|---|'];
  const by = {};
  for (const { r } of a.rows) (by[r.situation] ||= [0, 0], by[r.situation][0]++, by[r.situation][1] += r.loss);
  for (const [k, [n, l]] of Object.entries(by)) s.push(`| ${KINDS[k] || k} | ${n} | ${l.toFixed(2)} |`);
  s.push('', '# 傾向の検定', '均衡の頻度どおりに打った場合に期待される回数と、実際の回数の比較。ばらつきは標準偏差。', '| 行動 | 対象の場面 | 均衡で期待される回数 | 実際 | ばらつき | 判定 |', '|---|---|---|---|---|---|');
  for (const h of a.habits) s.push(`| ${h.name} | ${h.n} | ${h.want.toFixed(1)} | ${h.did} | ±${h.sd.toFixed(1)} | ${says(h)} |`);
  s.push('', '# 損の大きかった判断');
  if (!a.worst.length) s.push('「不正確」以下の判断はなかった。');
  a.worst.forEach(({ r, hand }, k) => {
    s.push(`## ${k + 1}. ハンド ${hand} ${STREET[r.street]} (${KINDS[r.situation] || r.situation})`,
      `- 自分: ${SEATS[r.pos]}、${r.cards.map(cardText).join('')} (${className(cls(...r.cards))})。相手: ${r.facts?.rivals?.length > 1 ? `${r.facts.rivals.map((s) => SEATS[s]).join('・')} (主な相手は ${SEATS[r.versus]})` : SEATS[r.versus] || '不明'}`, `- ボード: ${r.board.map(cardText).join(' ') || 'なし'}、ポット ${num(r.pot)}BB`,
      ...r.choices.map((c, i) => `- ${actionLabel(c.action, c.amount)}: EV ${two(c.ev)}BB${r.facts?.party ? '' : `、均衡での頻度 ${pct(c.freq, 0)}`}${i === r.chosen ? ' ← 選んだ行動' : ''}`),
      ...(r.usual?.length ? [`- 比較: 普段の額だけで解いた時は ${r.usual.map((c) => `${actionLabel(c.action, c.amount)} EV ${two(c.ev)}BB (${pct(c.freq, 0)})`).join('、')}`] : []),
      `- EV ロス ${two(r.loss)}BB、採点「${GRADE[r.grade]}」、${r.facts?.party ? `残り全員の手の幅からの見積もり (誤差 約 ${two(r.facts.margin)}BB)` : r.accuracy == null ? 'プリフロップは簡略モデルの近似' : `計算誤差はポットの約 ${r.accuracy.toFixed(1)}%`}`,
      ...r.checks.map((c) => `- 理由の検証 [${{ supported: '支持', refuted: '否定', unclear: '判断不能' }[c.verdict]}] ${c.claim}: ${c.detail}`));
  });
  s.push('', '# 前提と限界', '- EV と頻度は、両者が均衡戦略どおりに打つ前提の計算値。実際の相手は癖のある打ち方をしているので、均衡から外れた行動が得だった可能性は残る。', '- プリフロップは簡略モデル。3 人以上が残ったポットの採点は、残り全員が計算どおりに打つ前提で、2 人の時より粗い。フロップ以降は選べるベットサイズを絞っている。');
  return s.join('\n');
}

/** 対戦の流れ。リングは損益の累計、トーナメントは自分のスタック */
function flow(a, open) {
  const W = 640, H = 210, L = 46, R = 14, T = 14, B = 26, d = a.line, NS = 'http://www.w3.org/2000/svg';
  const v = a.ring ? [0, ...d.map((x) => x.value)] : [a.match.rules.stack, ...d.map((x) => x.value)];
  let lo = Math.min(...v, 0), hi = Math.max(...v, a.ring ? 0 : 1);
  const raw = (hi - lo || 1) / 4, mag = 10 ** Math.floor(Math.log10(raw)), gap = [1, 2, 5, 10].map((k) => k * mag).find((k) => k >= raw);
  lo = Math.floor(lo / gap) * gap; hi = Math.ceil(hi / gap) * gap; if (hi === lo) hi += gap;
  const x = (i) => L + ((W - L - R) * i) / (v.length - 1), y = (n) => T + ((H - T - B) * (hi - n)) / (hi - lo);
  const s = (tag, props, text) => { const e = document.createElementNS(NS, tag); for (const [k, q] of Object.entries(props)) e.setAttribute(k, q); if (text !== undefined) e.textContent = text; return e; };
  const name = a.ring ? '損益の累計 (BB)' : 'ハンド終了時のスタック (BB)';
  const svg = s('svg', { viewBox: `0 0 ${W} ${H}`, role: 'img', 'aria-label': `${name}の推移` });
  for (let n = lo; n <= hi + gap / 2; n += gap) svg.append(s('line', { x1: L, x2: W - R, y1: y(n), y2: y(n), class: Math.abs(n) < gap / 100 ? 'zero' : 'rule' }), s('text', { x: L - 8, y: y(n) + 4, 'text-anchor': 'end' }, num(n)));
  svg.append(s('text', { x: x(0), y: H - 6 }, '開始'), s('text', { x: W - R, y: H - 6, 'text-anchor': 'end' }, `${d.length} ハンド`));
  const cross = s('line', { class: 'cross', y1: T, y2: H - B, visibility: 'hidden' });
  svg.append(cross, s('polyline', { class: 'line', points: v.map((n, i) => `${x(i)},${y(n)}`).join(' ') }));
  d.forEach((p, i) => p.bad && svg.append(s('circle', { class: 'bad', cx: x(i + 1), cy: y(p.value), r: 5 })));
  const dot = s('circle', { class: 'now', r: 5, visibility: 'hidden' });
  svg.append(dot);
  const read = el('p.dim.read', null, '線の上を指すと、そのハンドの数字が出ます。押すと、そのハンドを卓で見返せます。'), rest = read.textContent;
  const at = (e) => { const q = svg.getBoundingClientRect(); return Math.max(0, Math.min(d.length - 1, Math.round((((e.clientX - q.left) / q.width) * W - L) / ((W - L - R) / (v.length - 1))) - 1)); };
  svg.addEventListener('pointermove', (e) => {
    const i = at(e), p = d[i];
    for (const [k, q] of [['x1', x(i + 1)], ['x2', x(i + 1)], ['visibility', 'visible']]) cross.setAttribute(k, q);
    dot.setAttribute('cx', x(i + 1)); dot.setAttribute('cy', y(p.value)); dot.setAttribute('visibility', 'visible');
    read.textContent = `ハンド ${p.hand}: ${signed(p.net)}BB → ${num(p.value)}BB　${p.lost >= 0.005 ? `EV ロス ${p.lost.toFixed(2)}BB` : 'EV ロスなし'}`;
  });
  svg.addEventListener('pointerleave', () => { cross.setAttribute('visibility', 'hidden'); dot.setAttribute('visibility', 'hidden'); read.textContent = rest; });
  svg.addEventListener('click', (e) => open(d[at(e)].seq));
  return el('figure.flow', null, el('figcaption', null, name), svg, d.some((p) => p.bad) && el('p.dim', null, el('i.bad'), '「ミス」か「大きなミス」があったハンド'), read,
    el('details', null, el('summary', null, 'ハンドごとの数字を表で見る'), el('div.scroll', null, el('table', null, el('tr', null, ['ハンド', '手札', '損益 (BB)', a.ring ? '累計 (BB)' : 'スタック (BB)', 'EV ロス (BB)', '採点'].map((t) => el('th', null, t))),
      d.map((p) => el('tr', null, el('td', null, el('button.link', { onclick: () => open(p.seq) }, p.hand)), el('td', null, p.cards && high(p.cards).map((c) => pc(c))), el('td', null, signed(p.net)), el('td', null, num(p.value)), el('td', null, p.lost.toFixed(2)), el('td', null, p.grade ? el('span.' + p.grade, null, GRADE[p.grade]) : '—')))))));
}

/** 総合評価。勝ち負けではなく、判断で失った分だけで決める */
function verdict(a) {
  const k = a.rank, facts = el('p.dim', null, [kind(a.match), `${a.real.length} ハンド`, `採点した判断 ${a.rows.length} 回`, outcome(a)].join('・') + (a.redo ? `。巻き戻して打ち直した分 (${a.redo} 件) は、ハンド数にも合計にも入れていません` : ''));
  if (!k) return el('div.panel.verdict', null, el('div', null, el('p', null, a.hints ? 'ヒントを見ていない判断がないので、評価は付きません。' : '採点した判断がないので、評価は付きません。'), facts));
  const bet = a.loose.filter((q) => q.all), blind = a.loose.length > 0 && el('p', null, `先にコールした人がいるプリフロップの判断 ${a.loose.length} 回は、古い版で打ったため採点がなく、この評価に入っていません。${bet.length ? `そのうちハンド ${bet.map((q) => q.hand).join('、')} は、オールインの判断です。勝負を決めた判断が抜けているかもしれないので、下の振り返りで見直してください。` : ''}`);
  return el('div.panel.verdict', null, el('div.letter.' + (k.early ? 'early' : k.id), { 'aria-label': k.early ? `まだ評価できません。今のところ ${k.id}` : `総合評価 ${k.id}` }, k.id),
    el('div', null, el('h2', null, k.early ? `まだ評価できません (今のところ ${k.id})` : `${k.about}です`), el('p', null, withTerms(`1 回の判断で失った分は、平均でポットの ${pct(k.mean)} でした。`), k.early ? ` 採点した判断が ${a.rows.length} 回だけなので、${FEWEST} 回に届くまでは評価とは呼べません。` : k.few && el('span.dim', null, ` 判断が ${ENOUGH} 回に届くまでは、参考の評価です (今 ${a.rows.length} 回)。`)), blind, facts),
    el('div.steps', null, RANKS.map((r) => el('div' + (r.id === k.id ? '.on' : ''), null, el('b', null, r.id), el('small', null, r.max < Infinity ? `${pct(r.max, 1)} 未満` : `${pct(RANKS.at(-2).max, 1)} 以上`)))));
}
/** 評価の決め方と、どれくらい動きうるか */
function rankNote(a) {
  const k = a.rank, at = (id) => RANKS.findIndex((r) => r.id === id);
  return [el('p', null, withTerms('EV ロス (判断で失った分) をポットに対する割合に直し、1 回の判断あたりの平均で決めます。1 回の大きな損だけで決まらないように、ポット 1 つ分 (100%) を上限に数えます。勝ち負けは入れません。')),
    k && !k.early && el('p', null, k.low === k.high ? `判断 ${a.rows.length} 回のばらつきを見込んでも、評価は変わりにくい結果です。` : `判断 ${a.rows.length} 回のばらつきを見込むと、${Math.abs(at(k.low) - at(k.high)) === 1 ? `${k.low} と ${k.high} のどちらも` : `${k.low} から ${k.high} までのどれも`}ありえます。`),
    a.rows.some(({ r }) => r.prize) && el('p', null, withTerms('賞金が関わる場面の EV ロスは、賞金の期待額 (ICM) を BB に直した値です。チップだけで数えた損より大きく出ることがあります。')),
    el('p', null, [a.skipped > 0 && `自動で省略した明らかなフォールド ${a.skipped} 回は、判断の集計に入っていません。`, a.hints > 0 && `ヒントを見た判断 ${a.hints} 件は除いています。`, a.vague > 0 && `「保留」の判断 ${a.vague} 件 (計算の誤差より小さい差で、良し悪しを決められないもの) も除いています。`, a.redo > 0 && `巻き戻しで中断・打ち直したハンド ${a.redo} 件は除いています。`].filter(Boolean).join(''))];
}

const WRONG = ['inaccuracy', 'mistake', 'blunder'];
/** 似た間違いをまとめる。同じ場面で、同じ種類の正解に対して、同じ種類の手を選んだ判断を 1 組とする。失った分の大きい順 */
export function slips(rows) {
  const by = new Map();
  for (const x of rows) {
    if (!WRONG.includes(x.r.grade)) continue;
    const c = x.r.choices[x.r.chosen], good = kindOf(right(x.r)[0].action), mine = kindOf(c.action), k = [x.r.situation, good, mine].join();
    (by.get(k) || by.set(k, { situation: x.r.situation, good, mine, list: [] }).get(k)).list.push(x);
  }
  return [...by.values()].map((g) => ({ ...g, list: g.list.sort((p, q) => q.r.loss - p.r.loss), loss: total(g.list.map((x) => x.r.loss)) })).sort((p, q) => q.loss - p.loss);
}
/** 次に直すこと。間違いの多い形 → 根拠 → なぜ → 次は、を 1 枚にまとめ、多くて 3 枚 */
function fixes(a, look) {
  const all = slips(a.rows), odd = a.habits.filter((h) => ['more', 'less'].includes(h.verdict));
  const word = (k, s) => ({ fold: 'フォールド', check: 'チェック', call: 'コール', limp: 'リンプ', hit: s === 'first' ? 'ベット' : 'レイズ' })[k];
  const card = (g) => {
    const x = g.list[0], b = brief(x.r), hands = [...new Set(g.list.map((y) => y.hand))];
    return el('li', null, el('small.dim', null, KINDS[g.situation] || g.situation),
      el('h3', null, g.good === g.mine ? `${word(g.mine, g.situation)}の額が合っていない` : `${word(g.good, g.situation)}が正解の時に、${word(g.mine, g.situation)}を選んだ`, el('span.dim', null, ` ${g.list.length} 回`)),
      el('p', null, `ハンド ${hands.slice(0, 6).join('、')}${hands.length > 6 ? ' など' : ''}。${g.list.length > 1 ? '損は合わせて ' : '損は '}`, el('b', null, `${two(g.loss)}BB`), ' です。', g.list.length === 1 && el('span.dim', null, '1 回だけなので、癖かどうかはまだ分かりません。')),
      el('div.why', null, el('p', null, el('b', null, `ハンド ${x.hand} の場合 `), high(x.r.cards).map((c) => pc(c)), x.r.board.length > 0 && el('span.b', null, x.r.board.map((c) => pc(c))), ` ${b.head}`), b.why.map((t) => el('p', null, withTerms(t))), b.next.length > 0 && el('p', null, el('b', null, '次は　'), withTerms(b.next.join('')))),
      el('div.row', null, el('button', { onclick: () => look(x.seq, x.i) }, `ハンド ${x.hand} を卓で見る`), lessonButton(g.situation), el('button', { onclick: () => drillFor(g.situation, [{ r: x.r, time: 0, rules: a.match.rules }]) }, ['first', 'facing'].includes(g.situation) ? 'フロップ以降を練習する (相手 1 人)' : 'この形のプリフロップを練習する')));
  };
  const cards = all.slice(0, 3).map(card);
  for (const h of odd.slice(0, 3 - cards.length)) cards.push(el('li', null, el('small.dim', null, '打ち方の傾向'), el('h3', null, `「${h.name}」回数が、${says(h)}`), el('p', null, withTerms(`${h.n} 回の場面で ${h.did} 回。均衡どおりなら ${h.want.toFixed(1)} 回ほどで、偶然の幅を超えています。`))));
  return el('div.panel', { style: 'margin-top:16px' }, el('h2', { style: 'margin-top:0' }, '次に直すこと'),
    cards.length ? el('ol.fixes', null, cards) : el('p', null, `${a.rows.length ? `採点した ${a.rows.length} 回の判断に、間違いはありませんでした。` : '採点した判断がありません。'}${a.rows.length < 15 ? '回数が少ないので、続けて打つと直すところが見えてきます。' : 'この調子で、判断の回数を増やしていきましょう。'}`),
    odd.slice(Math.max(0, 3 - all.length)).map((h) => el('p', null, el('b', null, '打ち方の傾向　'), `「${h.name}」回数が、${says(h)}。${h.n} 回の場面で ${h.did} 回 (均衡どおりなら ${h.want.toFixed(1)} 回ほど) で、偶然の幅を超えています。`)),
    all.length > 3 && el('p.dim', null, `ほかに ${all.length - 3} 種類の間違いがあります。下の「全ハンドの振り返り」で「損の大きい順」に並べると見られます。`));
}

/** 全ハンドの振り返り。行を押すと、そのハンドの判断が開く */
function review(a, look) {
  const box = el('div.all'), kinds = { all: '全部', bad: '損をしたハンド', big: '損の大きい順' };
  // ヒントを見た判断は採点に入れないので、ここでも損に数えず、印を付ける
  const hinted = (h, i) => (h.hints || []).includes(i), lost = (h) => total(h.view.records.map((r, i) => (hinted(h, i) ? 0 : r.loss)));
  let pick = 'all', opened = null, detail = null, whole = false;
  /** 初めに並べる数。残りはボタンで出す */
  const FIRST = 12;
  const row = (h) => {
    const v = h.view, on = opened === h.seq, me = v.seats.find((s) => s.hero), l = lost(h);
    const head = el('button', { 'aria-expanded': String(on), onclick: () => { opened = on ? null : h.seq; detail = null; draw(); } },
      el('span.dim', null, h.hand), el('span', null, me.name), el('span', null, high(me.cards).map((c) => pc(c))), el('span.b', null, v.board.map((c) => pc(c))),
      el('span.acts', { style: 'min-height:0' }, v.records.length || v.loose?.length ? decisions(v).map(({ r, i, x }) => x ? el('i.unsure', { title: `${STREET[x.street]}: 採点なし` }, ACTION[x.action], ' (採点なし)') : el('i.' + (hinted(h, i) ? 'unsure' : r.grade), { title: hinted(h, i) ? `${STREET[r.street]}: ヒントを見たので採点外 (見ていなければ「${GRADE[r.grade]}」)` : `${STREET[r.street]}: ${GRADE[r.grade]}` }, ACTION[r.choices[r.chosen].action], hinted(h, i) && ' (ヒント)')) : el('small.dim', null, '判断なし')),
      el('span' + (l >= 0.05 ? '' : '.dim'), null, v.records.length ? (l >= 0.005 ? two(l) : '0') : '—'), el('b.' + (h.net >= 0 ? 'plus' : 'minus'), null, signed(h.net)));
    if (!on) return head;
    return el('div.opened', null, head, el('div.inside', null,
      v.records.length || v.loose?.length ? el('table', null, el('tr', null, ['場面', 'ポット', 'あなた', '正解', '損 (BB)', '採点', ''].map((t) => el('th', null, t))),
        decisions(v).map(({ r, i, x }) => (x ? el('tr.off', { title: whyLoose(x) }, el('td', null, STREET[x.street]), el('td', null, num(x.pot)), el('td', null, actionLabel(x.action, x.amount)), el('td', null, '—'), el('td', null, '—'), el('td', null, el('span.dim', null, '採点なし')), el('td')) : el('tr', null, el('td', null, `${STREET[r.street]}${hinted(h, i) ? ' (ヒントあり・採点外)' : ''}`), el('td', null, num(r.pot)), el('td', null, actionLabel(r.choices[r.chosen].action, r.choices[r.chosen].amount)),
          el('td', null, r.grade === 'unsure' ? '—' : r.loss >= 0.005 ? answer(r) : '同じ'), el('td', null, r.grade === 'unsure' ? '—' : r.loss < 0.005 ? '0' : two(r.loss)), el('td', null, el('span.grade.' + r.grade, { style: 'font-size:inherit' }, GRADE[r.grade])),
          el('td', null, el('button.link', { 'aria-expanded': String(detail === i), onclick: () => { detail = detail === i ? null : i; draw(); } }, detail === i ? '閉じる' : '理由を見る'))))))
        : el('p.dim', null, '選択肢のある場面がないまま終わりました。'),
      (v.loose || []).filter((x) => x.why !== 'only').map((x) => el('div', null, el('p', null, el('b', null, `${STREET[x.street]}の${actionLabel(x.action, x.amount)}は採点なし　`), whyLoose(x)), looseTable(x))),
      el('div.row', null, el('button', { onclick: () => look(h.seq) }, 'このハンドを卓で見返す')),
      detail !== null && el('div.why', null, recordView(v.records[detail], undefined, v.seats))));
  };
  const draw = () => {
    const list = pick === 'all' ? a.real : a.real.filter((h) => lost(h) >= 0.05);
    if (pick === 'big') list.sort((p, q) => lost(q) - lost(p));
    const net = a.real.reduce((s, h) => s + h.net, 0);
    box.replaceChildren(el('div.row.between', null, el('div.row', null, Object.entries(kinds).map(([k, t]) => el('button', { 'aria-pressed': String(k === pick), onclick: () => { pick = k; opened = detail = null; draw(); } }, t))), el('div.colors', null, ['best', 'good', ...WRONG, 'unsure'].map((g) => el('i.' + g, null, GRADE[g])))),
      el('div.lines', null, el('div.head', null, ['', '席', '手札', 'ボード', '自分の行動 (色は採点)', '判断で失った分', '勝ち負け (BB)'].map((t) => el('span', null, t))), list.slice(0, whole ? undefined : FIRST).map(row), !whole && list.length > FIRST && el('button', { onclick: () => { whole = true; draw(); } }, `残りの ${list.length - FIRST} ハンドも並べる`), !list.length && el('p.dim', null, '当てはまるハンドはありません。'),
        pick === 'all' && a.ring && el('p.total', null, a.idle > 0.005 ? `並んでいるハンドの合計 ${signed(net)}BB と、自動で省略した明らかなフォールド ${a.skipped} 回で払ったブラインドなど −${num(a.idle)}BB を合わせて、` : '', el('b', null, `合計 ${signed(a.sum)}BB`))));
  };
  draw();
  return box;
}

/** 対戦の分析を組み立てる。look(seq, i) = そのハンドを (i 番目の判断から) 卓で見る、buttons = 上に並べるボタン */
export async function matchReport(id, { look, buttons = [] }) {
  const a = analyze(await getMatch(id)), title = `${a.match.rules.mode === 'real' ? '実践' : '対戦'}の分析`;
  const root = el('div.report');
  if (!a.real.length) { root.append(el('h1', null, title), el('div.row', null, buttons), el('p.dim', null, '最後まで打ったハンドがまだありません。')); return root; }
  const foe = foeName(a.match.rules.opponent, await opponents()), known = spots(a.rows.map(({ r }) => ({ k: r.situation, x: share(r) }))).some((x) => x.n >= FEW), tried = a.habits.filter((h) => h.n > 0);
  root.append(el('h1', null, title), el('div.row', null, buttons), verdict(a), fixes(a, look),
    el('div.panel', { style: 'margin-top:16px' }, el('h2', null, `全ハンドの振り返り (${a.real.length} ハンド)`), a.skipped > 0 && el('p.dim', null, `番号が飛んでいる所は、自動で省略した明らかなフォールドです (${a.skipped} 回)。`), review(a, look)),
    el('div.panel', { style: 'margin-top:16px' }, el('h2', { style: 'margin-top:0' }, 'Claude に対戦全体を解説してもらう'), askClaude(prompt(a))),
    el('div.panel', { style: 'margin-top:16px' }, el('h2', { style: 'margin-top:0' }, 'もっと詳しく'),
      fold('luck', a.ring ? '勝ち負けの推移と運' : 'スタックの推移と運', () => [el('p', null, luck(a)), a.line.length > 2 && flow(a, look)]),
      fold('spots', '場面別の損', () => (known ? [spotTable(a.rows.map(({ r }) => ({ k: r.situation, x: share(r) })), KINDS), el('p.dim', null, '割合は、1 回ごとの損をポットに対する割合に直してから数えています。大きなポットの 1 回だけで決まらないようにするためです。')]
        : el('p', null, `同じ場面の判断が ${FEW} 回に届くと、場面ごとの損を比べられます。対戦をまたいだ集計は、「成績と復習」で見られます。`))),
      fold('habits', '打ち方の傾向', () => (tried.some((h) => h.n >= NEED) ? [el('p.dim', null, withTerms('各場面の均衡の頻度を足し上げて、「均衡なら何回だったか」と比べます。偶然で起こる幅を超えた時だけ、傾向と判定します。')),
        el('table', null, el('tr', null, ['行動', '場面', '均衡なら', '実際', '判定'].map((t) => el('th', null, t))),
          tried.map((h) => el('tr', null, el('td', null, h.name), el('td', null, h.n), el('td', null, `${h.want.toFixed(1)} ± ${h.sd.toFixed(1)}`), el('td', null, h.did), el('td' + (['more', 'less'].includes(h.verdict) ? '.mistake' : '.dim'), null, says(h)))))]
        : el('p', null, `同じ種類の判断が ${NEED} 回に届くと、降りすぎ・攻めすぎなどの傾向を調べられます。`))),
      fold('rank', '評価の決め方と、集計に入れていないもの', () => rankNote(a)),
      foe && el('p.dim', { style: 'margin-top:14px' }, foe),
      a.last && a.match.rules.format !== 'mtt' && reveal(a.last.seats, { key: a.match.id, opponent: a.match.rules.opponent })));
  return root;
}
