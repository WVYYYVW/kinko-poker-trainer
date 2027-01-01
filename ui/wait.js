/* 計算を待つ間のバー。計算側の進み具合を読み、終わるまでの目安を出す。 */
import { tr } from './i18n.js';
import { el, invoke } from './common.js';

/** 待っている間だけ動くバー。text = 何を待っているか。使い終わったら stop() を呼ぶ */
export function waitBar(text) {
  const fill = el('i'), note = el('small', null, tr('まもなく終わります'));
  const bar = el('div.gauge', { role: 'progressbar', 'aria-label': text, 'aria-valuemin': 0, 'aria-valuemax': 100 }, fill);
  const node = el('div.wait', null, el('p', null, text), bar, note);
  let id = null, at = 0, live = true, shownLeft = 0, since = 0;
  const read = async () => {
    while (live) {
      const s = await invoke('play_progress').catch(() => null);
      if (!live) return;
      if (s) {
        // 次の計算 (ターンなど) に移ったら、バーも最初から
        if (s.id !== id) { id = s.id; at = 0; fill.style.transition = 'none'; fill.style.width = '0'; void fill.offsetWidth; fill.style.transition = ''; }
        at = Math.max(at, Math.min(0.97, s.spent / Math.max(s.total, 0.05)));
        const left = Math.ceil(s.total - s.spent);
        // 見積もりが延び続けて数字が動かない時は、秒数を出さない
        if (left !== shownLeft) { shownLeft = left; since = Date.now(); }
        note.textContent = tr`${s.label}を計算中　${left <= 0 || (left <= 2 && Date.now() - since > 1800) ? tr('まもなく終わります') : tr`${s.capped ? tr('最長あと') : tr('あと約')} ${left} 秒`}`;
      } else if (id !== null) { at = 1; note.textContent = tr('まもなく終わります'); }
      fill.style.width = at * 100 + '%';
      bar.setAttribute('aria-valuenow', Math.round(at * 100));
      await new Promise((r) => setTimeout(r, 110));
    }
  };
  read();
  return { node, stop: () => { live = false; } };
}
