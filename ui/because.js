/* 1 判断の「正解」「なぜ」「次は」を、1 か所で決める。画面のどこでも同じ答えを指すように、ここの結果だけを使う。
   理由の文は、計算側が数値で確かめたこと (checks と facts) が成り立つ時だけ作る。
   1 つに絞れない時は、作り話で埋めずに「絞れない」と書く */
import { tr, trc, join, show, lang } from './i18n.js';
import { num, pct, two, SEATS, actionLabel, bestOf, optionsOf, cls, className, kindName } from './common.js';
import { danger } from './board.js';

const RANK = 'AKQJT98765432';
export const kindOf = (a) => (['bet', 'raise', 'allin'].includes(a) ? 'hit' : a === 'limp' ? 'limp' : a);
const p0 = (x) => pct(x, 0);
/** 損がポットに占める割合。採点の境目 (2・6・15%) に近い所は、丸めると別の採点に見えるので小数 1 桁まで書く */
export const ofPot = (x) => { const edge = [0.02, 0.06, 0.15].find((e) => x < e && pct(x) === pct(e)); return x >= 0.995 ? tr`${num(x)} 倍` : edge ? pct(edge - 0.001) : x < 0.2 ? pct(x) : p0(x); };
/** 比べる 2 つの割合。丸めて同じ数字になる時だけ、小数 1 桁まで書く */
export const duo = (x, y) => (p0(x) === p0(y) && Math.abs(x - y) > 5e-4 ? [pct(x), pct(y)] : [p0(x), p0(y)]);
const same = (a, b) => a === b || (a.action === b.action && Math.abs(a.amount - b.amount) < 0.005);
/** 数字で終わる言葉のあとだけ、1 字分空ける */
export const apart = (t) => (lang === 'ja' ? t.replace(/\d$/, '$& ') : t);

/** 正解の一覧。計算の誤差の範囲で並ぶ手と、均衡で混ぜて使う手 (本来 EV が同じ) は、どれも正解とする。よく使う順 */
export function right(r) {
  const list = optionsOf(r), b = bestOf(r), m = r.facts?.margin ?? 0;
  const near = Math.min(Math.max(m, 0.05), 0.02 * Math.max(1, r.pot)), ok = list.filter((c) => same(c, b) || (c.freq != null && (c.freq >= 0.5 || (c.freq >= 0.1 && b.ev - c.ev < near))));
  // 自分で決めた額が並んだ時は、それを先頭にする。それ以外は、均衡でよく使う順
  return ok.sort((x, y) => (y.freq ?? 2) - (x.freq ?? 2));
}
/** 見積もりの誤差に入っていて、正解とも間違いとも言えない手 (先にコールした人がいるプリフロップだけ) */
export function blurred(r) {
  if (!r.facts?.party) return [];
  const ok = right(r), top = bestOf(r).ev;
  return optionsOf(r).filter((c) => !ok.some((q) => same(q, c)) && top - c.ev < r.facts.margin && !same(c, r.choices[r.chosen]));
}
/** 「正解」の欄に書く言葉 */
export const answer = (r, f = num) => { const v = right(r).map((c) => actionLabel(c.action, c.amount, f)); return show(v.slice(0, 2).join(tr(' か '))) + (v.length > 2 ? tr` (ほか ${v.length - 2} つも同じ)` : ''); };

const WHEN = { vs_open: tr('オープン'), vs_limp: tr('リンプ'), vs_iso: tr('レイズ'), vs_jam: tr('オールイン'), vs_3bet: tr('3ベット'), vs_4bet: tr('4ベット'), vs_5bet: tr('5ベット') };

/** r = 採点した判断、f = 金額の書き方。head = 結論、cost = 損の大きさ、why = 理由の文、show = 応じ方の図を出す行動、next = 次にどうするか */
export function brief(r, f = num) {
  const x = r.facts || {}, many = x.rivals?.length || 1, pre = r.street === 'preflop', ch = r.choices, chosen = ch[r.chosen];
  const label = (c) => actionLabel(c.action, c.amount, f), at = (c) => apart(label(c)), ok = right(r), b = bestOf(r);
  const mine = ok.some((c) => same(c, chosen)) || r.loss < 0.005, pot = Math.max(1, r.pot), share = r.loss / pot;
  const out = { ok, mine, head: '', cost: '', why: [], show: null, next: [] }, near = blurred(r);

  // ---- 結論と、損の大きさ
  if (r.grade === 'unsure') {
    const gap = two(b.ev - chosen.ev), wide = b.ev - chosen.ev >= Math.max(x.margin ?? 0, 0.02 * pot);
    out.head = tr('この判断は採点していません');
    out.cost = r.accuracy > 5 ? tr`計算が時間内にまとまらず、誤差がポットの約 ${r.accuracy.toFixed(0)}% 残っています。下の数字は大まかな目安です。`
      : wide ? tr`${at(b)}との差が ${gap}BB 残っていますが、この手についての計算がまとまりきっていないので、良し悪しを決めていません。`
        : tr`${at(b)}との差は ${gap}BB です。計算の誤差と区別できないので、良し悪しを決めていません。`;
    out.cost = join(out.cost, tr('成績にも入れません。'));
    return out;
  } else if (mine && r.loss < 0.005) {
    const others = ok.filter((c) => !same(c, chosen));
    out.head = tr`${at(chosen)}は正解です`;
    out.cost = others.length ? tr`${apart(others.slice(0, 2).map(label).join(tr(' や ')))}でも、価値はほぼ同じです。どれを選んでも損はありません。` : near.length ? tr`${apart(near.slice(0, 2).map(label).join(tr(" や ")))}との差は、見積もりの誤差 (${two(x.margin)}BB) より小さいので、そちらを選んでも間違いとは言えません。` : '';
  } else if (['best', 'good'].includes(r.grade)) {
    out.head = tr`${at(chosen)}で、ほぼ正解です`;
    out.cost = tr`一番良い${at(b)}との差は ${two(r.loss)}BB (ポットの ${ofPot(share)}) で、気にしなくてよい大きさです。`;
  } else {
    out.head = tr`${label(chosen)} → 正解は ${answer(r, f)}`;
    out.cost = join(tr`1 回あたり、平均で ${two(r.loss)}BB (ポットの ${ofPot(share)}) の損です。`, r.loss > 10 ? '' : r.prize ? tr`賞金総額の約 ${pct(r.loss / r.prize, r.loss / r.prize < 0.001 ? 2 : 1)} にあたります。` : tr`同じ選択を 100 回続けると、約 ${num(r.loss * 100, 0)}BB の差になります。`);
  }

  // ---- 比べる 2 つ。良い手 g と、それに劣る手 l
  const list = optionsOf(r), others = ok.filter((c) => !same(c, chosen));
  // 選択肢の表に出す損。理由の文も同じ数字を使う (額を自分で決めた時は、普段の額で解いた表から取る)
  const lossOf = (i) => {
    if (i === r.chosen) return mine ? 0 : r.loss;
    const c = list === ch ? ch[i] : list.filter((q) => !q.own && kindOf(q.action) === kindOf(ch[i].action)).sort((p, q) => Math.abs(p.amount - ch[i].amount) - Math.abs(q.amount - ch[i].amount))[0] ?? ch[i];
    return ok.some((q) => same(q, c)) ? 0 : b.ev - c.ev;
  };
  const find = (c) => { const i = ch.findIndex((q) => same(q, c)); if (i >= 0) return i; const k = ch.map((q, j) => [j, Math.abs(q.amount - c.amount)]).filter(([j]) => kindOf(ch[j].action) === kindOf(c.action)).sort((p, q) => p[1] - q[1])[0]; return k ? k[0] : -1; };
  const good = ok.map(find).filter((i) => mine || i !== r.chosen), sound = mine;
  const g = sound ? r.chosen : good.find((i) => i >= 0) ?? -1;
  const worse = ch.map((c, i) => i).filter((i) => i !== g && !good.includes(i)).sort((p, q) => ch[q].ev - ch[p].ev);
  // 降りるのが良い時は、一番迷いやすいコールと比べる
  const l = sound ? (g >= 0 && ch[g].action === 'fold' ? worse.find((i) => ch[i].action === 'call') : undefined) ?? worse[0] ?? -1 : r.chosen;
  const c169 = cls(...r.cards), twin = r.board.some((c, i) => r.board.some((d, j) => j < i && c >> 2 === d >> 2));
  const hand = pre ? className(c169) + (lang === 'ja' ? ' ' : '') : x.kind ? tr`この手 (${kindName(x.kind)}${twin && /ペア$/.test(x.kind) && x.kind !== 'ツーペア' ? tr('。ボードのペアと合わせてツーペア') : ''}) ` : tr('この手');
  // 後ろにまだ動いていない人がいるか
  const after = pre && ['vs_open', 'vs_limp', 'vs_jam'].includes(r.situation) && r.pos < 5;
  // 受けた後にチップがほとんど残らないなら、「後で打たれて降ろされる」は理由にならない
  const [jam, take] = ['allin', 'call'].map((n) => ch.find((c) => c.action === n)), short = pre && jam && take && jam.amount - take.amount < r.pot * 0.5;
  const later = short ? (after ? tr('後ろの人が、まだ参加してくることがある') : tr('残りのチップが少なく、後のベットで取れる分がほとんどない')) : pre ? tr`フロップ以降に打たれて降ろされること${after ? tr('や、後ろの人の参加') : ''}がある` : tr('この後も打たれて、勝つ前に降ろされたり、負けている時に多く払ったりする');
  // 打ち方の種類が違うのに、価値が同じ手
  const twins = mine ? [...others, ...near].map(find).filter((i) => i >= 0 && i !== r.chosen && kindOf(ch[i].action) !== kindOf(chosen.action)) : [];
  const peer = twins.find((i) => ['fold', 'call'].includes(ch[i].action) && ['fold', 'call'].includes(chosen.action)) ?? twins[0];
  const about = { x, many, pre, hand, at, f, later };
  if (peer !== undefined) {
    even(r, out, { a: r.chosen, b: peer, ...about });
    const bad = worse.find((i) => lossOf(i) >= 0.02 && ![chosen, ...ok, ...near].some((c) => kindOf(c.action) === kindOf(ch[i].action)));
    if (bad !== undefined) out.why.push(tr`避けたいのは${at(ch[bad])}で、平均で ${two(lossOf(bad))}BB 損です。`);
  } else if (g >= 0 && l >= 0 && g !== l) story(r, out, { g, l, ...about, gap: Math.max(0, lossOf(l) - lossOf(g)), lossOf });
  else if (g >= 0 && l < 0) out.why.push(tr('どの選択肢も、価値がほとんど変わらない場面です。'));
  // 自分で決めた額が良くない時。普段の額とは別に解いているので、額どうしの細かい比べ方はしない
  else if (g < 0) amount(r, out, { b, ...about });
  // 何人もが順に答える時、1 人の答え方だけを図にすると「全員が降りる割合」と食い違って見える
  if (r.checks.some((c) => c.id === 'all_fold' && c.action === out.show)) out.show = null;

  const top = Math.max(...r.range, 1e-6);
  if (r.range[c169] / top < 0.005 && !(pre && r.situation === 'rfi')) out.why.push(tr`なお、${className(c169)} は、均衡ではもっと前に別の行動を選ぶので、この場面まで来ることがほとんどない手です。前の判断に損が出ていれば、そこを直すのが先です。`);
  next(r, out, { x, many, pre, hand, label, at });
  return out;
}

/** 理由に使う数字を、確かめた結果から取り出す */
function facts(r, x, many) {
  const chk = (id, a) => r.checks.find((c) => c.id === id && c.action === a);
  const rep = (a) => { const v = (x.replies || []).filter((q) => q.action === a); return v.length === 1 ? v[0] : null; };
  // 降りる割合と境目
  const folds = (a) => { const c = chk('fold_only', a) || chk('all_fold', a); if (c) return { x: c.values[0], y: c.values[1], all: c.id === 'all_fold', v: c.verdict }; const q = rep(a); return q && q.need != null ? { x: q.mix[0][2], y: q.need, v: Math.abs(q.mix[0][2] - q.need) < 0.02 ? 'unclear' : q.mix[0][2] > q.need ? 'supported' : 'refuted' } : null; };
  // 受けられた時の勝率
  const called = (a) => chk('value', a)?.values[0] ?? rep(a)?.called ?? null;
  const who = (a) => (folds(a)?.all || many > 1 ? trc('全員', '主語') : trc('相手', '主語'));
  const odds = r.checks.find((c) => c.id === 'odds'), eq = odds?.values[0] ?? x.equity;
  const rake = odds?.values[3] > 0.002 ? tr(' (レーキ込み)') : '';
  // 打った額を受けてくる手の内訳。何人かが順に答える時は、受ける割合で重みを付けて合わせる
  const takers = (a) => {
    const sum = {}; let all = 0;
    for (const q of (x.replies || []).filter((q) => q.action === a && q.callers?.length)) { const w = 1 - (q.mix.find((m) => m[0] === 'fold')?.[2] ?? 0); all += w; q.callers.forEach(([n, p]) => { sum[n] = (sum[n] || 0) + p * w; }); }
    return all > 1e-6 ? Object.entries(sum).map(([n, p]) => [n, p / all]).sort((p, q) => q[1] - p[1]) : null;
  };
  return { chk, folds, called, who, odds, eq, rake, takers, win: many > 1 ? tr`残っている ${many} 人全員に勝つ割合` : tr('勝率') };
}

/** 自分で決めた額 (またはリンプ) より、普段の額 b のほうが良い理由。額ごとに別に解いているので、選んだ額で何が起きるかだけを書く */
function amount(r, out, { b, x, many, at }) {
  const a = r.chosen, A = r.choices[a], { chk, folds, called, who } = facts(r, x, many), say = (...t) => out.why.push(join(...t)), w = folds(a), z = called(a), end = tr`${at(b)}にすると、平均で ${two(r.loss)}BB 良くなります。`;
  if (kindOf(A.action) === 'limp') {
    const q = chk('limp_quiet', a);
    return say(tr('コールだけの参加 (リンプ) では、その場で全員が降りてポットを取れることがありません。'), q && tr`だれにもレイズされずにフロップを見られる割合は ${p0(q.values[0])} です。`, end);
  }
  if (!w) return say(z != null && tr`${at(A)}を受けてくる手への勝率は ${p0(z)} です。`, end);
  const [p, q] = duo(w.x, w.y), big = A.amount > b.amount;
  say(tr`${at(A)}に${who(a)}が降りる割合は ${p} (降ろすだけで得になる境目は ${q})${z != null ? tr`、受けられた時の勝率は ${p0(z)}` : ''} です。`);
  if (big && z != null && z < 0.5) say(tr('額が大きすぎると、弱い手は降りて、自分より強い手だけが受けてきます。'), end);
  else if (big && w.x > 0.6 && x.equity > 0.6) say(tr('勝っている手なのに、ほとんどの相手が降りてしまい、チップをもらえません。'), end);
  else say(end);
  if (many < 2) out.show = a;
}
/** 次の 1 枚でフラッシュになる手か (フロップとターンだけ)。なる割合を返す */
function flush(r) {
  if (![3, 4].includes(r.board.length)) return null;
  for (const s of [0, 1, 2, 3]) if (r.cards.some((c) => c % 4 === s) && [...r.cards, ...r.board].filter((c) => c % 4 === s).length === 4) return 9 / (50 - r.board.length);
  return null;
}

/** 選んだ手 a と、価値がほぼ同じ手 b。どちらでもよい訳を、数字を並べて見せる */
function even(r, out, { a, b, x, many, hand, at, later }) {
  const { folds, called, who, odds, win, chk, rake } = facts(r, x, many), A = r.choices[a], B = r.choices[b], kinds = [A, B].map((c) => kindOf(c.action)), say = (...t) => out.why.push(join(...t));
  const tie = tr`${at(A)}と ${at(B)}は、ほぼ同じ価値です。`;
  if (r.street === 'preflop' && kinds.includes('fold')) say(tr`${hand}は、${r.situation === 'rfi' ? tr('この席で参加するかどうか') : tr('続けるかどうか')}の境目にある手です。少し強い手なら参加し、少し弱い手なら降ります。`);
  if (kinds.includes('fold') && kinds.includes('call') && odds) {
    const [p, q] = duo(odds.values[0], odds.values[1]), n = tr`コールに必要な勝率は ${q}${rake}、${hand}の${win}は ${p} です。`;
    if (odds.verdict === 'unclear') say(n, tr('ほぼ同じなので、コールしても降りても、損得は変わりません。'));
    else if (r.street === 'river') say(n, tie);
    else if (odds.verdict === 'supported') say(n, tr`勝率は足りていますが、${later}ので、差し引きでは降りるのとほぼ同じ価値になります。`);
    else say(n, tr('足りない分を、この後のベットで取れる分が埋めるので、降りるのとほぼ同じ価値になります。'));
    return;
  }
  const h = kinds[0] === 'hit' ? a : kinds[1] === 'hit' ? b : -1, H = r.choices[h], O = h === a ? B : A;
  const w = h >= 0 && folds(h), z = h >= 0 ? called(h) : null;
  if (w) {
    const [p, q] = duo(w.x, w.y);
    if (z != null && z > 0.52) say(tr`${at(H)}を受けてくる手にも ${p0(z)} の割合で勝てます。ただ、${at(O)}でも同じくらい取れるので、どちらを選んでも変わりません。`);
    else if (w.v === 'supported') say(tr`${at(H)}に${who(h)}が ${p} 降りるので、打っても元は取れます (境目は ${q})。ただ、${at(O)}でも同じくらい取れるので、どちらを選んでも変わりません。`);
    else say(tr`${at(H)}に${who(h)}が降りる割合は ${p} (降ろすだけで得になる境目は ${q})${z != null ? tr`、受けられた時の勝率は ${p0(z)}` : ''} です。差し引きすると、${at(O)}とほぼ同じ価値になります。`);
    if (many < 2) out.show = h;
    return;
  }
  const quiet = kinds.includes('limp') && chk('limp_quiet', kinds[0] === 'limp' ? a : b);
  say(quiet && tr`だれにもレイズされずにフロップを見られる割合は ${p0(quiet.values[0])} です。`, tie);
}

/** 良い手 g が、劣る手 l より良い理由。成り立つと確かめた数字だけで書く。gap は、選択肢の表に出す差と同じ */
function story(r, out, { g, l, x, many, pre, hand, at, later, gap, lossOf }) {
  const ch = r.choices, G = ch[g], L = ch[l], [kg, kl] = [kindOf(G.action), kindOf(L.action)], river = r.street === 'river';
  const { chk, folds, called, who, odds, eq, win, rake, takers } = facts(r, x, many), bb = two(gap), say = (...t) => out.why.push(join(...t)), behind = 5 - r.pos;
  const folded = ch.findIndex((c) => c.action === 'fold'), pays = (i) => folded >= 0 && lossOf(i) < lossOf(folded) - 0.005; // 降りるより得か
  const flat = gap < 0.02, vague = () => say(flat ? tr`${at(G)}と ${at(L)}は、ほぼ同じ価値です。` : tr`計算では ${at(G)}のほうが平均で ${bb}BB 良いのですが、1 つに絞れる理由は、数字では見つかりませんでした。`);
  const seen = () => { const v = (x.foe_parts || []).slice().sort((p, q) => q[1] - p[1]).filter((q) => q[1] >= 0.1).slice(0, 2); if (!pre && v.length && many < 2) say(tr`相手がここで持っている手で多いのは、${v.map(([n, w]) => `${kindName(n)} (${p0(w)})`).join(tr(' と '))} です。`); };

  // ボードを見れば気づける「自分に勝っている手」と、実際に多い手。役ができている時だけ書く
  const loses = (parts) => { if (pre || !/(ペア|トリップス|ストレート|フラッシュ|フルハウス)$/.test(x.kind || '')) return; const v = danger(r.cards, r.board, parts); if (v.length) say(...v.map((q) => tr`${q}。`)); };
  const most = (parts) => { const v = (parts || []).filter((q) => q[1] >= 0.15).slice(0, 2); if (!pre && v.length) say(tr`受けてくる手で多いのは、${v.map(([n, w]) => `${kindName(n)} (${p0(w)})`).join(tr(' と '))} です。`); };

  if (kg === 'hit' && kl === 'hit') {
    const [a, b] = [folds(g), folds(l)], [p, q] = [called(g), called(l)], bigger = G.amount > L.amount;
    if (!a || !b) return vague();
    const [fa, fb] = duo(a.x, b.x), [pa, pb] = duo(p ?? 0, q ?? 0);
    if (p == null || q == null) return say(tr`${at(L)}にした時と ${at(G)}にした時で、${who(g)}が降りる割合は ${fb} と ${fa} です。`, flat ? tr('差し引きでは、ほぼ同じ価値です。') : tr`参加された後に勝つ分まで合わせると、${at(G)}のほうが平均で ${bb}BB 良くなります。`);
    say(tr`${at(L)}にした時と ${at(G)}にした時で、${who(g)}が降りる割合は ${fb} と ${fa}、受けられた時の勝率は ${pb} と ${pa} です。`);
    if (!bigger && p < 0.35 && q < 0.35 && a.x - a.y > b.x - b.y) say(tr`受けられるとたいてい負けるので、払う額は小さいほうが得です。降ろすだけで得になる境目も、${duo(b.y, a.y).join(tr(' から '))} に下がります。`);
    else if (bigger && p > 0.52) say(tr('大きくしても受けてくる手に勝てるので、その分だけ多く取れます。'));
    else if (!bigger && p - q > 0.015) say(tr('大きく打つほど、強い手しか残らなくなります。'));
    else if (bigger && a.x - b.x > 0.015) say(tr('大きいほうが、降りてもらえる分が増えます。'));
    else say(flat ? tr('差し引きでは、ほぼ同じ価値です。') : tr`差し引きで、${at(G)}のほうが平均で ${bb}BB 良くなります。`);
    out.show = g;
    return;
  }
  if (kg === 'hit') {
    const a = folds(g), z = called(g), each = (x.replies || []).filter((q) => q.action === g && q.called != null).map((q) => q.called), join = a?.all && each.length ? [Math.min(...each), Math.max(...each)] : null, strong = z != null && z > 0.52, enough = a?.v === 'supported';
    const bluff = chk('bluff', g), deny = chk('denial', g);
    if (strong) say(tr`${at(G)}を受けてくる手にも、${p0(z)} の割合で勝てます。勝っているうちにポットを大きくできます。`);
    else if (join && join[0] > 0.52) say(tr`${at(G)}に参加してくる手にも、${p0(join[0]) === p0(join[1]) ? p0(join[0]) : tr`${p0(join[0])}〜${p0(join[1])}`} の割合で勝てます。`);
    if (enough) {
      const [p, q] = duo(a.x, a.y);
      say(tr`${strong ? tr('しかも、') : ''}${at(G)}に${who(g)}が降りる割合は ${p} です。${q} を超えれば、手の強さに関係なく得になります。`,
        !strong && bluff?.verdict === 'supported' && tr`降ろせる手は、今はあなたに平均で ${p0(bluff.values[0])} の割合で勝っている手です。`,
        !strong && deny?.verdict === 'supported' && tr`降りる手にも ${p0(deny.values[0])} の割合で逆転される目があり、それも消せます。`);
      out.show = g;
    } else if (join && join[0] > 0.52) {
      out.show = null;
    } else if (!strong && a && G.ev > -0.05) {
      const [p, q] = duo(a.x, a.y), close = a.v === 'unclear' || p === q, short = close ? tr`、それだけで得になる境目 (${q}) とほぼ同じです` : tr`、それだけで得になる境目 (${q}) には届きません`, plus = G.ev > 0.005 ? tr('平均ではプラスになります') : tr('損得はほぼなくなります');
      out.show = g;
      if (kl === 'check' && !flat && z != null && z < 0.05) return say(tr`受けられるとほとんど負けるので、相手を降ろせる分だけが利益です。${at(G)}に${who(g)}が降りる割合は ${p} で${short}。`, bluff?.verdict === 'supported' && tr`降ろせる手は、今はあなたに平均で ${p0(bluff.values[0])} の割合で勝っている手です。`, tr`チェックして負けるより、平均で ${bb}BB 多く残ります。`);
      if (kl === 'check' && !flat) return say(tr`${at(G)}に${who(g)}が降りる割合は ${p} で${short}。${z != null ? tr`受けられた時の勝率も ${p0(z)} なので、` : ''}理由は 1 つに絞れません。ただ、降ろせる分と、受けられても勝てる分を合わせると、チェックより平均で ${bb}BB 多く取れます。`);
      say(tr`${at(G)}に${who(g)}が降りる割合は ${p} で${short}。${z != null ? tr`${close ? '' : tr('それでも、')}受けられた時に ${p0(z)} 勝つ分を合わせると、${plus}。` : tr`それでも、参加された後に勝つ分を合わせると、${plus}。`}`);
    } else if (!strong) return vague();
    if (!strong && flush(r)) say(tr`受けられても、次の 1 枚でフラッシュになる目が約 ${p0(flush(r))} 残っています。`);
    if (flat) return say(tr`${at(L)}とは、ほぼ同じ価値です。`);
    if (kl === 'fold') say(tr`降りると、平均で ${bb}BB を手放すことになります。`);
    else if (kl === 'limp') say(tr`コールだけの参加 (リンプ) では、その場で全員が降りてポットを取れることがありません。その差が、平均で ${bb}BB です。`);
    else if (kl === 'call') say(pays(l) ? tr`コールでも降りるよりは得ですが、平均で ${bb}BB を取り逃します。` : tr`コールより、平均で ${bb}BB 良くなります。`);
    else if (kl === 'check') say(tr`チェックより、平均で ${bb}BB 多く取れます。`);
    return;
  }
  if (kg === 'fold' && kl === 'call' || kg === 'call' && kl === 'fold') {
    if (!odds) return vague();
    const [p, q] = duo(odds.values[0], odds.values[1]), up = kg === 'call';
    if (up && odds.verdict === 'supported') say(tr`コールに必要な勝率は ${q}${rake} で、${hand}の${win}は ${p} あります。${flat ? '' : tr`降りると、平均で ${bb}BB を手放すことになります。`}`);
    else if (up) say(tr`コールに必要な勝率は ${q}${rake}、${hand}の${win}は ${p} です。勝率だけでは決められませんが、${river ? '' : tr('この後のベットで取れる分も含めると、')}コールのほうが平均で ${bb}BB 良くなります。${flush(r) ? tr`次の 1 枚でフラッシュになる目も、約 ${p0(flush(r))} あります。` : ''}`);
    else if (odds.verdict === 'refuted') say(tr`コールに必要な勝率は ${q}${rake} ですが、${hand}の${win}は ${p} しかありません。${flat ? '' : tr`コールは、平均で ${bb}BB の損です。`}`), loses(many < 2 ? x.foe_parts : null);
    else if (r.prize) say(tr`チップの計算では、必要な勝率 ${q} に対して ${p} あります。ただ、飛ぶと賞金の望みがなくなるので、賞金で考えるとコールは平均で ${bb}BB の損です。`);
    else if (river) { if (odds.verdict !== 'unclear') return vague(); say(tr`${win}は ${p} で、必要な ${q} とほぼ同じです。わずかな差で、${at(G)}のほうが平均で ${bb}BB 良くなります。`); }
    else say(tr`${win}は ${p} で、必要な ${q} に${odds.verdict === 'supported' ? tr('足りています') : tr('ほぼ並んでいます')}。それでも、${later}ので、勝率どおりにはポットを取れません。コールは平均で ${bb}BB の損です。`);
    return seen();
  }
  if (kl === 'hit') {
    // 降りる・受ける・チェックのほうが、攻めるより良い
    const b = folds(l), z = called(l), [p, q] = b ? duo(b.x, b.y) : [], weak = z != null && z < 0.48, none = chk('value_none', l);
    if (r.situation === 'rfi') {
      say(tr`後ろにまだ ${behind} 人います。`, b && tr`${at(L)}に全員が降りる割合は ${p}${b.v === 'supported' ? tr(' です。') : tr` で、それだけで得になる境目 (${q}) に届きません。`}`, flat ? '' : L.ev < -0.005 ? tr`${hand}は参加された後に勝てる分が少なく、${at(G)}より平均で ${bb}BB 悪くなります。` : tr`${at(L)}でも得ですが、${at(G)}のほうが平均で ${bb}BB 良くなります。`);
      return;
    }
    if (weak) say(tr`${at(L)}を受けてくる手への勝率は ${p0(z)} です。攻めると、自分より強い手${z < 0.3 ? tr('ばかりが') : tr('のほうが多く')}残ります。`), loses(takers(l)), most(takers(l));
    else if (none) say(tr`${at(L)}には、相手はほとんどコールしません。弱い手からチップを取れません。`);
    const to = weak || none ? '' : tr`${at(L)}に`;
    const beat = z != null && z > 0.52;
    if (b && beat) say(tr`${at(L)}を受けてくる手にも ${p0(z)} の割合で勝てます。${flat ? tr`${at(G)}とは、ほぼ同じ価値です。` : tr`ただ、${who(l)}が ${p} 降りてしまい、${kg === 'check' ? tr('チェックで相手の手を残しておく') : kg === 'call' ? tr('コールする') : tr('降りる')}ほうが、平均で ${bb}BB 良くなります。`}`);
    else if (b && b.v === 'supported') say(tr`${to}${who(l)}が ${p} 降りるので、打っても元は取れます (境目は ${q})。${flat ? tr`${at(G)}とは、ほぼ同じ価値です。` : tr`ただ、${kg === 'check' ? tr('チェック') : kg === 'call' ? tr('コール') : tr('フォールド')}のほうが、平均で ${bb}BB 多く残ります。`}`);
    else if (b && b.v === 'refuted') say(tr`${to}${who(l)}が降りる割合${weak || none ? tr('も') : tr('は')} ${p} で、降ろすだけで得になる境目 (${q}) に届きません。`);
    else if (b) say(tr`${to}${who(l)}が降りる割合は ${p} で、降ろすだけで得になる境目 (${q}) とほぼ同じです。${flat ? '' : tr`差し引きでは、${kg === 'check' ? tr('チェック') : kg === 'call' ? tr('コール') : tr('フォールド')}のほうが、平均で ${bb}BB 良くなります。`}`);
    if (kg === 'check' && b?.v === 'supported' && !weak && !flat && many < 2 && eq != null && z != null && z < 0.55 && eq - z > 0.05) say(tr`今の勝率は ${p0(eq)} ですが、受けてくる手に対しては ${p0(z)} に下がります。弱い手を降ろすより、残しておくほうが得になる手です。`);
    if (kg === 'call' && eq != null) say(tr`コールなら弱い手も相手に残るので、${win}は ${p0(eq)} あります${odds && eq > odds.values[1] ? tr` (コールに必要なのは ${p0(odds.values[1])}${rake ? tr('、レーキ込み') : ''})` : ''}。`);
    if (!out.why.length) vague();
    else if (!weak && !none && !(b && beat) && !['supported', 'unclear'].includes(b?.v)) say(flat ? tr`${at(G)}とは、ほぼ同じ価値です。` : tr`計算では、${at(L)}より平均で ${bb}BB 良くなります。`);
    if (b && !b.all && many < 2) out.show = l;
    return;
  }
  if (kl === 'limp') {
    const q = r.checks.find((c) => c.id === 'limp_quiet');
    return say(tr`後ろにまだ ${behind} 人います。`, q && tr`だれにもレイズされずにフロップを見られる割合は ${p0(q.values[0])} です。`, flat ? tr('リンプとは、ほぼ同じ価値です。') : tr`コールだけの参加 (リンプ) より、平均で ${bb}BB 良くなります。`);
  }
  if (kg === 'limp') {
    const q = r.checks.find((c) => c.id === 'limp_quiet');
    return say(q && tr`だれにもレイズされずにフロップを見られる割合は ${p0(q.values[0])} です。`, flat ? tr`${at(L)}とは、ほぼ同じ価値です。` : kl === 'fold' ? tr`降りるより、平均で ${bb}BB 良くなります。` : tr`安く参加するほうが、${at(L)}より平均で ${bb}BB 良くなります。`);
  }
  vague();
}

/** 次に同じような場面が来た時の一言。選んだ手が正解なら、必ず「同じでよい」から始める */
function next(r, out, { x, pre, label }) {
  const { ok, mine } = out, chosen = r.choices[r.chosen], others = ok.filter((c) => !same(c, chosen)), free = mine && others.length > 0;
  const pick = mine ? chosen : ok[0], type = kindOf(pick.action), act = (c) => apart(label(c)), either = !mine && ok.length > 1;
  const names = r.choices.map((c) => kindOf(c.action)), too = others.slice(0, 2).map(label).join(tr(' や '));
  if (pre) {
    const c = cls(...r.cards), [row, col] = [Math.floor(c / 13), c % 13], [hi, lo] = [Math.min(row, col), Math.max(row, col)], pair = row === col, suited = row < col;
    const who = SEATS[r.pos], foe = SEATS[r.versus], lead = r.situation === 'rfi' ? tr`${who} で、まだ誰も参加していない時` : x.party ? tr`${foe} の${WHEN[r.situation] || tr('レイズ')}にほかの人もコールした後、${who} で答える時` : tr`${foe} の${WHEN[r.situation] || tr('レイズ')}に、${who} で答える時`;
    const say = free ? tr`今回と同じ${act(pick)}で構いません。${apart(too)}でも損はありません` : either ? tr`${ok.slice(0, 2).map(label).join(tr(' か '))}。迷ったら${act(pick)}で構いません` : label(pick) + (type === 'limp' ? tr(' (コールだけの参加)') : '');
    out.next.push(tr`${lead}の ${className(c)} は、${say}。`);
    // 同じ仲間 (ペア、上の数字が同じスーテッド / オフスート) で、同じ打ち方をする範囲
    const fam = pair ? RANK.split('').map((_, i) => i * 14) : RANK.split('').map((_, i) => i).filter((i) => i > hi).map((i) => (suited ? hi * 13 + i : i * 13 + hi));
    const top = Math.max(...r.range, 1e-6), here = (q) => r.range[q] / top > 0.005, w = (q, t) => names.reduce((s, n, a) => s + (n === t ? r.grid[a * 169 + q] : 0), 0);
    const name = pair ? tr('ペア') : tr`${className(fam[0])}〜${className(fam.at(-1))} `, stay = r.situation === 'rfi' ? tr('参加する') : tr('続ける');
    const list = fam.filter(here), own = list.indexOf(c);
    if (free || either || fam.length < 2) return;
    if (type === 'fold') {
      const v = list.map((q) => w(q, 'fold') < 0.5), n = v.indexOf(false) < 0 ? v.length : v.indexOf(false), rest = v.slice(n).some(Boolean);
      if (own >= 0 && !v[own] && n === 0 && !rest && list.length > 1) out.next.push(tr`${name}に、${stay}手はありません。`);
      else if (own >= 0 && !v[own] && n > 0 && !rest) out.next.push(n === 1 ? tr`${name}の中で${stay}のは、${className(list[0])} だけです。` : tr`${name}の中で${stay}のは、${className(list[n - 1])} 以上です。`);
    } else if (own >= 0 && w(c, type) >= 0.5) {
      let [i, j] = [own, own];
      while (i > 0 && w(list[i - 1], type) >= 0.5) i--;
      while (j < list.length - 1 && w(list[j + 1], type) >= 0.5) j++;
      const how = { hit: tr('自分から上げる'), call: tr('コールする'), limp: tr('コールで参加する'), check: tr('チェックする') }[type];
      // 一番強い手から続いていない範囲は、もっと強い手の打ち方と合わせて言わないと誤解を生む。コールだけは、強い手がレイズに回るので自然
      if (j > i && (i === 0 || type === 'call')) out.next.push(i === 0 && j === list.length - 1 ? tr`${list.length === fam.length && pair ? tr('ペア') : tr`${className(list[0])}〜${className(list.at(-1))} `}は、どれも${how}のが目安です。` : i === 0 ? tr`${name}の中では、${className(list[j])} 以上が、${how}目安です。` : tr`${name}で${how}のは、${className(list[j])} から ${className(list[i])} までが目安です (もっと強い手は、ほかの打ち方をします)。`);
    }
    return;
  }
  const need = r.checks.find((c) => c.id === 'odds')?.values[1], size = need == null ? tr('ベットを受けた') : tr`コールに必要な勝率が約 ${p0(need)} の`, twin = r.board.some((c, i) => r.board.some((d, j) => j < i && c >> 2 === d >> 2));
  const lead = r.situation === 'facing' ? tr`${size}時` : tr('自分から打てる時'), k = x.kinds?.find((q) => q.own), word = { fold: tr('フォールド'), check: tr('チェック'), call: tr('コール'), hit: r.situation === 'facing' ? tr('レイズ') : tr('ベット') };
  if (free) out.next.push(tr`今回と同じ${act(pick)}で構いません。${apart(too)}でも損はありません。`);
  else if (either) out.next.push(tr`同じ場面なら、${ok.slice(0, 2).map(label).join(tr(' か '))}。迷ったら${act(pick)}で構いません。`);
  if (!k || k.mine < 0.01) { if (!free && !either) out.next.push(tr`同じ場面なら、${label(pick)}。`); return; }
  const by = {};
  k.play.forEach((q, a) => { by[names[a]] = (by[names[a]] || 0) + q; });
  const kind = kindName(k.name) + (twin && /ペア$/.test(k.name) && k.name !== 'ツーペア' ? tr(' (ボードのペアと合わせてツーペア)') : ''), [main, w] = Object.entries(by).sort((p, q) => q[1] - p[1])[0], own = by[type] || 0;
  if (own >= 0.6) out.next.push(tr`このボードで${lead}の「${kind}」は、${word[type]}が基本です (「${kind}」全体の ${p0(own)})。`);
  else if (own >= 0.25) out.next.push(tr`このボードで${lead}の「${kind}」は、手によって打ち方が分かれます (${Object.entries(by).filter((q) => q[1] >= 0.05).sort((p, q) => q[1] - p[1]).map(([n, q]) => `${word[n]} ${p0(q)}`).join(tr('、'))})。${free || either ? '' : tr`この手は、${word[type]}の側です。`}`);
  else if (free) out.next.push(tr`このボードで${lead}の「${kind}」は、${word[main]}が多い種類です (${p0(w)})。この手は、${word[type]}でも損をしない数少ない手です。`);
  else out.next.push(tr`${either ? '' : tr`この手は、${label(pick)}。`}同じ「${kind}」でも、ほかの手は${word[main]}が${w > 0.9 ? tr('ほとんど') : tr('多め')}なので、種類でまとめて覚えないでください。`);
}
