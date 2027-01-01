/* ハンドの見返しに使う時間軸。帯のどこを押しても、つかんで動かしても、一番近い場面へ移る。
   動かしている間に作り直さないこと。作り直すと、つかんでいる状態が切れて 1 場面しか進まなくなる。 */
import { tr } from './i18n.js';
import { el } from './common.js';

/** 場面の種類ごとの幅。自分の番は狙いやすいように広く、チップを集めるだけの場面は狭くする */
const WIDE = { deal: 1.2, gather: 0.45, board: 1.3, reveal: 1.2, win: 1.6 };

/** frames = 場面、groups = [{ name, from }] (ストリートの区切り)、marks = Map(場面 → { cls, title }) (自分の番)、
    caption(k) = 場面の説明、go(k, moving) = 場面を移る。moving = まだ動かしている途中 */
export function makeReel({ frames, groups, marks, caption, go }) {
  const n = frames.length;
  const size = frames.map((f, k) => (marks.has(k) ? 2.4 : WIDE[f.type] ?? 1));
  const total = size.reduce((s, x) => s + x, 0);
  let sum = 0;
  const edge = size.map((x) => { const a = sum / total; sum += x; return a; });
  // 最後の場面のつまみは、帯の右端に合わせる
  const mid = (k) => (k === n - 1 && n > 1 ? 1 : edge[k] + size[k] / total / 2);
  const at = (x) => { let k = 0; while (k < n - 1 && x >= edge[k + 1]) k++; return k; };
  const css = (x) => `left:${x * 100}%`;

  const thumb = el('div.thumb'), done = el('div.done'), tip = el('div.tip', { hidden: true });
  const track = el('div.track', { role: 'slider', tabIndex: 0, 'aria-label': tr('見返す場面'), 'aria-valuemin': 1, 'aria-valuemax': n },
    groups.map((g, i) => el('div.part', { style: `left:${edge[g.from] * 100}%;width:${((i + 1 < groups.length ? edge[groups[i + 1].from] : 1) - edge[g.from]) * 100}%` }, el('span', null, g.name))),
    done, frames.map((f, k) => !marks.has(k) && el('i.tick', { style: css(mid(k)) })),
    [...marks].map(([k, m]) => el('i.mark' + (m.cls ? '.' + m.cls : ''), { style: css(mid(k)) })), thumb, tip);
  let now = 0, held = false;
  const where = (e) => { const r = track.getBoundingClientRect(); return at(Math.max(0, Math.min(0.9999, (e.clientX - r.left) / r.width))); };
  const point = (k) => { tip.hidden = false; tip.style.left = `${mid(k) * 100}%`; tip.textContent = caption(k); tip.classList.toggle('left', mid(k) < 0.15); tip.classList.toggle('right', mid(k) > 0.85); };
  track.addEventListener('pointerdown', (e) => {
    if (e.button) return;
    held = true;
    track.setPointerCapture(e.pointerId);
    track.classList.add('held');
    const k = where(e);
    point(k); go(k, true);
  });
  track.addEventListener('pointermove', (e) => {
    const k = where(e);
    point(k);
    if (held && k !== now) go(k, true);
  });
  const drop = () => { if (!held) return; held = false; track.classList.remove('held'); tip.hidden = true; go(now, false); };
  track.addEventListener('pointerup', drop);
  track.addEventListener('pointercancel', drop);
  track.addEventListener('pointerleave', () => { if (!held) tip.hidden = true; });
  // ホイールは 1 目盛りで 1 場面
  track.addEventListener('wheel', (e) => { e.preventDefault(); const k = now + Math.sign(e.deltaY || e.deltaX); if (k >= 0 && k < n && k !== now) go(k, false); }, { passive: false });

  return {
    node: track,
    /** 表示を場面 k に合わせる */
    set(k) {
      now = k;
      thumb.style.left = `${mid(k) * 100}%`;
      done.style.width = `${mid(k) * 100}%`;
      track.setAttribute('aria-valuenow', k + 1);
      track.setAttribute('aria-valuetext', caption(k));
    },
    /** 前後の「自分の番」。無ければ -1 */
    jump(dir) { const ks = [...marks.keys()].sort((a, b) => a - b); return (dir > 0 ? ks.find((k) => k > now) : ks.filter((k) => k < now).at(-1)) ?? -1; },
  };
}
