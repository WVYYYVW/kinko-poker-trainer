/* 成績の数え方。どの画面でも同じ物差しを使い、少ない回数の差を実力と呼ばないようにする */

/** 1 判断の損の割合。小さなポットでの大きなオールインが 1 回あるだけで全体が決まらないよう、ポット 1 つ分で頭打ちにする */
export const share = (loss, pot) => Math.min(1, loss / Math.max(1, pot));
export const mean = (x) => (x.length ? x.reduce((s, q) => s + q, 0) / x.length : 0);
const variance = (x, m = mean(x)) => (x.length > 1 ? x.reduce((s, q) => s + (q - m) ** 2, 0) / (x.length - 1) : 0);

/** 平均と、同じ回数だけ打ち直した時に平均が収まる幅 (真ん中の 8 割)。
    少ない間は、打った判断から引き直すことを繰り返して幅を出す。多ければ正規分布で足りる */
export function band(x) {
  const n = x.length, m = mean(x);
  if (n > 600) { const d = 1.2816 * Math.sqrt(variance(x, m) / n); return { n, mean: m, low: Math.max(0, m - d), high: m + d }; }
  if (!n) return { n, mean: 0, low: 0, high: 0 };
  let seed = 7;
  const pick = () => (seed = (seed * 48271) % 2147483647) % n;
  const v = Array.from({ length: 400 }, () => { let s = 0; for (let i = 0; i < n; i++) s += x[pick()]; return s / n; }).sort((a, b) => a - b);
  return { n, mean: m, low: v[40], high: v[359] };
}

/** 2 組の平均の差。z = 差がばらつきの何倍か */
export function gap(a, b) {
  const d = mean(a) - mean(b), se = Math.sqrt(variance(a) / Math.max(1, a.length) + variance(b) / Math.max(1, b.length));
  return { d, se, z: se > 0 ? d / se : 0 };
}

/** 場面ごとの成績。rows = [{k, x}] (k = 場面、x = 損の割合)。損の合計が大きい順 */
export function spots(rows) {
  const by = new Map(), total = rows.reduce((s, r) => s + r.x, 0);
  for (const r of rows) (by.get(r.k) || by.set(r.k, []).get(r.k)).push(r.x);
  return [...by].map(([k, x]) => ({ k, x, ...band(x), part: total > 0 ? x.reduce((s, q) => s + q, 0) / total : 0 })).sort((a, b) => b.part - a.part);
}

/** 他の場面よりはっきり損をしている場面。10 種類ほどを同時に比べるので、よくある 2 倍ではなく 2.5 倍を境にする */
export const FEW = 20;
export function weakest(rows) {
  const list = spots(rows);
  const sure = list.filter((s) => s.n >= FEW && s.mean >= 0.005).map((s) => ({ ...s, ...gap(s.x, rows.filter((r) => r.k !== s.k).map((r) => r.x)) })).filter((s) => s.z >= 2.5);
  return sure.sort((a, b) => b.part - a.part)[0] || null;
}

/** 幅の付いた棒。max = 右端の値。点が平均、帯がばらつきの幅 */
export function spanStyle(b, max) {
  const p = (v) => Math.min(100, (v / max) * 100);
  return { bar: `left:${p(b.low)}%;width:${Math.max(1, p(b.high) - p(b.low))}%`, dot: `left:${p(b.mean)}%` };
}

/** engine の grade() と同じ決まりで採点する */
export function gradeOf(loss, freq, pot) {
  const x = loss / Math.max(1, pot);
  if (loss < 0.005 || x < 0.005 || freq >= 0.1) return freq > 0.15 ? 'best' : 'good';
  return x < 0.02 ? 'good' : x < 0.06 ? 'inaccuracy' : x < 0.15 ? 'mistake' : 'blunder';
}
