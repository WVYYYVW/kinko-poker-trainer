/* 成績と復習。数字はすべてこの PC の中で集計する。
   少ない回数の偏りを実力と呼ばないよう、平均には必ず「偶然でぶれる幅」を添え、幅で言えることだけを文にする */
import { tr, trc, lang } from './i18n.js';
import { el, store, pct, pc, high, two, STREET, GRADE, SEATS, num, kindName, fail, toast, invoke } from './common.js';
import { recordView, fold } from './study.js';
import { mistakes, dump, load } from './record.js';
import { band, gap, mean, share, spanStyle, spots, weakest, FEW } from './measure.js';
import { dueCards, startDrill } from './drill.js';
import { practice } from './play.js';
import { startExam, openExam, results, unfinished, current } from './exam.js';
import { withTerms } from './terms.js';

const FORMAT = { ring: tr('リング'), sng: 'S&G', mtt: 'MTT' };
export const KINDS = { rfi: tr('オープンの判断'), vs_open: tr('オープンに対して'), vs_limp: tr('リンプに対して'), vs_iso: tr('リンプした後のレイズに対して'), vs_jam: tr('オールインに対して'), vs_3bet: tr('3ベットに対して'), vs_4bet: tr('4ベットに対して'), vs_5bet: tr('5ベットに対して'), first: tr('フロップ以降: 先にベットするか'), facing: tr('フロップ以降: ベットに対して') };
let filter = 'all', opened = null, shown = 12, only = 'all', token = 0;

/** ハンド終了時に各判断を記録する。redo = 巻き戻して打ち直したハンド */
export function save(v, rules, hinted, redo) {
  const rows = store.get('stats', []);
  // 計算の誤差で良し悪しを決められなかった判断は、成績に入れない
  v.records.forEach((r, i) => r.grade !== 'unsure' && rows.push({ f: rules.format, m: rules.mode === 'real' ? 'r' : 'p', t: Date.now(), s: r.street, g: r.grade, l: +r.loss.toFixed(3), p: +r.pot.toFixed(1), o: r.pos, h: hinted.has(`${v.hand_no}:${i}`), k: r.situation, ...(r.facts?.kind && { c: r.facts.kind }), ...(redo && { r: 1 }) }));
  let n = 20000;
  while (n > 100 && !store.set('stats', rows.slice(-n))) n = Math.floor(n / 2);
}

/** 平均の損と、ぶれる幅の図 */
export function spanBar(b, max) {
  const s = spanStyle(b, max);
  return el('span.span', { title: tr`平均 ${pct(b.mean)}、偶然でぶれる幅 ${pct(b.low)}〜${pct(b.high)}` }, el('i', { style: s.bar }), el('u', { style: s.dot }));
}

/** 場面ごとの表。rows = [{k, x}]、act(k) で行の右端に置くボタンを作る */
export function spotTable(rows, names, act) {
  const list = spots(rows), max = Math.max(0.03, ...list.filter((s) => s.n >= FEW).map((s) => s.high));
  return el('div.spots' + (act ? '.act' : ''), null, el('div.head', null, ['', trc('判断', '回数'), tr('平均の損'), tr('偶然でぶれる幅'), tr('損の内訳'), act && ''].filter((x) => x !== null && x !== undefined).map((x) => el('span', null, x))),
    list.map((s) => el('div' + (s.n < FEW ? '.few' : ''), null, el('span', null, names[s.k] ?? s.k), el('span', null, s.n), s.n < FEW ? [el('span.dim', null, '—'), el('span.dim', null, tr`あと ${FEW - s.n} 回で表示`)] : [el('span', null, pct(s.mean)), spanBar(s, max)], el('span', null, pct(s.part, 0)), act && el('span', null, act(s.k)))));
}

/** 直近の調子。100 判断ずつの平均と幅 */
function trend(rows) {
  const x = rows.map((r) => share(r.l, r.p)), size = x.length >= 1200 ? 200 : 100, n = Math.floor(x.length / size);
  if (n < 2) return el('p.dim', null, tr`あと ${200 - x.length} 回の判断で、上達の推移を表示します。今は ${x.length} 回です。`);
  const parts = Array.from({ length: Math.min(n, 12) }, (_, i) => { const end = x.length - (Math.min(n, 12) - 1 - i) * size; return { ...band(x.slice(end - size, end)), end }; });
  const last = x.slice(-300), before = x.slice(-1200, -300), g = before.length >= 200 ? gap(last, before) : null;
  const max = Math.max(...parts.map((p) => p.high), 0.02), W = 640, H = 190, L = 46, B = 26, w = (W - L) / parts.length, y = (v) => 10 + (1 - v / max) * (H - B - 10);
  const svg = (t, a, ...k) => { const e = document.createElementNS('http://www.w3.org/2000/svg', t); for (const [n, v] of Object.entries(a)) e.setAttribute(n, v); e.append(...k); return e; };
  const read = el('p.read', null, tr`グラフの点にカーソルを置くと、その ${size} 判断の数字が出ます。`);
  const at = (i) => L + w * (i + 0.5);
  const ticks = [0, max / 2, max];
  const chart = svg('svg', { viewBox: `0 0 ${W} ${H}`, role: 'img', 'aria-label': tr`平均の損の推移。最初 ${pct(parts[0].mean)}、最後 ${pct(parts.at(-1).mean)}` },
    ...ticks.flatMap((v) => [svg('line', { class: 'rule', x1: L, x2: W, y1: y(v), y2: y(v) }), svg('text', { x: L - 6, y: y(v) + 4, 'text-anchor': 'end' }, pct(v))]),
    ...parts.map((p, i) => svg('rect', { class: 'span', x: at(i) - 5, width: 10, y: y(p.high), height: Math.max(2, y(p.low) - y(p.high)), rx: 4 })),
    svg('polyline', { class: 'line', points: parts.map((p, i) => `${at(i)},${y(p.mean)}`).join(' ') }),
    ...parts.flatMap((p, i) => [svg('circle', { class: 'now', cx: at(i), cy: y(p.mean), r: 4.5 })]),
    svg('text', { x: at(0), y: H - 6, 'text-anchor': 'middle' }, tr('古い')), svg('text', { x: at(parts.length - 1), y: H - 6, 'text-anchor': 'middle' }, tr('新しい')),
    ...parts.map((p, i) => { const r = svg('rect', { x: L + w * i, width: w, y: 0, height: H, fill: 'transparent' }); r.addEventListener('mouseenter', () => { read.textContent = tr`${i === parts.length - 1 ? tr('直近') : tr`${(parts.length - 1 - i) * size + 1}〜${(parts.length - i) * size} 回前`}の ${size} 判断: 平均の損はポットの ${pct(p.mean)} (偶然でぶれる幅 ${pct(p.low)}〜${pct(p.high)})`; }); return r; }));
  return el('div.flow', null, el('p', null, !g ? tr('前の成績と比べるには、あと少し判断数が要ります。') : Math.abs(g.z) < 2 ? tr('直近 300 回の損は、それまでと比べて「変わった」とは言えません。差は偶然でも起きる大きさです。') : g.d < 0 ? tr`上達しています。直近 300 回の平均の損は ${pct(mean(last))} で、それまでの ${pct(mean(before))} よりはっきり減りました。` : tr`直近 300 回の平均の損は ${pct(mean(last))} で、それまでの ${pct(mean(before))} よりはっきり増えています。形式や相手を変えたなら、その影響もあります。`),
    chart, read, el('p.dim', null, tr`点は ${size} 判断ごとの平均の損 (低いほど良い)、縦の帯は偶然でぶれる幅です。`));
}

/** 苦手な場面を実戦形式で練習する */
export const drillFor = (k, cards = []) => {
  const post = k === 'first' || k === 'facing';
  // 損をした対戦と同じ深さ・アンティ・オープンの額で練習する (賞金の計算は入れない)
  const from = cards.filter((x) => x.r.situation === k).sort((a, b) => b.time - a.time)[0]?.rules;
  const same = from ? Object.fromEntries(['stack', 'ante', 'bb_ante', 'open', 'raise', 'chip'].map((n) => [n, from[n]]).filter((x) => x[1] !== undefined)) : {};
  if (from && from.format !== 'ring') Object.assign(same, { rake: 0 });
  document.dispatchEvent(new CustomEvent('goto', { detail: 'play' }));
  practice({ focus: post ? 'postflop' : k, ...same, ...((k === 'vs_limp' || k === 'vs_iso') && same.open !== 1 ? { open: 1, raise: 2.5 } : {}) }, { title: tr`特訓: ${KINDS[k]}`, focus: `${post ? tr('フロップから始めます。') : tr('この場面だけを配ります。')}${from ? tr`損をした対戦と同じ ${num(from.stack)}BB です。` : ''}`, back: 'stats' });
};

export function initStats(root) {
  const id = ++token, all = store.get('stats', []), ok = (f) => filter === 'all' || f === filter;
  // ヒントを見た判断と、巻き戻して打ち直した判断は、実力の集計に含めない
  const rows = all.filter((r) => ok(r.f) && !r.h && !r.r), hints = all.filter((r) => ok(r.f) && r.h).length, redos = all.filter((r) => ok(r.f) && r.r).length;
  const again = () => initStats(root), reads = store.get('reads', { n: 0, ok: 0 });
  const keep = (k) => rows.map((r) => ({ k: r[k], x: share(r.l, r.p) })).filter((r) => r.k !== undefined);
  const by = keep('k'), weak = weakest(by), total = band(by.map((r) => r.x)), drill = el('section.panel.lead'), list = el('section.panel');
  const go = (k) => el('button', { onclick: () => drillFor(k, seen) }, tr('練習'));
  let seen = [];
  root.replaceChildren(...[el('div.row', { style: 'justify-content:space-between' }, el('h1', { style: 'margin:0' }, tr('成績と復習')),
    el('div.row', null, Object.entries({ all: tr('すべて'), ...FORMAT }).map(([k, t]) => el('button', { 'aria-pressed': String(k === filter), onclick: () => { filter = k; opened = null; again(); } }, t)))),
  !all.length && el('div.panel', { style: 'margin-top:16px;max-width:720px' }, el('h2', null, tr('まだ成績がありません')), el('p', null, tr('対戦すると、判断ごとの成績と、復習する場面がここに集まります。')), el('div.row', null, el('button.main', { onclick: () => document.dispatchEvent(new CustomEvent('goto', { detail: 'play' })) }, tr('対戦を始める')))),
  all.length > 0 && el('div.leads', null, drill,
    el('section.panel.lead', null, el('h2', null, tr('直すと一番効く場面')), weak ? [el('p', null, el('b', null, KINDS[weak.k])), el('p', null, tr`ほかの場面より、損がはっきり大きくなっています。平均の損はポットの ${pct(weak.mean)} で、損全体の ${pct(weak.part, 0)} を占めます。`), el('button.main', { onclick: () => drillFor(weak.k, seen) }, tr('この場面を練習'))]
      : el('p.dim', null, rows.length < 60 ? tr`判断が ${rows.length} 回では、まだ決められません。60 回を超えた頃から見えてきます。` : tr('ほかよりはっきり損が大きい場面は、今のところありません。差があっても、偶然で説明できる範囲です。'))),
    el('section.panel.lead', null, el('h2', null, tr('全体の成績')), rows.length ? [el('p', null, el('b.figure', null, pct(total.mean)), withTerms(tr(' 平均の損 (ポットに対する割合)'))), el('p.dim', null, tr`${rows.length} 回の判断。偶然でぶれる幅は ${pct(total.low)}〜${pct(total.high)}。1% 未満なら均衡にかなり近い打ち方です。`), reads.n > 0 && el('p.dim', null, tr`相手の性格を当てたのは、${reads.n} 人中 ${reads.ok} 人。あてずっぽうなら ${(reads.n / 6).toFixed(1)} 人ぐらいです。`)] : el('p.dim', null, tr('この形式の成績はまだありません。')))),
  all.length > 0 && list,
  rows.length > 0 && el('section.panel', null, el('h2', null, tr('場面別')), el('p.dim', null, tr('損の大きい順です。帯が偶然でぶれる幅で、帯が重なっている場面どうしは、どちらが苦手とも言えません。')), spotTable(by, KINDS, (k) => go(k)),
    fold('trend', tr('上達の推移'), () => trend(rows)),
    fold('streets', tr('ストリート別'), () => spotTable(keep('s'), STREET)), fold('seats', tr('席別'), () => spotTable(keep('o'), SEATS)),
    fold('hands', tr('手の種類別 (フロップ以降)'), () => { const v = keep('c').map((x) => ({ ...x, k: kindName(x.k) })); return v.length ? spotTable(v, {}) : el('p.dim', null, tr('この版で対戦した分から集計します。')); }),
    (hints || redos) > 0 && el('p.dim', null, tr`${hints ? tr`ヒントを見た ${hints} 件` : ''}${hints && redos ? tr('と、') : ''}${redos ? tr`巻き戻して打ち直した ${redos} 件` : ''}は除いています。`)),
  exams(root, again), backup(root)].filter(Boolean));

  if (!all.length) return;
  drill.append(el('h2', null, tr('復習ドリル')), el('p.dim', null, tr('記録を読んでいます…')));
  list.append(el('h2', null, tr('見直す判断')), el('p.dim', null, tr('記録を読んでいます…')));
  mistakes().then((v) => {
    if (id !== token) return;
    const cards = seen = v.filter((x) => ok(x.rules.format)), { all: n, due, done } = dueCards(cards);
    drill.replaceChildren(...[el('h2', null, tr('復習ドリル')), el('p', null, due.length ? tr`今日の問題は ${due.length} 問です。` : n ? tr('今日の分は終わりました。') : cards.length ? tr('損の小さい判断だけなので、出題するものはありません。') : tr('まだ問題がありません。')),
      el('p.dim', null, n ? tr`前に損をした場面を、答えを伏せてもう一度解きます。間をあけて出し直します (全 ${n} 問、卒業 ${done} 問)。` : tr('損をした判断が出ると、同じ場面を問題として出します。')), due.length > 0 && el('button.main', { onclick: () => { opened = null; startDrill(root, cards, again); } }, tr`始める (${Math.min(10, due.length)} 問)`)].filter(Boolean));
    reviewList(list, cards);
  }, (e) => { if (id === token) { drill.replaceChildren(el('h2', null, tr('復習ドリル')), el('p', null, tr('記録を読めませんでした。'))); list.replaceChildren(el('h2', null, tr('見直す判断')), el('p', null, tr('記録を読めませんでした。'))); fail(e); } });
}

/** 損をした判断の一覧。押すと右に分析が出る */
function reviewList(box, cards) {
  const v = cards.filter((x) => only === 'all' || x.r.situation === only), kinds = Object.keys(KINDS).filter((k) => cards.some((x) => x.r.situation === k)), again = () => reviewList(box, cards);
  const now = v.find((x) => x.key === opened);
  const day = (t) => new Date(t).toLocaleDateString(lang, { month: 'numeric', day: 'numeric' });
  box.replaceChildren(el('div.row', { style: 'justify-content:space-between' }, el('h2', { style: 'margin:0' }, tr`見直す判断 (${v.length} 件)`),
    kinds.length > 1 && el('select', { 'aria-label': tr('場面で絞り込む'), onchange: (e) => { only = e.target.value; opened = null; shown = 12; again(); } }, el('option', { value: 'all' }, tr('すべての場面')), kinds.map((k) => el('option', { value: k, selected: k === only }, KINDS[k])))),
  ...(v.length ? [el('div.review' + (now ? '.open' : ''), null, el('div', null, v.slice(0, Math.max(shown, now ? v.indexOf(now) + 1 : 0)).map((x) => el('button', { 'aria-pressed': String(x.key === opened), onclick: () => { opened = x.key === opened ? null : x.key; again(); } },
    el('b.' + x.r.grade, null, GRADE[x.r.grade]), el('span', null, high(x.r.cards).map((c) => pc(c))), el('span', null, `${STREET[x.r.street]}`), el('span.dim', null, day(x.time)), el('b', null, tr`損 ${two(x.r.loss)}BB`))),
    v.length > shown && el('button', { onclick: () => { shown += 24; again(); } }, tr`さらに表示 (残り ${v.length - shown} 件)`)),
    now && el('div', null, el('div.row', { style: 'justify-content:space-between' }, el('button', { onclick: () => document.dispatchEvent(new CustomEvent('review', { detail: { match: now.match, seq: now.seq, at: now.i, records: true, mode: now.rules.mode } })) }, tr('このハンドを卓で見る')), el('button', { onclick: () => { opened = null; again(); } }, tr('閉じる'))), recordView(now.r)))]
    : [el('p.dim', null, tr('「不正確」以下の判断は、まだありません。'))]));
}

/** 実力テストの入口と、これまでの点 */
function exams(root, again) {
  const v = results(), now = unfinished(), day = (t) => new Date(t).toLocaleDateString(lang);
  return el('section.panel', null, el('h2', null, tr('実力テスト')), el('p', null, tr('40 問を、採点を伏せたまま続けて解きます。毎回同じ難しさなので、前の自分と点を比べられます。15 分ほどで、途中でやめても続きから解けます。')),
    el('div.row', null, el('button', { onclick: () => startExam(root, again) }, now ? tr`続きから解く (${now.picks.length} / 40)` : v.length ? tr('もう一度受ける') : tr('受ける'))),
    v.length > 0 && el('table', { style: 'max-width:640px;margin-top:12px' }, el('tr', null, [tr('日付'), tr('点'), tr('ぶれる幅'), ''].map((t) => el('th', null, t))), v.map((x, k) => el('tr', null, el('td', null, day(x.t)), el('td', null, el('b', null, x.score.toFixed(0))), el('td', null, tr`${x.low.toFixed(0)}〜${Math.min(100, x.high).toFixed(0)}`.replace(/-/g, '−')), el('td', null, current(x) ? el('button.link', { onclick: () => openExam(root, k, again) }, tr('答え合わせを見る')) : el('span.dim', null, tr('問題を入れ替える前のテスト'))))).reverse()));
}

// ---- バックアップ
const KEEP = ['stats', 'lessons', 'presets', 'drill', 'premiss', 'rules', 'rules_real', 'reads', 'exams', 'guessed'];
function backup(root) {
  const box = el('div'), file = el('input', { type: 'file', accept: '.json,application/json', hidden: true, onchange: () => { const f = file.files[0]; file.value = ''; if (f) read(f); } });
  async function read(f) {
    try {
      const d = JSON.parse(await f.text().catch(() => { throw new Error(tr('ファイルを読めませんでした')); }));
      if (d?.app !== 'KINKO' || d.version !== 1 || !d.store || !d.records || !['matches', 'index', 'views'].every((n) => Array.isArray(d.records[n])) || (d.store.stats && !Array.isArray(d.store.stats))) throw new Error(tr('KINKO のバックアップではありません'));
      const back = async (replace) => {
        try {
          await load(d.records, replace);
          for (const k of KEEP) {
            if (d.store[k] === undefined) continue;
            const now = store.get(k, null);
            // 足す時は、同じ判断を 2 回数えないよう、時刻と中身が同じものを除く
            const sum = replace || now === null ? d.store[k] : k === 'stats' ? [...new Map([...now, ...d.store[k]].map((r, i) => [r.t ? JSON.stringify(r) : `${i}`, r])).values()] : k === 'exams' ? [...now, ...d.store[k].filter((x) => !now.some((y) => y.t === x.t))].sort((a, b) => a.t - b.t) : Array.isArray(now) ? [...now, ...d.store[k].filter((x) => !now.some((y) => y.name === x.name))] : { ...d.store[k], ...now };
            store.set(k, sum);
          }
          toast(tr('バックアップから戻しました')); initStats(root); box.scrollIntoView();
        } catch (e) { fail(e); }
      };
      box.replaceChildren(el('div.note', null, el('p', null, el('b', null, tr`${new Date(d.time).toLocaleString(lang)} のバックアップ`), tr`　対戦 ${d.records.matches.length} 回、ハンド ${d.records.index.length} 件、判断 ${(d.store.stats || []).length} 件`),
        el('p', null, tr('今の記録に足すか、今の記録を消して入れ替えるかを選んでください。')),
        el('div.row', null, el('button.main', { onclick: () => back(false) }, tr('今の記録に足す')), el('button.danger', { onclick: (e) => { if (e.target.dataset.sure) return back(true); e.target.dataset.sure = 1; e.target.textContent = tr('もう一度押すと、今の記録を消して入れ替えます'); } }, tr('入れ替える')), el('button', { onclick: () => box.replaceChildren() }, trc('やめる', '取り消し')))));
    } catch (e) { fail(e instanceof SyntaxError ? tr('ファイルの中身を読み取れません') : e); }
  }
  const write = async (e) => {
    const b = e.target; b.disabled = true;
    try {
      const data = { app: 'KINKO', version: 1, time: Date.now(), store: Object.fromEntries(KEEP.map((k) => [k, store.get(k, undefined)]).filter((x) => x[1] !== undefined && x[1] !== null)), records: await dump() };
      const to = await invoke('save_backup', { text: JSON.stringify(data), day: new Date().toLocaleDateString('sv-SE').replaceAll('-', '') });
      box.replaceChildren(el('p.note', null, tr`「ダウンロード」フォルダに ${to} を保存しました。`));
    } catch (x) { fail(x); } finally { b.disabled = false; }
  };
  return el('section.panel', null, fold('backup', tr('記録のバックアップ'), () => [el('p', null, tr('成績・対戦の記録・レッスンの進み具合・プリセットを、1 つのファイルに書き出します。PC を替える時や、念のための控えに使えます。')), el('p.dim', null, tr('ファイルはこの PC に保存するだけで、どこにも送りません。相手の性格など、対戦の答えも含まれます。')),
    el('div.row', null, el('button.main', { onclick: write }, tr('バックアップを保存')), el('button', { onclick: () => file.click() }, tr('バックアップから戻す')), file), box]));
}
