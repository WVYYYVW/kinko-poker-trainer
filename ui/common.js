import { withTerms } from './terms.js';
export const invoke = (cmd, args) => window.__TAURI__.core.invoke(cmd, args);
export const SEATS = ['UTG', 'HJ', 'CO', 'BTN', 'SB', 'BB'];
export const RANKS = 'AKQJT98765432';
const SUIT = ['♣', '♦', '♥', '♠'];
export const STREET = { preflop: 'プリフロップ', flop: 'フロップ', turn: 'ターン', river: 'リバー' };
export const ACTION = { fold: 'フォールド', check: 'チェック', call: 'コール', limp: 'リンプ', bet: 'ベット', raise: 'レイズ', allin: 'オールイン' };
export const GRADE = { best: '最善', good: '良い', inaccuracy: '不正確', mistake: 'ミス', blunder: '大きなミス' };

/** el('div.cls', {onclick}, ...children) */
export function el(tag, props, ...kids) {
  const [name, ...cls] = tag.split('.');
  const e = document.createElement(name || 'div');
  if (cls.length) e.className = cls.join(' ');
  for (const [k, v] of Object.entries(props || {})) {
    if (k.startsWith('on')) e.addEventListener(k.slice(2), v);
    else if (k === 'style') e.style.cssText = v;
    else if (k in e) e[k] = v;
    else e.setAttribute(k, v);
  }
  e.append(...kids.flat(Infinity).filter((x) => x !== null && x !== undefined && x !== false));
  return e;
}

export const num = (x, d = 1) => (Math.abs(x) < 0.5 * 10 ** -d ? 0 : x).toFixed(d).replace(/\.0$/, '');
export const pct = (x, d = 1) => (x * 100).toFixed(d) + '%';
export const cardText = (c) => 'AKQJT98765432'[12 - (c >> 2)] + SUIT[c & 3];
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
  t.textContent = msg;
  t.classList.add('on');
  clearTimeout(toast.t);
  toast.t = setTimeout(() => t.classList.remove('on'), 3500);
}
export const fail = (e) => toast(typeof e === 'string' ? e : e?.message || 'エラーが起きました');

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
      d.className = 'in';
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

const VERDICT = { supported: '支持', refuted: '否定', unclear: '判断不能' };
export const checkList = (checks) => el('ul.check', null, checks.map((c) =>
  el('li', null, el('b.' + c.verdict, null, VERDICT[c.verdict]), withTerms(c.claim), el('small', null, withTerms(c.detail)))));

/** 局面データをコピーし、Claude を開く。URL には何も載せない */
export function askClaude(prompt) {
  const copy = async (open) => {
    try {
      await navigator.clipboard.writeText(prompt);
      if (open) await invoke('open_claude');
      toast(open ? 'コピーしました。開いた Claude の入力欄に貼り付けて送信してください' : 'コピーしました');
    } catch (e) { fail(e); }
  };
  return el('div', null,
    el('div.row', null,
      el('button.main', { onclick: () => copy(true) }, 'コピーして Claude を開く'),
      el('button', { onclick: () => copy(false) }, 'コピーだけ')),
    el('details', null, el('summary.dim', null, '渡す内容を見る'), el('pre.scroll', { style: 'white-space:pre-wrap;font-size:12px' }, prompt)));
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
    const bad = () => { throw new Error(`「${raw}」を読み取れません`); };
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
