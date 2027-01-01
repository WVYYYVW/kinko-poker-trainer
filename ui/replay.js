/* ハンドの記録から、見せる場面 (コマ) を 1 つずつ組み立てる。
   同じハンドの後のほうの記録から作ったコマは、前の記録のコマで必ず始まる。 */
import { tr } from './i18n.js';
import { rank } from './board.js';
const CARDS = { preflop: 0, flop: 3, turn: 4, river: 5 };
const ORDER = ['preflop', 'flop', 'turn', 'river'];

export function buildFrames(v) {
  const s = new Map(v.seats.map((x) => [x.pos, { stack: x.start - x.blind, bet: x.blind, folded: false, last: null }]));
  let pot = v.antes; // 中央に集まった分。場に出ているベットは含めない
  let board = 0, open = false, seen = -1;
  const frames = [];
  const snap = (type, extra) => frames.push({ type, board, pot, open, i: seen, winners: [], seats: new Map([...s].map(([k, x]) => [k, { ...x }])), ...extra });
  const gather = () => {
    // 相手が払えない分は戻る
    const b = [...s.values()].sort((x, y) => y.bet - x.bet);
    const back = b[0].bet - b[1].bet;
    b[0].bet -= back; b[0].stack += back;
    const from = [...s].filter(([, x]) => x.bet > 0).map(([k]) => k);
    for (const x of s.values()) { pot += x.bet; x.bet = 0; x.last = null; }
    if (from.length) snap('gather', { from });
  };
  const advance = (n) => {
    gather();
    for (const k of ORDER) if (CARDS[k] > board && CARDS[k] <= n) { board = CARDS[k]; snap('board'); }
  };
  snap('deal');
  v.log.forEach((e, i) => {
    if (e.street === 'end') return;
    if (CARDS[e.street] > board) advance(CARDS[e.street]);
    const x = s.get(e.pos);
    if (e.action === 'fold') x.folded = true;
    else if (e.action !== 'check') { const d = e.amount - x.bet; x.bet = e.amount; x.stack -= d; }
    x.last = e.action;
    seen = i;
    snap(e.action, { pos: e.pos });
  });
  if (v.result) gather();
  if (v.result?.showdown) { open = true; snap('reveal'); }
  if (v.board.length > board) advance(v.board.length);
  if (v.result) {
    // 3 人以上のポットでは、額の違うポットを別々の人が取ることがある
    const end = v.log.filter((e) => e.street === 'end');
    const wins = end[0]?.action === 'split' ? new Map([...s].filter(([, x]) => !x.folded).map(([k], _, a) => [k, end[0].amount / a.length])) : new Map(end.map((e) => [e.pos, e.amount]));
    const winners = [...wins.keys()].sort((a, b) => (b === v.result.winner) - (a === v.result.winner));
    // 画面に出すのは、出した分を引いた増減。中央の額と合わない分はレーキ (場代) に取られている
    const nets = new Map(v.seats.filter((x) => wins.has(x.pos)).map((x) => [x.pos, x.stack - x.start]));
    for (const x of v.seats) s.get(x.pos).stack = x.stack;
    pot = 0;
    // 一番強い手の人。2 人以上なら引き分け。強い手の人が短いスタックだった時は、サイドポットをほかの人が取る
    const power = new Map(open ? winners.map((p) => [p, rank([...v.seats.find((x) => x.pos === p).cards, ...v.board])]) : []);
    const best = Math.max(...power.values()), top = open ? winners.filter((p) => power.get(p) === best) : winners;
    snap('win', { winners, wins, nets, top, tie: top.length > 1 });
  }
  return frames;
}

/** 全額が入って手札を開いた後、ボードが board 枚の時の、それぞれの勝つ割合。出さない場面なら null */
export function oddsAt(v, board) {
  const o = v.odds?.find((x) => x.board === board);
  // 0.1.4 までの記録は 2 人だけで、1 人目の割合しかない
  if (o) return { pos: o.pos, share: Array.isArray(o.share) ? o.share : [o.share, 1 - o.share] };
  if (board !== 5 || v.board.length < 5 || !v.odds?.length) return null;
  // 5 枚開いた後は、勝った人が 100% (引き分けなら人数で分ける)
  const { pos } = v.odds[0], power = pos.map((p) => rank([...v.seats.find((x) => x.pos === p).cards, ...v.board])), best = Math.max(...power), n = power.filter((x) => x === best).length;
  return { pos, share: power.map((x) => (x === best ? 1 / n : 0)) };
}

/** そのハンドで引かれたレーキ (場代)。全員のチップの減った分 */
export const rakeOf = (v) => { const x = v.result ? v.seats.reduce((s, q) => s + q.start - q.stack, 0) : 0; return x > 0.02 ? x : 0; };

/* 参考にしたスマホのポーカーゲームの動画では、相手 1 人の行動に 0.5〜1 秒、チップの回収に 0.3〜0.4 秒、
   カード 1 枚を開くのに 0.15〜0.25 秒を使っていた。順番と重なり方は残し、待つだけの時間を短くしてある。
   lead = 手番が光ってから行動するまで、hold = 動きが済んでから次に進むまで (ミリ秒)。
   実際の長さは、これに SPEEDS の倍率を掛ける。
   チップを出す行動には、この間に 430 ミリ秒の移動が入る */
export const TIME = {
  deal: [0, 900], fold: [150, 230], check: [190, 290], call: [190, 150], limp: [190, 150], bet: [240, 260], raise: [240, 280], allin: [260, 520],
  gather: [40, 190], board: [0, 230], reveal: [120, 800], win: [160, 1050],
};
export const SPEEDS = { slow: [tr('ゆっくり'), 1.8], normal: [tr('標準'), 1.2], fast: [tr('速い'), 0.6], off: [tr('動きなし'), 0] };
/** 自分が降りた後は、選ぶ操作がなく見るだけになる。誰が何をしたかを目で追えるように、さらにこの倍率だけ時間をかける */
export const WATCH = 1.5;

/** 採点した判断ごとの、記録の中での位置。選択肢が 1 つで自動で進んだ行動は採点がないので飛ばす */
export function judged(v) {
  const out = [], raise = (a) => (a === 'allin' ? 'raise' : a);
  v.log.forEach((e, i) => {
    const r = v.records[out.length];
    if (r && e.pos === r.pos && e.street === r.street && raise(e.action) === raise(r.choices[r.chosen].action)) out.push(i);
  });
  return out;
}
/** 採点しなかった判断 (v.loose) の、記録の中での位置 */
export function loosed(v) {
  const list = v.loose || [], out = [];
  v.log.forEach((e, i) => { const x = list[out.length]; if (x && e.pos === x.pos && e.street === x.street && (e.action === x.action || e.action === 'allin' || x.action === 'allin')) out.push(i); });
  return out;
}
/** 採点した判断と採点しなかった判断を、打った順に並べる。i = 判断の番号、l = 採点しなかった判断の番号 */
export const decisions = (v) => [...judged(v).map((at, i) => ({ at, i, r: v.records[i] })), ...loosed(v).map((at, l) => ({ at, l, x: v.loose[l] }))].sort((a, b) => a.at - b.at);
/** 採点しなかった理由 */
export const whyLoose = (x) => (x.why === 'callers' ? tr('先にコールした人がいるプリフロップです。0.1.4 までの版で打ったハンドなので、採点していません。') : x.why === 'multi' ? tr`${x.players} 人が残るポットでした。この記録を付けた版では、3 人以上の判断を採点していません。` : tr('前のベットやレイズをした相手より先に打つ番です。計算ではチェックだけを扱い、比べる手がないので、採点していません。'));

/** 判断ごとの、その直前の場面。見つからなければ -1 */
export const momentsOf = (v, frames) => judged(v).map((i) => frames.findIndex((f) => f.i === i) - 1);
