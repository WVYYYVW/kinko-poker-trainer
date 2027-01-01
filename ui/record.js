/* 対戦の記録。手元の IndexedDB に保存し、どこにも送らない。
   matches = 1 回の対戦、index = ハンドの見出し、views = ハンドの全データ */
import { tr, trc, lang } from './i18n.js';
import { matchReport } from './report.js';
import { el, pc, num, high, store, SEATS, GRADE, STREET, fail, toast } from './common.js';

const FORMAT = { ring: tr('リングゲーム'), sng: 'S&G', mtt: 'MTT' };
let db = null;
const open = () => (db ||= new Promise((ok, no) => {
  const r = indexedDB.open('kinko', 1);
  r.onupgradeneeded = () => {
    r.result.createObjectStore('matches', { keyPath: 'id' });
    for (const n of ['index', 'views']) r.result.createObjectStore(n, { keyPath: ['match', 'seq'] });
  };
  r.onsuccess = () => ok(r.result);
  r.onerror = () => { db = null; no(new Error(tr('対戦の記録を開けません'))); };
}));
const wait = (r) => new Promise((ok, no) => { r.onsuccess = () => ok(r.result); r.onerror = () => no(r.error); });
const range = (id) => IDBKeyRange.bound([id, 0], [id, Infinity]);

/** 新しい対戦を始める。parent = 巻き戻した元 { match, seq, hand } */
export async function newMatch(rules, title, parent) {
  const m = { id: Date.now(), rules: { ...rules }, title, parent, last: Date.now() };
  const d = await open();
  while (await wait(d.transaction('matches').objectStore('matches').get(m.id))) m.id += 1;
  await wait(d.transaction('matches', 'readwrite').objectStore('matches').put(m));
  return m.id;
}

/** ハンドを記録する。redo = 巻き戻して打ち直した、cut = 途中で巻き戻したので終わっていない */
export async function addHand(match, view, { redo = false, cut = false, hints = [], save } = {}) {
  const d = await open();
  const round = (a) => a.map((x) => +x.toFixed(2));
  // 読める桁に丸め、レンジに無いハンドの値は捨てて、記録を小さく保つ
  const slim = (f, range) => f && { ...f, foe: round(f.foe), eqs: round(f.eqs), evs: f.evs.map((x, i) => (range[i % 169] > 0.005 ? +x.toFixed(2) : 0)) };
  const v = { ...view, save: view.save || save, records: view.records.map((r) => ({ ...r, grid: round(r.grid), range: round(r.range), facts: slim(r.facts, r.range) })) };
  const tx = d.transaction(['matches', 'index', 'views'], 'readwrite');
  const done = new Promise((ok, no) => { tx.oncomplete = ok; tx.onabort = tx.onerror = () => no(tx.error || new Error(tr('記録できませんでした'))); });
  const last = await wait(tx.objectStore('index').openKeyCursor(range(match), 'prev'));
  const seq = last ? last.key[1] + 1 : 0;
  const me = view.seats.find((x) => x.hero);
  const bad = ['unsure', 'best', 'good', 'inaccuracy', 'mistake', 'blunder'];
  const worst = view.records.reduce((b, r) => Math.max(b, bad.indexOf(r.grade)), -1);
  tx.objectStore('index').put({ match, seq, hand: view.hand_no, time: Date.now(), pos: me.pos, name: me.name, cards: me.cards, board: view.board, net: view.result?.net ?? null, idle: view.skipped_net || 0, grade: bad[worst], street: view.street, redo, cut, hints, finished: view.finished });
  tx.objectStore('views').put({ match, seq, view: v });
  const m = await wait(tx.objectStore('matches').get(match));
  if (m) tx.objectStore('matches').put({ ...m, last: Date.now() });
  await done;
  return seq;
}

/** 打っている途中のハンドを控えておく。アプリを閉じても、続きから打てるようにするため。null で消す */
export async function setLive(match, live) {
  const d = await open(), s = d.transaction('matches', 'readwrite').objectStore('matches'), m = await wait(s.get(match));
  if (!m || (!live && !m.live)) return;
  const { live: _, ...rest } = m;
  await wait(s.put(live ? { ...rest, live, last: Date.now() } : rest));
}
/** 途中のハンドを控えたまま終わっている対戦のうち、一番新しいもの */
export async function lastLive(mode) {
  const d = await open(), all = await wait(d.transaction('matches').objectStore('matches').getAll());
  return all.filter((m) => m.live && (m.rules.mode || 'play') === mode).sort((a, b) => b.last - a.last)[0] || null;
}
/** 控えを「中断したハンド」の記録に直し、控えは消す。記録の番号を返す */
export async function settleLive(m) {
  const seq = await addHand(m.id, m.live.view, { cut: true, hints: m.live.hints, save: m.live.save, redo: m.live.redo });
  await setLive(m.id, null);
  return seq;
}
export async function dropHand(match, seq) {
  const d = await open(), tx = d.transaction(['index', 'views'], 'readwrite');
  for (const n of ['index', 'views']) tx.objectStore(n).delete([match, seq]);
  await new Promise((ok, no) => { tx.oncomplete = ok; tx.onerror = () => no(tx.error); });
}

/** 対戦 1 回の全ハンド。分析に使う */
export async function getMatch(id) {
  const d = await open();
  const [match, heads, views] = await Promise.all([
    wait(d.transaction('matches').objectStore('matches').get(id)),
    wait(d.transaction('index').objectStore('index').getAll(range(id))),
    wait(d.transaction('views').objectStore('views').getAll(range(id))),
  ]);
  if (!match) throw new Error(tr('記録が見つかりません'));
  const by = new Map(views.map((v) => [v.seq, v.view]));
  return { match, hands: heads.filter((h) => by.has(h.seq)).map((h) => ({ ...h, view: by.get(h.seq) })) };
}

/** 対戦の、新しいほうから limit ハンド。古い順に返す */
export async function getPast(match, limit) {
  const d = await open(), heads = (await wait(d.transaction('index').objectStore('index').getAll(range(match)))).slice(-limit);
  if (!heads.length) return [];
  const views = d.transaction('views').objectStore('views'), got = await Promise.all(heads.map((h) => wait(views.get([match, h.seq]))));
  return heads.map((h, i) => ({ seq: h.seq, redo: !!h.redo, cut: !!h.cut, view: got[i]?.view })).filter((h) => h.view);
}

export async function getHand(match, seq) {
  const d = await open();
  const [m, h, list, head] = await Promise.all([
    wait(d.transaction('matches').objectStore('matches').get(match)),
    wait(d.transaction('views').objectStore('views').get([match, seq])),
    wait(d.transaction('index').objectStore('index').getAllKeys(range(match))),
    wait(d.transaction('index').objectStore('index').get([match, seq])),
  ]);
  if (!m || !h) throw new Error(tr('記録が見つかりません'));
  return { match: m, seq, view: h.view, seqs: list.map((k) => k[1]), cut: !!head?.cut, redo: !!head?.redo, hints: head?.hints || [] };
}

/** 「不正確」以下の判断を、新しいハンドから順に集める。打ち直し・中断・ヒントを見た判断は除く。
    全部のハンドを読むと重くなるので、直近 limit ハンドまで */
export async function mistakes(limit = 200) {
  const d = await open();
  const [matches, heads] = await Promise.all(['matches', 'index'].map((n) => wait(d.transaction(n).objectStore(n).getAll())));
  const of = new Map(matches.map((m) => [m.id, m]));
  const bad = heads.filter((h) => !h.redo && !h.cut && of.has(h.match) && ['inaccuracy', 'mistake', 'blunder'].includes(h.grade)).sort((a, b) => b.time - a.time);
  const store = d.transaction('views').objectStore('views');
  const views = await Promise.all(bad.slice(0, limit).map((h) => wait(store.get([h.match, h.seq]))));
  return bad.slice(0, limit).flatMap((h, k) => (views[k]?.view.records || []).map((r, i) => ({ key: `${h.match}:${h.seq}:${i}`, match: h.match, seq: h.seq, i, r, hand: h.hand, time: h.time, view: views[k].view, rules: of.get(h.match).rules }))
    .filter((x) => ['inaccuracy', 'mistake', 'blunder'].includes(x.r.grade) && !(h.hints || []).includes(x.i)));
}

/** バックアップ用に、対戦の記録を全部取り出す */
export async function dump() {
  const d = await open(), names = ['matches', 'index', 'views'];
  return Object.fromEntries(await Promise.all(names.map(async (n) => [n, await wait(d.transaction(n).objectStore(n).getAll())])));
}
/** 書き戻す。replace なら今の記録を消してから。1 つの処理にまとめるので、途中で失敗したら何も変わらない */
export async function load(data, replace) {
  const d = await open(), names = ['matches', 'index', 'views'];
  const tx = d.transaction(names, 'readwrite');
  const done = new Promise((ok, no) => { tx.oncomplete = ok; tx.onabort = tx.onerror = () => no(tx.error || new Error(tr('記録を書き戻せませんでした'))); });
  try {
    for (const n of names) { if (replace) tx.objectStore(n).clear(); for (const x of data[n]) tx.objectStore(n).put(x); }
  } catch (e) { tx.abort(); await done.catch(() => {}); throw new Error(tr('ファイルの中身が正しくないので、何も変えませんでした')); }
  await done;
}

async function remove(id) {
  const d = await open();
  const tx = d.transaction(['matches', 'index', 'views'], 'readwrite');
  tx.objectStore('matches').delete(id);
  for (const n of ['index', 'views']) tx.objectStore(n).delete(range(id));
  await new Promise((ok, no) => { tx.oncomplete = ok; tx.onerror = () => no(tx.error); });
}

const when = (t) => new Date(t).toLocaleString(lang, { month: 'numeric', day: 'numeric', hour: '2-digit', minute: '2-digit' });
let picked = null, asking = null, showing = null;

/** メニューから開いた時は、分析ではなく一覧から始める */
export const listFirst = () => { showing = null; };
export async function initRecords(root) {
  let all, heads;
  try {
    const d = await open();
    [all, heads] = await Promise.all(['matches', 'index'].map((n) => wait(d.transaction(n).objectStore(n).getAll())));
  } catch (e) { return fail(e); }
  const of = Map.groupBy ? Map.groupBy(heads, (h) => h.match) : heads.reduce((m, h) => m.set(h.match, [...(m.get(h.match) || []), h]), new Map());
  const list = all.filter((m) => of.has(m.id)).sort((a, b) => b.last - a.last);
  const again = () => initRecords(root);
  const real = (m) => of.get(m.id).some((h) => !h.redo && !h.cut);
  const cur = list.find((m) => m.id === picked) || list[0];
  picked = cur?.id;
  const kind = (m) => tr`${m.rules.mode === 'real' ? tr('実践: ') : ''}${m.title || FORMAT[m.rules.format]}　${m.rules.format === 'mtt' ? tr`${m.rules.entrants} 人` : tr`${m.rules.players} 人`}・${m.rules.stack}BB`;
  const go = (match, seq, end, at) => document.dispatchEvent(new CustomEvent('review', { detail: { match, seq, end, at, records: true, mode: all.find((m) => m.id === match)?.rules.mode } }));
  if (showing !== null && of.has(showing)) {
    // 実践の分析。ここから卓で見返しても、閉じるとこの分析に戻る
    const id = showing;
    try { return root.replaceChildren(await matchReport(id, { look: (seq, at) => go(id, seq, false, at), buttons: [el('button.main', { onclick: () => { showing = null; again(); } }, tr('記録の一覧に戻る'))] })); } catch (e) { showing = null; fail(e); }
  }
  root.replaceChildren(el('h1', null, tr('対戦の記録')),
    el('p', null, tr('ハンドを選ぶと、卓の上で 1 手ずつ見返せます。止めた場面から、そのまま打ち直すこともできます。')),
    !list.length ? el('p.dim', null, tr('対戦すると、ハンドごとの記録がここに残ります。')) : el('div.log', null,
      el('div.matches', null, list.map((m) => {
        const hs = of.get(m.id), whole = hs.filter((h) => !h.redo && !h.cut);
        // 省略したハンドで払ったブラインドも、本当の収支に含める
        const net = whole.reduce((s, h) => s + h.net + (h.idle || 0), 0);
        const from = m.parent && all.find((x) => x.id === m.parent.match);
        return el('button', { 'aria-pressed': String(m === cur), onclick: () => { picked = m.id; asking = null; again(); } },
          el('b', null, kind(m)), el('span', null, when(m.id)),
          el('small', null, tr`${hs.length} ハンド`, m.rules.format === 'ring' && whole.length > 0 && tr`　合計 ${net >= 0 ? '+' : '−'}${num(Math.abs(net))}BB`, m.parent && tr`　ハンド ${m.parent.hand} から巻き戻し${from ? tr` (元: ${when(from.id)})` : ''}`));
      })),
      el('div.panel', null,
        el('div.row', { style: 'justify-content:space-between' }, el('h2', { style: 'margin:0' }, kind(cur)),
          el('div.row', null,
            !of.get(cur.id).at(-1).finished && el('button.main', { onclick: () => go(cur.id, of.get(cur.id).at(-1).seq, true) }, tr('続きから打つ')),
            real(cur) && el('button', { onclick: () => { showing = cur.id; again(); root.scrollTop = 0; } }, tr('対戦の分析')),
            asking === cur.id
              ? [el('button.danger', { onclick: async () => { asking = null; try { await remove(cur.id); toast(tr('記録を削除しました')); } catch (e) { fail(e); } again(); } }, tr('本当に削除する')), el('button', { onclick: () => { asking = null; again(); } }, trc('やめる', '取り消し'))]
              : el('button', { onclick: () => { asking = cur.id; again(); } }, tr('削除')))),
        el('div.hands', null, [...of.get(cur.id)].reverse().map((h) => el('button', { onclick: () => go(cur.id, h.seq) },
          el('span.dim', null, `${h.hand}`), el('span', null, h.name), el('span', null, high(h.cards).map((c) => pc(c))),
          el('span.b', null, h.board.map((c) => pc(c))),
          el('span.' + (h.grade || 'dim'), null, h.grade ? GRADE[h.grade] : tr('判断なし')),
          el('span.dim', { title: h.idle < -0.005 ? tr('このハンドの前に自動で降りた分の、ブラインドとアンティ') : '' }, h.cut ? tr`${STREET[h.street]}で中断` : h.redo ? tr('打ち直し') : h.idle < -0.005 && cur.rules.format === 'ring' ? tr`省略分 −${num(-h.idle)}` : ''),
          el('b' + (h.net === null ? '.dim' : h.net >= 0 ? '.plus' : '.minus'), null, h.net === null ? '—' : `${h.net >= 0 ? '+' : '−'}${num(Math.abs(h.net))}BB`)))))));
}
