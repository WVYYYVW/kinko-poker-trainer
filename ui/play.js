import { invoke, el, pc, num, pct, STREET, ACTION, GRADE, SEATS, actionLabel, strategyGrid, legend, checkList, askClaude, store, fail, cls } from './common.js';
import { save } from './stats.js';
import { newMatch, addHand, getHand } from './record.js';
import { withTerms } from './terms.js';
import { buildFrames, SPEEDS } from './replay.js';
import { Stage } from './stage.js';

const BASE = { players: 6, open: 2.5, ante: 0, rake: 0.05, rake_cap: 3, entrants: 100, level_hands: 10, stage: 'start', opponent: 'mixed', custom: { loose: 0, aggressive: 0, bluff: 0, sticky: 0 }, target: 1.5, limit: 3, two_sizes: false, skip_easy: true, bb_ante: false, levels: [], seats: 0, prizes: [], paid: 0, preset: '' };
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
const SHORT = { ...PRESET.mtt, ante: 1, bb_ante: true, open: 1, chip: 200, seats: 4 };
const MATCHES = [
  { id: 'short', name: '短期決戦トーナメント', about: '12 人、40BB。4 人卓で始まり、残り 6 人で 1 卓に。6 位まで入賞', rules: { ...SHORT, entrants: 12, stack: 40, levels: ladder(steps(13, (i) => (i > 9 ? 4 : 6))), prizes: [25, 17, 10, 5, 4, 3], paid: 6 } },
  { id: 'short_hard', name: '短期決戦トーナメント・上級', about: '12 人、50BB。序盤のブラインドが速く上がり、後半が長い。6 位まで入賞', rules: { ...SHORT, entrants: 12, stack: 50, levels: ladder(steps(13, (i) => (i < 3 ? 4 : 6))), prizes: [12, 8, 5, 3, 2, 2], paid: 6 } },
  { id: 'short_easy', name: '短期決戦トーナメント・入門', about: '8 人、40BB。4 人卓で始まり、残り 6 人で 1 卓に。4 位まで入賞', rules: { ...SHORT, entrants: 8, stack: 40, levels: ladder(steps(9, (i) => (i > 5 ? 4 : 6))), prizes: [32, 23, 14, 7, 2, 2, 1], paid: 4 } },
  { id: 'deep', name: 'アンティ付きディープリング', about: '6 人、250BB。全員が毎回 0.5BB のアンティを払うので、参加する価値が高い。レーキ 5%', rules: { ...PRESET.ring, stack: 250, ante: 0.5, open: 1, rake: 0.05, rake_cap: 20 } },
  { id: 'winner', name: '1 位総取り S&G', about: '6 人、25BB。賞は 1 位だけ。浅いスタックで始まる短い勝負', rules: { ...PRESET.sng, players: 6, stack: 25, ante: 0.125, open: 1, chip: 200, level_hands: 8, prizes: [1], paid: 1 } },
];
/** 記録に付ける名前。形式のルールを変えていたら、それも書く */
const titleOf = () => {
  const m = MATCHES.find((x) => x.id === rules.preset);
  return m && m.name + (Object.keys(m.rules).some((k) => !(k in own()) && JSON.stringify(m.rules[k]) !== JSON.stringify(rules[k]) && k !== 'preset') ? ' (変更あり)' : '');
};
const SPEED = { fast: [1.5, 3, false], standard: [0.7, 7, false], precise: [0.3, 25, true] };
const speedOf = () => (rules.manual ? 'manual' : Object.keys(SPEED).find((k) => SPEED[k][0] === rules.target && SPEED[k][1] === rules.limit) || 'manual');
const FORMAT = { ring: 'リングゲーム', sng: 'S&G', mtt: 'MTT' };
const ABOUT = {
  ring: '毎ハンド同じスタックに戻るキャッシュゲーム。',
  sng: '1 卓のトーナメント。4 人以上は上位 2 人が入賞 (65% / 35%)、3 人以下は 1 位が総取り。',
  mtt: '上位約 15% が入賞。入賞が近づくと賞金期待値 (ICM) で採点します。',
};
let root, rules, view, busy = false, instant = store.get('instant', true), auto = store.get('auto', true), hint = null, open = null, hinted = new Set(), lesson = null;
let motion = store.get('motion', matchMedia('(prefers-reduced-motion: reduce)').matches ? 'off' : 'normal');
let shown = { hand: -1, n: 0, graded: 0 }, ui = null, playing = false, quiet = 0, drawer = store.get('drawer', false), popped = false;

/** 金額の単位。チップの数は「BB の何倍か」に、今のレベルの 1BB のチップ数を掛けて出す */
let unit = store.get('unit', 'bb');
const chipBB = () => Math.max(1, rules.chip || 100) * (view?.scale || 1);
const whole = (x) => Math.round(x).toLocaleString('en-US');
const money = (x) => (unit === 'chip' ? whole(x * chipBB()) : num(x));
const suffix = () => (unit === 'chip' ? '' : 'BB');
function setUnit(u) {
  unit = u;
  store.set('unit', u);
  if (!ui) return;
  ui.stage.relabel();
  render();
  if (playing) trail(shown.at);
}

/** 記録中の対戦の番号、今のハンドを記録したか、巻き戻して打ち直したハンドか */
let match = null, kept = false, redo = false;
/** 見返している間の状態 { frames, k, live, from, seqs, seq, back, redraw } */
let look = null;
const keep = (v, extra) => (match === null ? null : addHand(match, v, extra).catch(fail));
const start = async (args, title) => {
  const v = await invoke('play_new', args);
  match = await newMatch(rules, title).catch((e) => { fail(e); return null; });
  redo = false;
  return v;
};

let foes = [];
let loaded = null;
export async function initPlay(r) {
  root = r;
  loaded = invoke('personas').then((x) => { foes = x; }, fail);
  await loaded;
  if (view) return;
  rules = { ...PRESET.ring, ...store.get('rules', {}) };
  setup();
}

/** レッスンの練習から始める */
export async function practice(change, note) {
  await loaded;
  const { format, ...rest } = change;
  rules = { ...PRESET[format || 'ring'], target: rules.target, limit: rules.limit, two_sizes: rules.two_sizes, ...rest };
  lesson = note;
  hinted.clear(); hint = open = null;
  leave();
  root.replaceChildren(el('p.dim', null, '準備中…'));
  try { await update(await start({ rules }, note.title)); } catch (e) { fail(e); setup(); }
}

/** 対戦形式を選び直しても変えない、相手と計算の設定 */
const own = () => Object.fromEntries(['opponent', 'custom', 'target', 'limit', 'two_sizes', 'skip_easy'].map((k) => [k, rules[k]]));

function setup() {
  leave();
  if (lesson) { lesson = null; rules = { ...PRESET.ring, ...store.get('rules', {}) }; }
  const f = rules.format;
  const input = (label, key, props, note) => el('label', null, el('span', null, withTerms(label)),
    el('input', { type: 'number', value: rules[key], ...props, onchange: (e) => { rules[key] = Number(e.target.value); } }), note && el('small', null, withTerms(note)));
  const pick = (label, key, opts, note) => el('label', null, el('span', null, withTerms(label)),
    el('select', { onchange: (e) => { rules[key] = isNaN(e.target.value) ? e.target.value : Number(e.target.value); } },
      Object.entries(opts).map(([v, t]) => el('option', { value: v, selected: String(rules[key]) === v }, t))), note && el('small', null, withTerms(note)));
  const stack = input(f === 'ring' ? 'スタック (BB)' : '開始スタック (BB)', 'stack', { min: 5, max: 300 });
  const chip = unit === 'chip' && input(f === 'ring' ? '1BB のチップ数' : '最初の 1BB のチップ数', 'chip', { min: 2, max: 100000 }, f !== 'ring' && 'ブラインドが上がると、1BB のチップ数も増えます');
  if (chip) {
    const total = el('small');
    const count = () => { total.textContent = `= ${whole(rules.stack * Math.max(1, rules.chip || 100))} チップ`; };
    count(); stack.append(total);
    for (const x of [stack, chip]) x.addEventListener('change', count);
  }
  const err = el('p.err');
  const begin = async () => {
    first.disabled = true; first.textContent = '準備中…'; err.textContent = '';
    store.set('rules', rules); store.set('instant', instant); store.set('auto', auto); store.set('welcomed', true);
    try { hinted.clear(); hint = open = null; await update(await start({ rules }, titleOf())); }
    catch (e) { err.textContent = e?.message || e; first.disabled = false; first.textContent = '対戦を始める'; }
  };
  const first = el('button.main', { onclick: begin }, '対戦を始める');
  const quick = async (e) => {
    rules = { ...PRESET.ring };
    e.target.disabled = true; e.target.textContent = '準備中…';
    await begin();
    if (e.target.isConnected) { e.target.disabled = false; e.target.textContent = 'おすすめ設定ですぐ始める'; }
  };
  root.replaceChildren(...[
    el('div.panel.welcome', null, el('div', null, el('h2', null, store.get('welcomed', false) ? 'すぐに打つ' : 'はじめての方へ'),
      store.get('welcomed', false) ? el('p', null, '6 人のリングゲーム、100BB、いろいろな癖の相手と打ちます。') : el('ol', null,
        el('li', null, '配られた 2 枚を見て、表示されたボタンから行動を選びます。'),
        el('li', null, '選ぶたびに採点と、その行動がなぜ良い・悪いのかの検証が右に出ます。'),
        el('li', null, 'もっと知りたい時は、局面のデータを Claude に渡して解説を聞けます。'),
        el('li', null, '点線の付いた言葉を押すと、意味が出ます。'))),
      el('button.main', { onclick: quick }, 'おすすめ設定ですぐ始める')),
    el('h1', null, '対戦形式を選ぶ'),
    el('div.foes.matchup', null, MATCHES.map((m) => el('button', { 'aria-pressed': String(rules.preset === m.id), onclick: () => { rules = { ...rules, ...m.rules, ...own(), preset: m.id }; setup(); } }, el('b', null, m.name), el('small', null, m.about)))),
    el('h1', null, rules.preset ? '細かく変える' : '自分で設定する'),
    el('div.row', null, Object.keys(FORMAT).map((k) => el('button', { 'aria-pressed': String(k === f), onclick: () => { rules = { ...rules, ...PRESET[k], ...own() }; setup(); } }, FORMAT[k]))),
    el('p.dim', null, withTerms(f !== 'ring' && rules.prizes.length ? '入賞の順位と賞の比率は下のとおりです。人数が少ないので、最初から賞金期待値 (ICM) で採点します。' : ABOUT[f])),
    el('div.form', null,
      f !== 'mtt' && pick('人数', 'players', { 2: '2 人', 3: '3 人', 4: '4 人', 5: '5 人', 6: '6 人' }),
      f === 'mtt' && input('参加人数', 'entrants', { min: 7, max: 1000 }),
      stack,
      el('label', null, el('span', null, '金額の表示'), el('select', { onchange: (e) => { setUnit(e.target.value); setup(); } },
        [['bb', 'BB (ブラインドの何倍か)'], ['chip', 'チップの数']].map(([v, t]) => el('option', { value: v, selected: v === unit }, t))), el('small', null, 'プレイ中も B キーで切り替えられます')),
      chip,
      f !== 'ring' && pick('開始する場面', 'stage', f === 'mtt' ? { start: '最初から', bubble: 'バブル付近', final: 'ファイナルテーブル (6 人)' } : { start: '最初から', bubble: 'バブル付近', final: '入賞後' }),
      f !== 'ring' && !rules.levels.length && input('ブラインドの上昇間隔 (ハンド)', 'level_hands', { min: 1, max: 200 }),
      f === 'mtt' && pick('1 卓の人数', 'seats', { 0: '6 人', 5: '5 人', 4: '4 人', 3: '3 人' }, '残りが 6 人以下になると 1 卓にまとまります'),
      el('label', null, el('span', null, 'オープンサイズ (BB)'), el('input', { type: 'number', min: 1, max: 5, step: 0.1, value: rules.open, onchange: (e) => { rules.open = Number(e.target.value); setup(); } }),
        el('small', null, rules.open === 1 ? 'リンプ (BB と同額) で参加します。後ろの席はレイズか降りるか、BB はチェックかレイズを選びます' : '1 にすると、レイズの代わりにリンプ (BB と同額) で参加します')),
      input('アンティ (1 人、BB)', 'ante', { min: 0, max: 1, step: 0.025 }),
      el('label', null, el('span', null, 'アンティを払う人'), el('select', { onchange: (e) => { rules.bb_ante = e.target.value === '1'; } }, el('option', { value: '0', selected: !rules.bb_ante }, '全員'), el('option', { value: '1', selected: rules.bb_ante }, 'BB の席だけ'))),
      f === 'ring' && el('label', null, el('span', null, 'レーキ (%)'), el('input', { type: 'number', min: 0, max: 10, step: 0.5, value: rules.rake * 100, onchange: (e) => { rules.rake = e.target.value / 100; } })),
      f === 'ring' && input('レーキ上限 (BB)', 'rake_cap', { min: 0, max: 20, step: 0.5 }),
      el('label', null, el('span', null, '計算の優先'), el('select', { onchange: (e) => {
        rules.manual = e.target.value === 'manual';
        if (!rules.manual) [rules.target, rules.limit, rules.two_sizes] = SPEED[e.target.value];
        setup();
      } }, Object.entries({ fast: '速さ優先 (誤差 1.5% まで)', standard: '標準 (誤差 0.7% まで)', precise: '正確さ優先 (誤差 0.3% まで)', manual: '自分で決める' }).map(([v, t]) => el('option', { value: v, selected: speedOf() === v }, t))),
        el('small', null, `フロップの計算は最長 ${rules.limit} 秒。考えている間に先読みするので、待ち時間はもっと短くなります`)),
      speedOf() === 'manual' && input('許容する誤差 (ポット比 %)', 'target', { min: 0.05, max: 10, step: 0.05 }, '小さいほど正確。時間内に届かなければ、その時点の結果を使い、実際の誤差を採点に表示します'),
      speedOf() === 'manual' && input('フロップ計算の上限 (秒)', 'limit', { min: 0.5, max: 300, step: 0.5 }),
      speedOf() === 'manual' && el('label.check', null, el('input', { type: 'checkbox', checked: rules.two_sizes, onchange: (e) => { rules.two_sizes = e.target.checked; } }), 'フロップのベットサイズを 2 種類にする'),
      el('label', null, el('span', null, '採点と分析を出す時'), el('select', { onchange: (e) => setWhen(e.target.value === '1') },
        el('option', { value: '1', selected: instant }, '操作のたびに'), el('option', { value: '0', selected: !instant }, 'ハンドの最後にまとめて')), el('small', null, 'プレイ中も、画面の上で切り替えられます')),
      el('label.check', null, el('input', { type: 'checkbox', checked: rules.skip_easy, onchange: (e) => { rules.skip_easy = e.target.checked; } }), '明らかなフォールドは自動で飛ばす'),
      el('label.check', null, el('input', { type: 'checkbox', checked: auto, onchange: (e) => { auto = e.target.checked; } }), '正しく降りたら、すぐ次のハンドへ進む')),
    f !== 'ring' && rules.levels.length > 0 && el('p.dim', null, 'ブラインドの進み方: ', rules.levels.map((l) => `${whole(l.sb * l.bb * rules.chip)}/${whole(l.bb * rules.chip)} (${l.hands} ハンド)`).join(' → ')),
    f !== 'ring' && rules.prizes.length > 0 && el('p.dim', null, '賞の比率: ', rules.prizes.map((p, i) => `${i + 1} 位 ${pct(p / rules.prizes.reduce((a, b) => a + b))}`).join('、')),
    el('h2', null, '相手の傾向'),
    el('p.dim', null, 'プレイ中は席名だけを表示し、性格は伏せます。打ち方から読み、ハンド終了後の分析で答え合わせができます。'),
    el('div.foes', null, [{ id: 'mixed', kind: 'いろいろな相手', about: '席ごとに違う性格の相手と打つ' }, ...foes, { id: 'custom', kind: '自分で設定', about: '4 つの傾向を自分で決める' }].map((p) =>
      el('button', { 'aria-pressed': String(rules.opponent === p.id), onclick: () => { rules.opponent = p.id; setup(); } }, el('b', null, p.kind), el('small', null, p.about)))),
    rules.opponent === 'custom' && el('div.form', null, [['loose', 'プリフロップの参加', '絞る', '広い'], ['aggressive', '攻める度合い', '受け身', '攻撃的'], ['bluff', 'ブラフ', '少ない', '多い'], ['sticky', 'ベットへの対応', 'すぐ降りる', '降りない']].map(([k, t, a, b]) =>
      el('label', null, el('span', null, t), el('input', { type: 'range', min: -1, max: 1, step: 0.1, value: rules.custom[k], oninput: (e) => { rules.custom = { ...rules.custom, [k]: Number(e.target.value) }; } }), el('small', { style: 'display:flex;justify-content:space-between' }, el('span', null, a), el('span', null, '均衡'), el('span', null, b))))),
    el('p.dim', null, '採点は均衡戦略が基準です。それとは別に、フロップ以降は「この相手に合わせるとどれだけ得か」を、ハンド終了後の分析に表示します。'),
    first, err].filter(Boolean));
}

// ---- 卓の画面。最初の 1 回だけ組み立て、あとは中身を入れ替える
function enter() {
  if (ui) return;
  shown = { hand: -1, n: 0, graded: 0 }; // 前の対戦と同じハンド番号でも、席から描き直す
  const stage = new Stage();
  stage.money = money;
  stage.unit = () => (unit === 'chip' ? '' : ' BB');
  ui = {
    stage, head: el('div.info'), note: el('div.note'), pad: el('div.pad'), log: el('div.trail'), mark: el('div.mark'), units: el('div.units'), side: el('aside.drawer'),
    hint: el('button', { onclick: askHint, title: 'H キー' }, 'ヒント', el('kbd', null, 'H')),
    more: el('button', { onclick: () => toggle(), title: 'E キー' }, '分析', el('kbd', null, 'E')),
  };
  stage.node.append(ui.pad, ui.log, ui.mark, ui.units);
  stage.box.addEventListener('click', (e) => { if (playing && !e.target.closest('button')) stop(); });
  const speed = el('select', { 'aria-label': '動きの速さ', onchange: (e) => { motion = e.target.value; store.set('motion', motion); e.target.blur(); } }, Object.entries(SPEEDS).map(([v, [t]]) => el('option', { value: v, selected: v === motion }, `動き: ${t}`)));
  const when = el('select', { 'aria-label': '採点と分析を出す時', title: '採点と分析を、操作のたびに出すか、ハンドの最後にまとめて出すか', onchange: (e) => { e.target.blur(); setWhen(e.target.value === '1'); } },
    el('option', { value: '1', selected: instant }, '採点: 操作ごと'), el('option', { value: '0', selected: !instant }, '採点: 最後に'));
  root.replaceChildren(
    el('header.bar', null,
      el('button', { 'aria-label': 'メニューを開く', title: 'メニュー', onclick: () => document.body.classList.toggle('menu') }, '☰'), ui.head, ui.note,
      el('div.tools', null, when, speed, ui.hint, ui.more, el('button', { onclick: setup }, 'ルールを変える'))),
    el('div.floor', null, stage.box, ui.side));
  root.classList.add('arena');
}
function leave() {
  ui = look = null;
  playing = false;
  root.classList.remove('arena');
  document.body.classList.remove('menu');
}
/** 採点と分析を出す時。操作ごとなら分析欄を開いたまま、まとめてならハンドが終わるまで閉じておく */
function setWhen(each) {
  instant = each;
  store.set('instant', each);
  popped = false;
  drawer = each;
  store.set('drawer', each);
  if (ui && !root.hidden) render();
}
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
  if (popped && !v.result) { popped = false; drawer = store.get('drawer', false); }
  if (shown.hand !== v.hand_no) { shown = { hand: v.hand_no, n: 0, graded: 0 }; kept = redo = false; ui.stage.setup(v); }
  if (v.result && !kept) {
    kept = true;
    if (v.records.length) save(v, rules, hinted, redo);
    keep(v, { redo });
  }
  ui.stage.view = v;
  view = v;
  if (instant && v.records.length > shown.graded) grade(r);
  shown.graded = v.records.length;
  // 正しいプリフロップのフォールドは振り返る点が少ないので、止めずに次へ
  if (auto && instant && !redo && v.result && !v.finished && v.records.length === 1 && r.street === 'preflop' && r.choices[r.chosen].action === 'fold' && ['best', 'good'].includes(r.grade)) return call('play_next');
  await play(buildFrames(v));
  if (ui !== mine) return;
  // まとめて見る設定では、ハンドが終わった時に分析欄を開いて全部の判断を並べる
  if (!instant && v.result && v.records.length && !drawer) drawer = popped = true;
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
  const top = r.choices.reduce((b, c) => (c.ev > b.ev ? c : b));
  const e = el('div', null, el('p', null, el('b.' + r.grade, null, GRADE[r.grade]), r.loss >= 0.05 && ` EV −${r.loss.toFixed(2)}BB`), r.loss >= 0.05 && el('p', null, `一番良い手は${actionLabel(top.action, top.amount, money)}`));
  ui.mark.replaceChildren(e);
  e.animate([{ opacity: 0, transform: 'translateY(8px)' }, { opacity: 1, transform: 'none', offset: 0.08 }, { opacity: 1, offset: 0.85 }, { opacity: 0 }], { duration: 2400, fill: 'forwards' });
}

async function call(cmd, args) {
  if (busy) return;
  busy = true;
  hint = null; open = null;
  const mine = ui;
  const keep = view;
  let moving = null, slow = null;
  if (cmd === 'play_act') {
    // 計算を待たずに、自分の行動をすぐ場に出す
    const [action, x] = view.decision.actions[args.action];
    const me = view.seats.find((q) => q.hero);
    const amount = action === 'call' ? me.bet + view.decision.to_call : action === 'fold' || action === 'check' ? 0 : x;
    view = { ...view, decision: null, log: [...view.log, { street: view.street, pos: me.pos, action, amount }] };
    ui.stage.view = view;
    moving = Promise.resolve().then(() => play(buildFrames(view))).catch((e) => { console.error(e); if (ui === mine) playing = false; });
  } else render();
  slow = setTimeout(() => ui === mine && ui.pad.replaceChildren(el('p.wait', null, cmd === 'play_next' ? '次のハンドを配っています' : '相手が考えています')), moving ? 650 : 200);
  let v, error;
  try { v = await invoke(cmd, args); } catch (e) { error = e; }
  await moving;
  clearTimeout(slow);
  busy = false;
  if (ui !== mine) return; // 待つ間に設定へ戻った
  if (error === undefined) return update(v);
  fail(error);
  view = keep;
  ui.stage.view = keep;
  const f = buildFrames(keep);
  shown.n = f.length;
  ui.stage.paint(f.at(-1));
  render();
}

// ---- 見返しと巻き戻し
/** 記録したハンドを卓に開く。end = 最後の場面から開く (続きから打つ時) */
export async function review({ match: id, seq, end }) {
  let h;
  try { h = await getHand(id, seq); } catch (e) { return fail(e); }
  if (ui && playing) ui.stage.skip();
  // 進行中の対戦があれば、閉じた時にそこへ戻る
  const back = look?.from ? look.back : ui && view ? { rules, view, lesson } : null;
  lesson = null;
  rules = h.match.rules;
  enter();
  openLook(h.view, { from: h, back, end });
}
function openLook(v, { from = null, back = null, end = !from } = {}) {
  hint = open = null;
  view = v;
  const frames = buildFrames(v);
  look = { frames, k: end ? frames.length - 1 : 0, from, back, redraw: look?.redraw || false };
  ui.stage.view = v;
  ui.stage.setup(v);
  step(look.k);
}
function step(k) {
  look.k = Math.max(0, Math.min(look.frames.length - 1, k));
  const f = look.frames[look.k];
  ui.stage.paint(f);
  shown.at = f.i;
  // 分析欄には、この場面までの最後の判断を出す
  const n = judged().filter((i) => i <= f.i).length;
  open = n ? n - 1 : null;
  render();
}
const hero = () => view.seats.find((x) => x.hero);
/** 採点した判断ごとの、記録の中での位置。選択肢が 1 つで自動で進んだ行動は採点がないので飛ばす */
function judged() {
  const out = [], raise = (a) => (a === 'allin' ? 'raise' : a);
  view.log.forEach((e, i) => {
    const r = view.records[out.length];
    if (r && e.pos === r.pos && e.street === r.street && raise(e.action) === raise(r.choices[r.chosen].action)) out.push(i);
  });
  return out;
}
function closeLook() {
  const b = look.back, from = look.from;
  look = null; open = null;
  if (from && !b) { view = null; rules = { ...PRESET.ring, ...store.get('rules', {}) }; setup(); return document.dispatchEvent(new CustomEvent('goto', { detail: 'records' })); }
  if (b) { rules = b.rules; view = b.view; lesson = b.lesson; }
  ui.stage.view = view;
  ui.stage.setup(view);
  const f = buildFrames(view);
  shown = { hand: view.hand_no, n: f.length, graded: view.records.length, at: f.at(-1).i };
  ui.stage.paint(f.at(-1));
  render();
}
/** コマの説明 */
function caption(f) {
  const e = view.log[f.i];
  if (f.type === 'deal') return '配られたところ';
  if (f.type === 'gather') return 'ベットをポットへ集める';
  if (f.type === 'board') return `${{ 3: 'フロップ', 4: 'ターン', 5: 'リバー' }[f.board]}が開く`;
  if (f.type === 'reveal') return '手札を見せ合う';
  if (f.type === 'win') return 'ハンド終了';
  return `${STREET[e.street]}: ${e.pos === hero().pos ? 'あなた' : name(e.pos)}の${ACTION[e.action]}${e.amount > 0 ? ' ' + money(e.amount) : ''}`;
}
/** この場面から再開できるか。できない時は理由を返す */
function blocked() {
  const f = look.frames[look.k], acts = view.log.filter((e) => e.street !== 'end').length;
  const over = view.result && f.i + 1 >= acts;
  if (over && view.finished) return 'トーナメントはここで終わっています';
  if (!view.save && look.from) return 'この記録からは再開できません';
  if (!look.from && f.i + 1 >= acts && !(look.redraw && !view.result)) return 'ここが最新の場面です';
  return '';
}
async function resume() {
  if (busy || blocked()) return;
  const f = look.frames[look.k], k = look.k, from = look.from, v = view, redraw = look.redraw;
  const acts = v.log.filter((e) => e.street !== 'end'), upto = f.i + 1;
  const done = !!v.result && upto >= acts.length;
  busy = true;
  render();
  const slow = setTimeout(() => ui?.pad.replaceChildren(el('p.wait', null, 'この場面を計算し直しています')), 200);
  let w;
  try {
    if (from) {
      w = await invoke('play_resume', { save: v.save, past: acts.slice(0, upto), seen: f.board, redraw, done });
      // 最後のハンドの続きなら同じ対戦に足す。それ以外は、元の記録を残して枝分かれさせる
      const same = done && from.seq === from.seqs.at(-1);
      match = same ? from.match.id : await newMatch(rules, from.match.title, { match: from.match.id, seq: from.seq, hand: v.hand_no });
      hinted.clear();
    } else {
      if (!v.result) await keep(v, { cut: true, redo, save: await invoke('play_save') });
      w = await invoke('play_rewind', { upto, seen: f.board, redraw });
      for (const h of [...hinted]) { const [a, b] = h.split(':').map(Number); if (a === v.hand_no && b >= w.records.length) hinted.delete(h); }
    }
  } catch (e) { clearTimeout(slow); busy = false; fail(e); return render(); }
  clearTimeout(slow);
  busy = false;
  look = null; open = null;
  shown = { hand: v.hand_no, n: k + 1, graded: w.records.length, at: f.i };
  if (done) { kept = true; view = v; return call('play_next'); }
  kept = false; redo = true;
  ui.stage.view = w;
  ui.stage.setup(w);
  ui.stage.paint(f);
  view = w;
  await update(w);
}
/** 見返している間の操作盤 */
function lookPad() {
  if (busy) return [];
  const f = look.frames[look.k], why = blocked(), n = look.frames.length;
  const done = view.result && f.i + 1 >= view.log.filter((e) => e.street !== 'end').length;
  return [
    el('div.where', null, el('b', null, caption(f)), el('span', null, `${look.k + 1} / ${n}`)),
    el('input', { type: 'range', min: 0, max: n - 1, value: look.k, 'aria-label': '場面', oninput: (e) => { const v = Number(e.target.value); step(v); ui.pad.querySelector('input[type=range]')?.focus(); } }),
    !done && el('label.check', { title: 'まだ見えていないカードと相手の手札を、ここまでの行動に合うように引き直します。答えを知らない状態で打ち直せます' }, el('input', { type: 'checkbox', checked: look.redraw, onchange: (e) => { look.redraw = e.target.checked; render(); } }), '相手の手札とこの先のカードを引き直す'),
    el('div.main', null,
      el('button.go.step', { onclick: () => step(look.k - 1), disabled: look.k === 0, 'aria-label': '1 つ前へ' }, el('b', null, '◀')),
      el('button.go.step', { onclick: () => step(look.k + 1), disabled: look.k === n - 1, 'aria-label': '1 つ先へ' }, el('b', null, '▶')),
      el('button.go.wide.next', { onclick: resume, disabled: !!why, title: why }, el('b', null, why && !look.from ? 'ここが最新' : done ? '次のハンドから再開' : 'ここから再開'), !why && el('kbd', null, 'Enter'))),
  ];
}

async function askHint() {
  if (!view?.decision || busy || playing || look) return;
  if (hint) return toggle();
  const at = `${view.hand_no}:${view.records.length}`, mine = view;
  ui.hint.disabled = true;
  try {
    const h = await invoke('play_explain');
    if (view === mine) { hint = h; hinted.add(at); drawer = true; }
  } catch (e) { fail(e); }
  if (ui) render();
}

/** ベットの大きさを、額と一緒に「ポットの何割か」「何倍か」で示す */
function scale(a, x) {
  const top = Math.max(...view.seats.map((s) => s.bet));
  if (a === 'allin') return '全額';
  if (a === 'bet') return pct(x / view.pot, 0);
  return view.street === 'preflop' && top <= 1 && !view.log.some((e) => e.action === 'limp') ? 'オープン' : `×${num(x / top)}`;
}

/** 右下の操作盤。降りる・受けるを大きく、上げる額はその上に並べる */
function pad() {
  const d = view.decision;
  if (look) return lookPad();
  if (playing || busy) return [];
  if (d) {
    const go = (i) => () => call('play_act', { action: i });
    let n = 0;
    const big = [], sizes = [];
    d.actions.forEach(([a, x], i) => {
      if (a === 'fold') big.push(el('button.go.a-fold', { onclick: go(i) }, el('b', null, 'フォールド'), el('kbd', null, 'F')));
      else if (a === 'check') big.push(el('button.go.wide.a-check', { onclick: go(i) }, el('b', null, 'チェック'), el('kbd', null, 'C')));
      else if (a === 'call') big.push(el('button.go.wide.a-call', { onclick: go(i) }, el('b', null, 'コール'), el('span', null, '+' + money(d.to_call)), el('kbd', null, 'C')));
      else if (a === 'limp') big.push(el('button.go.wide.a-limp', { onclick: go(i), title: 'BB と同額を出して参加する' }, el('b', null, 'リンプ'), el('span', null, money(x)), el('kbd', null, 'C')));
      else sizes.push(el('button.size.a-' + (a === 'allin' ? 'allin' : 'raise'), { onclick: go(i), title: actionLabel(a, x, money) }, el('small', null, scale(a, x)), el('b', null, money(x)), el('kbd', null, ++n)));
    });
    // 上げる額が 1 つしかなく受ける選択肢も無い時 (オープンなど) は、大きいボタンにする
    const only = d.actions.filter(([a]) => !['fold', 'check', 'call', 'limp'].includes(a));
    if (only.length === 1 && d.actions.every(([a]) => a === 'fold' || a === only[0][0])) {
      const [a, x] = only[0];
      big.push(el('button.go.wide.a-' + (a === 'allin' ? 'allin' : 'raise'), { onclick: go(d.actions.indexOf(only[0])) }, el('b', null, ACTION[a]), el('span', null, money(x)), el('kbd', null, '1')));
      sizes.length = 0;
    }
    return [sizes.length && el('div.sizes', null, el('span', null, ACTION[d.actions.find(([a]) => a === 'bet' || a === 'raise')?.[0] || 'allin']), sizes), el('div.main', null, big)];
  }
  if (!view.result) return [];
  const r = view.result, t = view.tourney;
  return [
    el('div.outcome', null, el('span', null, view.finished ? `${t.place} 位で終了` : 'このハンド'), el('b' + (r.net >= 0 ? '.plus' : '.minus'), null, `${r.net >= 0 ? '+' : '−'}${money(Math.abs(r.net))}${suffix()}`),
      view.finished && t.prize > 0 && el('span', null, `賞金総額の ${pct(t.prize)}`)),
    view.records.length > 0 && el('div.grades', null, worst(view.records).map((i) => el('button.' + view.records[i].grade, { onclick: () => { open = i; toggle(true); } }, el('small', null, STREET[view.records[i].street]), GRADE[view.records[i].grade]))),
    el('div.main', null, el('button.go', { onclick: () => toggle() }, el('b', null, '分析'), el('kbd', null, 'E')),
      view.finished ? el('button.go.wide.next', { onclick: setup }, el('b', null, '設定に戻る')) : el('button.go.wide.next', { onclick: () => call('play_next') }, el('b', null, '次のハンド'), el('kbd', null, 'Space'))),
  ];
}

/** ストリートごとに、一番損の大きかった判断 */
const worst = (rs) => Object.keys(STREET).map((s) => rs.reduce((b, r, i) => (r.street === s && (b < 0 || r.loss / r.pot > rs[b].loss / rs[b].pot) ? i : b), -1)).filter((i) => i >= 0);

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

function render() {
  if (!ui) return;
  const t = view.tourney;
  ui.head.replaceChildren(el('b', null, FORMAT[rules.format]), t
    ? `残り ${t.remaining}/${t.entrants} 人　入賞 ${t.paid} 人　平均 ${money(t.average)}${suffix()}　レベル ${t.level} (あと ${t.next_level_in} ハンド)${t.icm ? '　ICM で採点' : ''}`
    : `ハンド ${view.hand_no}`, view.skipped > 0 ? el('small', null, `明らかなフォールド ${view.skipped} 回を省略`) : '');
  if (look?.from) {
    const { seqs, seq, match: m } = look.from, at = seqs.indexOf(seq);
    const go = (i) => () => review({ match: m.id, seq: seqs[i] });
    ui.note.replaceChildren(el('b', null, `ハンド ${view.hand_no} の記録`), el('button', { onclick: go(at - 1), disabled: at <= 0 }, '前のハンド'), el('button', { onclick: go(at + 1), disabled: at >= seqs.length - 1 }, '次のハンド'));
  } else ui.note.replaceChildren(...(lesson ? [el('b', null, lesson.title), el('span', null, lesson.focus), el('button', { onclick: () => document.dispatchEvent(new CustomEvent('goto', { detail: 'lessons' })) }, 'レッスンに戻る')] : []));
  ui.note.hidden = !lesson && !look?.from;
  ui.pad.replaceChildren(...pad().filter(Boolean));
  ui.units.replaceChildren(el('div', { role: 'group', 'aria-label': '金額の表示', title: 'B キー' }, [['bb', 'BB'], ['chip', 'チップ']].map(([v, x]) => el('button', { 'aria-pressed': String(v === unit), onclick: (e) => { e.target.blur(); setUnit(v); } }, x))),
    el('button.rewind', { 'aria-pressed': String(!!look), title: 'R キー', disabled: playing || busy, onclick: () => (look ? closeLook() : openLook(view)) }, look ? '見返しを閉じる' : '巻き戻す', el('kbd', null, 'R')),
    unit === 'chip' ? el('span', null, `ブラインド ${money(view.blinds[0])} / ${money(1)}${view.blinds[1] > 0 ? `　アンティ ${money(view.blinds[1])}${view.bb_ante ? ' (BB の席だけ)' : ''}` : ''}`) : '');
  ui.stage.turn(view.decision && !playing && !busy && !look ? view.seats.find((x) => x.hero).pos : null);
  ui.hint.disabled = !view.decision || playing || busy || !!look;
  ui.more.setAttribute('aria-pressed', String(drawer));
  if (!playing) trail(look ? look.frames[look.k].i : Infinity);
  ui.side.hidden = !drawer;
  if (drawer) { const y = ui.side.scrollTop; ui.side.replaceChildren(...side()); ui.side.scrollTop = y; }
}

/** 右の分析欄 */
function side() {
  const rs = view.records, out = [];
  if (view.decision && !playing && !look) {
    out.push(el('h2', null, 'この局面の理由を調べる'));
    if (hint) out.push(checkList(hint.checks), el('h2', null, 'Claude に解説してもらう'), askClaude(hint.prompt));
    else out.push(el('p.dim', null, '行動する前でも、理由の検証結果と Claude に渡すデータを見られます。答えが分かるため、成績には「ヒントあり」と記録します。'), el('button', { onclick: askHint }, 'ヒントを見る'));
  }
  if (rs.length && (instant || (view.result && !playing))) {
    const i = open ?? (instant || look ? rs.length - 1 : worstOf(rs));
    const all = view.result && rs.length > 1;
    if (all) out.push(summary(rs, i));
    if (all) out.push(el('h2', null, `${STREET[rs[i].street]}の判断`));
    else out.push(el('h2', null, '採点'), el('div.row', null, rs.map((r, k) =>
      el('button', { 'aria-pressed': String(k === i), onclick: () => { if (look) return step(frameOf(k)); open = k; render(); } }, `${STREET[r.street]} `, el('span', null, GRADE[r.grade])))));
    out.push(recordView(rs[i], unit === 'chip' ? (x) => `${money(x)} (${num(x)}BB)` : num));
  } else if (!view.decision || playing) out.push(el('p.dim', null, view.result && !playing ? 'このハンドでは判断する場面がありませんでした。' : instant ? '採点は、行動の後にここへ出ます。' : '採点と分析は、ハンドが終わってからまとめて出ます。'));
  if (view.result && !playing) out.push(el('details.secret', null, el('summary', null, 'この卓の相手の性格 (答え合わせ)'),
    el('p.dim', null, '同じ相手と打ち続けるので、読む練習を続けたい時は開かずに進めてください。'),
    el('dl', null, view.seats.filter((x) => x.character).map((x) => [el('dt', null, `${x.name}　${x.character.kind}`), el('dd', null, x.character.about + (x.character.tilted ? '。このハンドでは荒れていました' : ''))]))));
  return out;
}

const worstOf = (rs) => rs.reduce((b, r, i) => (r.loss / r.pot > rs[b].loss / rs[b].pot ? i : b), 0);
/** ハンド全体のまとめ。行を押すと、その判断の詳しい分析に切り替わる */
function summary(rs, now) {
  const show = (c) => actionLabel(c.action, c.amount, money), total = rs.reduce((s, r) => s + r.loss, 0);
  return el('div.recap', null, el('h2', null, 'このハンドの判断'), el('table', null, el('tr', null, ['場面', 'あなた', '一番良い手', 'EV ロス', '採点'].map((x) => el('th', null, withTerms(x)))),
    rs.map((r, k) => {
      const best = r.choices.reduce((b, c) => (c.ev > b.ev ? c : b));
      return el('tr' + (k === now ? '.chosen' : ''), { onclick: () => { if (look) return step(frameOf(k)); open = k; render(); } },
        el('td', null, STREET[r.street]), el('td', null, show(r.choices[r.chosen])), el('td', null, r.loss < 0.005 ? '同じ' : show(best)), el('td', null, r.loss < 0.005 ? '0' : r.loss.toFixed(2)), el('td', null, el('span.grade.' + r.grade, null, GRADE[r.grade])));
    })), el('p.dim', null, total < 0.005 ? '損をした判断はありません。' : `EV ロスの合計は ${total.toFixed(2)}BB です。行を押すと、詳しい分析が下に出ます。`));
}

/** k 番目の判断をしたコマ */
const frameOf = (k) => { const i = judged()[k]; return Math.max(0, look.frames.findIndex((f) => f.i === i)); };

/** 1 判断の詳しい採点。復習画面でも使う */
export function recordView(r, f = num) {
  const names = r.choices.map((c) => c.action);
  const totals = names.map((_, a) => {
    let s = 0, w = 0;
    for (let c = 0; c < 169; c++) {
      const k = r.range[c] * (Math.floor(c / 13) === c % 13 ? 6 : Math.floor(c / 13) < c % 13 ? 4 : 12);
      s += k * r.grid[a * 169 + c]; w += k;
    }
    return w ? s / w : 0;
  });
  const best = Math.max(...r.choices.map((c) => c.ev));
  return el('div', null,
    el('p', null, el('span.grade.' + r.grade, null, GRADE[r.grade]), r.loss >= 0.005 ? withTerms(`　EV ロス ${r.loss.toFixed(2)}BB`) : '　EV ロスなし'),
    el('p', null, SEATS[r.pos], ' ', r.cards.map((c) => pc(c)), r.board.length ? ' ／ ' : '', r.board.map((c) => pc(c))),
    el('table', null, el('tr', null, ['アクション', 'EV', '差', '頻度'].map((x) => el('th', null, withTerms(x)))), r.choices.map((c, i) =>
      el('tr' + (i === r.chosen ? '.chosen' : ''), null, el('td', null, actionLabel(c.action, c.amount, f) + (i === r.chosen ? ' ← 選択' : '')), el('td', null, c.ev.toFixed(2)), el('td', null, (c.ev - best).toFixed(2)), el('td', null, pct(c.freq, 0))))),
    el('p.dim', null, r.accuracy == null ? 'プリフロップは簡略モデルの近似です。' : `戦略全体の計算誤差: ポットの約 ${r.accuracy < 0.1 ? r.accuracy.toFixed(2) : r.accuracy.toFixed(1)}%`),
    f !== num && el('p.dim', null, `EV と理由の検証は、ブラインドが変わっても比べられるように BB で表示します (このハンドは 1BB = ${money(1)})。`),
    r.loss < 0.005 && best - r.choices[r.chosen].ev >= 0.05 && el('p.dim', null, '選んだ行動は、均衡でも 1 割以上の頻度で使います。均衡で混ぜて使う行動の EV は本来同じなので、表に残った差は計算の粗さとみて、損に数えていません。'),
    r.foe && foeView(r, f),
    el('h2', null, '理由の検証'), checkList(r.checks),
    el('h2', null, 'Claude に解説してもらう'), askClaude(r.prompt),
    el('h2', null, withTerms('レンジ全体の戦略')), legend(names, r.choices.map((c) => c.amount), totals, f),
    strategyGrid(names, r.grid, r.range, { selected: cls(...r.cards) }));
}

/** 相手の性格と、それに合わせた打ち方。ハンド終了後の記録にだけ入っている */
function foeView(r, f) {
  const x = r.exploit, b = x && r.choices[x.best];
  return el('details.secret', null, el('summary', null, `${SEATS[r.versus]} の性格と、合わせた打ち方`),
    el('p', null, el('b', null, r.foe.kind), `　${r.foe.about}${r.foe.tilted ? '。このハンドでは荒れていました' : ''}`),
    !x ? el('p.dim', null, r.street === 'preflop' ? '合わせた打ち方の計算は、フロップ以降だけに対応しています。' : '癖のない相手なので、均衡の打ち方がそのまま最善です。')
      : [x.gain < 0.05 ? el('p', null, 'この場面では、均衡の最善手のままで十分です。')
        : el('p', null, el('b', null, actionLabel(b.action, b.amount, f)), `に変えると、均衡の最善手より ${x.gain.toFixed(2)}BB 得です。`),
        el('p.dim', null, r.choices.map((c, i) => `${actionLabel(c.action, c.amount, f)} ${x.ev[i].toFixed(2)}`).join(' ／ ')),
        el('p.dim', null, '相手がこの性格のまま打ち続ける前提の計算です。プレイ中に確信できる情報ではなく、読みが外れると損になります。')]);
}

document.addEventListener('keydown', (e) => {
  // 場面のつまみを動かした後も、矢印以外のキーは使えるようにする
  const knob = look && e.target.type === 'range' && !/^(Arrow|Home|End|Page)/.test(e.key);
  if (!ui || root.hidden || e.ctrlKey || e.metaKey || e.altKey || (/^(INPUT|SELECT|TEXTAREA)$/.test(e.target.tagName) && !knob)) return;
  const k = e.key.toLowerCase();
  const space = k === ' ' || k === 'enter';
  if (k === 'b') return setUnit(unit === 'chip' ? 'bb' : 'chip');
  if (playing) { if (space || /^[a-z0-9]$/.test(k)) { e.preventDefault(); if (!e.repeat) stop(); } return; }
  if (k === 'e') return toggle();
  if (k === 'r' && !busy) return look ? closeLook() : openLook(view);
  if (look) {
    const to = { arrowleft: look.k - 1, arrowright: look.k + 1, home: 0, end: look.frames.length - 1 }[k];
    if (to !== undefined) { e.preventDefault(); step(to); }
    else if (k === 'escape') closeLook();
    else if (k === 'enter' && !/^(BUTTON|SUMMARY)$/.test(e.target.tagName)) { e.preventDefault(); resume(); }
    return;
  }
  if (k === 'h') return void askHint();
  // ボタンにフォーカスがある時の Space / Enter は、そのボタンを押す操作
  if (busy || e.repeat || Date.now() < quiet || (space && /^(BUTTON|SUMMARY)$/.test(e.target.tagName))) return;
  const d = view.decision;
  if (!d) { if (space && view.result && !view.finished) { e.preventDefault(); call('play_next'); } return; }
  const at = (...names) => d.actions.findIndex(([a]) => names.includes(a));
  const sizes = d.actions.map(([a], i) => (['bet', 'raise', 'allin'].includes(a) ? i : -1)).filter((i) => i >= 0);
  const i = k === 'f' ? at('fold') : k === 'c' || k === ' ' ? at('check', 'call', 'limp') : k >= '1' && k <= '9' ? sizes[k - 1] ?? -1 : -1;
  if (i >= 0) { e.preventDefault(); call('play_act', { action: i }); }
});
