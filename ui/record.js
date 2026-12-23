/* 対戦の記録。手元の IndexedDB に保存し、どこにも送らない。
   matches = 1 回の対戦、index = ハンドの見出し、views = ハンドの全データ */
import { el, pc, num, store, SEATS, GRADE, STREET, fail, toast } from './common.js';

const FORMAT = { ring: 'リングゲーム', sng: 'S&G', mtt: 'MTT' };
let db = null;
const open = () => (db ||= new Promise((ok, no) => {
  const r = indexedDB.open('kinko', 1);
  r.onupgradeneeded = () => {
    r.result.createObjectStore('matches', { keyPath: 'id' });
    for (const n of ['index', 'views']) r.result.createObjectStore(n, { keyPath: ['match', 'seq'] });
  };
  r.onsuccess = () => ok(r.result);
  r.onerror = () => { db = null; no(new Error('対戦の記録を開けません')); };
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
export async function addHand(match, view, { redo = false, cut = false, save } = {}) {
  const d = await open();
  const round = (a) => a.map((x) => +x.toFixed(2));
  const v = { ...view, save: view.save || save, records: view.records.map((r) => ({ ...r, grid: round(r.grid), range: round(r.range) })) };
  const tx = d.transaction(['matches', 'index', 'views'], 'readwrite');
  const done = new Promise((ok, no) => { tx.oncomplete = ok; tx.onabort = tx.onerror = () => no(tx.error || new Error('記録できませんでした')); });
  const last = await wait(tx.objectStore('index').openKeyCursor(range(match), 'prev'));
  const seq = last ? last.key[1] + 1 : 0;
  const me = view.seats.find((x) => x.hero);
  const bad = ['best', 'good', 'inaccuracy', 'mistake', 'blunder'];
  const worst = view.records.reduce((b, r) => Math.max(b, bad.indexOf(r.grade)), -1);
  tx.objectStore('index').put({ match, seq, hand: view.hand_no, time: Date.now(), pos: me.pos, name: me.name, cards: me.cards, board: view.board, net: view.result?.net ?? null, grade: bad[worst], street: view.street, redo, cut, finished: view.finished });
  tx.objectStore('views').put({ match, seq, view: v });
  const m = await wait(tx.objectStore('matches').get(match));
  if (m) tx.objectStore('matches').put({ ...m, last: Date.now() });
  await done;
  return seq;
}

export async function getHand(match, seq) {
  const d = await open();
  const [m, h, list] = await Promise.all([
    wait(d.transaction('matches').objectStore('matches').get(match)),
    wait(d.transaction('views').objectStore('views').get([match, seq])),
    wait(d.transaction('index').objectStore('index').getAllKeys(range(match))),
  ]);
  if (!m || !h) throw new Error('記録が見つかりません');
  return { match: m, seq, view: h.view, seqs: list.map((k) => k[1]) };
}

async function remove(id) {
  const d = await open();
  const tx = d.transaction(['matches', 'index', 'views'], 'readwrite');
  tx.objectStore('matches').delete(id);
  for (const n of ['index', 'views']) tx.objectStore(n).delete(range(id));
  await new Promise((ok, no) => { tx.oncomplete = ok; tx.onerror = () => no(tx.error); });
}

const when = (t) => new Date(t).toLocaleString('ja-JP', { month: 'numeric', day: 'numeric', hour: '2-digit', minute: '2-digit' });
let picked = null, asking = null;

export async function initRecords(root) {
  let all, heads;
  try {
    const d = await open();
    [all, heads] = await Promise.all(['matches', 'index'].map((n) => wait(d.transaction(n).objectStore(n).getAll())));
  } catch (e) { return fail(e); }
  const of = Map.groupBy ? Map.groupBy(heads, (h) => h.match) : heads.reduce((m, h) => m.set(h.match, [...(m.get(h.match) || []), h]), new Map());
  const list = all.filter((m) => of.has(m.id)).sort((a, b) => b.last - a.last);
  const again = () => initRecords(root);
  const cur = list.find((m) => m.id === picked) || list[0];
  picked = cur?.id;
  const kind = (m) => `${m.title || FORMAT[m.rules.format]}　${m.rules.format === 'mtt' ? `${m.rules.entrants} 人` : `${m.rules.players} 人`}・${m.rules.stack}BB`;
  const go = (match, seq, end) => document.dispatchEvent(new CustomEvent('review', { detail: { match, seq, end } }));
  root.replaceChildren(el('h1', null, '対戦の記録'),
    el('p', null, 'ハンドを選ぶと、卓の上で 1 手ずつ見返せます。止めた場面から、そのまま打ち直すこともできます。'),
    !list.length ? el('p.dim', null, '対戦すると、ハンドごとの記録がここに残ります。') : el('div.log', null,
      el('div.matches', null, list.map((m) => {
        const hs = of.get(m.id), real = hs.filter((h) => !h.redo && !h.cut);
        const net = real.reduce((s, h) => s + h.net, 0);
        const from = m.parent && all.find((x) => x.id === m.parent.match);
        return el('button', { 'aria-pressed': String(m === cur), onclick: () => { picked = m.id; asking = null; again(); } },
          el('b', null, kind(m)), el('span', null, when(m.id)),
          el('small', null, `${hs.length} ハンド`, m.rules.format === 'ring' && real.length > 0 && `　合計 ${net >= 0 ? '+' : '−'}${num(Math.abs(net))}BB`, m.parent && `　ハンド ${m.parent.hand} から巻き戻し${from ? ` (元: ${when(from.id)})` : ''}`));
      })),
      el('div.panel', null,
        el('div.row', { style: 'justify-content:space-between' }, el('h2', { style: 'margin:0' }, kind(cur)),
          el('div.row', null,
            !of.get(cur.id).at(-1).finished && !of.get(cur.id).at(-1).cut && el('button.main', { onclick: () => go(cur.id, of.get(cur.id).at(-1).seq, true) }, '続きから打つ'),
            asking === cur.id
              ? [el('button.danger', { onclick: async () => { asking = null; try { await remove(cur.id); toast('記録を削除しました'); } catch (e) { fail(e); } again(); } }, '本当に削除する'), el('button', { onclick: () => { asking = null; again(); } }, 'やめる')]
              : el('button', { onclick: () => { asking = cur.id; again(); } }, '削除'))),
        el('div.hands', null, [...of.get(cur.id)].reverse().map((h) => el('button', { onclick: () => go(cur.id, h.seq) },
          el('span.dim', null, `${h.hand}`), el('span', null, h.name), el('span', null, h.cards.map((c) => pc(c))),
          el('span.b', null, h.board.map((c) => pc(c))),
          el('span.' + (h.grade || 'dim'), null, h.grade ? GRADE[h.grade] : '判断なし'),
          el('span.dim', null, h.cut ? `${STREET[h.street]}で中断` : h.redo ? '打ち直し' : ''),
          el('b' + (h.net === null ? '.dim' : h.net >= 0 ? '.plus' : '.minus'), null, h.net === null ? '—' : `${h.net >= 0 ? '+' : '−'}${num(Math.abs(h.net))}BB`)))))));
}
