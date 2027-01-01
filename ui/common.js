import { tr, tx, show } from './i18n.js';
import { withTerms } from './terms.js';
export const invoke = (cmd, args) => window.__TAURI__.core.invoke(cmd, args);
export const SEATS = ['UTG', 'HJ', 'CO', 'BTN', 'SB', 'BB'];
/** 相手の呼び名。番号は対戦を通して変わらない (席の名前は毎ハンド回る)。at = 今の席も添える */
export const foe = (x, at = false) => (x.hero ? tr('あなた') : tr`相手 ${x.player}${at ? ` (${x.name})` : ''}`);
export const RANKS = 'AKQJT98765432';
const SUIT = ['♣', '♦', '♥', '♠'];
export const STREET = { preflop: tr('プリフロップ'), flop: tr('フロップ'), turn: tr('ターン'), river: tr('リバー') };
export const ACTION = { fold: tr('フォールド'), check: tr('チェック'), call: tr('コール'), limp: tr('リンプ'), bet: tr('ベット'), raise: tr('レイズ'), allin: tr('オールイン') };
export const GRADE = { unsure: tr('保留'), best: tr('最善'), good: tr('良い'), inaccuracy: tr('不正確'), mistake: tr('ミス'), blunder: tr('大きなミス') };

/** el('div.cls', {onclick}, ...children) */
export function el(tag, props, ...kids) {
  const [name, ...cls] = tag.split('.');
  const e = document.createElement(name || 'div');
  if (cls.length) e.className = cls.join(' ');
  for (const [k, v] of Object.entries(props || {})) {
    if (k.startsWith('on')) e.addEventListener(k.slice(2), v);
    else if (k === 'style') e.style.cssText = v;
    else { const w = typeof v === 'string' && k !== 'value' ? show(v) : v; if (k in e) e[k] = w; else e.setAttribute(k, w); }
  }
  e.append(...kids.flat(Infinity).filter((x) => x !== null && x !== undefined && x !== false).map((x) => (typeof x === 'string' ? show(x) : x)));
  return e;
}

/** 小数の丸め。4.55 と 104.55 のような「ちょうど半分」を、同じ向き (絶対値の大きいほう) に揃え、−0 を出さない */
const round = (x, d) => { const k = 10 ** d, r = Math.round(Math.abs(x) * k + 1e-3) / k; return (x < 0 && r ? -r : r).toFixed(d); };
export const num = (x, d = 1) => round(x, d).replace(/\.0$/, '');
export const pct = (x, d = 1) => round(x * 100, d) + '%';
/** EV などの、小数 2 桁の値 */
export const two = (x) => round(x, 2);
/** 表に並べた数字 (小数 2 桁) を足した合計。丸める前の値で足すと、表の合計と 0.01 食い違うことがある */
export const total = (list) => list.reduce((s, x) => s + Math.round(x * 100), 0) / 100;
export const cardText = (c) => 'AKQJT98765432'[12 - (c >> 2)] + SUIT[c & 3];
/** 手札は、強いカードを先に並べる */
export const high = (cards) => [...cards].sort((a, b) => (b >> 2) - (a >> 2) || (b & 3) - (a & 3));
export const pc = (c, big) => el('span.pc.s' + (c & 3) + (big ? '.big' : ''), null, cardText(c).replace('T', '10'));
export const cls = (a, b) => {
  const [x, y] = [12 - (a >> 2), 12 - (b >> 2)];
  const [hi, lo] = [Math.min(x, y), Math.max(x, y)];
  return (a & 3) === (b & 3) ? hi * 13 + lo : lo * 13 + hi;
};
export const className = (c) => {
  const [r, k] = [Math.floor(c / 13), c % 13];
  return r === k ? RANKS[r] + RANKS[r] : r < k ? RANKS[r] + RANKS[k] + 's' : RANKS[k] + RANKS[r] + 'o';
};
export const combos = (c) => (Math.floor(c / 13) === c % 13 ? 6 : Math.floor(c / 13) < c % 13 ? 4 : 12);

export function toast(msg) {
  const t = document.getElementById('toast');
  t.textContent = show(msg);
  t.classList.add('on');
  clearTimeout(toast.t);
  toast.t = setTimeout(() => t.classList.remove('on'), 3500);
}
export const fail = (e) => toast(typeof e === 'string' ? e : e?.message || tr('エラーが起きました'));

/** 手の種類の呼び名。計算側の区分のうち、そのままでは伝わりにくいものだけ言い換える */
export const kindName = (n) => (n === 'それ以外のペア' ? tr('トップペアより弱いペア') : tx(n));

/** 一番良い手。好きな額で打った時は、比べる相手にした標準サイズも候補に入る */
/** 比べる選択肢。額を自分で決めた判断 (own) は、普段の額だけで解いた表 (usual) と並べる。割合は、同じ表の中でだけ比べられる。
    standard は前の版の記録。割合が別々の計算から来ているので、出さない */
export const optionsOf = (r) => (r.usual?.length ? [...r.usual, { ...r.choices[r.chosen], freq: null, own: true }] : r.standard ? [...r.choices.map((c, i) => ({ ...c, freq: null, own: i === r.chosen })), { ...r.standard, freq: null }] : r.choices);
export const bestOf = (r) => optionsOf(r).reduce((b, c) => (c.ev > b.ev ? c : b));

/** アクション名の並びから色を決める。レイズが 2 つ以上なら大きいほど濃い */
export function colors(names) {
  let n = 0;
  return names.map((a) => {
    if (a === 'fold') return 'var(--fold)';
    if (['check', 'call', 'limp'].includes(a)) return 'var(--call)';
    if (a === 'allin') return 'var(--allin)';
    return n++ ? 'var(--bet2)' : 'var(--bet)';
  });
}

export const actionLabel = (a, x, f = num) => ACTION[a] + (['bet', 'raise', 'allin'].includes(a) ? ' ' + f(x) : '');

/** 戦略表。freq = [action*169+class]、range = レンジの重み (高さで表現) */
export function strategyGrid(names, freq, range, { selected, onpick } = {}) {
  const col = colors(names);
  const max = range ? Math.max(...range, 1e-6) : 1;
  return el('div.grid', null, Array.from({ length: 169 }, (_, c) => {
    const w = range ? range[c] / max : 1;
    let x = 0;
    const stops = names.map((_, a) => {
      const from = x;
      x += freq[a * 169 + c] * 100;
      return `${col[a]} ${from}% ${x}%`;
    });
    const d = el('div', { title: className(c) + '\n' + names.map((n, a) => `${ACTION[n]} ${pct(freq[a * 169 + c], 0)}`).join('\n') }, className(c));
    if (w > 0.005 && x > 1) {
      const h = Math.max(12, Math.min(1, w) * 100);
      d.style.background = `linear-gradient(90deg, ${stops.join(',')}) bottom / 100% ${h}% no-repeat, var(--cell)`;
      d.className = h > 60 ? 'in' : 'pale';
    }
    if (c === selected) d.classList.add('sel');
    if (onpick) { d.style.cursor = 'pointer'; d.addEventListener('click', () => onpick(c)); }
    return d;
  }));
}

export function legend(names, amounts, totals, f) {
  const col = colors(names);
  return el('div.legend', null, names.map((n, a) =>
    el('span', null, el('i', { style: `background:${col[a]}` }), actionLabel(n, amounts[a], f) + (totals ? ' ' + pct(totals[a]) : ''))));
}

const VERDICT = { supported: tr('支持'), refuted: tr('否定'), unclear: tr('判断不能') };
export const checkList = (checks) => el('ul.check', null, checks.map((c) =>
  el('li', null, el('b.' + c.verdict, null, VERDICT[c.verdict]), withTerms(c.claim), el('small', null, withTerms(c.detail)))));

/** 局面データをコピーし、Claude を開く。URL には何も載せない */
export function askClaude(text) {
  const prompt = tx(text);
  const copy = async (open) => {
    try {
      await navigator.clipboard.writeText(prompt);
      if (open) await invoke('open_claude');
      toast(open ? tr('コピーしました。開いた Claude の入力欄に貼り付けて送信してください') : tr('コピーしました'));
    } catch (e) { fail(e); }
  };
  return el('div', null,
    el('div.row', null,
      el('button.main', { onclick: () => copy(true) }, tr('コピーして Claude を開く')),
      el('button', { onclick: () => copy(false) }, tr('コピーだけ'))),
    el('details', null, el('summary.dim', null, tr('渡す内容を見る')), el('pre.scroll', { style: 'white-space:pre-wrap;font-size:12px' }, prompt)));
}

export const store = {
  get(k, d) { try { return JSON.parse(localStorage.getItem(k)) ?? d; } catch { return d; } },
  set(k, v) { try { localStorage.setItem(k, JSON.stringify(v)); return true; } catch { return false; } },
};

/** "22+, A5s+, KTs-K8s, T9o:0.5" → 169 要素。不正な語は例外 */
export function parseRange(text) {
  const w = new Array(169).fill(0);
  const id = (h) => {
    const m = /^([AKQJT2-9])([AKQJT2-9])([so]?)$/i.exec(h);
    if (!m) return null;
    let [a, b] = [RANKS.indexOf(m[1].toUpperCase()), RANKS.indexOf(m[2].toUpperCase())];
    if (a > b) [a, b] = [b, a];
    return { a, b, k: (m[3] || '').toLowerCase() };
  };
  const put = (a, b, k, v) => {
    if (a === b) w[a * 13 + a] = v;
    else { if (k !== 'o') w[a * 13 + b] = v; if (k !== 's') w[b * 13 + a] = v; }
  };
  for (const raw of text.split(/[\s,、]+/).filter(Boolean)) {
    const [t, f] = raw.split(':');
    const v = f === undefined ? 1 : Number(f);
    const bad = () => { throw new Error(tr`「${raw}」を読み取れません`); };
    if (!(v >= 0 && v <= 1)) bad();
    const plus = t.endsWith('+');
    const [x, y] = (plus ? t.slice(0, -1) : t).split('-');
    const p = id(x) || bad();
    if (y !== undefined) {
      const q = id(y) || bad();
      if (p.a === p.b && q.a === q.b) for (let i = Math.min(p.a, q.a); i <= Math.max(p.a, q.a); i++) put(i, i, '', v);
      else if (p.a === q.a && p.k === q.k) for (let i = Math.min(p.b, q.b); i <= Math.max(p.b, q.b); i++) put(p.a, i, p.k, v);
      else bad();
    } else if (!plus) put(p.a, p.b, p.k, v);
    else if (p.a === p.b) for (let i = 0; i <= p.a; i++) put(i, i, '', v);
    else for (let i = p.a + 1; i <= p.b; i++) put(p.a, i, p.k, v);
  }
  return w;
}
export const rangeText = (w) => w.map((v, c) => (v > 0.005 ? className(c) + (v > 0.995 ? '' : ':' + v.toFixed(2)) : '')).filter(Boolean).join(', ');
export const rangeShare = (w) => w.reduce((s, v, c) => s + v * combos(c), 0) / 1326;
