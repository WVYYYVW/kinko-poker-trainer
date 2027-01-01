// 訳の確認。node scripts/lang.mjs        抜け・余り・差し込みの違いを調べる (あれば終了コード 1)
//           node scripts/lang.mjs keys   原文の一覧を JSON で出す (訳を足す時に使う)
import { readFileSync, readdirSync, statSync } from 'node:fs';
import { join, dirname } from 'node:path';
import { fileURLToPath } from 'node:url';

const ROOT = join(dirname(fileURLToPath(import.meta.url)), '..'), TEXT = /[\u3000-\u30ff\u4e00-\u9fff\uff01-\uff60]/;
const read = (...p) => readFileSync(join(ROOT, ...p), 'utf8').replaceAll('\r\n', '\n');
const ESC = { n: '\n', t: '\t', r: '\r', 0: '\0' };

/** s[i] の引用符から始まる文字列を読む。[中身, 終わりの次の位置] */
function quoted(s, i) {
  const q = s[i++]; let out = '';
  for (; s[i] !== q; i++) out += s[i] === '\\' ? ESC[s[++i]] ?? s[i] : s[i];
  return [out, i + 1];
}
/** s[i] の ` から始まるテンプレートを、差し込みを {0} {1} … にして読む */
function template(s, i) {
  let out = '', n = 0;
  for (i++; s[i] !== '`'; i++) {
    if (s[i] === '\\') out += ESC[s[++i]] ?? s[i];
    else if (s[i] === '$' && s[i + 1] === '{') { out += `{${n++}}`; i = code(s, i + 2) - 1; }
    else out += s[i];
  }
  return [out, i + 1];
}
/** 差し込みの式を読み飛ばし、閉じかっこの次の位置を返す */
function code(s, i) {
  for (let depth = 1; ; i++) {
    const c = s[i];
    if (c === "'" || c === '"') i = quoted(s, i)[1] - 1;
    else if (c === '`') i = template(s, i)[1] - 1;
    else if (c === '/' && /[(,=:]\s*$/.test(s.slice(0, i))) { for (i++; s[i] !== '/'; i++) if (s[i] === '\\') i++; }
    else if (c === '{') depth++;
    else if (c === '}' && !--depth) return i + 1;
  }
}
function screens() {
  const out = new Map(), add = (k, at) => { if (!out.has(k)) out.set(k, at); };
  for (const f of readdirSync(join(ROOT, 'ui')).filter((x) => x.endsWith('.js') && x !== 'i18n.js')) {
    const s = read('ui', f), at = (i) => `ui/${f}:${s.slice(0, i).split('\n').length}`;
    for (const m of s.matchAll(/(?<![\w$]|[^.]\.)(trn?)(?=`)|(?<![\w$]|[^.]\.)(trc?)\((?=['"])/g)) {
      const i = m.index + m[0].length;
      if (m[1]) add(template(s, i)[0], at(i));
      else { const [k, j] = quoted(s, i); add(m[2] === 'trc' ? `${k}|${quoted(s, s.slice(j).search(/['"]/) + j)[0]}` : k, at(i)); }
    }
  }
  return out;
}
/** 計算側の文字列。format! の差し込みは {0} {1} … に、改行のある文は 1 行ずつに分ける */
function engine() {
  const out = new Map(), files = [];
  const walk = (d) => { for (const f of readdirSync(join(ROOT, d))) { const p = `${d}/${f}`; if (statSync(join(ROOT, p)).isDirectory()) { if (f !== 'bin') walk(p); } else if (f.endsWith('.rs')) files.push(p); } };
  walk('engine/src'); walk('src-tauri/src');
  for (const f of files) {
    const s = read(f).split('#[cfg(test)]\nmod tests')[0];
    for (const m of s.matchAll(/\/\/[^\n]*|'(?:\\[^']+|[^\\'])'|"((?:\\[^]|[^"\\])*)"/g)) {
      if (m[1] === undefined || !TEXT.test(m[1])) continue;
      const text = m[1].replace(/\\\n\s*/g, '').replace(/\\([^])/g, (_, c) => ESC[c] ?? c);
      for (const line of text.split('\n')) { let n = 0; const k = line.replace(/\{[^{}]*\}/g, () => `{${n++}}`); if (TEXT.test(k) && !out.has(k)) out.set(k, `${f}:${s.slice(0, m.index).split('\n').length}`); }
    }
  }
  for (const t of JSON.parse(read('engine/data/levels.json'))) for (const k of [t.name, t.about, ...t.kinds.flatMap((x) => [x.kind, x.about])]) out.set(k, 'engine/data/levels.json');
  return out;
}

const want = { ui: screens(), engine: engine() };
if (process.argv[2] === 'keys') { console.log(JSON.stringify(Object.fromEntries(Object.entries(want).map(([k, v]) => [k, Object.fromEntries(v)])), null, 1)); process.exit(); }
let bad = 0;
const say = (...x) => { bad++; console.log(...x); }, slots = (s) => [...new Set([...s.matchAll(/\{(\d+)/g)].map((m) => m[1]))].sort().join();
for (const f of readdirSync(join(ROOT, 'ui', 'lang'))) {
  const dict = JSON.parse(read('ui', 'lang', f));
  for (const [part, keys] of Object.entries(want)) {
    for (const [k, at] of keys) if (!(k in dict[part])) say(`${f} ${part} 訳がない: ${at} ${k}`);
    for (const [k, v] of Object.entries(dict[part])) {
      if (!keys.has(k)) say(`${f} ${part} 使われていない: ${k}`);
      else if (slots(k) !== slots(v)) say(`${f} ${part} 差し込みが違う: ${k} => ${v}`);
      for (const p of v.match(/\{[^}]*\}?/g) ?? []) if (!/^\{\d+(?::[lu]|\|[^|{}]*\|[^|{}]*)?\}$/.test(p)) say(`${f} ${part} 書き方が違う ${p}: ${v}`);
      if (/[ぁ-ゖァ-ヺ]/.test(v)) say(`${f} ${part} 日本語が残っている: ${v}`);
    }
  }
}
console.log(`画面 ${want.ui.size} 件、計算側 ${want.engine.size} 件。問題 ${bad} 件`);
process.exitCode = bad ? 1 : 0;
