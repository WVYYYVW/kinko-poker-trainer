import { tr, trc, tx, show, lang } from './i18n.js';
import { total, two, invoke, el, pc, num, pct, foe, STREET, ACTION, GRADE, SEATS, actionLabel, strategyGrid, legend, checkList, askClaude, store, fail, toast, cls } from './common.js';
import * as sound from './sound.js';
import { save } from './stats.js';
import { newMatch, addHand, getHand, getPast, setLive, lastLive, settleLive, dropHand } from './record.js';
import { matchReport } from './report.js';
import { withTerms } from './terms.js';
import { buildFrames, SPEEDS, judged, momentsOf, decisions, loosed, rakeOf, whyLoose } from './replay.js';
import { Stage } from './stage.js';
import { LogView, slim, command } from './logview.js';
import { waitBar } from './wait.js';
import { raisePad, sizesOf, chosen, nudge } from './raise.js';
import { makeReel } from './reel.js';
import { fold, foesOf, hintView, looseTable, recordView, reasons, replyView } from './study.js';
import { answer } from './because.js';
import { share } from './measure.js';
import { foeName as titled, opponents, reveal } from './reads.js';

const BASE = { players: 6, open: 2.5, ante: 0, rake: 0.05, rake_cap: 3, entrants: 100, level_hands: 10, stage: 'start', opponent: 'mixed', custom: { loose: 0, aggressive: 0, bluff: 0, sticky: 0 }, target: 1.5, limit: 3, two_sizes: false, skip_easy: true, bb_ante: false, levels: [], seats: 0, prizes: [], paid: 0, preset: '', raise: 0, length: 0, multiway: true };
const PRESET = {
  // chip = 最初のビッグブラインドのチップ数。MTT はアンティ (0.125BB) も整数になる額
  ring: { ...BASE, format: 'ring', stack: 100, chip: 100 },
  sng: { ...BASE, format: 'sng', stack: 50, open: 2.2, rake: 0, chip: 100 },
  mtt: { ...BASE, format: 'mtt', stack: 60, open: 2.2, rake: 0, ante: 0.125, chip: 400 },
};
/** ブラインド表。[SB, BB, ハンド数] をチップの数で書き、最初の BB を 1 とした倍率に直す */
const ladder = (rows) => rows.map(([sb, bb, hands]) => ({ bb: bb / rows[0][1], sb: sb / bb, hands }));
const steps = (n, hands) => [[100, 200], [200, 300], [200, 400], [300, 600], [500, 1000], [800, 1600], [1000, 2000], [1500, 3000], [2000, 4000], [2500, 5000], [3000, 6000], [4000, 8000], [5000, 10000]].slice(0, n).map((x, i) => [...x, hands(i)]);
/** よく遊ばれている対戦形式。分で決まるブラインドの間隔は、3 分 = 6 ハンド、2 分 = 4 ハンドとして換算 */
const SHORT = { ...PRESET.mtt, ante: 1, bb_ante: true, open: 1, raise: 2.5, chip: 200, seats: 4 };
const MATCHES = [
  { id: 'short', name: tr('短期決戦トーナメント'), about: tr('12 人、40BB。4 人卓で始まり、残り 6 人で 1 卓に。6 位まで入賞'), rules: { ...SHORT, entrants: 12, stack: 40, levels: ladder(steps(13, (i) => (i > 9 ? 4 : 6))), prizes: [25, 17, 10, 5, 4, 3], paid: 6 } },
  { id: 'short_hard', name: tr('短期決戦トーナメント・上級'), about: tr('12 人、50BB。序盤のブラインドが速く上がり、後半が長い。6 位まで入賞'), rules: { ...SHORT, entrants: 12, stack: 50, levels: ladder(steps(13, (i) => (i < 3 ? 4 : 6))), prizes: [12, 8, 5, 3, 2, 2], paid: 6 } },
  { id: 'short_easy', name: tr('短期決戦トーナメント・入門'), about: tr('8 人、40BB。4 人卓で始まり、残り 6 人で 1 卓に。4 位まで入賞 (5〜7 位にも少し賞が出る)'), rules: { ...SHORT, entrants: 8, stack: 40, levels: ladder(steps(9, (i) => (i > 5 ? 4 : 6))), prizes: [32, 23, 14, 7, 2, 2, 1], paid: 4 } },
  { id: 'deep', name: tr('アンティ付きディープリング'), about: tr('6 人、250BB。全員が毎回 0.5BB のアンティを払うので、参加する価値が高い。レーキ 5%'), rules: { ...PRESET.ring, stack: 250, ante: 0.5, open: 1, raise: 2.5, rake: 0.05, rake_cap: 20 } },
  { id: 'winner', name: tr('1 位総取り S&G'), about: tr('6 人、25BB。賞は 1 位だけ。浅いスタックで始まる短い勝負'), rules: { ...PRESET.sng, players: 6, stack: 25, ante: 0.125, open: 1, raise: 2.5, chip: 200, level_hands: 8, prizes: [1], paid: 1 } },
];
/** 今の対戦、なければ設定画面のルール (プリフロップ表で同じ条件を使う) */
export const tableRules = () => rules;
/** 自分で保存したプリセット。相手の傾向と計算の設定も含めて、ルールを丸ごと持つ */
const mine = () => store.get('presets', []).map((x) => ({ ...x, rules: renew(x.rules) }));
const plain = (r) => { const { preset, mode: _, ...rest } = r; return JSON.stringify(rest, Object.keys(rest).sort().concat(['loose', 'aggressive', 'bluff', 'sticky', 'bb', 'sb', 'hands'])); };
let removing = null;
/** 記録に付ける名前。形式のルールを変えていたら、それも書く */
const titleOf = () => {
  const own_one = mine().find((x) => x.id === rules.preset);
  if (own_one) return own_one.name + (plain({ ...BASE, ...own_one.rules }) !== plain({ ...BASE, ...rules }) ? tr(' (変更あり)') : '');
  const m = MATCHES.find((x) => x.id === rules.preset);
  return m && m.name + (Object.keys(m.rules).some((k) => !(k in own()) && JSON.stringify(m.rules[k]) !== JSON.stringify(rules[k]) && k !== 'preset') ? tr(' (変更あり)') : '');
};
const SPEED = { fast: [1.5, 3, false], standard: [0.5, 7, false], precise: [0.2, 25, true] };
/** 0.1.1 までの「標準」「正確さ優先」。保存してある設定も、今の値に読み替える */
const BEFORE = { standard: [0.7, 7], precise: [0.3, 25] };
const renew = (r) => { const k = !r.manual && Object.keys(BEFORE).find((x) => BEFORE[x][0] === r.target && BEFORE[x][1] === r.limit); return k ? { ...r, target: SPEED[k][0] } : r; };
const speedOf = () => (rules.manual ? 'manual' : Object.keys(SPEED).find((k) => SPEED[k][0] === rules.target && SPEED[k][1] === rules.limit) || 'manual');
const FORMAT = { ring: tr('リングゲーム'), sng: 'S&G', mtt: 'MTT' };
const ABOUT = {
  ring: tr('キャッシュゲーム。練習しやすいように、毎ハンド全員が決めたスタックに戻ってから始まります。勝ち負けは記録に積み上がります。'),
  sng: tr('1 卓のトーナメント。4 人以上は上位 2 人が入賞 (65% / 35%)、3 人以下は 1 位が総取り。'),
  mtt: tr('上位約 15% が入賞。入賞が近づくと賞金期待値 (ICM) で採点します。'),
};
let root, rules, view, busy = false, when = store.get('when', store.get('instant', true) ? 'each' : 'hand') === 'each' ? 'each' : 'hand', auto = store.get('next', false), hint = null, open = null, hinted = new Set(), lesson = null;
let motion = store.get('motion', matchMedia('(prefers-reduced-motion: reduce)').matches ? 'off' : 'normal');
let shown = { hand: -1, n: 0, graded: 0 }, ui = null, playing = false, quiet = 0, drawer = store.get('drawer', when === 'each'), popped = false;

/** ハンドが終わってから、自動で次へ進むまでの秒数。0 なら押すまで待つ */
const PACES = [0, 2, 4, 8];
let pace = PACES.includes(store.get('pace', 0)) ? store.get('pace', 0) : 0, timer = null, held = null;
function hold(touched = false) {
  if (!timer) return;
  clearTimeout(timer.id);
  timer = null;
  if (touched) { held = view; if (ui && !root.hidden) render(); }
}
/** 自動で次へ進む時計を動かす。待つ間に分析などを触ったら、読んでいるとみてそのハンドでは止める */
function arm() {
  hold();
  if (!pace || !ui || !view?.result || held === view || over() || look || quitting || busy || playing || root.hidden || document.hidden) return;
  const v = view;
  timer = { from: performance.now(), id: setTimeout(() => { timer = null; if (view === v && !look && !quitting && !root.hidden) call('play_next'); }, pace * 1000) };
}
function setPace(n) {
  pace = n;
  store.set('pace', n);
  held = null;
  arm();
  if (ui && !root.hidden) render();
}
const paceBar = () => el('div.pace', { role: 'group', 'aria-label': tr('自動で次のハンドへ進む'), title: tr('ハンドが終わったら、この秒数で次へ進みます。待つ間に分析などを触ると、そのハンドでは止まります') },
  el('span', null, pace && held === view ? tr('止めました') : tr('自動で次へ')), PACES.map((n) => el('button', { 'aria-pressed': String(n === pace), onclick: (e) => { e.target.blur(); setPace(n); } }, n ? tr`${n} 秒` : tr('オフ'))));
const reading_now = (e) => { if (timer && !e.target.closest?.('.next, .pace, .looks, .units')) hold(true); };
document.addEventListener('pointerdown', reading_now);
document.addEventListener('wheel', reading_now, { passive: true });
document.addEventListener('visibilitychange', () => { if (document.hidden) hold(); else arm(); });

/** 金額の単位。チップの数は「BB の何倍か」に、今のレベルの 1BB のチップ数を掛けて出す */
let unit = store.get('unit', 'bb');
const chipBB = () => Math.max(1, rules.chip || 100) * (view?.scale || 1);
const whole = (x) => Math.round(x).toLocaleString('en-US');
const money = (x) => (unit === 'chip' ? whole(x * chipBB()) : num(x));
/** 済んだハンドの額。チップの数は、そのハンドの時のブラインドで出す */
const moneyOf = (x, v) => (unit === 'chip' ? whole(x * Math.max(1, rules.chip || 100) * (v.scale || 1)) : num(x));
const suffix = () => (unit === 'chip' ? '' : 'BB');
function setUnit(u) {
  unit = u;
  store.set('unit', u);
  if (!ui) return;
  ui.stage.relabel();
  render();
  if (playing) trail(shown.at);
}

/** play = 対戦 (打ちながら採点を見る)、real = 実践 (決着まで何も教えず、最後に全体を分析する) */
let mode = 'play';
const KEY = { play: 'rules', real: 'rules_real' };
const first = (m) => (m === 'real' ? { ...BASE, ...MATCHES[0].rules, preset: MATCHES[0].id, length: 30, opponent: 'levels' } : { ...PRESET.ring });
const usual = () => renew({ ...first(mode), ...store.get(KEY[mode], {}) });
const modeOf = (r) => r.mode || 'play';
/** 採点を出す時。実践では、決着がつくまで出さない */
const timing = () => (mode === 'real' ? 'match' : when);

/** 記録中の対戦の番号、今のハンドを記録したか、巻き戻して打ち直したハンドか、この対戦で打ったハンド数 */
let match = null, kept = false, redo = false, saving = null, played = 0;
/** 別の画面やもう一方のモードを開いている間、取っておくもの。打っている途中の対戦 { rules, view, lesson, ui, next } か、開いていた分析 { rules, match, report } */
let paused = null;
/** 見返している間の状態 { frames, k, from, back, redraw, marks, reel, later } */
let look = null;
/** 計算を待つ間のバー */
let waiting = null;
/** 実践を途中で終えるか、確かめているところ */
let quitting = false;
/** 決着したか。リングの実践は、決めたハンド数を打ったら終わり */
const over = () => !!view?.result && (view.finished || (mode === 'real' && rules.format === 'ring' && rules.length > 0 && played >= rules.length));
/** 記録への書き込みは、呼んだ順に 1 つずつ行う */
const queue = (job) => (saving = Promise.resolve(saving).then(job).catch(fail));
const keep = (v, extra, id = match) => {
  const hints = hintsOf(v), h = noted(id, v, extra);
  return id === null ? null : queue(async () => { h.seq = await addHand(id, v, { hints, ...extra }); await setLive(id, null); });
};
/** ログ表示に並べる、済んだハンドの控え。対戦の番号ごとに持つ */
const logs = new Map();
let notes = 0;
const pastOf = (id) => { if (!logs.has(id)) logs.set(id, []); return logs.get(id); };
const noted = (id, v, { redo = false, cut = false } = {}) => { const h = { key: `n${notes += 1}`, v: slim(v), redo, cut }; pastOf(id).push(h); return h; };
/** 記録してある対戦のハンドを、控えに読み込む */
async function recall(id) {
  if (logs.has(id)) return;
  logs.set(id, []);
  try { const old = await getPast(id, 200); logs.set(id, [...old.map(({ view: v, ...h }) => ({ ...h, key: `r${id}:${h.seq}`, v: slim(v) })), ...logs.get(id)]); } catch (e) { console.error(e); }
  if (ui && !root.hidden) ui.stage.sync?.();
}
const hintsOf = (v) => [...hinted].map((h) => h.split(':').map(Number)).filter(([a]) => a === v.hand_no).map(([, b]) => b);
/** 打っている途中のハンドを控える */
function jot(v) {
  if (match === null || v.result) return;
  const id = match, again = redo;
  queue(async () => { const save = await invoke('play_save'); if (save && view === v) await setLive(id, { view: v, save, redo: again, hints: hintsOf(v), played }); });
}
/** 途中のハンドを、続きから打てる形で記録に残す */
function halt() {
  const v = view, id = match, again = redo, h = noted(id, v, { cut: true, redo });
  queue(async () => { const save = await invoke('play_save'); h.seq = await addHand(id, v, { hints: hintsOf(v), cut: true, redo: again, save }); await setLive(id, null); });
}
const start = async (args, title) => {
  args.rules.mode = mode;
  // 途中のまま残っている対戦は、記録のほうへ移す
  await queue(async () => { const m = await lastLive(mode); if (m) await settleLive(m); });
  stranded = null;
  const v = await invoke('play_new', args);
  match = await newMatch(rules, title).catch((e) => { fail(e); return null; });
  logs.set(match, []);
  redo = quitting = false;
  played = 0;
  paused = null;
  return v;
};

let foes = [], tiers = [];
let loaded = null;
/** 前にアプリを閉じた時、打っている途中だった対戦 */
let stranded = null;
async function pickUp() {
  const m = stranded;
  stranded = null;
  try { const seq = await settleLive(m); await review({ match: m.id, seq, end: true }); } catch (e) { fail(e); return setup(); }
  return resume();
}
/** 「細かく変える」と、相手の強さの説明を開いているか */
let fine = false, about = false;
/** 「対戦」と「実践」を切り替える。途中の対戦は取っておき、戻った時に続ける */
export async function openMode(r, m) {
  loaded ||= opponents().then((x) => { foes = x.personas; tiers = x.tiers; }, fail);
  await loaded;
  if (root && m === mode) return;
  root = r;
  if (look?.from) paused = look.back || paused;
  else if (ui && view) { ui.stage.skip(); paused = { rules, view, lesson, ui }; }
  leave();
  mode = m;
  if (paused && modeOf(paused.rules) === m) return unpark();
  rules = usual();
  setup();
  const m0 = await lastLive(m).catch(() => null);
  if (m0 && mode === m && !ui && !paused && match === null) { stranded = m0; setup(); }
}
/** 取っておいた対戦や分析に戻る */
async function unpark(b = paused) {
  paused = null;
  rules = b.rules;
  mode = modeOf(rules);
  if (b.report) { match = b.match; return openReport(); }
  view = b.view; lesson = b.lesson;
  attach(b.ui);
  if (ui.layout !== layout) { const old = ui.stage.box; build(); old.replaceWith(ui.stage.box); }
  restore();
  if (b.next) return update(b.next);
}

/** レッスンの練習から始める */
export async function practice(change, note) {
  await loaded;
  const { format, ...rest } = change;
  rules = { ...PRESET[format || 'ring'], target: rules.target, limit: rules.limit, two_sizes: rules.two_sizes, multiway: false, ...rest };
  lesson = note;
  hinted.clear(); hint = open = null;
  leave();
  const bar = waitBar(tr('練習の場面を用意しています'));
  root.replaceChildren(bar.node);
  try { await update(await start({ rules }, note.title)); } catch (e) { fail(e); setup(); } finally { bar.stop(); }
}

/** 対戦形式を選び直しても変えない、相手と計算の設定 */
const own = () => Object.fromEntries(['opponent', 'custom', 'target', 'limit', 'two_sizes', 'skip_easy', 'length', 'multiway'].map((k) => [k, rules[k]]));

function setup() {
  leave();
  if (lesson) { lesson = null; rules = usual(); }
  const f = rules.format, real = mode === 'real', name = real ? tr('実践') : tr('対戦');
  const input = (label, key, props, note) => el('label', null, el('span', null, withTerms(label)),
    el('input', { type: 'number', value: rules[key], ...props, onchange: (e) => { rules[key] = Number(e.target.value); } }), note && el('small', null, withTerms(note)));
  const pick = (label, key, opts, note) => el('label', null, el('span', null, withTerms(label)),
    el('select', { onchange: (e) => { rules[key] = isNaN(e.target.value) ? e.target.value : Number(e.target.value); } },
      Object.entries(opts).map(([v, t]) => el('option', { value: v, selected: String(rules[key]) === v }, t))), note && el('small', null, withTerms(note)));
  const stack = input(f === 'ring' ? tr('スタック (BB)') : tr('開始スタック (BB)'), 'stack', { min: 5, max: 300 });
  const chip = unit === 'chip' && input(f === 'ring' ? tr('1BB のチップ数') : tr('最初の 1BB のチップ数'), 'chip', { min: 2, max: 100000 }, f !== 'ring' && tr('ブラインドが上がると、1BB のチップ数も増えます'));
  if (chip) {
    const total = el('small');
    const count = () => { total.textContent = tr`= ${whole(rules.stack * Math.max(1, rules.chip || 100))} チップ`; };
    count(); stack.append(total);
    for (const x of [stack, chip]) x.addEventListener('change', count);
  }
  const err = el('div.err'), wait = el('div'), sum = el('div');
  const recap = () => sum.replaceChildren(el('b', null, titleOf() || FORMAT[rules.format]), el('small.dim', null, brief(rules)), wait, err);
  recap();
  root.onchange = () => { if (!ui && sum.isConnected) { err.textContent = ''; recap(); } };
  const begin = async () => {
    const bar = waitBar(tr('最初のハンドを用意しています'));
    go.disabled = true; err.textContent = ''; wait.replaceChildren(bar.node); bar.node.scrollIntoView({ block: 'nearest' });
    store.set(KEY[mode], rules); store.set('next', auto); store.set('welcomed', true);
    try { hinted.clear(); hint = open = null; await update(await start({ rules }, titleOf())); }
    catch (e) { err.textContent = e?.message || e; go.disabled = false; } finally { bar.stop(); wait.replaceChildren(); }
  };
  const go = el('button.main', { onclick: begin }, real ? tr('実践を始める') : tr('対戦を始める'));
  const quick = async (e) => {
    rules = first(mode);
    e.target.disabled = true;
    e.target.after(err);
    await begin();
    if (e.target.isConnected) e.target.disabled = false;
  };
  root.replaceChildren(...[
    paused && !paused.report && el('div.panel.note.parked', null, el('span', null, tr`「${mode === 'real' ? tr('対戦') : tr('実践')}」に、打っている途中の対戦があります。ここで新しく始めると、そちらは「対戦の記録」から続きを打つ形になります。`)),
    stranded && el('div.panel.note.parked', null, el('span', null, tr`前回、ハンドの途中で閉じた${name}があります (${stranded.title || FORMAT[stranded.rules.format]}、ハンド ${stranded.live.view.hand_no})。`), el('span.row', null, el('button.main', { onclick: pickUp }, tr('続きから打つ')), el('button', { onclick: async () => { const m = stranded; stranded = null; await settleLive(m).catch(fail); setup(); } }, tr('記録に残して閉じる')))),
    ended && modeOf(ended.rules) === mode && el('div.panel.note.parked', null, el('span', null, ended.place && el('b', null, ended.place, trc('　', '順位の後')), tr`対戦を終えました (${ended.played} ハンド)。${ended.mid ? tr('途中のハンドは「対戦の記録」から続きを打てます。') : ''}`), ended.played > 0 && el('button.main', { onclick: () => { ({ match, rules } = ended); ended = null; openReport(); } }, tr('この対戦を振り返る'))),
    el('div.panel.welcome', null, real
      ? el('div', null, el('h2', null, tr('実践: 決着まで打って、最後に振り返る')), el('p', null, tr('プレイ中は、採点・ヒント・巻き戻しを出しません。決着がつくと、S〜E の評価と、次に直すこと、全部のハンドの振り返りが出ます。')), el('p.dim', null, tr`おすすめは「${MATCHES[0].name}」。${MATCHES[0].about}。`))
      : el('div', null, el('h2', null, store.get('welcomed', false) ? tr('すぐに打つ') : tr('はじめての方へ')),
        store.get('welcomed', false) ? el('p', null, tr('6 人のリングゲーム、100BB、いろいろな癖の相手と打ちます。')) : el('ol', null,
          el('li', null, tr('配られた 2 枚を見て、表示されたボタンから行動を選びます。')),
          el('li', null, tr('選ぶたびに、採点と正解、そうなる理由が右に出ます。')),
          el('li', null, tr('弱くて迷う余地のない手は、自動で降りて次のハンドへ進みます。')),
          el('li', null, tr('点線の付いた言葉を押すと、意味が出ます。')))),
      el('div', null, el('button.main', { onclick: quick }, tr('おすすめ設定ですぐ始める')))),
    el('h1', null, tr('対戦形式を選ぶ')),
    el('div.foes.matchup', null, MATCHES.map((m) => el('button', { 'aria-pressed': String(rules.preset === m.id), onclick: () => { rules = { ...rules, ...m.rules, ...own(), preset: m.id }; setup(); } }, el('b', null, m.name), el('small', null, m.about)))),
    mine().length > 0 && el('h1', null, tr('自分のプリセット')),
    mine().length > 0 && el('div.foes.matchup.mine', null, mine().map((m) => el('div', null,
      el('button', { 'aria-pressed': String(rules.preset === m.id), onclick: () => { removing = null; rules = { ...BASE, ...structuredClone(m.rules), preset: m.id }; setup(); } }, el('b', null, m.name), el('small', null, brief(m.rules))),
      removing === m.id
        ? el('div.row', null, el('button.danger', { onclick: () => { removing = null; store.set('presets', mine().filter((x) => x.id !== m.id)); if (rules.preset === m.id) rules.preset = ''; setup(); } }, tr('本当に削除する')), el('button', { onclick: () => { removing = null; setup(); } }, trc('やめる', '取り消し')))
        : el('button.link', { onclick: () => { removing = m.id; setup(); }, 'aria-label': tr`${m.name}を削除` }, tr('削除'))))),
    el('h1', null, tr('相手の強さ')),
    el('div.foes.matchup.levels', null, [...tiers, { id: 'levels', name: tr('いろいろな強さ'), about: tr`席ごとに強さが違う卓。実際の記録にいた割合で座ります (${tiers.filter((x) => x.share).map((x) => `${tx(x.name)} ${pct(x.share, 0)}`).join(tr('、'))})` }, { id: 'theory', name: tr('均衡どおり'), about: tr('計算した均衡のとおりに打つ。癖がなく、つけ込む隙もありません') }].map((t) =>
      el('button', { 'aria-pressed': String(rules.opponent === t.id), onclick: () => { rules.opponent = t.id; setup(); } }, el('b', null, t.name), el('small', null, t.about)))),
    levelView(),
    el('details.fold.fine', { open: fine || !rules.preset, ontoggle: (e) => { fine = e.target.open; } }, el('summary', null, rules.preset ? tr('細かく変える (人数・スタック・相手の性格・計算の速さなど)') : tr('自分で設定する')),
    el('div.row', null, Object.keys(FORMAT).map((k) => el('button', { 'aria-pressed': String(k === f), onclick: () => { rules = { ...rules, ...PRESET[k], ...own() }; setup(); } }, FORMAT[k]))),
    el('p.dim', null, withTerms(f !== 'ring' && rules.prizes.length ? tr('入賞の順位と賞の比率は下のとおりです。人数が少ないので、最初から賞金期待値 (ICM) で採点します。') : ABOUT[f])),
    el('div.form', null,
      f !== 'mtt' && pick(tr('人数'), 'players', { 2: tr('2 人'), 3: tr('3 人'), 4: tr('4 人'), 5: tr('5 人'), 6: tr('6 人') }),
      real && f === 'ring' && pick(tr('決着までのハンド数'), 'length', { 10: tr('10 ハンド'), 30: tr('30 ハンド'), 50: tr('50 ハンド'), 100: tr('100 ハンド'), 0: tr('決めない (自分で終える)') }, tr('自動で飛ばしたフォールドは数えません')),
      f === 'mtt' && input(tr('参加人数'), 'entrants', { min: 7, max: 1000 }),
      stack,
      el('label', null, el('span', null, tr('金額の表示')), el('select', { onchange: (e) => { setUnit(e.target.value); setup(); } },
        [['bb', tr('BB (ブラインドの何倍か)')], ['chip', tr('チップの数')]].map(([v, t]) => el('option', { value: v, selected: v === unit }, t))), el('small', null, tr('プレイ中も B キーで切り替えられます'))),
      chip,
      f !== 'ring' && pick(tr('開始する場面'), 'stage', f === 'mtt' ? { start: trc('最初から', '開始する場面'), bubble: tr('バブル付近'), final: tr('ファイナルテーブル (6 人)') } : { start: trc('最初から', '開始する場面'), bubble: tr('バブル付近'), final: tr('入賞後') }),
      f !== 'ring' && !rules.levels.length && input(tr('ブラインドの上昇間隔 (ハンド)'), 'level_hands', { min: 1, max: 200 }),
      f === 'mtt' && pick(tr('1 卓の人数'), 'seats', { 0: tr('6 人'), 5: tr('5 人'), 4: tr('4 人'), 3: tr('3 人') }, tr('残りが 6 人以下になると 1 卓にまとまります')),
      el('label', null, el('span', null, tr('オープンサイズ (BB)')), el('input', { type: 'number', min: 1, max: 5, step: 0.1, value: rules.open, onchange: (e) => { rules.open = Number(e.target.value); setup(); } }),
        el('small', null, withTerms(rules.open === 1 ? tr('最初の参加は、リンプ (BB と同額) が基本になります') : tr('相手が最初に参加する時の額です。自分は、リンプも好きな額のレイズもできます')))),
      rules.open === 1 && el('label', null, el('span', null, tr('リンプと並べるレイズ (BB)')), el('input', { type: 'number', min: 0, max: 5, step: 0.1, value: rules.raise, onchange: (e) => { const x = Number(e.target.value); rules.raise = x > 0 ? Math.max(2, Math.min(5, x)) : 0; e.target.value = rules.raise; } }), el('small', null, tr('相手が最初からレイズする時の額 (2〜5)。0 にすると、相手はリンプかオールインだけで参加します'))),
      input(tr('アンティ (1 人、BB)'), 'ante', { min: 0, max: 1, step: 0.025 }),
      el('label', null, el('span', null, tr('アンティを払う人')), el('select', { onchange: (e) => { rules.bb_ante = e.target.value === '1'; } }, el('option', { value: '0', selected: !rules.bb_ante }, tr('全員')), el('option', { value: '1', selected: rules.bb_ante }, tr('BB の席だけ')))),
      f === 'ring' && el('label', null, el('span', null, tr('レーキ (%)')), el('input', { type: 'number', min: 0, max: 10, step: 0.5, value: rules.rake * 100, onchange: (e) => { rules.rake = e.target.value / 100; } })),
      f === 'ring' && input(tr('レーキ上限 (BB)'), 'rake_cap', { min: 0, max: 20, step: 0.5 }),
      rules.players > 2 && el('label', null, el('span', null, tr('3 人以上のポット')), el('select', { onchange: (e) => { rules.multiway = e.target.value === '1'; } }, el('option', { value: '1', selected: rules.multiway }, tr('起こる')), el('option', { value: '0', selected: !rules.multiway }, tr('起こらない (いつも 2 人の勝負)'))),
        el('small', null, tr('3 人以上の採点は、2 人の勝負より粗い目安です。2 人の勝負だけで練習したい時は「起こらない」を選びます'))),
      el('label', null, el('span', null, tr('計算の優先')), el('select', { onchange: (e) => {
        rules.manual = e.target.value === 'manual';
        if (!rules.manual) [rules.target, rules.limit, rules.two_sizes] = SPEED[e.target.value];
        setup();
      } }, Object.entries({ fast: tr('速さ優先 (誤差 1.5% まで)'), standard: tr('標準 (誤差 0.5% まで)'), precise: tr('正確さ優先 (誤差 0.2% まで)'), manual: tr('自分で決める') }).map(([v, t]) => el('option', { value: v, selected: speedOf() === v }, t))),
        el('small', null, tr`フロップの計算は最長 ${rules.limit} 秒。考えている間に先読みするので、待ち時間はもっと短くなります`)),
      speedOf() === 'manual' && input(tr('許容する誤差 (ポット比 %)'), 'target', { min: 0.05, max: 10, step: 0.05 }, tr('小さいほど正確。時間内に届かなければ、その時点の結果を使い、実際の誤差を採点に表示します')),
      speedOf() === 'manual' && input(tr('フロップ計算の上限 (秒)'), 'limit', { min: 0.5, max: 300, step: 0.5 }),
      speedOf() === 'manual' && el('label.check', null, el('input', { type: 'checkbox', checked: rules.two_sizes, onchange: (e) => { rules.two_sizes = e.target.checked; } }), tr('フロップのベットサイズを 2 種類にする')),
      !real && el('label', null, el('span', null, tr('採点と分析を出す時')), el('select', { onchange: (e) => { setWhen(e.target.value); setup(); } },
        Object.entries({ each: tr('操作のたびに'), hand: tr('ハンドの最後にまとめて') }).map(([v, t]) => el('option', { value: v, selected: v === when }, t))),
        el('small', null, tr('プレイ中も、画面の上で切り替えられます。決着まで見ずに打ちたい時は「実践」を使います'))),
      el('label', null, el('span', null, tr('対戦画面の見た目')), el('select', { onchange: (e) => setLayout(e.target.value) }, el('option', { value: 'table', selected: layout === 'table' }, tr('卓 (カードとチップが動く)')), el('option', { value: 'log', selected: layout === 'log' }, tr('ログ (これまでの行動を一覧で読む)'))),
        el('small', null, tr('プレイ中も、画面の上か V キーで切り替えられます'))),
      el('label', null, el('span', null, tr('ハンドが終わったら')), el('select', { onchange: (e) => setPace(Number(e.target.value)) }, PACES.map((n) => el('option', { value: n, selected: n === pace }, n ? tr`${n} 秒たったら自動で次へ進む` : tr('「次のハンド」を押すまで待つ')))),
        el('small', null, tr('待つ間に分析などを触ると、そのハンドでは止まります。ハンドが終わった時にも変えられます'))),
      el('div.volume', null, el('b', null, tr('音')), sliders(), el('small', null, tr('プレイ中も、画面の上の「音」で変えられます'))),
      el('label.check', null, el('input', { type: 'checkbox', checked: rules.skip_easy, onchange: (e) => { rules.skip_easy = e.target.checked; } }), tr('明らかなフォールドは自動で飛ばす')),
      timing() !== 'hand' && el('label.check', null, el('input', { type: 'checkbox', checked: auto, onchange: (e) => { auto = e.target.checked; } }), real ? tr('プリフロップで降りたら、残りを見ずに次のハンドへ進む') : tr('プリフロップで正しく降りたら、残りを見ずに次のハンドへ進む'))),
    f !== 'ring' && rules.levels.length > 0 && el('p.dim', null, tr('ブラインドの進み方: '), rules.levels.map((l) => tr`${whole(l.sb * l.bb * rules.chip)}/${whole(l.bb * rules.chip)} (${l.hands} ハンド)`).join(' → ')),
    f !== 'ring' && rules.prizes.length > 0 && el('p.dim', null, tr`入賞は ${rules.paid || rules.prizes.length} 位まで。賞の比率: `, rules.prizes.map((p, i) => tr`${i + 1} 位 ${pct(p / rules.prizes.reduce((a, b) => a + b))}`).join(tr('、'))),
    el('h2', null, tr('強さの代わりに、性格で相手を選ぶ')),
    el('p.dim', null, tr('決まった癖を持つ相手だけを集めて、対策を練習できます。プレイ中は席名と相手の番号だけを表示し、性格は伏せます。打ち方から読み、ハンド終了後の分析で答え合わせができます。')),
    el('div.foes', null, [{ id: 'mixed', kind: tr('いろいろな相手'), about: tr('席ごとに違う性格の相手と打つ') }, ...foes.filter((p) => p.id !== 'theory'), { id: 'custom', kind: tr('自分で設定'), about: tr('4 つの傾向を自分で決める') }].map((p) =>
      el('button', { 'aria-pressed': String(rules.opponent === p.id), onclick: () => { rules.opponent = p.id; setup(); } }, el('b', null, p.kind), el('small', null, p.about)))),
    rules.opponent === 'custom' && el('div.form', null, [['loose', tr('プリフロップの参加'), tr('絞る'), tr('広い')], ['aggressive', tr('攻める度合い'), tr('受け身'), tr('攻撃的')], ['bluff', tr('ブラフ'), tr('少ない'), tr('多い')], ['sticky', tr('ベットへの対応'), tr('すぐ降りる'), tr('降りない')]].map(([k, t, a, b]) =>
      el('label', null, el('span', null, t), el('input', { type: 'range', min: -1, max: 1, step: 0.1, value: rules.custom[k], oninput: (e) => { rules.custom = { ...rules.custom, [k]: Number(e.target.value) }; } }), el('small', { style: 'display:flex;justify-content:space-between' }, el('span', null, a), el('span', null, tr('均衡')), el('span', null, b))))),
    el('p.dim', null, tr('採点は均衡戦略が基準です。それとは別に、フロップ以降は「この相手に合わせるとどれだけ得か」を、ハンド終了後の分析に表示します。')),
    el('div.saving', null, el('h2', null, tr('この設定を取っておく')), saver())),
    el('div.row.begin', null, sum, go)].filter(Boolean));
}

/** ルールで選んだ相手の呼び方 */
const foeName = (id) => titled(id, { personas: foes, tiers });
/** 選んだ強さが、実際のデータのどんな人たちから作られているか */
function levelView() {
  const t = tiers.find((x) => x.id === rules.opponent);
  if (!t) return null;
  const s = t.stats, all = (f) => tiers.map((x) => f(x.stats)), p = (x) => pct(x / 100, 0);
  const rows = [[tr('参加する手'), (x) => x.vpip, tr('配られた手のうち、自分から額を払って参加した割合')], [tr('上げて参加'), (x) => x.pfr, tr('プリフロップで自分からレイズした割合')], [tr('リンプで始める'), (x) => x.limp, tr('前に誰も参加していない時に、レイズせず BB と同額で入った割合')],
    [tr('レイズに降りる'), (x) => x.fold_pre, tr('プリフロップで先にレイズされた時に降りた割合')], [tr('フロップで降りる'), (x) => x.fold[0], tr('フロップでベットされた時に降りた割合')], [tr('リバーで降りる'), (x) => x.fold[2], tr('リバーでベットされた時に降りた割合')], [tr('ショーダウンまで'), (x) => x.wtsd, tr('フロップを見た後、最後の見せ合いまで残った割合')]];
  return el('details.fold.fine.tier', { open: about, ontoggle: (e) => { about = e.target.open; } }, el('summary', null, tr`${t.name}は、どんな打ち方をするか`),
    el('div.scroll', null, el('table', null, el('thead', null, el('tr', null, el('th', null, ''), tiers.map((x) => el(x === t ? 'th.now' : 'th', null, x.name)))),
      el('tbody', null, rows.map(([n, f, note]) => el('tr', null, el('th', { title: note }, n), all(f).map((v, i) => el(tiers[i] === t ? 'td.now' : 'td', null, p(v))))),
        el('tr', null, el('th', { title: tr('100 ハンドあたりの、実際の収支 (BB)。プロは相手もプロと AI なので、ほかの段階とは比べられません') }, tr('実際の収支')), tiers.map((x) => el(x === t ? 'td.now' : 'td', null, x.share ? `${x.stats.win < 0 ? '−' : '+'}${num(Math.abs(x.stats.win))}BB` : '—')))))),
    el('p', null, t.kinds.length > 1 ? tr`次の ${t.kinds.length} つの型が、実際にいた割合で席に着きます。どの席がどの型かは、プレイ中は伏せます。` : tr('全員が、次の打ち方をします。')),
    el('dl', null, t.kinds.map((k) => [el('dt', null, `${show(k.kind)} (${p(k.share * 100)})`), el('dd', null, k.about)])),
    el('p.dim', null, tr`${t.share ? tr`オンラインの対戦の記録から、この段階の ${whole(s.people)} 人・のべ ${whole(s.hands)} ハンド` : tr`プロ選手 ${whole(s.people)} 人が AI と打った記録、のべ ${whole(s.hands)} ハンド`}の打ち方を集計し、その傾向どおりに打つようにしています。答えに一律のミスを混ぜたものではありません。2009 年と 2019 年の記録なので、今の同じ段階の人とは違うことがあります。`));
}

/** プリセットの説明文 */
function brief(r) {
  const foe = foeName(r.opponent);
  return tr`${FORMAT[r.format]}、${r.format === 'mtt' ? r.entrants : r.players} 人、${num(r.stack)}BB。${r.open === 1 ? tr`リンプ${r.raise ? tr`か ${num(r.raise)}BB` : ''}` : tr`オープン ${num(r.open)}BB`}${r.ante ? tr`、アンティ ${+r.ante.toFixed(3)}BB` : ''}。${foe || ''}`;
}
/** 今の設定に名前を付けて保存する欄。同じ名前があれば上書きする */
function saver() {
  const cur = mine().find((x) => x.id === rules.preset);
  const name = el('input', { type: 'text', maxLength: 30, placeholder: tr('プリセットの名前'), 'aria-label': tr('プリセットの名前'), value: cur?.name || '' });
  const button = el('button', { onclick: () => {
    const n = name.value.trim();
    if (!n) { toast(tr('プリセットの名前を入れてください')); return name.focus(); }
    const list = mine(), old = list.find((x) => x.name === n), { preset, mode: _, ...rest } = rules;
    const item = { id: old?.id || `my-${Date.now()}`, name: n, rules: structuredClone(rest) };
    if (!store.set('presets', old ? list.map((x) => (x === old ? item : x)) : [...list, item])) return toast(tr('保存できませんでした'));
    rules.preset = item.id;
    const y = root.scrollTop;
    setup();
    root.scrollTop = y;
    toast(old ? tr`「${n}」を上書きしました` : tr`「${n}」を保存しました`);
  } });
  const label = () => { button.textContent = mine().some((x) => x.name === name.value.trim()) ? tr('上書き保存') : tr('この設定をプリセットに保存'); };
  name.addEventListener('input', label);
  name.addEventListener('keydown', (e) => { if (e.key === 'Enter' && !e.isComposing) button.click(); });
  label();
  return el('div.row.saver', null, name, button, el('small.dim', null, tr('相手の傾向と計算の設定も一緒に保存します')));
}

// ---- 卓の画面。最初の 1 回だけ組み立て、あとは中身を入れ替える
function enter() {
  if (ui) return;
  shown = { hand: -1, n: 0, graded: 0 }; // 前の対戦と同じハンド番号でも、席から描き直す
  ui = {
    head: el('div.info'), note: el('div.note'), pad: el('div.pad'), log: el('div.trail'), mark: el('div.mark'), units: el('div.units'), side: el('aside.drawer'), film: el('div.film', { hidden: true }),
    hint: el('button', { onclick: askHint, title: tr('H キー') }, tr('ヒント'), el('kbd', null, 'H')),
    more: el('button', { onclick: () => toggle(), title: tr('E キー') }, tr('分析'), el('kbd', null, 'E')),
    quit: el('button', { onclick: finish }),
  };
  ui.looks = el('div.looks', { role: 'group', 'aria-label': tr('対戦画面の見た目'), title: tr('卓とログ表示を切り替える (V キー)') }, Object.entries(LAYOUT).map(([v, t]) => el('button', { 'data-v': v, onclick: (e) => { e.target.blur(); setLayout(v); } }, t)));
  build();
  const speed = el('select', { 'aria-label': tr('動きの速さ'), onchange: (e) => { motion = e.target.value; store.set('motion', motion); e.target.blur(); } }, Object.entries(SPEEDS).map(([v, [t]]) => el('option', { value: v, selected: v === motion }, tr`動き: ${t}`)));
  ui.timing = el('select', { 'aria-label': tr('採点と分析を出す時'), title: tr('採点と分析を出す時'), onchange: (e) => { e.target.blur(); setWhen(e.target.value); } },
    Object.entries({ each: tr('採点: 操作ごと'), hand: tr('採点: ハンドの最後') }).map(([v, t]) => el('option', { value: v, selected: v === when }, t)));
  ui.top = el('header.bar', null,
    el('button', { 'aria-label': tr('メニューを開く'), title: tr('メニュー'), onclick: () => document.body.classList.toggle('menu') }, '☰'), ui.head, ui.note,
    el('div.tools', null, ui.looks, ui.timing, speed, volume(), ui.hint, ui.more, ui.quit));
  // マウスで開け閉めした後に Space を押すと、また開閉せずに次へ進めるようにする (キーボードで選んだ時は、そのまま操作できる)
  for (const x of [ui.side, ui.film]) x.addEventListener('click', (e) => { if (e.detail > 0 && /^(BUTTON|SUMMARY)$/.test(document.activeElement?.tagName)) document.activeElement.blur(); });
  ui.floor = el('div.floor', null, ui.stage.box, ui.side);
  attach(ui);
}
// ---- 見た目: 卓か、ログ表示か
const LAYOUT = { table: tr('卓'), log: tr('ログ') };
let layout = store.get('layout', 'table') === 'log' ? 'log' : 'table';
/** 選んだ見た目の場を組み立てる。操作盤などの部品は、どちらの見た目でも同じものを使う */
function build() {
  const log = layout === 'log', s = log ? new LogView(ui) : new Stage();
  Object.assign(s, { money: log ? (x, v) => (v ? moneyOf(x, v) : money(x)) : money, unit: () => (unit === 'chip' ? '' : ' BB'), sfx: sound.play, hush: sound.hush });
  if (log) {
    s.history = () => {
      const from = look?.from, list = pastOf(from ? from.match.id : match), k = from ? list.findIndex((h) => h.seq === from.seq) : view?.result && list.at(-1)?.v.hand_no === view.hand_no ? list.length - 1 : -1;
      // 今のハンドの結果は、動きを見せ終わるまで収支に入れない
      return k < 0 ? { before: list, after: [], now: null } : { before: list.slice(0, k), after: list.slice(k + 1), now: playing ? null : list[k] };
    };
    s.graded = (h) => (h ? mode !== 'real' || !!look?.from : !!open_now());
    s.canReview = () => mode !== 'real' || !!look?.from;
    s.review = (h) => { if (!busy) review({ match: look?.from ? look.from.match.id : match, seq: h.seq }); };
    s.pick = (i) => {
      if (look) return () => step(Math.max(0, look.frames.findIndex((f) => f.i === i) - (view.log[i].pos === hero().pos ? 1 : 0)));
      const k = judged(view).indexOf(i);
      return k >= 0 && open_now() ? () => { open = k; toggle(true); } : null;
    };
    s.run = said;
  } else s.node.append(ui.pad, ui.log, ui.mark, ui.units);
  s.box.addEventListener('click', (e) => { if (playing && !e.target.closest('button, input, label, .line')) stop(); });
  ui.stage = s;
  ui.layout = layout;
}
/** 今の場面のまま、見た目だけを入れ替える */
function swap() {
  const old = ui.stage.box;
  build();
  old.replaceWith(ui.stage.box);
  if (!view) return;
  ui.stage.setup(view);
  if (look) return step(look.k);
  ui.stage.paint(buildFrames(view).at(-1));
  render();
}
export function setLayout(v) {
  layout = v;
  store.set('layout', v);
  if (!ui || ui.layout === v) return;
  if (playing) stop(); // 動いている途中なら、最後の場面まで進めてから入れ替える
  swap();
}
/** ログ表示で、文字で入れた行動。だめな時は理由を返す */
function said(text) {
  if (playing) { if (text.trim()) return tr('相手の行動が終わってから入れてください'); stop(); return ''; }
  if (busy || look || quitting) return look ? tr('見返しを閉じると打てます') : tr('計算が終わるまで待ってください');
  const c = command(text, view, { list: view.decision ? sizesOf(view) : [], unit: unit === 'chip' ? chipBB() : 1, money });
  if (c.error) return c.error;
  if (c.cmd === 'help') return tr('c コール・チェック / f フォールド / 7.5 額 / x3 3 倍 / 50% ポットの割合 / a オールイン / 空の Enter 次のハンド');
  if (c.cmd === 'hint') { if (mode === 'real') return tr('実践では、ヒントは出しません'); askHint(); return ''; }
  if (c.cmd === 'next') { over() ? finish() : call('play_next'); return ''; }
  shoot(c);
  return armed === view ? tr('オールインでよければ、もう一度 a と入れてください') : '';
}
/** 音の設定。効果音と BGM を別々に変えられる */
function sliders() {
  const s = sound.settings();
  const line = (key, text) => el('label', null, el('span', null, text), el('input', { type: 'range', min: 0, max: 100, value: Math.round(s[key] * 100), 'aria-label': tr`${text}の大きさ`, oninput: (e) => sound.change({ [key]: e.target.value / 100, off: false }), onchange: () => key === 'fx' && sound.play('bet') }));
  return [line('fx', tr('効果音')), line('bgm', 'BGM')];
}
function volume() {
  const face = el('summary', { title: tr('音の設定 (M キーで消す・戻す)') }), box = el('div.box');
  const draw = () => {
    const off = sound.settings().off;
    face.replaceChildren(off ? tr('音: なし') : tr('音'));
    box.replaceChildren(...sliders(), el('button', { 'aria-pressed': String(off), onclick: () => { sound.change({ off: !off }); draw(); } }, tr('音を消す'), el('kbd', null, 'M')));
  };
  draw();
  box.addEventListener('input', () => { if (face.textContent !== tr('音')) face.replaceChildren(tr('音')); });
  const d = el('details.volume', null, face, box);
  d.redraw = draw;
  return d;
}
// 音の設定は、ほかの場所を押したら閉じる。その後の Space で、また開かないようにもする
document.addEventListener('pointerdown', (e) => {
  const box = ui?.top.querySelector('details.volume[open]');
  if (box && !box.contains(e.target)) { box.open = false; box.firstChild.blur(); }
});
/** 別の画面を開いている間は、BGM を止める */
export const seen = (on) => { if (ui) sound.music(on); if (on) queueMicrotask(arm); else hold(); };
function attach(u) {
  ui = u;
  root.replaceChildren(ui.top, ui.floor, ui.film);
  sound.music(true);
  root.classList.add('arena');
}
function leave() {
  hold();
  sound.music(false);
  sound.hush();
  clearTimeout(look?.later);
  ui = look = null;
  playing = quitting = false;
  root.classList.remove('arena');
  document.body.classList.remove('menu');
}
/** 採点と分析を出す時。操作ごとなら分析欄を開いたまま、まとめてなら閉じておく */
function setWhen(v) {
  when = v;
  store.set('when', v);
  popped = false;
  drawer = v === 'each';
  store.set('drawer', drawer);
  if (ui && !root.hidden) render();
}
/** 今、採点を見せてよいか。記録を見返している時は、いつでも見せる */
const open_now = () => timing() === 'each' || look?.from || (view.result && !playing && timing() === 'hand');
function toggle(on = !drawer) {
  popped = false;
  drawer = on;
  store.set('drawer', on);
  render();
}
function stop() {
  quiet = Date.now() + 250; // 飛ばすための連打が、次の行動の選択にならないようにする
  ui?.stage.skip();
}

async function update(v) {
  enter();
  const mine = ui;
  const r = v.records.at(-1);
  if (popped && !v.result) { popped = false; drawer = store.get('drawer', timing() === 'each'); }
  if (shown.hand !== v.hand_no) { shown = { hand: v.hand_no, n: 0, graded: 0 }; kept = redo = false; ui.stage.setup(v); }
  if (v.result && !kept) {
    kept = true;
    if (!redo) played += 1;
    if (v.records.length) save(v, rules, hinted, redo);
    keep(v, { redo });
  }
  if ((v.loose?.length || 0) > (view?.hand_no === v.hand_no ? view.loose?.length || 0 : 0)) hinted.delete(`${v.hand_no}:${v.records.length}`);
  ui.stage.view = v;
  view = v;
  if (timing() === 'each' && v.records.length > shown.graded) grade(r);
  shown.graded = v.records.length;
  // 正しいプリフロップのフォールドは振り返る点が少ないので、止めずに次へ。実践では、正誤が漏れないよう区別しない
  const folded = !redo && v.result && !over() && v.records.length === 1 && r.street === 'preflop' && r.choices[r.chosen].action === 'fold';
  if (auto && folded && (mode === 'real' || (when === 'each' && ['best', 'good'].includes(r.grade)))) return call('play_next');
  await play(buildFrames(v));
  if (ui !== mine) return;
  if (v.decision) { sound.play('turn'); jot(v); }
  // まとめて見る設定では、ハンドが終わった時に分析欄を開いて全部の判断を並べる
  if (timing() === 'hand' && v.result && v.records.length && !drawer) drawer = popped = true;
  arm();
  render();
}

/** まだ見せていないコマだけを再生する */
async function play(frames) {
  const from = shown.n, mine = ui;
  shown.n = frames.length;
  playing = true;
  render();
  ui.stage.onframe = (f) => { if (ui === mine) { shown.at = f.i; trail(f.i); } };
  try {
    await ui.stage.play(frames.slice(Math.min(from, frames.length - 1)), from >= frames.length ? 0 : SPEEDS[motion]?.[1] ?? 1);
  } catch (e) {
    // 動きの表示に失敗しても、対戦は止めない。最後の状態だけを描いて先へ進む
    console.error(e);
    if (ui === mine) { try { ui.stage.paint(frames.at(-1)); shown.at = frames.at(-1).i; } catch (x) { console.error(x); } }
  }
  if (ui === mine) playing = false;
}

/** 行動した直後に、採点だけを短く出す。詳しくは分析で見る */
function grade(r) {
  const wrong = ['inaccuracy', 'mistake', 'blunder'].includes(r.grade);
  const e = el('div', null, el('p', null, el('b.' + r.grade, null, GRADE[r.grade]), wrong && ` −${two(r.loss)}BB`), wrong && el('p', null, tr`正解は ${answer(r, money)}`));
  flash(e);
}
function flash(e) {
  ui.mark.replaceChildren(e);
  e.animate([{ opacity: 0, transform: 'translateY(8px)' }, { opacity: 1, transform: 'none', offset: 0.08 }, { opacity: 1, offset: 0.85 }, { opacity: 0 }], { duration: 2400, fill: 'forwards' });
}

async function call(cmd, args) {
  if (busy) return;
  hold();
  busy = true;
  hint = null; open = null;
  const mine = ui;
  const keep = view;
  let moving = null;
  if (cmd !== 'play_next') {
    // 計算を待たずに、自分の行動をすぐ場に出す
    const [action, x] = cmd === 'play_raise' ? [args.action, args.to] : view.decision.actions[args.action];
    const me = view.seats.find((q) => q.hero);
    const amount = action === 'call' ? me.bet + view.decision.to_call : action === 'fold' || action === 'check' ? 0 : x;
    view = { ...view, decision: null, log: [...view.log, { street: view.street, pos: me.pos, action, amount }] };
    ui.stage.view = view;
    moving = Promise.resolve().then(() => play(buildFrames(view))).catch((e) => { console.error(e); if (ui === mine) playing = false; });
  } else { ui.mark.replaceChildren(); render(); }
  const done = wait(cmd === 'play_next' ? tr('次のハンドを配っています') : tr('相手が考えています'), moving ? 650 : 200);
  let v, error;
  try { v = await invoke(cmd, cmd === 'play_raise' ? { to: args.to } : args); } catch (e) { error = e; }
  await moving;
  done();
  busy = false;
  // 待つ間に別の画面を開いていたら、戻った時に続ける
  const away = look?.back || paused;
  if (ui !== mine || look) {
    if (error !== undefined) fail(error);
    if (away && away.ui === mine) { if (error === undefined) away.next = v; else away.view = keep; }
    return;
  }
  if (error === undefined) return update(v);
  fail(error);
  view = keep;
  ui.stage.view = keep;
  const f = buildFrames(keep);
  shown.n = f.length;
  ui.stage.paint(f.at(-1));
  render();
}
/** 少し待っても終わらなければ、進み具合のバーを操作盤の所に出す。戻り値を呼ぶと片付ける */
function wait(text, delay) {
  let bar = null;
  const t = setTimeout(() => { waiting = bar = waitBar(text); if (ui && !root.hidden) ui.pad.replaceChildren(...pad().filter(Boolean)); }, delay);
  return () => { clearTimeout(t); bar?.stop(); if (waiting === bar) waiting = null; };
}
/** 上げる操作の部品から呼ばれる。決まったサイズならその番号で、好きな額ならその額で打つ */
const shoot = (s) => {
  if (s.i !== undefined) return call('play_act', { action: s.i });
  // 計算に入れていないほど深いオールインは、押し間違いのことが多いので、もう一度押して確定する。ほかの行動を選ぶまで待つ
  if (s.a === 'allin' && !s.sure && armed !== view) {
    armed = view;
    return render();
  }
  armed = null;
  return call('play_raise', { to: s.x, action: s.a });
};
let armed = null;

// ---- 見返しと巻き戻し
/** 記録したハンドを卓に開く。end = 最後の場面から開く (続きから打つ時)、records = 記録の画面から開いた */
export async function review({ match: id, seq, end, at, records }) {
  let h;
  try { h = await getHand(id, seq); } catch (e) { return fail(e); }
  if (ui && playing) ui.stage.skip();
  // 進行中の対戦や、開いていた分析があれば、閉じた時にそこへ戻る。記録の画面から開いた時は、分析ではなく記録に戻る
  let back = null;
  if (look?.from) back = look.back;
  else if (ui && view) back = { rules, view, lesson, ui };
  else if (paused && modeOf(paused.rules) === mode && !(records && paused.report)) { back = paused; paused = null; }
  clearTimeout(look?.later);
  lesson = null; quitting = false;
  rules = h.match.rules;
  enter();
  openLook(h.view, { from: h, back, end, at });
}
function openLook(v, { from = null, back = null, end = !from, at = null } = {}) {
  hint = open = null;
  view = v;
  const frames = buildFrames(v);
  look = { frames, k: 0, from, back, redraw: look?.redraw || false, later: 0 };
  if (from) recall(from.match.id);
  ui.stage.ghost = true;
  // 自分の番の印。行動する直前の場面に付けるので、そこから再開すると、その判断を打ち直せる
  const grades = open_now();
  look.marks = new Map(momentsOf(v, frames).map((k, n) => [k, { n, cls: grades ? v.records[n].grade : '' }]).filter(([k]) => k >= 0));
  // 採点しなかった判断も、そこから打ち直せるように印だけ付ける
  loosed(v).forEach((i, l) => { const k = frames.findIndex((f) => f.i === i) - 1; if (k >= 0) look.marks.set(k, { n: -2, cls: '', street: v.loose[l].street }); });
  if (v.decision) look.marks.set(frames.length - 1, { n: -1, cls: 'now' });
  const groups = [{ name: tr('プリフロップ'), from: 0 }];
  frames.forEach((f, k) => { if (f.type === 'board') groups.push({ name: { 3: tr('フロップ'), 4: tr('ターン'), 5: tr('リバー') }[f.board], from: k }); });
  look.reel = makeReel({ frames, groups, marks: look.marks, caption: (k) => caption(k), go: step });
  ui.stage.view = v;
  ui.stage.setup(v);
  // 記録は、一番損の大きかった判断の直前から開く。卓と分析が同じ場面を指すようにする
  const k = from && v.records.length ? worstOf(v.records) : -1;
  step(end ? frames.length - 1 : at !== null ? frameOf(at) : k >= 0 && v.records[k].loss >= 0.005 ? frameOf(k) : 0);
}
/** 場面 k を卓に出す。moving = 時間軸を動かしている途中。その間は卓だけを描き、手が止まってから分析も合わせる */
function step(k, moving = false) {
  look.k = Math.max(0, Math.min(look.frames.length - 1, k));
  const f = look.frames[look.k], mark = look.marks.get(look.k);
  ui.stage.paint(f);
  ui.stage.turn(mark ? hero().pos : null);
  shown.at = f.i;
  look.reel.set(look.k);
  if (!moving) ui.stage.show?.();
  clearTimeout(look.later);
  const settle = () => {
    // 分析欄には、自分の番ならその判断を、それ以外はこの場面までの最後の判断を出す
    const n = judged(view).filter((i) => i <= f.i).length;
    open = mark && mark.n >= 0 ? mark.n : n ? n - 1 : null;
    render();
  };
  if (!moving) return settle();
  trail(f.i);
  film();
  look.later = setTimeout(settle, 140);
}
const hero = () => view.seats.find((x) => x.hero);
function closeLook() {
  const { back: b, from, later } = look;
  clearTimeout(later);
  look = null; open = null;
  if (from && !b) { view = null; rules = usual(); setup(); return document.dispatchEvent(new CustomEvent('goto', { detail: 'records' })); }
  if (b) return void unpark(b);
  restore();
}
/** 今の view を、動きなしで卓に描く */
function restore() {
  ui.stage.ghost = false;
  ui.stage.view = view;
  ui.stage.setup(view);
  const f = buildFrames(view);
  shown = { hand: view.hand_no, n: f.length, graded: view.records.length, at: f.at(-1).i };
  ui.stage.paint(f.at(-1));
  render();
}
/** 場面の説明 */
function caption(k) {
  const f = look.frames[k], e = view.log[f.i], mark = look.marks.get(k);
  if (mark) return tr`${STREET[mark.street || (mark.n < 0 ? view.street : view.records[mark.n].street)]}: あなたの番`;
  if (f.type === 'deal') return tr('配られたところ');
  if (f.type === 'gather') return tr('ベットをポットへ集める');
  if (f.type === 'board') return tr`${{ 3: tr('フロップ'), 4: tr('ターン'), 5: tr('リバー') }[f.board]}が開く`;
  if (f.type === 'reveal') return tr('手札を見せ合う');
  if (f.type === 'win') return tr('ハンド終了');
  return tr`${STREET[e.street]}: ${called(e.pos)}の${ACTION[e.action]}${e.amount > 0 ? ' ' + money(e.amount) : ''}`;
}
/** この場面から再開できるか。できない時は理由を返す */
function blocked() {
  const f = look.frames[look.k], acts = view.log.filter((e) => e.street !== 'end').length;
  const over = view.result && f.i + 1 >= acts;
  if (over && view.finished) return tr('トーナメントはここで終わっています');
  if (!view.save && look.from) return tr('この記録からは再開できません');
  if (!look.from && f.i + 1 >= acts && !(look.redraw && !view.result)) return tr('ここが最新の場面です');
  return '';
}
async function resume() {
  if (busy || blocked()) return;
  const f = look.frames[look.k], k = look.k, from = look.from, v = view, redraw = look.redraw;
  const acts = v.log.filter((e) => e.street !== 'end'), upto = f.i + 1;
  const done = !!v.result && upto >= acts.length;
  busy = true;
  clearTimeout(look.later);
  render();
  const settled = wait(tr('この場面を計算し直しています'), 200), mine = ui;
  let w, carry = false;
  try {
    if (from) {
      w = await invoke('play_resume', { save: v.save, past: acts.slice(0, upto), seen: f.board, redraw, done });
      // 最後のハンドの続きなら同じ対戦に足す。それ以外は、元の記録を残して枝分かれさせる
      const last = from.seq === from.seqs.at(-1);
      carry = last && from.cut && !done && !redraw && upto >= acts.length;
      const same = carry || (done && last);
      match = same ? from.match.id : await newMatch(rules, from.match.title, { match: from.match.id, seq: from.seq, hand: v.hand_no });
      mode = modeOf(rules);
      played = same ? from.seqs.length - (carry ? 1 : 0) : 0;
      paused = null;
      hinted.clear();
      // 中断したハンドをそのまま続けるので、中断の記録は消し、終わった時に 1 つのハンドとして残す
      if (carry) { for (const i of from.hints) hinted.add(`${v.hand_no}:${i}`); queue(() => dropHand(from.match.id, from.seq)); }
    } else {
      if (!v.result) await keep(v, { cut: true, redo, save: await invoke('play_save') });
      w = await invoke('play_rewind', { upto, seen: f.board, redraw });
      for (const h of [...hinted]) { const [a, b] = h.split(':').map(Number); if (a === v.hand_no && b >= w.records.length) hinted.delete(h); }
    }
  } catch (e) { settled(); busy = false; fail(e); return ui === mine && look ? render() : undefined; }
  settled();
  busy = false;
  if (ui !== mine) return;
  look = null; open = null;
  ui.stage.ghost = false;
  if (carry) logs.set(match, pastOf(match).filter((h) => h.seq !== from.seq));
  else if (from && match !== from.match.id) logs.set(match, []);
  shown = { hand: v.hand_no, n: k + 1, graded: w.records.length, at: f.i };
  if (done) { kept = true; view = v; return call('play_next'); }
  kept = false; redo = carry ? from.redo : true;
  ui.stage.view = w;
  ui.stage.setup(w);
  ui.stage.paint(f);
  view = w;
  await update(w);
}
/** 見返している間、卓の下に出す時間軸と操作 */
function film() {
  const f = look.frames[look.k], why = blocked(), n = look.frames.length;
  const done = view.result && f.i + 1 >= view.log.filter((e) => e.street !== 'end').length;
  const jump = (d) => { const k = look.reel.jump(d); if (k >= 0) step(k); };
  const move = (label, title, fn, off, key) => el('button', { onclick: fn, disabled: off || busy, title: key ? `${title} (${key})` : title, 'aria-label': title }, label);
  if (look.reel.node.parentNode !== ui.film) ui.film.replaceChildren(look.reel.node, el('div.keys'));
  ui.film.lastChild.replaceChildren(...[
    move('⏮', tr('前の自分の番'), () => jump(-1), look.reel.jump(-1) < 0, 'Shift + ←'), move('◀', tr('1 つ前の場面'), () => step(look.k - 1), look.k === 0, '←'),
    move('▶', tr('1 つ先の場面'), () => step(look.k + 1), look.k === n - 1, '→'), move('⏭', tr('次の自分の番'), () => jump(1), look.reel.jump(1) < 0, 'Shift + →'),
    el('b', null, caption(look.k)), el('small.dim', null, `${look.k + 1} / ${n}`),
    el('div.end', null,
      !done && el('label.check', { title: tr('まだ見えていないカードと相手の手札を、ここまでの行動に合うように引き直します。答えを知らない状態で打ち直せます') }, el('input', { type: 'checkbox', checked: look.redraw, onchange: (e) => { look.redraw = e.target.checked; render(); } }), tr('見えていないカードを引き直す')),
      el('button.main', { onclick: resume, disabled: !!why || busy, title: why }, why && !look.from ? tr('ここが最新') : done ? tr('次のハンドから再開') : tr('ここから再開'), !why && el('kbd', null, 'Enter')),
      el('button', { onclick: closeLook, disabled: busy }, tr('閉じる'), el('kbd', null, 'R'))),
  ].filter(Boolean));
}

// ---- 対戦の終わり
/** 対戦を終える。実践は、終えてよいか確かめてから全体の分析を開く */
function finish() {
  if (mode === 'real' && match !== null) {
    if (over() && !playing) return openReport();
    quitting = !quitting;
    return render();
  }
  // 途中のハンドは、続きから打てる形で記録に残す
  const mid = match !== null && view && !view.result, t = view?.finished && view.tourney;
  if (mid) halt();
  ended = match !== null && (played > 0 || mid) ? { match, rules, played, mid, place: t && tr`${t.entrants} 人中 ${t.place} 位${t.prize > 0 ? tr` (賞金総額の ${pct(t.prize)})` : tr(' (入賞なし)')}` } : null;
  setup();
}
/** 終えたばかりの対戦。設定画面から、全体の分析を開けるようにする */
let ended = null;
let opening = false;
async function openReport() {
  // 開く途中でもう一度押されても、2 回は開かない
  if (opening) return;
  opening = true;
  try { await showReport(); } finally { opening = false; }
}
async function showReport() {
  if (match !== null && view && !view.result && ui) halt();
  await saving;
  const id = match;
  let page;
  try {
    page = await matchReport(id, {
      look: (seq, at) => review({ match: id, seq, at }),
      buttons: [el('button.main', { onclick: again }, tr('同じ設定でもう一度')), el('button', { onclick: () => { paused = ended = null; setup(); } }, tr`${mode === 'real' ? tr('実践') : tr('対戦')}の設定へ`)],
    });
  } catch (e) { fail(e); return setup(); }
  leave();
  paused = { rules, match: id, report: true };
  sound.play('end');
  root.replaceChildren(page);
  root.scrollTop = 0;
}
async function again(e) {
  const bar = waitBar(tr('最初のハンドを用意しています'));
  e.target.disabled = true;
  e.target.parentNode.after(bar.node);
  hinted.clear(); hint = open = null;
  try { await update(await start({ rules }, titleOf())); } catch (x) { fail(x); setup(); } finally { bar.stop(); }
}

async function askHint() {
  if (!view?.decision || busy || playing || look || mode === 'real') return;
  if (hint) return toggle();
  const at = `${view.hand_no}:${view.records.length}`, mine = view;
  ui.hint.disabled = true;
  try {
    const h = await invoke('play_explain');
    if (view === mine) { hint = h; hinted.add(at); drawer = true; }
  } catch (e) { fail(e); }
  if (ui) render();
}

/** BB と同額で参加するボタン。実際のゲームと同じく「コール」と書く */
const limp = (onclick, me) => el('button.go.wide.a-limp', { onclick, title: tr('BB と同額を出して参加する (リンプ)') }, el('b', null, tr('コール')), el('span', null, '+' + money(1 - me.bet)), el('kbd', null, 'C'));

/** 右下の操作盤。降りる・受けるを大きく、上げる額はその上に並べる */
function pad() {
  const d = view.decision;
  if (quitting) return [
    el('div.ask', null, el('b', null, tr('ここで実践を終えますか？')), el('span', null, tr('最後まで打ったハンドだけを分析します。途中のハンドは入りません。'))),
    el('div.main', null, el('button.go', { onclick: () => { quitting = false; render(); } }, el('b', null, trc('続ける', 'ボタン'))), el('button.go.wide.next', { onclick: () => openReport() }, el('b', null, tr('終えて分析を見る'))))];
  if (waiting) return [waiting.node];
  // 降りた後は見るだけなので、待たずに結果まで進む道も出しておく
  if (playing && !busy && !look && view.log.some((e) => e.action === 'fold' && e.pos === hero().pos)) return [el('div.main', null, el('button.go.wide', { onclick: stop }, el('b', null, tr('結果まで飛ばす')), el('kbd', null, 'Space')))];
  if (look || playing || busy) return [];
  if (d) {
    const go = (i) => () => call('play_act', { action: i }), me = hero();
    const big = d.actions.map(([a], i) => {
      if (a === 'fold') return el('button.go.a-fold', { onclick: go(i) }, el('b', null, tr('フォールド')), el('kbd', null, 'F'));
      if (a === 'check') return el('button.go.wide.a-check', { onclick: go(i) }, el('b', null, tr('チェック')), el('kbd', null, 'C'));
      if (a === 'call') return el('button.go.wide.a-call', { onclick: go(i) }, el('b', null, tr('コール')), el('span', null, '+' + money(d.to_call)), el('kbd', null, 'C'));
      return a === 'limp' && limp(go(i), me);
    });
    if (d.limp) big.push(limp(() => shoot({ a: 'limp', x: 1 }), me));
    return [...raisePad({ view, money, unit: unit === 'chip' ? chipBB() : 1, go: shoot, armed: armed === view }), el('div.main', null, big.filter(Boolean))];
  }
  if (!view.result) return [];
  const r = view.result, t = view.tourney;
  const sum = el('div.outcome', null, el('span', null, view.finished ? tr`${t.place} 位で終了` : tr('このハンド')), el('b' + (r.net >= 0 ? '.plus' : '.minus'), null, `${r.net >= 0 ? '+' : '−'}${money(Math.abs(r.net))}${suffix()}`),
    view.finished && t.prize > 0 && el('span', null, tr`賞金総額の ${pct(t.prize)}`));
  return [
    rakeOf(view) > 0 && el('p.decided', { title: tr('勝った人のポットから、部屋の取り分として引かれる額です。率と上限は、対戦の設定で変えられます。プリフロップで終わったハンドからは引きません') }, tr`ポットからレーキ (場代) ${money(rakeOf(view))}${suffix()} が引かれています。`),
    r.why && el('p.decided', null, r.winner === hero().pos ? tr`あなたの勝ち。同じ役ですが、${r.why}です。` : tr`${called(r.winner)}の勝ち。同じ役ですが、${r.why}です。`),
    view.records.length > 0 && open_now() && el('div.grades', null, worst(view.records).map((i) => el('button.' + view.records[i].grade, { onclick: () => { open = i; toggle(true); } }, el('small', null, STREET[view.records[i].street]), GRADE[view.records[i].grade]))),
    mode === 'real' && over() && !view.finished && el('div.ask', null, el('span', null, tr`${played} ハンド打ち終わりました。`)),
    el('div.closing', null, sum, !over() && paceBar()),
    el('div.main', null, open_now() && el('button.go', { onclick: () => toggle() }, el('b', null, tr('分析')), el('kbd', null, 'E')),
      !over() ? el('button.go.wide.next' + (timer ? '.counting' : ''), { style: timer ? `--pace:${pace}s;--spent:${Math.round(timer.from - performance.now())}ms` : '', onclick: () => call('play_next') }, el('b', null, tr('次のハンド')), el('kbd', null, 'Space'))
        : mode === 'real' || view.finished ? el('button.go.wide.next', { onclick: () => openReport() }, el('b', null, tr('全体の分析を見る')), el('kbd', null, 'Space'))
          : el('button.go.wide.next', { onclick: finish }, el('b', null, tr('対戦設定へ')), el('kbd', null, 'Space'))),
  ];
}

/** ストリートごとに、一番損の大きかった判断 */
const worst = (rs) => Object.keys(STREET).map((s) => rs.reduce((b, r, i) => (r.street === s && (b < 0 || share(r.loss, r.pot) > share(rs[b].loss, rs[b].pot)) ? i : b), -1)).filter((i) => i >= 0);

/** 左下: ここまでの流れ */
function trail(upto = Infinity) {
  const rows = [];
  let st = '';
  for (const [i, e] of view.log.entries()) {
    if (e.street === 'end' || i > upto) continue;
    if (e.street !== st) { st = e.street; rows.push(el('p', null, el('b', null, STREET[st]))); }
    rows.at(-1).append(el('span.a-' + e.action, null, `${name(e.pos)} ${ACTION[e.action]}${e.amount > 0 ? ' ' + money(e.amount) : ''}`));
  }
  ui.log.replaceChildren(...rows);
}
const name = (p) => view.seats.find((s) => s.pos === p)?.name || SEATS[p];
const called = (p) => { const x = view.seats.find((s) => s.pos === p); return x ? foe(x, true) + (x.hero || lang !== 'ja' ? '' : ' ') : SEATS[p]; };

function render() {
  if (!ui) return;
  // 結果を見せる前に、上の欄の残り人数で勝ち負けが分からないようにする
  if (!(playing && view.result)) shown.t = view.tourney;
  const t = view.tourney && (shown.t || view.tourney);
  const real = mode === 'real' && !look?.from;
  ui.head.replaceChildren(...[el('b', null, (real ? tr('実践　') : '') + FORMAT[rules.format]), t
    ? [tr`${look ? tr('このハンドの後: ') : ''}残り ${t.remaining}/${t.entrants} 人`, tr`入賞 ${t.paid} 人`, tr`平均 ${money(t.average)}${suffix()}`, tr`レベル ${t.level} (あと ${t.next_level_in} ハンド)`, t.icm && tr('ICM で採点')].filter(Boolean).map((x) => el('span', null, x))
    : tr`ハンド ${view.hand_no}${real && rules.length ? tr`　全 ${rules.length} ハンドのうち ${Math.min(rules.length, played + (kept ? 0 : 1))} ハンド目` : ''}`, view.skipped > 0 ? el('small', { title: tr('迷う余地のないハンドは、自動で降りて先へ進めます。その間に払ったブラインドとアンティも、損益に含めています。') }, tr`この前に、明らかなフォールド ${view.skipped} 回を省略${view.skipped_net < -0.005 ? ` (${money(view.skipped_net).replace('-', '−')}${suffix()})` : ''}`) : ''].flat());
  ui.head.title = ui.head.innerText.replace(/\s*\n\s*/g, tr('、')); // 狭い窓で隠れた分も読めるようにする
  if (look?.from) {
    const { seqs, seq, match: m } = look.from, at = seqs.indexOf(seq);
    const go = (i) => () => review({ match: m.id, seq: seqs[i] });
    ui.note.replaceChildren(el('b', null, tr`ハンド ${view.hand_no} の記録`), el('button', { onclick: go(at - 1), disabled: at <= 0 }, tr('前のハンド')), el('button', { onclick: go(at + 1), disabled: at >= seqs.length - 1 }, tr('次のハンド')));
  } else ui.note.replaceChildren(...(lesson ? [el('b', null, lesson.title), el('span', { title: lesson.focus }, lesson.focus), el('button', { onclick: () => document.dispatchEvent(new CustomEvent('goto', { detail: lesson.back || 'lessons' })) }, lesson.back ? tr('成績に戻る') : tr('レッスンに戻る'))] : []));
  ui.note.hidden = !lesson && !look?.from;
  ui.pad.replaceChildren(...pad().filter(Boolean));
  ui.film.hidden = !look;
  if (look) film();
  ui.units.replaceChildren(...[el('div', { role: 'group', 'aria-label': tr('金額の表示'), title: tr('B キー') }, [['bb', 'BB'], ['chip', tr('チップ')]].map(([v, x]) => el('button', { 'aria-pressed': String(v === unit), onclick: (e) => { e.target.blur(); setUnit(v); } }, x))),
    !real && !look && el('button.rewind', { title: tr('R キー'), disabled: playing || busy, onclick: () => openLook(view) }, tr('巻き戻す'), el('kbd', null, 'R')),
    unit === 'chip' ? el('span', null, tr`ブラインド ${money(view.blinds[0])} / ${money(1)}${view.blinds[1] > 0 ? tr`　アンティ ${money(view.blinds[1])}${view.bb_ante ? tr(' (BB の席だけ)') : ''}` : ''}`) : ''].filter(Boolean));
  if (!look) ui.stage.turn(view.decision && !playing && !busy ? hero().pos : null);
  for (const b of ui.looks.children) b.setAttribute('aria-pressed', String(b.dataset.v === layout));
  ui.stage.sync?.();
  ui.hint.disabled = !view.decision || playing || busy || !!look;
  ui.more.setAttribute('aria-pressed', String(drawer));
  ui.quit.textContent = real ? tr('実践を終える') : tr('対戦を終える');
  ui.quit.hidden = !!look;
  ui.hint.hidden = real || !!look;
  ui.timing.hidden = ui.more.hidden = real;
  if (look?.from) ui.timing.hidden = true;
  if (!playing) trail(look ? look.frames[look.k].i : Infinity);
  ui.side.hidden = !drawer || real;
  if (drawer && !real) {
    const y = ui.side.scrollTop, page = side();
    ui.side.replaceChildren(...page);
    // 別の判断に変わったら、必ず先頭から読めるようにする
    ui.side.scrollTop = ui.page === reading ? y : 0;
    ui.page = reading;
  }
}

/** 今、分析欄に出しているもの。変わったら、欄を先頭に戻す */
let reading = '';
/** 右の分析欄。行動する前のヒントか、済んだ判断の分析の、どちらか片方だけを出す */
function side() {
  const rs = view.records, out = [], f = unit === 'chip' ? (x) => `${money(x)} (${num(x)}BB)` : num;
  if (hint && view.decision && !playing && !look) {
    reading = `${view.hand_no}:hint:${rs.length}`;
    const d = view.decision, top = hint.checks.find((c) => c.id === 'clear_best')?.action ?? 0, choices = d.actions.map(([action, amount]) => ({ action, amount })), many = foesOf(hint.facts);
    out.push(el('h2', null, tr('この局面のヒント')), hintView(hint.best, { checks: hint.checks, choices, f, many, rough: d.callers > 0 && !hint.facts.party }),
      hint.facts.party && el('p.aside', null, withTerms(tr`先に ${d.callers} 人がコールで加わっているので、残っている全員の手の幅から見積もった値です。${two(hint.facts.margin)}BB くらいまでの差は、見積もりの誤差と区別しません。`)),
      d.callers > 0 && !hint.facts.party && el('p.aside', null, withTerms(tr`先に ${d.callers} 人がコールで加わっています。このヒントは、その人たちがいない 2 人の勝負として計算した目安です。この判断は採点しません。`)),
      !hint.facts.party && (d.quick.length || d.raise) && el('p.dim', null, tr('ほかの額で打っても、その額で計算し直して採点します。')),
      el('h2', null, tr('もっと詳しく')), fold('checks', tr('理由を数字で確かめる'), () => reasons(hint.checks, choices, { best: top, others: true, f: money, many })),
      hint.facts.replies.length > 0 && fold('replies', tr('相手はどう応じるか'), () => replyView(hint.facts, choices, { best: top, f: money })),
      fold('claude', tr('Claude に解説してもらう'), () => askClaude(hint.prompt)), el('p.dim', null, tr('答えが分かるため、この判断は成績に「ヒントあり」と記録します。')));
    return out.flat(Infinity).filter(Boolean);
  }
  if (rs.length && open_now()) {
    const done = view.result && !playing, i = open ?? (look ? null : done ? worstOf(rs) : rs.length - 1);
    reading = `${view.hand_no}:${look?.from?.seq ?? ''}:${i}:${done}`;
    const all = view.result && rs.length + (view.loose?.length || 0) > 1;
    if (all) out.push(summary(rs, i));
    else if (rs.length > 1) out.push(el('div.row', null, rs.map((r, k) => el('button', { 'aria-pressed': String(k === i), onclick: () => { if (look) return step(frameOf(k)); open = k; render(); } }, `${spotName(rs, k)} `, el('span', null, GRADE[r.grade])))));
    if (i === null) out.push(!all && el('p.dim', null, tr('まだ判断する前の場面です。場面を進めると、ここに分析が出ます。')));
    else out.push(el('h2', null, tr`${spotName(rs, i)}の判断`), recordView(rs[i], f, view.seats));
    if (!all) out.push(loosely());
  } else {
    reading = `${view.hand_no}:none`;
    if (view.loose?.length && open_now()) out.push(loosely());
    else out.push(guide(), el('p.dim', null, view.result && !playing ? tr('このハンドでは判断する場面がありませんでした。') : { each: tr('行動すると、ここに採点と理由が出ます。打つ前に理由を知りたい時は、「ヒント」を押してください。'), hand: tr('採点と分析は、ハンドが終わってからまとめて出ます。') }[when]));
  }
  if (view.result && !playing) out.push(reveal(view.seats, { key: look?.from?.match.id ?? match ?? 'now', opponent: rules.opponent }));
  return out.flat(Infinity).filter(Boolean);
}

const worstOf = (rs) => rs.reduce((b, r, i) => (share(r.loss, r.pot) > share(rs[b].loss, rs[b].pot) ? i : b), 0);
/** この画面だけで通じる決まりごと。はじめの数ハンドは開いて見せ、その後は畳んでおく */
function guide() {
  const seen = store.get('table_guide', 0), row = (a, ...b) => el('p', null, el('b', null, a), el('span', null, withTerms(b.join(''))));
  const box = el('details.guide2', { open: seen < 2 && layout === 'table', ontoggle: (e) => { if (!e.target.open) store.set('table_guide', 9); } }, el('summary', null, tr('この画面の決まりごと')),
    row(tr('席の名前'), tr('UTG → HJ → CO → BTN → SB → BB の順に動きます。フロップ以降は SB からです。D の印がディーラーボタンです。')),
    row(tr('カードの色'), tr('見分けやすいように 4 色にしています。黒 = スペード、赤 = ハート、青 = ダイヤ、緑 = クラブ。')),
    rules.skip_easy && row(tr('飛ばすハンド'), tr('配られた瞬間に降りるしかない弱い手は、自動で降りて次へ進めます。全部打ちたい時は、設定の「明らかなフォールドは自動で飛ばす」を外してください。')),
    rules.format === 'ring' && row(tr('チップ'), tr`毎ハンド、全員が ${num(rules.stack)}BB に戻って始まります。勝ち負けは記録に積み上がります。`),
    rules.format === 'ring' && rules.rake > 0 && row(tr('レーキ'), tr`フロップまで進んだポットから、場代として ${pct(rules.rake, 1).replace('.0%', '%')} (${num(rules.rake_cap)}BB まで) が引かれます。`),
    row(tr('オールインの確認'), tr('めったに使わない深いオールインを選んだ時だけ、もう一度押して確定します。よくあるオールインは、1 回で決まります。')),
    row(tr('点線の付いた言葉'), tr('押すと、意味が出ます。')));
  if (box.open && !guide.counted.has(view.hand_no)) { guide.counted.add(view.hand_no); store.set('table_guide', seen + 1); }
  return box;
}
guide.counted = new Set();
/** 判断の呼び名。同じストリートで 2 回以上判断した時は、何に対する判断かも書く */
const spotName = (rs, k) => {
  const r = rs[k], more = rs.filter((x) => x.street === r.street).length > 1, twice = (x) => x.street === r.street && x.situation === r.situation, nth = rs.filter(twice).length > 1 ? tr`・${rs.slice(0, k + 1).filter(twice).length} 回目` : '';
  return STREET[r.street] + (more ? ` (${{ rfi: tr('参加'), vs_open: tr('オープンに'), vs_limp: tr('リンプに'), vs_iso: tr('レイズに'), vs_jam: tr('オールインに'), vs_3bet: tr('3ベットに'), vs_4bet: tr('4ベットに'), vs_5bet: tr('5ベットに'), first: tr('先に打つか'), facing: tr('ベットに') }[r.situation] || ''}${nth})` : '');
};
/** ハンド全体のまとめ。行を押すと、その判断の詳しい分析に切り替わる */
function summary(rs, now) {
  const show = (c) => actionLabel(c.action, c.amount, money), sum = total(rs.map((r) => r.loss)), net = view.result?.net;
  return el('div.recap', null, el('h2', null, tr('このハンドの判断')), el('table', null, el('tr', null, [tr('場面'), tr('あなた'), trc('正解', '列'), tr('損 (BB)'), tr('採点')].map((x) => el('th', null, x))),
    decisions(view).map(({ r, i: k, x }) => {
      if (x) return el('tr.off', { title: whyLoose(x) }, el('td', null, STREET[x.street]), el('td', null, show(x)), el('td', null, '—'), el('td', null, '—'), el('td', null, el('span.dim', null, tr('採点なし'))));
      const open_ = () => { if (look) return step(frameOf(k)); open = k; render(); };
      return el('tr' + (k === now ? '.chosen' : ''), { tabIndex: 0, 'aria-current': String(k === now), onclick: open_, onkeydown: (e) => { if (e.key === 'Enter') { e.preventDefault(); e.stopPropagation(); open_(); } } },
        el('td', null, spotName(rs, k)), el('td', null, show(r.choices[r.chosen])), el('td', null, r.grade === 'unsure' ? '—' : r.loss >= 0.005 ? answer(r, money) : tr('同じ')), el('td', null, r.grade === 'unsure' ? '—' : r.loss < 0.005 ? '0' : two(r.loss)), el('td', null, el('span.grade.' + r.grade, null, GRADE[r.grade])));
    })),
    el('p', null, sum < 0.005 ? rs.every((r) => r.grade === 'unsure') ? tr('計算の誤差より小さい差だったので、採点していません。') : tr('損をした判断はありません。') : tr`判断で失った分は、平均で ${two(sum)}BB です。`,
      net != null && el('span.dim', null, tr` 実際の勝ち負け (${net >= 0 ? '+' : '−'}${num(Math.abs(net))}BB) には札の運が入るので、打ち方の良し悪しは表の「損」で見ます。`)), view.loose?.length > 0 && loosely());
}
function loosely() {
  const v = view.loose || [], [multi, callers] = ['multi', 'callers'].map((k) => v.filter((x) => x.why === k)), only = v.length - multi.length - callers.length;
  const each = (x) => el('div', null, el('b', null, `${STREET[x.street]}${tr(': ')}${actionLabel(x.action, x.amount, money)}`), looseTable(x, money, suffix()));
  if (!v.length) return null;
  return fold('loose', tr`採点していない判断 ${v.length} 件の理由`, () => [
    multi.length > 0 && el('p.dim', null, tr('0.1.2 までの版で打ったハンドなので、3 人以上が残るポットの判断は採点していません。勝率は、相手がそれまでに見せた行動から見積もった目安です。')),
    multi.map(each),
    callers.length > 0 && el('p.dim', null, withTerms(tr`${whyLoose(callers[0])}下の勝率は、最後まで降りずに見せ合った場合の目安です。相手の手の幅は、設定した強さや性格の平均的な打ち方から見積もっています。途中で降りることもあるので、コールして得になるには、必要な勝率より少し高い割合が要ります。`)),
    callers.map(each),
    only > 0 && el('p.dim', null, tr`${only} 件は、${whyLoose({ why: 'only' })}`)]);
}

/** k 番目の判断をする直前の場面 */
const frameOf = (k) => [...look.marks].find(([, m]) => m.n === k)?.[0] ?? 0;

document.addEventListener('keydown', (e) => {
  // 額のつまみを動かした後も、矢印以外のキーは使えるようにする
  const knob = e.target.type === 'range' && !/^(Arrow|Home|End|Page)/.test(e.key);
  if (!ui || root.hidden || e.ctrlKey || e.metaKey || e.altKey || (/^(INPUT|SELECT|TEXTAREA)$/.test(e.target.tagName) && !knob)) return;
  const k = e.key.toLowerCase();
  const space = k === ' ' || k === 'enter';
  if (timer && !space && !/^([bvm]|shift|capslock)$/.test(k)) hold(true);
  const box = k === 'escape' && ui.top.querySelector('details.volume[open]');
  if (box) { box.open = false; return; }
  if (k === 'b') return setUnit(unit === 'chip' ? 'bb' : 'chip');
  if (k === 'v') return setLayout(layout === 'log' ? 'table' : 'log');
  if ((k === '/' || k === ':') && layout === 'log' && !look) { e.preventDefault(); return ui.stage.input.focus(); }
  if (k === 'm') { sound.change({ off: !sound.settings().off }); return ui.top.querySelector('.volume').redraw(); }
  if (playing) { if (space || /^[a-z0-9]$/.test(k)) { e.preventDefault(); if (!e.repeat) stop(); } return; }
  if (k === 'e' && (mode !== 'real' || look?.from)) return toggle();
  if (k === 'r' && !busy && (look || mode !== 'real')) return look ? closeLook() : openLook(view);
  if (look) {
    if (busy) return;
    const jump = (d) => { const j = look.reel.jump(d); return j < 0 ? look.k : j; };
    const to = { arrowleft: e.shiftKey ? jump(-1) : look.k - 1, arrowright: e.shiftKey ? jump(1) : look.k + 1, home: 0, end: look.frames.length - 1 }[k];
    if (to !== undefined) { e.preventDefault(); step(to); }
    else if (k === 'escape') closeLook();
    else if (k === 'enter' && !/^(BUTTON|SUMMARY)$/.test(e.target.tagName)) { e.preventDefault(); resume(); }
    return;
  }
  if (k === 'h') return void askHint();
  // ボタンにフォーカスがある時の Space / Enter は、そのボタンを押す操作
  if (k === 'escape' && quitting) { quitting = false; return render(); }
  if (view.decision && (k === 'arrowup' || k === 'arrowdown')) { e.preventDefault(); return nudge(k === 'arrowup' ? 1 : -1); }
  if (busy || quitting || e.repeat || Date.now() < quiet || (space && /^(BUTTON|SUMMARY)$/.test(e.target.tagName))) return;
  const d = view.decision;
  if (!d) { if (space && view.result) { e.preventDefault(); if (!over()) call('play_next'); else if (mode === 'real' || view.finished) openReport(); else finish(); } return; }
  const at = (...names) => d.actions.findIndex(([a]) => names.includes(a));
  const list = sizesOf(view), all = list.find((s) => s.a === 'allin'), sizes = list.filter((s) => s !== all);
  const to = chosen(view), i = k === 'f' ? at('fold') : k === 'c' ? at('check', 'call', 'limp') : -1;
  const s = i >= 0 ? { i } : k === 'c' && d.limp ? { a: 'limp', x: 1 } : k === 'a' ? all : k === 'enter' && to !== null ? { a: to >= d.raise[1] - 0.01 ? 'allin' : hero() && Math.max(...view.seats.map((q) => q.bet)) > 0 ? 'raise' : 'bet', x: to, sure: true } : /^[1-9]$/.test(k) ? sizes[k - 1] : null;
  if (s) { e.preventDefault(); shoot(s); }
});
