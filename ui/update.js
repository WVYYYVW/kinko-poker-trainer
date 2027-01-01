/* アプリの更新。GitHub につなぐのは、「更新を確認」を押した時と、自動の確認を自分で入れた時だけ */
import { LANGS, lang, tr } from './i18n.js';
import { el, invoke, store, toast } from './common.js';

const MB = (n) => (n / 1048576).toFixed(1);
let news = null, busy = false;

/** 変わったこと。初めが日本語で、後ろに「### English」のような見出しを付けて、ほかの言語の分が続く。使っている言語の分がなければ英語、それもなければ日本語を出す */
function mine(text) {
  const [ja, ...rest] = text.split(new RegExp(`^### (${Object.values(LANGS).join('|')})[ \\t]*\\r?$`, 'm')), of = (l) => (l === 'ja' ? ja : rest[rest.indexOf(LANGS[l]) + 1 || NaN]);
  return of(lang) ?? of('en') ?? ja;
}
/** 見出し (**…**) と箇条書きだけを読む */
function notes(text) {
  const out = [];
  for (const line of mine(text).split(/\r?\n/).map((x) => x.trim()).filter(Boolean)) {
    const head = line.match(/^(?:#+\s*(.+)|\*\*(.+)\*\*)$/);
    if (head) out.push(el('h3', null, head[1] || head[2]));
    else if (/^[-*] /.test(line)) { if (out.at(-1)?.tagName !== 'UL') out.push(el('ul')); out.at(-1).append(el('li', null, line.slice(2))); }
    else out.push(el('p', null, line));
  }
  return out;
}

const mark = () => { const b = document.querySelector('nav [data-page=update]'); b.textContent = news ? tr`更新があります (${news.version})` : tr('アプリの更新'); b.classList.toggle('news', !!news); };

/** 起動した時の確認。つながらない時は黙っておく */
export async function autoUpdate() {
  if (!store.get('autoupdate', false)) return;
  try { news = await invoke('update_check'); mark(); if (news) toast(tr`新しい版 ${news.version} があります。左の「更新があります」から入れられます。`); } catch { /* 次に開いた時に、また確かめる */ }
}

export async function initUpdate(root) {
  const now = await window.__TAURI__.app.getVersion(), result = el('div', { 'aria-live': 'polite' });
  const check = el('button.main', { onclick: look }, tr('更新を確認'));
  root.replaceChildren(el('h1', null, tr('アプリの更新')), el('p', null, tr`今の版は ${now} です。`),
    el('div.row', null, check, el('button', { onclick: () => invoke('open_releases').catch((e) => toast(e)) }, tr('リリースのページを開く'))),
    el('label.auto', null, el('input', { type: 'checkbox', checked: store.get('autoupdate', false), onchange: (e) => store.set('autoupdate', e.target.checked) }), tr(' KINKO を開いた時に、自動で確認する')),
    el('p.dim', null, tr('確認と更新の時だけ、GitHub につなぎます。対戦の記録や設定は送りません。')), result);
  if (news) offer();

  async function look() {
    if (busy) return;
    check.disabled = true; result.replaceChildren(el('p.dim', null, tr('確認しています…')));
    try { news = await invoke('update_check'); mark(); if (news) offer(); else result.replaceChildren(el('p', null, tr`今の版 (${now}) が最新です。`)); }
    catch (e) { result.replaceChildren(el('p.warn', null, String(e))); }
    check.disabled = false;
  }

  function offer() {
    const go = el('button.main', { onclick: () => run(go) }, tr('更新して開き直す'));
    result.replaceChildren(el('section.panel.lead.news', null, el('h2', null, tr`新しい版 ${news.version}`, news.date && el('small.dim', null, ` ${news.date}`)),
      notes(news.notes), el('p.dim', null, tr('記録と設定はそのまま残ります。途中の対戦は、開き直した後に「今日」から続けられます。')), el('div.row', null, go)));
  }

  async function run(go) {
    if (busy) return;
    busy = true; check.disabled = go.disabled = true;
    const fill = el('i'), note = el('small', null, tr('GitHub につないでいます')), bar = el('div.gauge', { role: 'progressbar', 'aria-label': tr('更新を受け取っています'), 'aria-valuemin': 0, 'aria-valuemax': 100 }, fill);
    const wait = el('div.wait', null, bar, note);
    go.parentElement.after(wait);
    const tick = setInterval(async () => {
      const s = await invoke('update_progress').catch(() => null);
      if (!s?.got || !busy) return;
      const all = s.total && s.got >= s.total;
      if (s.total) { fill.style.width = 100 * s.got / s.total + '%'; bar.setAttribute('aria-valuenow', Math.round(100 * s.got / s.total)); }
      note.textContent = all ? tr('入れ替えています。終わると、自動で開き直します') : tr`受け取っています ${MB(s.got)}${s.total ? ` / ${MB(s.total)}` : ''} MB`;
    }, 120);
    try { await invoke('update_install'); }
    catch (e) { wait.replaceWith(el('p.warn', null, String(e))); check.disabled = go.disabled = false; }
    busy = false; clearInterval(tick);
  }
}
