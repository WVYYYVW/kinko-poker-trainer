/* 画面の言葉。原文は日本語で、コードの中にそのまま書く。ほかの言語の訳は lang/<言語>.json にあり、原文をキーにして引く。
   ui     = 画面側の文。tr`相手 ${n}` のキーは「相手 {0}」
   engine = 計算側が作る文の型。計算側・記録・同梱の問題は日本語のまま持ち、画面に出す時に型へ当てはめて訳す
   terms  = 用語を文の中から見つける時の、言葉の変化形
   訳の中では {0} が原文の差し込みで、{0|hand|hands} は 0 番の値に合わせて形を選ぶ (英語は単数か複数、韓国語は終声の有無)。
   {0:l} と {0:u} は、差し込む言葉の頭を小文字・大文字にする (BTN や EV のような略語はそのまま) */
export const LANGS = { ja: '日本語', en: 'English', 'zh-CN': '简体中文', 'zh-TW': '繁體中文', ko: '한국어' };

/** 使う言語。選んであればそれを、なければパソコンの言語に合わせる。0.1.6 までは日本語だけだったので、その頃から使っている人は日本語のまま */
function choose() {
  try { const v = localStorage.getItem('lang'); if (v in LANGS) return v; if (localStorage.length) return 'ja'; } catch { /* 読めなければ、パソコンの言語 */ }
  for (const l of navigator.languages ?? [navigator.language]) {
    if (/^zh/i.test(l)) return /hant|tw|hk|mo/i.test(l) ? 'zh-TW' : 'zh-CN';
    const k = l.slice(0, 2).toLowerCase();
    if (k in LANGS) return k;
  }
  return 'en';
}
const wish = choose();
const load = async (l) => { try { const r = await fetch(`lang/${l}.json`); return r.ok ? await r.json() : null; } catch { return null; } };
const words = wish === 'ja' ? null : await load(wish);
export const lang = words ? wish : 'ja';
document.documentElement.lang = lang;
try { localStorage.setItem('lang', lang); } catch { /* 次に開いた時に、また選び直す */ }
/** 言葉の多くは画面を作る時に決まるので、読み込み直して切り替える */
export function setLang(l) { localStorage.setItem('lang', l); location.reload(); }
/** 用語の、文の中での形。辞書になければ名前だけ */
export const formsOf = (name) => words?.terms?.[name] ?? [];

const SPACED = ['en', 'ko'].includes(lang), TEXT = /[\u3000-\u30ff\u4e00-\u9fff\uff01-\uff60]/, KANA = /[ぁ-ゖァ-ヺ]/;
/** 訳が見つからなかった原文。確認用 */
export const missing = new Set();

/** 韓国語で、最後の音に終声があるか。ㄹ は 8。後ろのかっこは読まない */
function tail(s) {
  const c = s.replace(/\s*\([^()]*\)$/, '').replace(/[\s)\]」』"'”’]+$/, '').at(-1) ?? '';
  if (c >= '가' && c <= '힣') return (c.charCodeAt(0) - 0xac00) % 28;
  return { 0: 21, 1: 8, 3: 16, 6: 1, 7: 8, 8: 8, L: 8, M: 16, N: 4, R: 8 }[c.toUpperCase()] ?? 0;
}
function form(arg, one, other) {
  if (lang !== 'ko') return /^[+−-]?1$/.test(arg.trim()) ? one : other;
  const t = tail(arg);
  return t && !(t === 8 && one.startsWith('으로')) ? one : other;
}
const head = (s, c) => (typeof s !== 'string' ? s : c === 'u' ? s.charAt(0).toUpperCase() + s.slice(1) : /^[A-Z][a-z]/.test(s) ? s.charAt(0).toLowerCase() + s.slice(1) : s);
const compiled = new Map();
function fill(text, args) {
  let p = compiled.get(text);
  if (!p) compiled.set(text, p = text.split(/(\{\d+(?::[lu]|\|[^|{}]*\|[^|{}]*)?\})/).map((x, i) => { if (!(i % 2)) return x; const [n, a, b] = x.slice(1, -1).split('|'), [k, c] = n.split(':'); return { n: k, a, b, c }; }));
  return p.map((x) => (typeof x === 'string' ? x : x.a !== undefined ? form(String(args[x.n]), x.a, x.b) : x.c ? head(args[x.n], x.c) : args[x.n] ?? ''));
}
/** つなげた所の空白。英語と韓国語は文と文の間、中国語は漢字と英数字の間だけを空ける */
const space = SPACED ? (s) => s.replace(/([.!?])(?=[A-Z가-힣])|(?<=[가-힣)][.!?])(?=\d)/g, '$1 ') : (s) => s.replace(/(?<=[\u4e00-\u9fff])(?=[A-Za-z0-9])|(?<=[A-Za-z0-9%+)])(?=[\u4e00-\u9fff])/g, ' ').replace(/(?<=[\u4e00-\u9fff]) (?=[\u4e00-\u9fff])/g, '');
const keys = new WeakMap();
const keyOf = (s) => { let k = keys.get(s); if (k === undefined) keys.set(s, k = s.reduce((a, b, i) => `${a}{${i - 1}}${b}`)); return k; };
const find = (key) => { const v = words.ui[key]; if (v === undefined) missing.add(key); return v; };

/** 画面側の文。tr('原文') か tr`原文 ${値}` */
export function tr(s, ...args) {
  if (!words) return typeof s === 'string' ? s : String.raw({ raw: s }, ...args);
  const one = typeof s === 'string', v = find(one ? s : keyOf(s)), a = args.map(show);
  return v === undefined ? (one ? s : String.raw({ raw: s }, ...a)) : space(fill(v, a).join(''));
}
/** 同じ言葉でも、使う所によって訳が変わるもの。キーは「原文|場面」 */
export const trc = (s, where) => (words ? words.ui[`${s}|${where}`] ?? find(s) ?? s : s);
/** 途中に画面の部品が入る文。el に渡せる並びを返す */
export function trn(s, ...args) {
  const a = args.map((x) => (x instanceof Node || Array.isArray(x) ? x : show(x))), v = words && find(keyOf(s));
  return v ? fill(v, a) : s.flatMap((x, i) => (i ? [a[i - 1], x] : [x]));
}
/** 文をつなげる。空のものは飛ばす */
export const join = (...list) => list.filter(Boolean).join(SPACED ? ' ' : '');
/** 差し込む値や、画面に出す文字。計算側の言葉が混ざっていれば訳す */
export const show = (x) => (typeof x === 'string' ? (words ? space(tx(x)) : x) : String(x));

const esc = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
const NUMBER = '([-+−]?[\\d.,]+(?:%|BB)?|[A-Z][A-Za-z0-9+]*)';
/** 対戦の名前は、始めた時の言葉で記録に残る。日本語のものは、計算側の文と同じように訳す */
const saved = words ? [' (変更あり)', '特訓: {0}'].filter((k) => k in words.ui).map((k) => (k.includes('{0}') ? [k, words.ui[k]] : [`{0}${k}`, `{0}${words.ui[k]}`])) : [];
/** 計算側の文の型。長いものから当てる。差し込みが 2 つ続く時 ({1}{2}) の後ろは、付かないこともある補足 (「。」「、」「 (」で始まる) */
// 計算側の言い方を直した時は、前の言い方と今の言い方をここに残す。前の版で打った対戦の記録も訳せるようにするため
const before = Object.entries({
  '全員が降りる確率 {0}、損益分岐 {1}': '全員が降りる割合 {0}、損益分岐 {1}',
  '、受けた時の勝率 {0}': '、コールされた時の勝率 {0}',
}).flatMap(([old, now]) => (words?.engine?.[now] ? [[old, words.engine[now]]] : []));
const shapes = [...Object.entries(words?.engine ?? {}), ...before, ...saved].map(([from, to]) => {
  const bits = from.split(/\{\d+\}/), n = bits.length - 1, size = bits.join('').length;
  return { from, to, n, size, only: new RegExp(`^${bits.map(esc).join(NUMBER)}$`), head: bits[0], end: bits.at(-1), core: bits.reduce((a, b) => (b.length > a.length ? b : a)), full: n ? new RegExp(`^${bits.map(esc).reduce((a, b, i) => a + (bits[i - 1] === '' && i > 1 ? '( \\([^()]*\\)|[。、][^]*?| [^ (][^]*?)??' : '([^]*?)') + b)}$`) : null, part: new RegExp(bits.map(esc).join(NUMBER), 'g') };
}).sort((a, b) => b.size - a.size);
const done = new Map();
/** 計算側が作った日本語の文を訳す */
export function tx(s) {
  if (!words || typeof s !== 'string' || !TEXT.test(s)) return s;
  let v = done.get(s);
  if (v === undefined) { v = s.includes('\n') ? s.split('\n').map(tx).join('\n') : line(s); if (done.size > 5000) done.clear(); done.set(s, v); }
  return v;
}
/** 差し込みが数字だけの、短い言葉 */
function short(s) {
  const same = words.engine[s] ?? words.ui[s];
  if (same !== undefined) return same;
  for (const p of shapes) { const m = p.n && s.startsWith(p.head) && p.only.exec(s); if (m) return fill(p.to, m.slice(1)).join(''); }
}
function line(s) {
  const same = words.engine[s] ?? words.ui[s];
  if (same !== undefined) return same;
  // 「レイズ (合計 2.5BB)、オールイン (合計 12BB)」のような並びは、1 つずつ訳す
  if (s.includes('、')) { const list = s.split('、').map(short); if (list.every((x) => x !== undefined)) return list.join(words.ui['、'] ?? '、'); }
  // 「- 」「| 」「# 」で始まる行は、その記号を含む型にだけ当てる
  const mark = /^\s*[-|#]/.test(s);
  for (const p of shapes) {
    if (!p.n || !s.startsWith(p.head) || !s.endsWith(p.end) || !s.includes(p.core) || (mark && !p.head)) continue;
    const m = p.full.exec(s);
    if (m) return fill(p.to, m.slice(1).map((x) => tx(x ?? ''))).join('');
  }
  // 漢字だけの文は、もう訳してある中国語かもしれない
  if (!KANA.test(s) && (!SPACED || !/[、。]/.test(s))) return s;
  let out = s;
  for (const p of shapes) if (out.includes(p.core)) out = out.replace(p.part, (...m) => fill(p.to, m.slice(1, p.n + 1)).join(''));
  if (KANA.test(out)) missing.add(s);
  return out;
}
