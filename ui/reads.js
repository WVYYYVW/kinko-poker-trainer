/* 相手の性格の答え合わせ。見る前に予想を立てられる。
   席の名前は毎ハンド回るので、動かない「左へ何人目か」で呼ぶ。 */
import { el, invoke, store, pct } from './common.js';

/** 強さの段階の id。engine/data/levels.json と同じ */
const TIERS = ['novice', 'basic', 'middle', 'upper', 'pro'];
let lists = null, opened = new Set(), guess = {};
/** 性格の一覧と、強さの段階の一覧 */
export const opponents = () => (lists ||= Promise.all([invoke('personas'), invoke('tiers')]).then(([personas, tiers]) => ({ personas, tiers })));
/** 強さの段階から選んだ相手の、段階と型 */
const typeOf = (id, tiers) => { for (const t of tiers) { const k = t.kinds.find((x) => x.id === id); if (k) return [t, k]; } return null; };
/** 実際のデータでの統計を 1 行で */
export const statLine = (s) => `参加 ${pct(s.vpip / 100, 0)}、上げて参加 ${pct(s.pfr / 100, 0)}、フロップのベットに降りる ${pct(s.fold[0] / 100, 0)}、ショーダウンまで行く ${pct(s.wtsd / 100, 0)}`;

/** ルールで選んだ相手の呼び名 */
export function foeName(id, { personas, tiers }) {
  const t = tiers.find((x) => x.id === id);
  return t ? `相手は${t.name}` : { mixed: 'いろいろな性格の相手', levels: 'いろいろな強さの相手', custom: '相手の傾向は自分で設定', theory: '均衡どおりの相手' }[id] || (personas.find((p) => p.id === id)?.kind ?? '');
}

/** 左へ何人目か。いなくなった人は数えない */
export const leftOf = (x, seats) => { const me = seats.find((s) => s.hero).player, ring = seats.map((s) => s.player).sort((a, b) => a - b), at = (p) => ring.indexOf(p); return (at(x.player) - at(me) + ring.length) % ring.length; };

/** key = 同じ相手と打ち続けている間は変わらない印、opponent = ルールで選んだ相手 */
export function reveal(seats, { key, opponent }) {
  const foes = seats.filter((s) => s.character).sort((p, q) => leftOf(p, seats) - leftOf(q, seats));
  if (!foes.length) return null;
  const id = `${key}:${foes.map((s) => s.player).join('.')}`, body = el('div');
  const name = (s) => `左へ ${leftOf(s, seats)} 人目 (今 ${s.name})`;
  const seen = (s) => { const t = s.stats, r = (a, b) => (b ? pct(a / b, 0) : '—'); return t?.hands ? `${t.hands} ハンド: 参加 ${r(t.entered, t.hands)}、上げて参加 ${r(t.raised, t.hands)}、ベットに降りた ${r(t.folded, t.faced)}` : ''; };
  let tiers = [];
  const levels = opponent === 'levels', typed = (s) => typeOf(s.character.id, tiers);
  // いろいろな強さの卓では強さを、それ以外では型や性格を当てる
  const truth = (s) => (levels ? typed(s)?.[0].name : s.character.kind) ?? s.character.kind;
  const what = levels ? '強さ' : TIERS.includes(opponent) ? '打ち方の型' : '性格';
  const answer = (mine) => el('div', null, mine && el('p', null, el('b', null, `${foes.length} 人中 ${foes.filter((s) => mine[s.player] === truth(s)).length} 人正解`), mine.total),
    el('dl', null, foes.map((s) => { const t = typed(s), hit = mine && mine[s.player] === truth(s); return [el('dt', null, `${name(s)}　${t ? `${t[0].name}・` : ''}${s.character.kind}`, mine && el('span.' + (hit ? 'good' : 'dim'), null, hit ? '　当たり' : `　予想: ${mine[s.player]}`)),
      el('dd', null, s.character.about + (s.character.tilted ? '。このハンドでは荒れていました' : '')), t && el('dd.dim', null, `実際のデータでの平均: ${statLine(t[1].stats)}`), seen(s) && el('dd.dim', null, `この対戦: ${seen(s)}`)]; })));
  const draw = async () => {
    const all = await opponents(); tiers = all.tiers;
    const list = opponent === 'mixed' ? all.personas : levels ? tiers.filter((t) => t.share).map((t) => ({ kind: t.name, about: t.about })) : tiers.find((t) => t.id === opponent)?.kinds;
    if (!(list?.length > 1) || opened.has(id)) return body.replaceChildren(answer());
    const mine = (guess.id === id ? guess : (guess = { id, pick: {} })).pick;
    const check = el('button.main', { disabled: true, onclick: () => {
      const ok = foes.filter((s) => mine[s.player] === truth(s)).length, old = store.get('reads', { n: 0, ok: 0 }), now = { n: old.n + foes.length, ok: old.ok + ok };
      store.set('reads', now); opened.add(id);
      body.replaceChildren(answer({ ...mine, total: `。これまでの合計は ${now.n} 人中 ${now.ok} 人です (あてずっぽうなら ${(now.n / list.length).toFixed(1)} 人ぐらい)。` }));
    } }, '答え合わせをする');
    const ready = () => { check.disabled = !foes.every((s) => mine[s.player]); };
    ready();
    body.replaceChildren(el('p.dim', null, '見る前に、打ち方から予想してみましょう。数字は、これまでに見えた行動だけを数えています。30 ハンドより少ないと、偶然の偏りが大きく出ます。'),
      el('div.guess', null, foes.map((s) => el('label', null, el('span', null, name(s)), el('select', { 'aria-label': `${name(s)}の${what}`, onchange: (e) => { mine[s.player] = e.target.value; e.target.blur(); ready(); } }, el('option', { value: '', selected: !mine[s.player] }, '予想を選ぶ'), list.map((p) => el('option', { value: p.kind, selected: mine[s.player] === p.kind }, p.kind))), el('small.dim', null, seen(s))))),
      el('div.row', null, check, el('button', { onclick: () => { opened.add(id); draw(); } }, '予想せずに見る')),
      el('details', null, el('summary.dim', null, `${what}の一覧`), el('dl', null, list.map((p) => [el('dt', null, p.kind), el('dd', null, p.about)]))));
  };
  const box = el('details.secret', { ontoggle: () => { if (box.open) draw(); }, open: opened.has(id) }, el('summary', null, opened.has(id) || ['custom', 'pro', 'theory'].includes(opponent) ? `相手の${what}` : `相手の${what}を当てる・答え合わせ`), body);
  return box;
}
