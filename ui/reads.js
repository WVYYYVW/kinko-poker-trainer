/* 相手の性格の答え合わせ。見る前に予想を立てられる。
   席の名前は毎ハンド回るので、動かない「左へ何人目か」で呼ぶ。 */
import { el, invoke, store, pct } from './common.js';

let kinds = null, opened = new Set(), guess = {};
const load = () => { kinds ||= invoke('personas'); return kinds; };

/** 左へ何人目か。いなくなった人は数えない */
export const leftOf = (x, seats) => { const me = seats.find((s) => s.hero).player, ring = seats.map((s) => s.player).sort((a, b) => a - b), at = (p) => ring.indexOf(p); return (at(x.player) - at(me) + ring.length) % ring.length; };

/** key = 同じ相手と打ち続けている間は変わらない印、mixed = 席ごとに性格が違う卓 */
export function reveal(seats, { key, mixed }) {
  const foes = seats.filter((s) => s.character).sort((p, q) => leftOf(p, seats) - leftOf(q, seats));
  if (!foes.length) return null;
  const id = `${key}:${foes.map((s) => s.player).join('.')}`, body = el('div');
  const name = (s) => `左へ ${leftOf(s, seats)} 人目 (今 ${s.name})`;
  const seen = (s) => { const t = s.stats, r = (a, b) => (b ? pct(a / b, 0) : '—'); return t?.hands ? `${t.hands} ハンド: 参加 ${r(t.entered, t.hands)}、上げて参加 ${r(t.raised, t.hands)}、ベットに降りた ${r(t.folded, t.faced)}` : ''; };
  const answer = (mine) => el('div', null, mine && el('p', null, el('b', null, `${foes.length} 人中 ${foes.filter((s) => mine[s.player] === s.character.kind).length} 人正解`), mine.total),
    el('dl', null, foes.map((s) => [el('dt', null, `${name(s)}　${s.character.kind}`, mine && el('span.' + (mine[s.player] === s.character.kind ? 'good' : 'dim'), null, mine[s.player] === s.character.kind ? '　当たり' : `　予想: ${mine[s.player]}`)),
      el('dd', null, s.character.about + (s.character.tilted ? '。このハンドでは荒れていました' : '')), seen(s) && el('dd.dim', null, seen(s))])));
  const draw = async () => {
    if (!mixed || opened.has(id)) return body.replaceChildren(answer());
    const list = await load(), mine = (guess.id === id ? guess : (guess = { id, pick: {} })).pick;
    const check = el('button.main', { disabled: true, onclick: () => {
      const ok = foes.filter((s) => mine[s.player] === s.character.kind).length, old = store.get('reads', { n: 0, ok: 0 }), now = { n: old.n + foes.length, ok: old.ok + ok };
      store.set('reads', now); opened.add(id);
      body.replaceChildren(answer({ ...mine, total: `。これまでの合計は ${now.n} 人中 ${now.ok} 人です (あてずっぽうなら ${(now.n / list.length).toFixed(1)} 人ぐらい)。` }));
    } }, '答え合わせをする');
    const ready = () => { check.disabled = !foes.every((s) => mine[s.player]); };
    ready();
    body.replaceChildren(el('p.dim', null, '見る前に、打ち方から予想してみましょう。数字は、これまでに見えた行動だけを数えています。30 ハンドより少ないと、偶然の偏りが大きく出ます。'),
      el('div.guess', null, foes.map((s) => el('label', null, el('span', null, name(s)), el('select', { 'aria-label': `${name(s)}の性格`, onchange: (e) => { mine[s.player] = e.target.value; e.target.blur(); ready(); } }, el('option', { value: '', selected: !mine[s.player] }, '予想を選ぶ'), list.map((p) => el('option', { value: p.kind, selected: mine[s.player] === p.kind }, p.kind))), el('small.dim', null, seen(s))))),
      el('div.row', null, check, el('button', { onclick: () => { opened.add(id); draw(); } }, '予想せずに見る')),
      el('details', null, el('summary.dim', null, '性格の一覧'), el('dl', null, list.map((p) => [el('dt', null, p.kind), el('dd', null, p.about)]))));
  };
  const box = el('details.secret', { ontoggle: () => { if (box.open) draw(); }, open: opened.has(id) }, el('summary', null, opened.has(id) ? '相手の性格' : mixed ? '相手の性格を当てる・答え合わせ' : '相手の性格'), body);
  return box;
}
