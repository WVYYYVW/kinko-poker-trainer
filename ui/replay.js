/* ハンドの記録から、見せる場面 (コマ) を 1 つずつ組み立てる。
   同じハンドの後のほうの記録から作ったコマは、前の記録のコマで必ず始まる。 */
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
    const end = v.log.at(-1);
    const winners = end.action === 'split' ? [...s].filter(([, x]) => !x.folded).map(([k]) => k) : [v.result.winner];
    for (const x of v.seats) s.get(x.pos).stack = x.stack;
    pot = 0;
    snap('win', { winners, amount: end.amount / winners.length });
  }
  return frames;
}

/* 参考にしたスマホのポーカーゲームの動画では、相手 1 人の行動に 0.5〜1 秒、チップの回収に 0.3〜0.4 秒、
   カード 1 枚を開くのに 0.15〜0.25 秒を使っていた。順番と重なり方は残し、待つだけの時間を短くしてある。
   lead = 手番が光ってから行動するまで、hold = 動きが済んでから次に進むまで (ミリ秒、標準の速さ)。
   チップを出す行動には、この間に 430 ミリ秒の移動が入る */
export const TIME = {
  deal: [0, 900], fold: [150, 230], check: [190, 290], call: [190, 150], limp: [190, 150], bet: [240, 260], raise: [240, 280], allin: [260, 520],
  gather: [40, 190], board: [0, 230], reveal: [120, 800], win: [160, 1050],
};
export const SPEEDS = { slow: ['ゆっくり', 1.6], normal: ['標準', 1], fast: ['速い', 0.6], off: ['動きなし', 0] };
