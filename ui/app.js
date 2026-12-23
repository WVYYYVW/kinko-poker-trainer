import { initPlay, review } from './play.js';
import { initStats } from './stats.js';
import { initRecords } from './record.js';
import { initPreflop } from './preflop.js';
import { initLessons } from './lessons.js';
import { initSolver } from './solver.js';
import { initTerms } from './terms.js';
import { initHow } from './how.js';

const pages = { play: initPlay, lessons: initLessons, stats: initStats, records: initRecords, preflop: initPreflop, solver: initSolver, terms: initTerms, how: initHow };
const shown = {};

export function show(name) {
  document.body.classList.remove('menu');
  for (const p of Object.keys(pages)) {
    document.getElementById(p).hidden = p !== name;
    const b = document.querySelector(`nav [data-page=${p}]`);
    if (p === name) b.setAttribute('aria-current', 'page'); else b.removeAttribute('aria-current');
  }
  // 成績は開くたびに最新にする
  if (!shown[name] || ['stats', 'lessons', 'records'].includes(name)) pages[name](document.getElementById(name));
  shown[name] = true;
}
document.getElementById('nav').addEventListener('click', (e) => e.target.dataset.page && show(e.target.dataset.page));
document.addEventListener('goto', (e) => show(e.detail));
document.addEventListener('review', (e) => { show('play'); review(e.detail); });
show('play');
