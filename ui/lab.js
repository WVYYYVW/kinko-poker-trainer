// 相手の癖に合わせると、打ち方がどう変わるかを調べる
import { tr } from './i18n.js';
import { apart } from './because.js';
import { invoke, el, actionLabel, className, cls, fail, store } from './common.js';
import { explorer, mixBar } from './study.js';
import { withTerms } from './terms.js';

const TRAITS = [['aggressive', tr('攻める度合い'), tr('受け身'), tr('攻撃的')], ['bluff', tr('ブラフ'), tr('少ない'), tr('多い')], ['sticky', tr('ベットへの対応'), tr('すぐ降りる'), tr('降りない')]];
let foes = null, pick = store.get('lab', 'station'), own = store.get('lab_own', { loose: 0, aggressive: 0, bluff: 0, sticky: 0 });
/** 計算済みの結果。{ key, hands }。局面・相手・計算の回数のどれかが変わったら計算し直す */
let last = null, seq = 0;

const traitsOf = () => (pick === 'custom' ? own : foes.find((p) => p.id === pick)?.traits || own);

/** o = { path, info, grid, range, iterations, error (BB), names: [自分, 相手], selected, onpick } */
export function labView(o) {
  const box = el('div.lab');
  const draw = () => {
    const key = JSON.stringify([o.path, traitsOf(), o.iterations]);
    const slide = ([k, t, a, b]) => el('label', null, el('span', null, t), el('input', { type: 'range', min: -1, max: 1, step: 0.1, value: own[k], onchange: (e) => { own = { ...own, [k]: Number(e.target.value) }; store.set('lab_own', own); draw(); } }), el('small.ends', null, el('span', null, a), el('span', null, tr('均衡')), el('span', null, b)));
    const out = el('div');
    box.replaceChildren(
      el('p.dim', null, withTerms(tr`${o.names[1]} が均衡どおりに打たない時、${o.names[0]} はどう打つと一番得かを計算します。相手の癖は、この場面までと、この先の両方に効くものとして扱います。`)),
      el('div.row.who', null, [...foes.filter((p) => p.id !== 'theory' && p.id !== 'emotional'), { id: 'custom', kind: tr('自分で設定'), about: tr('3 つの傾向を自分で決める') }].map((p) => el('button', { 'aria-pressed': String(p.id === pick), title: p.about, onclick: () => { pick = p.id; store.set('lab', pick); draw(); } }, p.kind))),
      pick === 'custom' ? el('div.form', null, TRAITS.map(slide)) : el('p', null, tr`${foes.find((p) => p.id === pick)?.about}。`), out);
    if (last?.key === key) return result(out);
    out.replaceChildren(el('p.dim', null, tr('計算しています…')));
    const id = ++seq;
    invoke('solver_exploit', { path: o.path, traits: traitsOf() }).then((hands) => { if (id !== seq) return; last = { key, hands }; result(out); }, (e) => { if (id === seq) { out.replaceChildren(); fail(e); } });
  };
  const result = (out) => {
    const { info } = o, na = info.actions.length, me = info.hands[info.player], names = info.actions.map((a) => a.type), amounts = info.actions.map((a) => a.amount || 0);
    const of = new Map(me.map((h) => [h.cards.join(), h]));
    // 行動の割合: 均衡と、相手に合わせた時。上乗せ: 均衡どおりに打った時との EV の差
    const base = new Array(na).fill(0), best = new Array(na).fill(0), g = new Array(na * 169).fill(0), ev = new Array(na * 169).fill(0), w = new Array(169).fill(0);
    let sum = 0, gain = 0;
    const moved = new Array(169).fill(0);
    for (const h of last.hands) {
      const e = of.get(h.cards.join());
      if (!e || h.weight <= 0) continue;
      const top = Math.max(...h.ev), k = h.ev.indexOf(top), c = cls(...h.cards), plain = e.strategy.reduce((s, f, a) => s + f * h.ev[a], 0);
      // 差が計算の誤差より小さい手は、均衡のまま打つものとして数える
      const change = top - plain > o.error;
      for (let a = 0; a < na; a++) {
        const f = change ? Number(a === k) : e.strategy[a];
        base[a] += h.weight * e.strategy[a]; best[a] += h.weight * f;
        g[a * 169 + c] += h.weight * f; ev[a * 169 + c] += h.weight * h.ev[a];
      }
      w[c] += h.weight; sum += h.weight;
      if (change) { gain += h.weight * (top - plain); moved[c] += h.weight * (top - plain); }
    }
    if (!sum) { out.replaceChildren(el('p', null, tr('この相手は、この場面まで来ません。'))); return; }
    for (let i = 0; i < na * 169; i++) { const x = w[i % 169]; if (x > 0) { g[i] /= x; ev[i] /= x; } }
    const mix = (v) => mixBar(names.map((n, a) => [n, amounts[a], v[a] / sum]));
    const diff = best.map((x, a) => [(x - base[a]) / sum, a]).sort((x, y) => Math.abs(y[0]) - Math.abs(x[0])).filter(([d]) => Math.abs(d) > 0.02).slice(0, 2);
    const key = moved.map((x, c) => [x, c]).sort((x, y) => y[0] - x[0]).filter(([x]) => x > 0).slice(0, 6).map(([, c]) => { let a = 0; for (let k = 1; k < na; k++) if (g[k * 169 + c] > g[a * 169 + c]) a = k; return tr`${className(c)} は${actionLabel(names[a], amounts[a])}`; });
    out.replaceChildren(
      el('p.worth', null, gain / sum < 0.005 ? tr('この相手でも、均衡どおりに打って構いません。変えても、計算の誤差を超える得はありません。') : tr`この場面の打ち方を変えると、平均で ${(gain / sum).toFixed(2)}BB 得をします。${diff.map(([d, a]) => tr`${apart(actionLabel(names[a], amounts[a]))}を ${Math.round(Math.abs(d) * 100)} ポイント${d > 0 ? tr('増やし') : tr('減らし')}`).join(tr('、'))}${diff.length ? tr('ます。') : ''}`),
      el('div.versus', null, el('span', null, tr('均衡どおり')), mix(base), el('span', null, tr('この相手に')), mix(best)),
      ...(key.length ? [el('p', null, el('small', null, tr('得が大きい手')), ` ${key.join(tr('、'))}`)] : []),
      explorer({ names, amounts, grid: g, range: o.range, evs: ev, selected: o.selected, onpick: o.onpick }),
      el('p.dim', null, withTerms(tr('表は、この相手への最善の打ち方です。相手が本当にこの癖どおりに打つ場合の値なので、読みが外れると、均衡より損をすることもあります。均衡との差が計算の誤差より小さい手は、均衡のままにしています。'))));
  };
  if (foes) draw();
  else { box.append(el('p.dim', null, tr('準備しています…'))); invoke('personas').then((v) => { foes = v; draw(); }, fail); }
  return box;
}
