import { LANGS, lang, setLang, tr } from './i18n.js';
import { el } from './common.js';
import { initToday } from './today.js';
import { openMode, review, seen } from './play.js';
import { initStats } from './stats.js';
import { initRecords, listFirst } from './record.js';
import { initPreflop } from './preflop.js';
import { initLessons, openLesson } from './lessons.js';
import { initSolver, openSpot } from './solver.js';
import { initTerms } from './terms.js';
import { initHow } from './how.js';
import { initUpdate, autoUpdate } from './update.js';

/** 対戦と実践は、同じ画面を使う */
const HOST = { play: 'play', real: 'play' };
const pages = { today: initToday, play: (r) => openMode(r, 'play'), real: (r) => openMode(r, 'real'), lessons: initLessons, stats: initStats, records: initRecords, preflop: initPreflop, solver: initSolver, terms: initTerms, how: initHow, update: initUpdate };
const shown = {};
const NAMES = { today: tr('今日'), play: tr('対戦'), real: tr('実践'), lessons: tr('レッスン'), stats: tr('成績と復習'), records: tr('対戦の記録'), preflop: tr('プリフロップ表'), solver: tr('ソルバー'), terms: tr('用語と基本'), how: tr('計算のしくみ'), update: tr('アプリの更新') };
for (const [p, name] of Object.entries(NAMES)) document.querySelector(`nav [data-page=${p}]`).textContent = name;
document.querySelector('nav small').textContent = tr('学習用です。プレイ中の使用は、多くのポーカーサイトで禁止されています。');
// 言語の名前は、その言語で書く。今の言語を読めない人でも選び直せる
document.getElementById('lang').append(el('span', { 'aria-hidden': 'true' }, '🌐'), el('select', { 'aria-label': 'Language', onchange: (e) => setLang(e.target.value) }, Object.entries(LANGS).map(([id, name]) => el('option', { value: id, selected: id === lang, lang: id }, name))));

export function show(name) {
  document.body.classList.remove('menu');
  const host = HOST[name] || name;
  for (const m of document.querySelectorAll('main')) m.hidden = m.id !== host;
  for (const p of Object.keys(pages)) {
    const b = document.querySelector(`nav [data-page=${p}]`);
    if (p === name) b.setAttribute('aria-current', 'page'); else b.removeAttribute('aria-current');
  }
  seen(host === 'play');
  // 成績や記録は、開くたびに最新にする
  if (shown[name] && !['today', 'play', 'real', 'stats', 'lessons', 'records', 'update'].includes(name)) return;
  shown[name] = true;
  document.getElementById(host).scrollTop = 0;
  return pages[name](document.getElementById(host));
}
document.getElementById('nav').addEventListener('click', (e) => { const p = e.target.dataset.page; if (p === 'records') listFirst(); if (p) show(p); });
document.addEventListener('goto', (e) => show(e.detail));
document.addEventListener('review', async (e) => { await show(e.detail.mode || 'play'); review(e.detail); });
document.addEventListener('lesson', (e) => { show('lessons'); openLesson(e.detail); });
document.addEventListener('solver', async (e) => { const r = e.detail; show('solver'); openSpot(r); });
show('today');
autoUpdate();
