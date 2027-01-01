/* ログ表示の対戦画面。卓 (stage.js) と同じ操作の口を持ち、play.js からはどちらも同じように使う。

   列 = 席、行 = 時間。列は自分の左隣から時計回りに並べ、最後を自分にしてある。行動は必ず時計回りに回るので、
   時間はいつも「左から右、上から下」に進み、1 行が「前の自分の番の後に起きたことと、それへの自分の答え」になる。
   済んだハンドは同じ列のまま 1 行に畳むので、列を縦に読むと、その相手がこれまでに何をしてきたかが分かる。 */
import { tr, trc } from './i18n.js';
import { el, num, two, pct, high, foe, cardText, STREET, ACTION, GRADE } from './common.js';
import { TIME, WATCH, oddsAt, judged, loosed, whyLoose } from './replay.js';
import { card } from './stage.js';

const CARDS = { preflop: 0, flop: 3, turn: 4, river: 5 };
const NAMES = ['preflop', 'flop', 'turn', 'river'];
/** 畳んだ行で使う記号 */
const SIGN = { fold: 'F', check: 'X', call: 'C', limp: 'L', bet: 'B', raise: 'R', allin: 'A' };
/** 採点の印。色だけに頼らないように形も変える */
const MARK = { best: '✓', good: '✓', inaccuracy: '△', mistake: '✗', blunder: '✗✗', unsure: '?' };
/** 一度に並べる済んだハンドの数 */
const PAGE = 150;

const suit = (c) => el('span.s' + (c & 3), null, cardText(c));
const cards = (list) => el('span.cd', null, list.map(suit));
/** 並びが同じなら、触らない */
const put = (box, list) => { if (list.length !== box.children.length || list.some((e, i) => e !== box.children[i])) box.replaceChildren(...list); };
const signed = (x, f) => { const t = f(Math.abs(x)); return /[1-9]/.test(t) ? (x < 0 ? '−' : '+') + t : t; };
const raises = (a) => a === 'bet' || a === 'raise' || a === 'allin';

/** ログ表示に要る分だけを残した、ハンドの控え。レンジなどの重いデータは持たない */
export const slim = (v) => ({
  hand_no: v.hand_no, scale: v.scale, seats: v.seats, board: v.board, pot: v.pot, antes: v.antes, blinds: v.blinds, bb_ante: v.bb_ante, log: v.log, odds: v.odds, result: v.result, skipped: v.skipped, skipped_net: v.skipped_net, tourney: v.tourney ? 1 : 0,
  records: v.records.map(({ pos, street, choices, chosen, grade, loss, pot }) => ({ pos, street, choices, chosen, grade, loss, pot })), loose: v.loose || [],
});

/** 収支の動きの小さな線。横線は 0 */
function spark(list) {
  const W = 120, H = 20, low = Math.min(...list, 0), top = Math.max(...list, 0), y = (x) => H - 2 - ((x - low) / (top - low || 1)) * (H - 4), at = list.map((x, i) => `${((i / (list.length - 1)) * W).toFixed(1)},${y(x).toFixed(1)}`);
  const s = el('span.spark', { title: tr('収支の動き (直近 40 ハンドまで)。横線は 0 です') });
  s.innerHTML = `<svg viewBox="0 0 ${W} ${H}" width="${W}" height="${H}" aria-hidden="true"><path class="zero" d="M0 ${y(0)}H${W}"/><polyline points="${at.join(' ')}"/></svg>`;
  return s;
}

/** 自分の左隣から時計回りに並べた席。最後が自分 */
const around = (v) => { const n = v.seats.length, me = v.seats.findIndex((x) => x.hero); return v.seats.map((_, i) => v.seats[(me + 1 + i) % n]); };
/** 相手の番号。狭い列に収まるように、数字だけを四角で囲む */
const badge = (x) => !x.hero && el('span.num', { title: foe(x) }, x.player);
/** ディーラーボタンの席 */
const isButton = (x, v) => x.pos === 3 || (v.seats.length === 2 && x.pos === 4);

/** 記録を行に分ける。1 行 = 自分の番の次から、自分の番まで */
export function turnsOf(v) {
  const col = new Map(around(v).map((x, i) => [x.pos, i]));
  const bets = new Map(v.seats.map((x) => [x.pos, x.blind]));
  const rows = [];
  let pot = v.antes + v.seats.reduce((s, x) => s + x.blind, 0), last = -1;
  v.log.forEach((e, i) => {
    if (e.street === 'end') return;
    const c = col.get(e.pos);
    let row = rows.at(-1);
    if (!row || row.street !== e.street) for (const k of bets.keys()) if (row) bets.set(k, 0);
    if (!row || row.street !== e.street || c <= last) rows.push(row = { street: e.street, cells: [], pot });
    last = c;
    const top = Math.max(...bets.values()), add = raises(e.action) || e.action === 'call' || e.action === 'limp' ? e.amount - bets.get(e.pos) : 0;
    // 額の大きさ: 上げ直しは何倍か、最初のベットはポットの何割か
    const size = !raises(e.action) ? null : top > 0 ? { text: `×${num(e.amount / top, e.amount / top < 10 ? 1 : 0)}`, part: add / pot } : { text: pct(e.amount / pot, 0), part: e.amount / pot };
    pot += add;
    if (add) bets.set(e.pos, e.amount);
    row.cells[c] = { i, e, size };
    row.pot = pot;
  });
  return rows;
}

/** 入力した文字を行動に直す。戻り値は play.js の打ち方 ({ i } か { a, x })、{ cmd }、または { error } */
export function command(text, view, { list, unit, money }) {
  const t = text.normalize('NFKC').trim().toLowerCase().replace(/[,\s]/g, '').replace(/bb$/, ''), d = view.decision;
  // 画面に出ている言葉でも打てるようにする
  const word = (...names) => names.some((n) => n.toLowerCase().replace(/\s/g, '') === t);
  if (/^(h|hint|ヒント)$/.test(t) || word(tr('ヒント'))) return { cmd: 'hint' };
  if (/^(\?|help|ヘルプ|使い方)$/.test(t)) return { cmd: 'help' };
  if (!d) return /^(n|next|次)?$/.test(t) && view.result ? { cmd: 'next' } : { error: tr('今は、あなたの番ではありません') };
  if (!t) return { error: tr('例: c (コール・チェック)、f (フォールド)、7.5 (額)、x3 (3 倍)、50% (ポットの半分)、a (オールイン)') };
  const at = (...names) => d.actions.findIndex(([a]) => names.includes(a));
  if (/^(f|fold|降りる|フォールド)$/.test(t) || word(ACTION.fold)) return at('fold') >= 0 ? { i: at('fold') } : { error: tr('降りなくても、チェック (c) で無料で続けられます') };
  if (/^(c|k|x|l|call|check|limp|コール|チェック|リンプ)$/.test(t) || word(ACTION.call, ACTION.check, ACTION.limp)) { const i = at('check', 'call', 'limp'); return i >= 0 ? { i } : d.limp ? { a: 'limp', x: 1 } : { error: tr('ここでは、コールもチェックもできません') }; }
  const all = list.find((s) => s.a === 'allin');
  if (/^(a|all|allin|all-in|オールイン|全部)$/.test(t) || word(ACTION.allin)) return all || { error: tr('ここでは、オールインできません') };
  const up = [ACTION.raise, ACTION.bet].map((n) => n.toLowerCase()).find((n) => t.startsWith(n)), s = up ? t.slice(up.length).replace(/^to/, '') : t.replace(/^(raise|bet|r|b|レイズ|ベット)(to)?/, '');
  const top = Math.max(...view.seats.map((q) => q.bet)), share = (p) => top + p * (view.pot + d.to_call);
  let m, x;
  if ((m = s.match(/^(?:[x×*]([\d.]+)|([\d.]+)[x×倍배])$/))) { if (!top) return { error: tr('まだ誰も打っていないので、倍率では決められません。額か、50% のような割合で入れてください') }; x = top * (m[1] ?? m[2]); }
  else if ((m = s.match(/^([\d.]+)%$/))) x = share(m[1] / 100);
  else if ((m = s.match(/^(\d+)\/(\d+)$/))) x = share(m[1] / m[2]);
  else if (/^(p|pot|ポット)$/.test(s)) x = share(1);
  else if (/^\d*\.?\d+$/.test(s)) x = s / unit;
  if (!Number.isFinite(x)) return { error: tr`「${text.trim()}」は読み取れませんでした。例: 7.5、x3、50%、c、f、a` };
  const same = list.find((q) => Math.abs(q.x - x) < 0.01);
  if (same) return same;
  if (!d.raise) return { error: list.length ? tr`ここで打てる額は ${list.map((q) => money(q.x)).join(tr('、'))} です` : tr('ここでは、上げられません') };
  if (x < d.raise[0] - 0.005) return { error: tr`上げられる一番小さい額は ${money(d.raise[0])} です` };
  if (x > d.raise[1] + 0.005) return { error: tr`持っているチップは ${money(d.raise[1])} までです。全額なら a と入れてください` };
  return { a: x >= d.raise[1] - 0.01 ? 'allin' : top > 0 ? 'raise' : 'bet', x: Math.max(d.raise[0], Math.min(d.raise[1], x)), sure: true };
}

export class LogView {
  /** slots = play.js が中身を入れる部品 (pad: 操作盤、units: 単位の切り替えなど、mark: 採点の知らせ) */
  constructor(slots) {
    this.money = num;
    this.unit = () => ' BB';
    this.sfx = () => {};
    this.hush = () => {};
    /** 済んだハンド。play.js が、今の対戦の控えを返す関数に差し替える */
    this.history = () => ({ before: [], after: [] });
    /** 採点を見せてよいか。entry が無ければ今のハンド */
    this.graded = () => false;
    this.canReview = () => true;
    /** 行動を押した時の操作を返す。押せない所では null */
    this.pick = () => null;
    this.review = () => {};
    this.run = () => {};
    this.k = 1;
    this.opened = new Set();
    this.focus = null;
    this.filter = 'all';
    this.wide = false;
    this.pages = 1;
    this.lines = new Map();
    this.pinned = true;
    this.acting = null;

    this.tabs = el('div.tabs', { role: 'group', 'aria-label': tr('並べるハンド') });
    this.trend = el('div.trend');
    this.head = el('div.r.now', { role: 'row' });
    this.old = el('div.old');
    this.live = el('div.live');
    this.later = el('div.old');
    this.roll = el('div.roll', { tabIndex: 0, role: 'log', 'aria-label': tr('対戦のログ') }, this.head, this.old, this.live, this.later);
    this.down = el('button.down', { hidden: true, onclick: () => { this.pinned = true; this.follow(true); } }, tr('最新へ ↓'));
    this.hand = el('div.mycards');
    this.table = el('div.boardnow');
    this.facts = el('div.facts');
    this.say = el('div.say', { 'aria-live': 'polite' });
    this.guided = this.guide();
    this.input = el('input', { type: 'text', autocomplete: 'off', spellcheck: false, 'aria-label': tr('行動を文字で入れる'), placeholder: tr('/ を押すと、文字でも打てます (例: c、7.5、x3、50%)') });
    this.reply = el('small');
    const line = el('label.cmd', null, el('b', null, '❯'), this.input, this.reply);
    this.dock = el('div.dock', null, el('div.sight', null, el('div.cardsrow', null, this.hand, this.table, this.facts), this.say, line), slots?.pad, slots?.mark);
    this.box = el('div.console', null, el('div.tools2', null, this.tabs, this.trend, slots?.units), el('div.rollbox', null, this.roll, this.down), this.dock);
    this.node = this.box;

    this.roll.addEventListener('scroll', () => { this.pinned = this.roll.scrollHeight - this.roll.scrollTop - this.roll.clientHeight < 48; this.down.hidden = this.pinned; }, { passive: true });
    new ResizeObserver(() => this.follow()).observe(this.roll);
    this.input.addEventListener('input', () => { this.reply.textContent = ''; });
    this.input.addEventListener('keydown', (e) => {
      if (e.isComposing) return;
      if (e.key === 'Escape') { this.input.value = ''; this.reply.textContent = ''; this.input.blur(); }
      if (e.key !== 'Enter') return;
      e.preventDefault(); e.stopPropagation();
      const said = this.run(this.input.value);
      this.reply.textContent = said || '';
      if (!said) this.input.value = '';
    });
  }

  // ---- play.js から使う口 (卓と同じ)
  setup(v) {
    this.view = v;
    this.me = v.seats.find((x) => x.hero).pos;
    this.f = null;
    this.acting = null;
    this.past();
  }
  /** 単位を切り替えた時 */
  relabel() { this.lines.clear(); this.sync(); }
  /** 済んだハンドの控えや、採点の見せ方に合わせて描き直す */
  sync() { this.box.classList.toggle('looking', !!this.ghost); this.past(); this.draw(); }
  turn(pos) {
    if (this.acting === pos) return;
    this.acting = pos;
    this.draw();
  }
  paint(f) { this.f = f; this.draw(); }
  skip() { this.skipped = true; this.hush(); this.wake?.(); }
  sleep(ms) {
    if (!this.k || this.skipped || ms <= 0) return Promise.resolve();
    return new Promise((r) => { this.wake = r; setTimeout(r, ms * this.k); });
  }
  ring(name, delay = 0, big = 1) { if (this.k && !this.skipped) this.sfx(name, delay * this.k, big); }

  async play(frames, k) {
    this.k = k;
    this.skipped = false;
    for (const f of frames) {
      if (this.skipped || !k) break;
      this.k = f.pos !== this.me && f.seats.get(this.me)?.folded ? k * WATCH : k;
      await this.step(f);
    }
    if (frames.length) { this.acting = null; this.paint(frames.at(-1)); this.onframe?.(frames.at(-1)); }
    this.skipped = false;
  }
  async step(f) {
    const [lead, hold] = TIME[f.type] ?? TIME.call, hero = f.pos === this.me, show = () => { this.paint(f); this.onframe?.(f); };
    if (f.pos !== undefined) {
      // 手番の欄でカーソルが点滅し、行動が書き込まれる
      if (!hero) { this.turn(f.pos); await this.sleep(lead * 1.5); if (this.skipped) return; }
      this.acting = null;
      show();
      this.glow(`[data-i="${f.i}"]`);
      this.ring(f.type === 'fold' || f.type === 'check' ? f.type : f.type === 'allin' ? 'allin' : raises(f.type) ? 'bet' : 'chip', 0, hero ? 1 : 0.75);
      return this.sleep(hero ? hold * 0.6 : hold + (raises(f.type) ? 260 : 120));
    }
    if (f.type === 'gather') { show(); this.ring('gather', 0, 0.6); return this.sleep(120); }
    if (f.type !== 'deal') await this.sleep(lead);
    if (this.skipped) return;
    show();
    if (f.type === 'deal') { this.ring('deal', 60, 0.9); this.ring('deal', 170, 0.9); this.turnUp([...this.hand.children], 90); return this.sleep(520); }
    if (f.type === 'board') { const n = f.board === 3 ? 3 : 1, new_ = [...this.table.children].slice(f.board - n, f.board); this.turnUp(new_, 110); new_.forEach((_, i) => this.ring('flip', i * 110 + 60)); this.glow('.step:last-child .gut'); return this.sleep(hold + n * 110 + (f.open ? 380 : 120)); }
    if (f.type === 'reveal') { this.ring('flip', 0); this.glow('.shown'); return this.sleep(hold); }
    if (f.type === 'win') { this.ring(f.winners.includes(this.me) ? 'win' : 'chip', 60, f.winners.includes(this.me) ? 1 : 0.8); this.glow('.outcome1'); return this.sleep(hold * 0.8); }
  }
  /** 今書き込まれた所を、少しの間だけ明るくする */
  glow(sel) {
    if (!this.k || this.skipped) return;
    for (const e of this.live.querySelectorAll(sel)) e.animate([{ backgroundColor: 'color-mix(in srgb, var(--bet) 45%, transparent)' }, { backgroundColor: 'transparent' }], { duration: 900 * this.k, easing: 'ease-out' });
  }
  turnUp(list, gap) {
    if (!this.k || this.skipped) return;
    list.forEach((c, i) => c.firstChild?.animate([{ transform: 'rotateY(180deg)' }, { transform: 'rotateY(0)' }], { duration: 210 * this.k, delay: i * gap * this.k, fill: 'backwards', easing: 'ease-in-out' }));
  }

  /** 一番下まで送る。上を読んでいる時は動かさない */
  follow(force) {
    if (this.jump) return;
    if (force || this.pinned) this.roll.scrollTop = this.roll.scrollHeight;
    this.down.hidden = this.pinned || force;
  }

  // ---- 1 つのハンドを開いた形
  cell(c, f, { marks, pick, money }) {
    if (!c) return el('div.c');
    const { e, i, size } = c, later = f && i > f.i, r = marks?.get(i);
    const kids = [el('b', null, ACTION[e.action]), e.amount > 0 && el('span', null, money(e.amount)), size && el('small', null, size.text), r && el('i.g.' + r.cls, { title: r.title }, r.text)];
    const bar = size && el('u', { style: `width:${Math.min(100, Math.round(size.part * 62))}%`, title: tr`ポットの ${pct(size.part, 0)} を足した` });
    const go = pick?.(i);
    return el(`${go ? 'button' : 'div'}.c.k-${e.action}${later ? '.later' : ''}`, { 'data-i': i, ...(go ? { onclick: go, title: tr('この場面を開く') } : {}) }, el('span.t', null, kids), bar);
  }
  /** 自分の行動の横に付ける採点 */
  marksOf(v) {
    const m = new Map();
    judged(v).forEach((at, k) => { const r = v.records[k], bad = r.loss >= 0.005 && r.grade !== 'unsure'; m.set(at, { cls: r.grade, text: MARK[r.grade] + (bad && !['best', 'good'].includes(r.grade) ? ` −${two(r.loss)}` : ''), title: `${GRADE[r.grade]}${bad ? tr` (平均で ${two(r.loss)}BB の損)` : ''}`, sign: MARK[r.grade] }); });
    loosed(v).forEach((at, l) => m.set(at, { cls: 'unsure', text: '—', title: whyLoose(v.loose[l]), sign: '' }));
    return m;
  }
  block(v, f, { graded, pick, acting = null, money, no, tail }) {
    const seats = around(v), n = seats.length, marks = graded ? this.marksOf(v) : null, over = !f || f.type === 'win', open = f ? f.open : !!v.result?.showdown;
    const board = f ? f.board : v.board.length, whole = !f || this.ghost;
    const row = (cls, gut, cells, pot = '', end = '') => el('div.r.step' + cls, { style: `--n:${n - 1}`, role: 'row' }, el('div.gut', null, gut), cells, el('div.pot', null, pot), el('div.end', null, end));
    const out = [];
    // 今のハンドの番号は、すぐ上の見出しに出ている
    const name = (x) => [!f && badge(x), el('b', null, x.name), isButton(x, v) && el('span.d', { title: tr('ディーラーボタン') }, 'D')];
    out.push(row('.title', [no, tail], seats.map((x) => el('div.c' + (x.hero ? '.me' : ''), null, el('span.t', null, name(x), x.hero ? cards(high(x.cards)) : null, el('span.dim', null, money(x.start)))))));
    const dealt = v.antes + v.seats.reduce((s, x) => s + x.blind, 0);
    out.push(row('.blinds', [el('span', null, tr('ブラインド'))], seats.map((x) => el('div.c', null, x.blind > 0 && el('span.t', null, money(x.blind)))), money(dealt)));
    const rows = turnsOf(v), at = f ? f.i : Infinity;
    const lastStreet = rows.at(-1)?.street ?? 'preflop';
    const cursor = (x) => el('div.c.acting' + (x.hero ? '.me' : ''), null, el('span.t', null, el('i.cursor', null, '▍'), x.hero ? tr('あなたの番') : ''));
    const now = NAMES.findLast((s) => CARDS[s] <= board);
    for (const s of NAMES) {
      const seen = CARDS[s] <= board;
      if (!seen && !whole) break;
      if (CARDS[s] > v.board.length) break;
      const mine = rows.filter((q) => q.street === s && (whole || q.cells.some((c) => c && c.i <= at)));
      const first = [el('b', null, STREET[s]), s !== 'preflop' && cards(v.board.slice(s === 'flop' ? 0 : CARDS[s] - 1, CARDS[s]))];
      const lines = mine.map((q, k) => {
        const drawn = q.cells.filter((c) => c && c.i <= at), pot = drawn.length || whole ? q.pot : '';
        return { cols: seats.map((x, i) => { const c = q.cells[i]; return c && (whole || c.i <= at) ? c : null; }), pot, faded: !drawn.length, k };
      });
      // 手番のカーソルを置く欄。今の行の右に入らなければ、次の行に置く
      if (acting !== null && s === now && !over) {
        const c = seats.findIndex((x) => x.pos === acting), cur = lines.filter((l) => !l.faded).at(-1);
        const filled = cur ? cur.cols.findLastIndex((x) => x && x.i <= at) : -1;
        if (cur && c > filled) cur.cursor = c;
        else { const next = lines.find((l) => l.faded); if (next) next.cursor = c; else lines.push({ cols: seats.map(() => null), pot: '', cursor: c }); }
      }
      if (!lines.length) lines.push({ cols: seats.map(() => null), pot: '' });
      // 全額が入った後は、カードが開くたびの勝率を並べる
      const odds = (open || (whole && v.result?.showdown)) && CARDS[s] >= CARDS[lastStreet] && oddsAt(v, CARDS[s]);
      lines.forEach((l, k) => {
        const cells = seats.map((x, i) => (l.cursor === i ? cursor(x) : this.cell(l.cols[i], f, { marks: x.hero ? marks : null, pick, money })));
        cells[n - 1].classList.add('me');
        out.push(row((k ? '' : '.first') + (l.faded || !seen ? '.later' : ''), k ? '' : first, cells, l.pot === '' ? '' : money(l.pot)));
      });
      if (odds) out.push(row('.oddsrow' + (seen ? '' : '.later'), [el('span.dim', null, tr('勝つ割合'))], seats.map((x) => { const j = odds.pos.indexOf(x.pos), p = j < 0 ? null : odds.share[j]; return el('div.c' + (x.hero ? '.me' : ''), null, p !== null && el('span.t', null, el('b', null, pct(p, 0))), p !== null && el('u', { style: `width:${p * 100}%` })); })));
    }
    if (v.result && (over || (open && !over))) {
      const end = v.log.filter((e) => e.street === 'end'), folded = new Set(v.log.filter((e) => e.action === 'fold').map((e) => e.pos));
      if (v.result.showdown) out.push(row('.first', [el('b', null, tr('ショーダウン'))], seats.map((x) => {
        if (folded.has(x.pos) || !x.cards) return el('div.c' + (x.hero ? '.me' : ''));
        const m = x.made.find((q) => q.board === board);
        return el('div.c.shown' + (x.hero ? '.me' : ''), null, el('span.t', null, cards(high(x.cards)), m && el('small', null, m.name)));
      })));
      if (over) {
        const wins = end[0]?.action === 'split' ? new Map(seats.filter((x) => !folded.has(x.pos)).map((x, _, a) => [x.pos, end[0].amount / a.length])) : new Map(end.map((e) => [e.pos, e.amount]));
        out.push(row('.first.outcome1', [el('b', null, tr('結果'))], seats.map((x) => el('div.c' + (x.hero ? '.me' : ''), null, wins.has(x.pos) && el('span.t', null, el('b' + (x.stack - x.start >= 0 ? '.plus' : '.minus'), { title: tr`ポットから ${money(wins.get(x.pos))} を取り、自分が出した分を引いた増減` }, signed(x.stack - x.start, money))))), '', el('b' + (v.result.net >= 0 ? '.plus' : '.minus'), { title: tr('このハンドの増減') }, signed(v.result.net, money))));
      }
    }
    return out;
  }

  // ---- 畳んだ 1 行
  line(h, order) {
    const v = h.v, seats = around(v), money = (x) => this.money(x, v), marks = this.graded(h) ? this.marksOf(v) : null, n = order.length;
    const slots = Array.from({ length: n }, () => []);
    // 同じ相手は、今と同じ列に置く。今はいない相手は、席の順を保って空いた列に入れる
    let low = 0;
    const known = seats.slice(0, -1).map((x) => order.findIndex((q) => !q.hero && q.player === x.player));
    seats.forEach((x, i) => {
      if (x.hero) return slots[n - 1].push(x);
      let c = known[i];
      if (c < low) { const next = known.slice(i + 1).find((k) => k >= low) ?? n - 1; c = Math.max(0, Math.min(low, next - 1, n - 2)); }
      if (n > 1) slots[c].push(x);
      low = Math.max(low, c + 1);
    });
    const cell = (x) => {
      const mine = v.log.map((e, i) => ({ e, i })).filter(({ e }) => e.pos === x.pos && e.street !== 'end'), parts = [];
      for (const { e, i } of mine) {
        // ストリートごとにまとめ、折り返す時もその間で切る
        if (parts.at(-1)?.street !== e.street) parts.push({ street: e.street, node: el('span.st', null, parts.length > 0 && el('span.sep', null, '│')) });
        const m = x.hero && marks?.get(i);
        parts.at(-1).node.append(el('span.k-' + e.action, { title: `${STREET[e.street]}${tr(': ')}${ACTION[e.action]}${e.amount > 0 ? ' ' + money(e.amount) : ''}${m ? ` — ${m.title}` : ''}` }, SIGN[e.action] + (raises(e.action) ? money(e.amount) : ''), m && m.sign && el('i.g.' + m.cls, null, m.sign)));
      }
      const show = !x.hero && v.result?.showdown && x.cards && !mine.some(({ e }) => e.action === 'fold');
      const gone = !x.hero && !order.some((q) => q.player === x.player);
      return el('span.one' + (gone ? '.gone' : ''), gone ? { title: tr`${foe(x)}。今はこの卓にいません` } : null, gone && badge(x), el('span.dim', null, x.name), x.hero && cards(high(x.cards)), parts.map((p) => p.node), show && cards(high(x.cards)));
    };
    const net = v.result?.net, id = h.key, on = this.wide !== this.opened.has(id);
    const flip = () => { this.opened.has(id) ? this.opened.delete(id) : this.opened.add(id); this.lines.delete(id); this.past(); };
    const tail = h.redo ? el('small.dim', null, tr('打ち直し')) : h.cut && el('small.dim', null, tr('中断'));
    const no = el('button.no', { 'aria-expanded': String(on), title: on ? tr('1 行に畳む') : tr('このハンドの流れを開く'), onclick: flip }, `${on ? '▾' : '▸'} ${v.hand_no}`);
    if (on) {
      const open = h.seq !== undefined && this.canReview(h) && el('button.go2', { onclick: () => this.review(h) }, tr('見返す'));
      return el('div.block', null, this.block(v, null, { graded: !!marks, money, no, tail: [tail, open] }));
    }
    return el('div.r.line', { style: `--n:${n - 1}`, role: 'row', onclick: (e) => { if (!e.target.closest('button') && !getSelection().toString()) flip(); } },
      el('div.gut', null, no, v.board.length ? cards(v.board) : tail), slots.map((xs, i) => el('div.c' + (i === n - 1 ? '.me' : this.focus !== null && order[i].player === this.focus ? '.focus' : ''), null, xs.map(cell))),
      el('div.pot', { title: tr('最後のポット') }, v.result ? money(v.log.filter((e) => e.street === 'end').reduce((s, e) => s + e.amount, 0)) : ''), el('div.end', null, net == null ? '' : el('b' + (net > 0 ? '.plus' : net < 0 ? '.minus' : ''), null, net === 0 ? '0' : signed(net, money))));
  }

  /** 絞り込みに合うか */
  fits(h) {
    const v = h.v, joined = (pos) => v.log.some((e) => e.street === 'preflop' && e.pos === pos && ['call', 'limp', 'raise', 'allin'].includes(e.action));
    if (this.focus !== null) { const x = v.seats.find((q) => !q.hero && q.player === this.focus); if (!x || !joined(x.pos)) return false; }
    const me = v.seats.find((q) => q.hero).pos;
    if (this.filter === 'in') return joined(me) || v.log.some((e) => e.pos === me && e.street !== 'preflop' && e.street !== 'end');
    if (this.filter === 'show') return !!v.result?.showdown;
    if (this.filter === 'bad') return this.graded(h) && v.records.some((r) => ['inaccuracy', 'mistake', 'blunder'].includes(r.grade));
    return true;
  }
  /** 済んだハンドを並べる。描いた行は使い回す */
  past() {
    if (!this.view) return;
    const order = around(this.view), { before, after, now } = this.history(), who = order.map((x) => x.player).join();
    if (this.who !== who) { this.lines.clear(); this.who = who; }
    if (this.focus !== null && !order.some((x) => x.player === this.focus)) this.focus = null;
    const get = (h) => { const old = this.lines.get(h.key), g = this.graded(h); if (old && old.g === g && old.seq === h.seq) return old.e; const e = this.line(h, order); this.lines.set(h.key, { e, g, seq: h.seq }); return e; };
    const list = before.filter((h) => this.fits(h)), cut = Math.max(0, list.length - PAGE * this.pages), rows = [];
    if (cut) rows.push(el('button.more', { onclick: () => { this.pages += 1; this.past(); } }, tr`さらに前の ${cut} ハンドを出す`));
    list.slice(cut).forEach((h, i, a) => {
      const gap = i && this.filter === 'all' && this.focus === null ? h.v.hand_no - a[i - 1].v.hand_no - 1 : 0;
      if (gap > 0) rows.push(el('div.skip', null, tr`┄ 自動で降りた ${gap} ハンド`));
      rows.push(get(h));
    });
    if (!before.length && !after.length) rows.unshift(this.guided);
    else if (!list.length && before.length) rows.push(el('div.skip', null, tr('┄ 当てはまるハンドは、まだありません')));
    put(this.old, rows);
    put(this.later, after.filter((h) => this.fits(h)).map(get));
    this.bar([...before, ...(now ? [now] : []), ...after]);
    this.follow();
  }
  /** 最初のハンドの間だけ出す、読み方 */
  guide() {
    const p = (a, b) => el('p', null, el('b', null, a), b);
    return el('div.guide', null, p(tr('読み方'), tr('列が席、行が時間です。左から右、上から下へ進み、右端があなたです。1 行に、あなたの前に起きたことと、あなたの答えが並びます。')),
      p(tr('終わったハンド'), tr('1 行に畳んで上に残します。行を押すと、もう一度開けます。列を縦に読むと、その相手がこれまでどう打ってきたかが分かります。')),
      p(tr('相手の番号'), tr('四角の中の数字です。席の名前 (BTN など) は毎ハンド動きますが、番号は対戦が終わるまで同じ相手を指します。')),
      p(tr('記号'), tr('F フォールド　X チェック　C コール　L リンプ　B ベット　R レイズ　A オールイン　│ 次のカード')));
  }
  /** 上の帯: 絞り込みと、収支の動き */
  bar(all) {
    const done = all.filter((h) => h.v.result && !h.redo), set = (k) => () => { this.filter = k; this.pinned = true; this.past(); };
    const grades = all.some((h) => this.graded(h) && h.v.records.length);
    if (this.filter === 'bad' && !grades) this.filter = 'all';
    const focus = this.focus !== null && around(this.view).find((x) => x.player === this.focus);
    this.tabs.replaceChildren(...[['all', tr('すべて')], ['in', tr('参加した')], ['show', tr('見せ合い')], ['bad', trc('ミス', '絞り込み')]].map(([k, t]) => el('button', { 'aria-pressed': String(this.filter === k), disabled: k === 'bad' && !grades, onclick: set(k) }, t)),
      el('button', { 'aria-pressed': String(this.wide), title: tr('済んだハンドを、すべて開いた形で並べる'), onclick: () => { this.wide = !this.wide; this.opened.clear(); this.lines.clear(); this.past(); } }, tr('くわしく')),
      ...(focus ? [el('button.on', { onclick: () => { this.focus = null; this.lines.clear(); this.past(); this.draw(); } }, tr`${focus.name} の人が参加したハンド ×`)] : []));
    let sum = 0;
    const run = done.map((h) => (sum += (h.v.result.net + (h.v.tourney ? 0 : h.v.skipped_net || 0)) * (h.v.scale || 1))), last = [0, ...run].slice(-40);
    this.trend.replaceChildren(...(done.length > 1 ? [spark(last), el('span', { title: tr('自動で降りたハンドのブラインドも含めた合計です。巻き戻して打ち直したハンドは入れていません') }, el('span.w', null, tr`${done.length} ハンド `), el('b' + (sum >= 0 ? '.plus' : '.minus'), null, signed(sum / (this.view.scale || 1), (x) => this.money(x)), this.unit()))] : []));
  }

  // ---- 今のハンド
  draw() {
    const v = this.view, f = this.f;
    if (!v || !f) return;
    const seats = around(v), n = seats.length, money = (x) => this.money(x), over = f.type === 'win';
    // 列の見出し。今の席名・残りのチップ・観察した傾向
    this.head.style.setProperty('--n', n - 1);
    this.head.replaceChildren(el('div.gut', null, el('span.dim', null, tr('ハンド'))), ...seats.map((x) => {
      const s = f.seats.get(x.pos), t = x.stats, cls = (x.hero ? '.me' : '') + (s.folded ? '.out' : '') + (this.acting === x.pos ? '.turn' : '') + (!x.hero && x.player === this.focus ? '.focus' : '');
      const top = [badge(x), el('b', null, x.name), isButton(x, v) && el('span.d', { title: tr('ディーラーボタン') }, 'D')], left = el('b', null, money(s.stack));
      if (x.hero) return el('div.c' + cls, null, el('span.t', null, top, el('small', null, tr('あなた'))), el('small', null, left));
      const p = (a, b) => (b ? pct(a / b, 0).replace('%', '') : '—');
      return el('button.c' + cls, { title: t ? tr`${foe(x)}。これまでに見た ${t.hands} ハンドで、参加 ${p(t.entered, t.hands)}%、上げて参加 ${p(t.raised, t.hands)}%、ベットに降りた割合 ${p(t.folded, t.faced)}% (${t.faced} 回中)。${t.hands < 30 ? tr('まだ少ないので、偶然の偏りが大きい数字です。') : ''}押すと、この人が参加したハンドだけを並べます` : '', onclick: () => { this.focus = this.focus === x.player ? null : x.player; this.pinned = true; this.lines.clear(); this.past(); this.draw(); } },
        el('span.t', null, top), el('small', null, left, !t ? '' : el('span', null, t.hands ? [el('span.w', null, trc('参加', '割合')), p(t.entered, t.hands), el('span.w', null, tr(' 上げ')), el('span.nw', null, '/'), p(t.raised, t.hands), el('span.w', null, ` (${t.hands})`)] : tr('情報なし'))));
    }), el('div.pot', null, el('span.dim', null, tr('ポット'))), el('div.end', null, el('span.dim', null, tr('増減'))));

    const me = v.seats.find((x) => x.hero), mine = f.seats.get(me.pos);
    this.live.replaceChildren(...this.block(v, f, { graded: this.graded(), pick: (i) => this.pick(i), acting: this.acting, money, no: el('b.no', null, `● ${v.hand_no}`) }));

    // 下の欄: 自分の手札、ボード、ポット
    const same = (box, list) => [...box.children].map((c) => c.dataset.c).join() === list.join();
    const hole = high(me.cards), up = v.board.slice(0, f.board);
    if (!same(this.hand, hole)) this.hand.replaceChildren(...hole.map((c) => card(c)));
    this.hand.classList.toggle('gone', mine.folded);
    if (!same(this.table, up)) {
      while (this.table.children.length && this.table.children.length > up.length) this.table.lastChild.remove();
      up.forEach((c, i) => { if (Number(this.table.children[i]?.dataset.c) !== c) { const x = card(c); this.table.children[i] ? this.table.children[i].replaceWith(x) : this.table.append(x); } });
    }
    const bets = [...f.seats.values()].reduce((s, x) => s + x.bet, 0), pot = f.pot + bets, made = !mine.folded && me.made.find((q) => q.board === f.board), d = v.decision && !over && this.acting === me.pos ? v.decision : null;
    const rivals = v.seats.filter((x) => !x.hero && !f.seats.get(x.pos).folded).map((x) => f.seats.get(x.pos).stack + f.seats.get(x.pos).bet), deep = Math.min(mine.stack + mine.bet, Math.max(0, ...rivals));
    const fact = (t, x, title) => el('div', title ? { title } : null, el('small', null, t), el('b', null, x));
    this.facts.replaceChildren(...[made && el('div.made', null, el('small', null, tr('今の役')), el('b', null, made.name)), !over && fact(tr('ポット'), money(pot)), d?.to_call > 0 && fact(tr('コール'), '+' + money(d.to_call)), fact(tr('残り'), money(mine.stack)),
      !over && f.board > 0 && !mine.folded && pot > 0 && fact(trc('ポット比', 'SPR'), num((deep - mine.bet) / pot), tr('有効スタック (相手と比べて少ないほうの残り) が、ポットの何倍あるか (SPR)。小さいほど、全額の勝負になりやすい'))].filter(Boolean));
    this.say.replaceChildren(...this.words(v, f, d, money));
    this.follow();
  }
  /** 今起きていることを 1 文で */
  words(v, f, d, money) {
    const who = (p) => foe(v.seats.find((q) => q.pos === p), true);
    const did = (e) => `${who(e.pos)}${tr(': ')}${ACTION[e.action]}${e.amount > 0 ? ' ' + money(e.amount) : ''}`;
    if (d) {
      const now = v.log.filter((e) => e.street === v.street), hit = now.findLast((e) => raises(e.action)), calls = hit ? now.slice(now.indexOf(hit) + 1).filter((e) => e.action === 'call') : now.filter((e) => e.action === 'limp' || e.action === 'call');
      const names = calls.map((e) => who(e.pos)).join(trc('・', '人の並び')), came = !names ? '' : hit ? tr`${names} がコール` : tr`${names} がリンプ`, also = came && tr`、${came}`;
      const lead = hit ? tr`${who(hit.pos)} が ${money(hit.amount)} ${hit.action === 'bet' ? tr('をベット') : hit.action === 'allin' ? tr('でオールイン') : tr('にレイズ')}${also}` : v.street === 'preflop' ? came || tr('まだ誰も参加していません') : now.length ? tr('ここまで全員チェック') : tr('あなたが最初に打つ番です');
      return [el('b.you', null, tr('あなたの番')), el('span', null, tr`${lead}。`)];
    }
    if (f.type === 'win') { const mine = f.top.includes(this.me), side = !mine && f.winners.includes(this.me), r = v.result, names = f.top.map(who).join(trc('・', '人の並び')); return [el('b', null, f.tie ? (mine ? tr('引き分け') : tr`${names} の引き分け`) : mine ? tr('あなたの勝ち') : tr`${names} の勝ち${side ? tr(' (サイドポットはあなた)') : ''}`), el('span', null, r.showdown ? '' : tr('全員が降りたので、手札は見せずに終わります'))]; }
    if (f.type === 'board') return [el('span', null, tr`${{ 3: tr('フロップ'), 4: tr('ターン'), 5: tr('リバー') }[f.board]}が開きました`)];
    if (f.type === 'reveal') return [el('span', null, tr('手札を見せ合います'))];
    const e = v.log[f.i];
    return [el('span', null, e && e.street !== 'end' ? did(e) : tr('カードが配られました'))];
  }
  /** 見返している場面が見えるように送る */
  show() {
    const list = this.live.querySelectorAll('[data-i]:not(.later)');
    (list[list.length - 1] || this.live.firstChild)?.scrollIntoView({ block: 'nearest' });
  }
}
