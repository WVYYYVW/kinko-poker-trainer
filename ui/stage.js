/* 卓の表示と動き。1200×700 の座標で組み、窓の大きさに合わせて全体を拡大・縮小する。
   要素は作り直さずに使い回すので、チップやカードの動きがコマをまたいで途切れない。 */
import { tr, trc, show } from './i18n.js';
import { el, num, pct, high, foe, SEATS, ACTION } from './common.js';
import { TIME, WATCH, oddsAt } from './replay.js';

const W = 1200, H = 700;
/** 席の中心 (x, y) と、ベットを置く場所 (bx, by)。0 番が自分で、時計回り */
const SLOT = [
  { x: 452, y: 588, bx: 600, by: 458 }, { x: 134, y: 408, bx: 340, by: 418 }, { x: 180, y: 164, bx: 384, by: 194 },
  { x: 600, y: 72, bx: 800, by: 104 }, { x: 1020, y: 164, bx: 816, by: 194 }, { x: 1066, y: 408, bx: 860, by: 418 },
];
const SEATING = { 2: [0, 3], 3: [0, 2, 4], 4: [0, 1, 3, 5], 5: [0, 1, 2, 4, 5], 6: [0, 1, 2, 3, 4, 5] };
const POT = { x: 600, y: 190 };
const BOARD = { x: 600, y: 294, w: 84, gap: 9 };
const SUIT = ['♣', '♦', '♥', '♠'];
/** チップが動く時間 (ミリ秒) */
const MOVE = 430;
const boardX = (i) => BOARD.x + (i - 2) * (BOARD.w + BOARD.gap);

/** 表裏のあるカード。c が無ければ裏だけ */
export function card(c, up = true) {
  const face = el('div.face');
  const e = el('div.card' + (up ? '.up' : ''), null, el('div.turn', null, face, el('div.rear')));
  e.set = (x) => {
    face.className = 'face s' + (x & 3);
    face.replaceChildren(el('b', null, 'AKQJT98765432'[12 - (x >> 2)].replace('T', '10')), el('i', null, SUIT[x & 3]));
    e.dataset.c = x;
  };
  if (c !== undefined && c !== null) e.set(c);
  return e;
}

const COIN = [100, 25, 5, 1, 0.5];
/** 額面ごとに積んだチップ。大きい額面から 3 列まで。細かい端数は金額の表示に任せる */
function chips(x) {
  let left = Math.max(0.5, Math.round(x * 2) / 2);
  const cols = [];
  COIN.forEach((v, k) => {
    const n = Math.floor(left / v);
    left -= n * v;
    if (n && cols.length < 3) cols.push(el('span.col', { style: `height:${22 + Math.min(n, 5) * 8}px` }, Array.from({ length: Math.min(n, 5) }, (_, i) => el('i.v' + k, { style: `bottom:${i * 8}px` }))));
  });
  return el('span.chips', null, cols);
}

export class Stage {
  constructor() {
    /** 金額の書き方。対戦画面が、選んだ単位 (BB かチップ) のものに差し替える */
    this.money = num;
    this.unit = () => ' BB';
    /** 効果音。(名前, 何ミリ秒後か, 強さ) */
    this.sfx = () => {};
    this.hush = () => {};
    this.live = new Set();
    this.seats = new Map();
    this.k = 1;
    this.pot = el('div.potbox', null, el('div.pile'), el('div.amount', null, el('small', null, tr('ポット')), el('b')));
    this.board = el('div.boardrow', null, [0, 1, 2, 3, 4].map((i) => el('div.slot', { style: `left:${boardX(i)}px;top:${BOARD.y}px` })));
    this.plaque = el('div.plaque');
    this.odds = el('div.odds');
    this.fx = el('div.fx');
    this.people = el('div.people');
    this.node = el('div.stage', null, el('div.cloth'), this.board, this.pot, this.plaque, this.odds, this.people, this.fx);
    this.box = el('div.stagebox', null, this.node);
    new ResizeObserver(() => this.fit()).observe(this.box);
    this.cards = [];
  }

  fit() {
    const { clientWidth: w, clientHeight: h } = this.box;
    if (!w || !h) return;
    const s = Math.min(w / W, h / H);
    this.node.style.transform = `translate(${(w - W * s) / 2}px, ${(h - H * s) / 2}px) scale(${s})`;
  }

  /** 席を並べ直す。ハンドの最初に 1 回呼ぶ */
  setup(v) {
    this.view = v;
    this.me = v.seats.find((x) => x.hero).pos;
    this.seats.clear();
    this.people.replaceChildren();
    this.fx.replaceChildren();
    for (const c of this.cards) c.remove();
    this.cards = [];
    const n = v.seats.length, me = v.seats.findIndex((x) => x.hero);
    v.seats.forEach((x, i) => {
      const at = SLOT[SEATING[n][(i - me + n) % n]];
      const hole = el('div.hole', null, x.hero ? high(x.cards).map((c) => card(c)) : [card(null, false), card(null, false)]);
      const button = x.pos === 3 || (n === 2 && x.pos === 4);
      const o = {
        x, at, hole, tag: el('div.tag'), stack: el('div.stack'), role: el('div.role', { style: `left:${at.x > 600 ? -52 : 144}px` }),
        bet: el('div.bet', { style: `left:${at.bx}px;top:${at.by}px` }),
      };
      o.node = el('div.seat' + (x.hero ? '.hero' : ''), { style: `left:${at.x}px;top:${at.y}px` },
        el('div.emblem' + (x.name.length > 3 ? '.long' : ''), null, el('b', null, x.name), x.hero ? el('small', null, tr('あなた')) : x.stats && el('small.no', null, `${trc('相手', '席の札')} ${x.player}`)), o.stack, o.tag, o.role, button && el('div.button' + (at.x > 600 ? '.out' : ''), { title: tr('ディーラーボタン') }, 'D'), !x.hero && x.stats && this.hud(x));
      this.seats.set(x.pos, o);
      this.people.append(o.node, o.bet);
      hole.style.left = (x.hero ? 600 : at.x + (at.x > 600 ? -72 : 72)) + 'px';
      hole.style.top = (x.hero ? 592 : at.y + 8) + 'px';
      hole.style.setProperty('--out', at.x > 600 ? '-26px' : '26px');
      if (x.hero) hole.classList.add('mine');
      this.people.append(hole);
    });
  }

  /** 観察できた傾向。席にカーソルを置くと出る */
  hud(x) {
    const s = x.stats, r = (a, b) => (b ? pct(a / b, 0) : '—');
    return el('div.hud', null, el('b', null, tr`${foe(x)} の観察 (${s.hands} ハンド)`),
      el('div', null, el('span', null, tr('自分から参加した')), el('b', null, r(s.entered, s.hands))),
      el('div', null, el('span', null, tr('上げて参加した')), el('b', null, r(s.raised, s.hands))),
      el('div', null, el('span', null, tr('ベットに降りた')), el('b', null, r(s.folded, s.faced)), el('small', null, tr`${s.faced} 回中`)),
      el('small', null, s.hands < 30 ? tr('まだ少ないので、偶然の偏りが大きい数字です') : tr('判断の手がかりにできます')));
  }

  // ---- 動きの道具
  anim(node, frames, ms, { delay = 0, easing = 'cubic-bezier(.2,.75,.3,1)', fill = 'backwards' } = {}) {
    if (!this.k || this.skipped) return;
    const a = node.animate(frames, { duration: ms * this.k, delay: delay * this.k, easing, fill });
    this.live.add(a);
    a.finished.then(() => this.live.delete(a), () => this.live.delete(a));
    return a;
  }
  sleep(ms) {
    if (!this.k || this.skipped || ms <= 0) return Promise.resolve();
    return new Promise((r) => { this.wake = r; setTimeout(r, ms * this.k); });
  }
  /** 動きの速さに合わせて、少し後に鳴らす音 */
  ring(name, delay = 0, big = 1) { if (this.k && !this.skipped) this.sfx(name, delay * this.k, big); }
  skip() {
    this.skipped = true;
    this.hush();
    for (const a of this.live) a.finish();
    this.fx.replaceChildren();
    this.wake?.();
  }
  /** チップを a から b へ動かす。線で道筋を、札で金額を見せる */
  fly(a, b, x, { delay = 0, ms = MOVE, pre = '', big = 1, mute = false } = {}) {
    if (!this.k || this.skipped) return;
    const [dx, dy] = [a.x - b.x, a.y - b.y];
    // 線は席の丸の外から引き、名前や残りの額に重ねない
    const far = Math.hypot(dx, dy), gap = Math.min(44, far / 3), len = far - gap;
    const once = (e, frames, t, opt) => {
      this.fx.append(e);
      const an = this.anim(e, frames, t, { fill: 'both', ...opt });
      an ? an.finished.then(() => e.remove(), () => e.remove()) : e.remove();
    };
    once(el('div.streak', { style: `left:${a.x - (dx / far) * gap}px;top:${a.y - (dy / far) * gap}px;width:${len}px;rotate:${Math.atan2(-dy, -dx)}rad` }),
      [{ transform: 'scaleX(0)', opacity: 1 }, { transform: 'scaleX(1)', opacity: 0.9, offset: 0.6 }, { transform: 'scaleX(1)', opacity: 0 }], ms * 1.5, { delay, easing: 'ease-out' });
    once(el('div.flying', { style: `left:${b.x}px;top:${b.y}px` }, chips(x), mute ? null : this.sum(el('b'), x, pre)), [
      { transform: `translate(-50%,-50%) translate(${dx}px,${dy}px) scale(${0.85 * big})` },
      { transform: `translate(-50%,-50%) translate(${dx / 2}px,${dy / 2 - 24}px) scale(${1.12 * big})`, offset: 0.5 },
      { transform: `translate(-50%,-50%) scale(${big})` },
    ], ms, { delay, easing: 'cubic-bezier(.4,.1,.3,1)' });
  }
  pop(node, delay = 0) {
    this.anim(node, [{ transform: 'scale(.4)', opacity: 0 }, { transform: 'scale(1.16)', opacity: 1, offset: 0.6 }, { transform: 'scale(1)' }], 190, { delay });
  }
  flip(c, delay = 0, ms = 200) {
    this.anim(c.firstChild, [{ transform: 'rotateY(180deg)' }, { transform: 'rotateY(0)' }], ms, { delay, easing: 'ease-in-out' });
  }

  /** 金額を書く。元の額を要素に残し、単位を切り替えた時に書き直せるようにする */
  sum(e, x, pre = '', unit = false) {
    e.dataset.v = x;
    e.dataset.pre = pre;
    if (unit) e.dataset.unit = '1';
    e.textContent = pre + this.money(x) + (unit ? this.unit() : '');
    return e;
  }
  /** 単位を切り替えた時。動いている途中のチップの札も書き直す */
  relabel() {
    for (const e of this.node.querySelectorAll('[data-v]')) this.sum(e, Number(e.dataset.v), e.dataset.pre, !!e.dataset.unit);
  }

  // ---- 描画
  setBet(o, x) {
    o.bet.replaceChildren(...(x > 0 ? [chips(x), this.sum(el('b'), x)] : []));
  }
  setPot(x) {
    this.potNow = x;
    this.pot.firstChild.replaceChildren(...(x > 0 ? [chips(x)] : []));
    this.sum(this.pot.querySelector('b'), x);
    this.pot.classList.toggle('empty', x <= 0);
  }
  /** 手番の席を塗りつぶす。null で消す */
  turn(pos) {
    for (const [p, o] of this.seats) o.node.classList.toggle('acting', p === pos);
  }

  /** コマの状態をそのまま描く (動きなし)。hush = まだ開き切っていないカードの役や勝率を出さない */
  paint(f, hush = false) {
    const v = this.view, over = f.type === 'win';
    for (const x of v.seats) {
      const o = this.seats.get(x.pos), s = f.seats.get(x.pos);
      if (!o) continue;
      o.bet.dataset.x = s.bet;
      this.sum(o.stack, s.stack, '', true);
      o.tag.className = 'tag' + (s.last ? ' a-' + s.last : s.folded ? ' a-fold' : '');
      o.tag.textContent = s.last ? ACTION[s.last] : s.folded ? tr('フォールド') : '';
      o.node.classList.toggle('folded', s.folded);
      o.node.classList.toggle('winner', f.winners.includes(x.pos));
      this.setBet(o, s.bet);
      const up = x.hero || (f.open && !s.folded && x.cards);
      if (up && !x.hero) [...o.hole.children].forEach((c, i) => c.set(high(x.cards)[i]));
      o.hole.classList.toggle('open', !!(up && !x.hero));
      o.hole.classList.toggle('gone', s.folded);
      const lost = over && f.open && !f.winners.includes(x.pos);
      [...o.hole.children].forEach((c) => { c.classList.toggle('up', !!up); c.classList.toggle('lose', lost); c.classList.remove('key'); });
      const m = f.open && !s.folded && x.made.find((q) => q.board === f.board);
      if (!hush) o.role.textContent = m && !x.hero ? show(m.name) : '';
    }
    while (this.cards.length > f.board) this.cards.pop().remove();
    while (this.cards.length < f.board) {
      const i = this.cards.length, c = card(v.board[i]);
      c.classList.add('onboard');
      c.style.cssText = `left:${boardX(i)}px;top:${BOARD.y}px`;
      this.board.append(c);
      this.cards.push(c);
    }
    this.setPot(over ? 0 : f.pot);
    if (hush) return;
    // 役の名前と、役を作っているカード
    const hero = v.seats.find((x) => x.hero);
    const who = over && f.open ? v.seats.find((x) => x.pos === (f.top.includes(hero.pos) ? hero.pos : f.top[0])) : f.seats.get(hero.pos).folded ? null : hero;
    const m = who?.made.find((q) => q.board === f.board);
    this.plaque.textContent = m ? (over && f.open ? `${f.tie ? tr('引き分け') : who.hero ? tr('あなたの勝ち') : tr`${foe(who, true)} の勝ち`}${tr(': ')}${show(m.name)}` : show(m.name)) : '';
    this.plaque.classList.toggle('on', !!m);
    this.plaque.classList.toggle('win', over && !!m);
    const all = [...this.cards, ...(who ? this.seats.get(who.pos).hole.children : [])];
    for (const c of this.cards) c.classList.remove('key', 'lose');
    for (const c of all) {
      const key = !!m && m.cards.includes(Number(c.dataset.c));
      c.classList.toggle('key', key);
      if (over && f.open && this.cards.includes(c)) c.classList.toggle('lose', !key);
    }
    this.share(f);
  }

  /** 全額が入った後の、それぞれの勝つ割合。ボードが開くたびに動き、結果が出るまで残す */
  share(f) {
    const o = f.open && oddsAt(this.view, f.board);
    this.odds.classList.toggle('on', !!o);
    if (!o) return;
    const seat = (p) => this.view.seats.find((x) => x.pos === p), name = (p) => foe(seat(p), true);
    // 自分がいれば左に置く
    const list = o.pos.map((p, i) => [p, o.share[i]]).sort((a, b) => !!seat(b[0]).hero - !!seat(a[0]).hero), key = list.map((x) => x[0]).join(), many = list.length > 2;
    if (this.odds.dataset.key !== key) {
      const meter = () => el('div.meter', null, el('i'));
      this.odds.dataset.key = key;
      this.odds.classList.toggle('many', many);
      this.odds.replaceChildren(...(many ? list.map(() => el('div', null, el('span'), meter())) : [el('span'), meter(), el('span')]));
    }
    const texts = this.odds.querySelectorAll('span'), bars = this.odds.querySelectorAll('i');
    list.forEach(([p, x], i) => {
      texts[i].textContent = i && !many ? `${pct(1 - list[0][1], 0)} ${name(p)}` : `${name(p)} ${pct(x, 0)}`;
      if (bars[i]) bars[i].style.width = x * 100 + '%';
    });
  }

  // ---- 再生
  /** コマを順に動かす。途中で skip() を呼ぶと最後の状態まで飛ぶ */
  async play(frames, k) {
    this.k = k;
    this.skipped = false;
    for (const f of frames) {
      if (this.skipped || !k) break;
      // 自分が降りた後の、ほかの人の動きはゆっくり見せる
      this.k = f.pos !== this.me && f.seats.get(this.me)?.folded ? k * WATCH : k;
      await this.step(f);
    }
    if (frames.length) { this.paint(frames.at(-1)); this.onframe?.(frames.at(-1)); this.turn(null); }
    this.skipped = false;
  }

  async step(f) {
    const [lead, hold] = TIME[f.type] ?? TIME.call;
    const o = f.pos !== undefined && this.seats.get(f.pos);
    if (o) {
      // 自分の行動は選んだ瞬間に出す
      this.turn(f.pos);
      if (!o.x.hero) await this.sleep(lead);
      if (this.skipped) return;
      const before = Number(o.bet.dataset.x || 0), now = f.seats.get(f.pos).bet;
      this.paint(f);
      this.onframe?.(f);
      this.pop(o.tag);
      if (f.type === 'fold' || f.type === 'check') this.ring(f.type, 0, o.x.hero ? 1 : 0.75);
      if (f.type === 'fold') this.muck(o);
      if (f.type === 'allin') this.cut(tr('オールイン'), this.sum(el('span'), now, '', true));
      if (now > before) {
        // 着くまでは、それまで出ていた分だけを置いておく
        this.setBet(o, before);
        this.fly(o.at, { x: o.at.bx, y: o.at.by }, now - before, { pre: '+', big: f.type === 'allin' ? 1.25 : 1 });
        this.ring(f.type === 'allin' ? 'allin' : ['bet', 'raise'].includes(f.type) ? 'bet' : 'chip', MOVE * 0.82);
        await this.sleep(MOVE);
        if (this.skipped) return;
        this.setBet(o, now);
        this.pop(o.bet.lastChild);
      }
      await this.sleep(o.x.hero ? hold * 0.6 : hold);
      this.turn(null);
      return;
    }
    await this.sleep(lead);
    if (this.skipped) return;
    await ({ deal: this.onDeal, gather: this.onGather, board: this.onBoard, reveal: this.onReveal, win: this.onWin })[f.type].call(this, f);
    this.onframe?.(f);
    await this.sleep(f.type === 'board' && f.open ? hold + 380 : hold);
  }

  muck(o) {
    const g = o.hole.cloneNode(true);
    g.classList.remove('gone');
    this.fx.append(g);
    const a = this.anim(g, [{ transform: 'translate(-50%,-50%)', opacity: 1 }, { transform: `translate(calc(-50% + ${(600 - o.at.x) * 0.35}px), calc(-50% + ${(300 - o.at.y) * 0.35}px)) rotate(14deg) scale(.7)`, opacity: 0 }], 260, { easing: 'ease-in', fill: 'both' });
    a ? a.finished.then(() => g.remove(), () => g.remove()) : g.remove();
  }

  onDeal(f) {
    this.paint(f);
    const order = [...this.seats.values()];
    const n = order.length;
    order.forEach((o, i) => {
      [...o.hole.children].forEach((c, j) => {
        const delay = 40 + (i + j * n) * 38;
        const [hx, hy] = [parseFloat(o.hole.style.left), parseFloat(o.hole.style.top)];
        this.anim(c, [{ transform: `translate(${600 - hx}px,${250 - hy}px) rotate(-120deg) scale(.6)`, opacity: 0 }, { opacity: 1, offset: 0.2 }, {}], 250, { delay });
        this.ring('deal', delay + 60, o.x.hero ? 0.9 : 0.5);
        if (o.x.hero) this.flip(c, 40 + n * 2 * 38 + 130 + j * 70, 220);
      });
      const b = f.seats.get(o.x.pos).bet;
      if (b > 0) { this.fly(o.at, { x: o.at.bx, y: o.at.by }, b); this.anim(o.bet, [{ opacity: 0 }, { opacity: 1 }], 60, { delay: MOVE - 30 }); }
    });
  }

  async onGather(f) {
    const old = f.from.map((p) => [this.seats.get(p).at, Number(this.seats.get(p).bet.dataset.x || 1)]);
    const was = this.potNow || 0;
    this.paint(f);
    this.setPot(was);
    for (const [at, x] of old) this.fly({ x: at.bx, y: at.by }, POT, x);
    this.ring('gather', MOVE * 0.75, Math.min(1, 0.55 + old.length * 0.15));
    await this.sleep(MOVE);
    if (this.skipped) return;
    this.setPot(f.pot);
    this.pop(this.pot);
  }

  /** 裏向きで滑り込み、1 枚ずつ開く。役の名前は開き終わってから出す */
  async onBoard(f) {
    const from = this.cards.length;
    this.paint(f, true);
    this.cards.slice(from).forEach((c, i) => {
      const d = i * 130;
      this.anim(c, [{ transform: `translate(-50%,-50%) translate(${POT.x - boardX(from + i)}px,-150px) scale(.7)`, opacity: 0 }, { opacity: 1, offset: 0.3 }, { transform: 'translate(-50%,-50%)' }], 210, { delay: d });
      this.flip(c, d + 170, 210);
      this.ring('flip', d + 215);
    });
    await this.sleep((f.board - from - 1) * 130 + 350);
    if (this.skipped) return;
    const had = this.plaque.textContent;
    this.paint(f);
    if (this.plaque.textContent !== had) this.anim(this.plaque, [{ transform: 'translate(-50%,-50%) scaleX(.5)', opacity: 0 }, { transform: 'translate(-50%,-50%)', opacity: 1 }], 160);
  }

  onReveal(f) {
    this.paint(f);
    for (const o of this.seats.values()) if (!o.x.hero && o.hole.classList.contains('open')) [...o.hole.children].forEach((c, i) => { this.flip(c, i * 90, 240); this.ring('flip', i * 90 + 60); });
    if (this.odds.classList.contains('on')) this.anim(this.odds, [{ opacity: 0, transform: 'translate(-50%,-50%) scaleX(.6)' }, { opacity: 1, transform: 'translate(-50%,-50%)' }], 260);
    else this.cut(tr('ショーダウン'));
  }

  onWin(f) {
    this.paint(f);
    for (const p of f.winners) {
      const o = this.seats.get(p);
      this.fly(POT, o.at, f.wins.get(p), { delay: 60, ms: 620, big: 1.2, mute: true });
      this.ring(o.x.hero ? 'win' : 'chip', o.x.hero ? 420 : 600, o.x.hero ? 1 : 0.8);
      if (o.x.hero) this.ring('gather', 540, 0.8);
      const e = this.sum(el('div.gain', { style: `left:${o.at.x}px;top:${o.at.y - 92}px` }), Math.max(0, f.nets.get(p)), '+');
      this.fx.append(e);
      const a = this.anim(e, [{ transform: 'translate(-50%,10px)', opacity: 0 }, { transform: 'translate(-50%,0)', opacity: 1, offset: 0.2 }, { transform: 'translate(-50%,-4px)', opacity: 1, offset: 0.8 }, { transform: 'translate(-50%,-10px)', opacity: 0 }], 1500, { delay: 640, fill: 'both' });
      a ? a.finished.then(() => e.remove(), () => e.remove()) : e.remove();
    }
  }

  /** 大きな場面だけ、中央を横切る帯を出す */
  cut(text, sub) {
    const e = el('div.cut', null, el('b', null, text), sub);
    this.fx.append(e);
    const a = this.anim(e, [{ transform: 'translate(-60%,-50%)', opacity: 0 }, { transform: 'translate(-50%,-50%)', opacity: 1, offset: 0.22 }, { transform: 'translate(-49%,-50%)', opacity: 1, offset: 0.78 }, { transform: 'translate(-40%,-50%)', opacity: 0 }], 720, { fill: 'both' });
    a ? a.finished.then(() => e.remove(), () => e.remove()) : e.remove();
  }
}
