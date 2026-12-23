import { el, pct } from './common.js';
import { withTerms } from './terms.js';

/* 体験用の小さなゲーム。攻める側は「必ず勝つ手」と「必ず負ける手」を半分ずつ持ち、相手はその中間の手を持つ。
   本体のエンジンと同じ後悔の割引を使い、作戦のやり直し (4 の累乗回ごと) だけ省いている */
export function toy(bet) {
  const mk = () => ({ r: [0, 0], s: [0, 0] });
  const nuts = mk(), air = mk(), foe = mk(); // [チェック/フォールド, ベット/コール]
  let t = 0;
  const now = (n) => { const a = n.r.map((x) => Math.max(0, x)), k = a[0] + a[1]; return k > 0 ? a[1] / k : 0.5; };
  const avg = (n) => { const k = n.s[0] + n.s[1]; return k > 0 ? n.s[1] / k : 0.5; };
  const learn = (n, ev) => {
    const p = now(n), v = (1 - p) * ev[0] + p * ev[1];
    const a = Math.max(0, t - 1) ** 1.5, g = (t / (t + 1)) ** 3;
    ev.forEach((x, i) => {
      n.r[i] = n.r[i] * (n.r[i] > 0 ? a / (a + 1) : 0.5) + (x - v);
      n.s[i] = n.s[i] * g + (i ? p : 1 - p);
    });
  };
  // ポットを 1 とした損益
  const hero = (c) => [[1, 1 + bet * c], [0, (1 - c) - bet * c]];
  const villain = (n, a) => [0, 0.5 * (a * (1 + bet) - n * bet)];
  return {
    step() {
      const [n, a] = hero(now(foe));
      learn(nuts, n); learn(air, a);
      learn(foe, villain(now(nuts), now(air)));
      t++;
    },
    state() {
      const [n, a, c] = [avg(nuts), avg(air), avg(foe)];
      const [en, ea] = hero(c), v = villain(n, a);
      const mix = (e, p) => (1 - p) * e[0] + p * e[1];
      const gain = 0.5 * (Math.max(...en) - mix(en, n) + Math.max(...ea) - mix(ea, a)) + Math.max(...v) - mix(v, c);
      return { t, value: n, bluff: a, call: c, error: gain / 2 };
    },
  };
}

const S = (tag, at, ...kids) => {
  const e = document.createElementNS('http://www.w3.org/2000/svg', tag);
  for (const k in at) e.setAttribute(k, at[k]);
  e.append(...kids);
  return e;
};
const W = 640, L = 46, R = 116, MAX = 1000;
const X = (t) => L + (Math.log10(Math.max(1, t)) / 3) * (W - L - R);

/** 横軸が繰り返し回数 (対数) の折れ線。series = [{ name, color, of, goal }] */
function chart(rows, { title, height, top, ticks, series, onhover }) {
  const Y = (v) => 14 + (1 - Math.min(v, top) / top) * (height - 44);
  const svg = S('svg', { viewBox: `0 0 ${W} ${height}`, role: 'img', 'aria-label': title });
  for (const v of ticks) svg.append(S('line', { x1: L, x2: W - R, y1: Y(v), y2: Y(v), class: 'rule' }), S('text', { x: L - 8, y: Y(v) + 4, 'text-anchor': 'end' }, pct(v, 0)));
  for (const v of [1, 10, 100, 1000]) svg.append(S('text', { x: X(v), y: height - 8, 'text-anchor': 'middle' }, v + ' 回'));
  const ends = [];
  for (const s of series) {
    if (s.goal !== undefined) svg.append(S('line', { x1: L, x2: W - R, y1: Y(s.goal), y2: Y(s.goal), class: 'goal', style: `stroke:${s.color}` }));
    svg.append(S('polyline', { points: rows.map((r) => `${X(r.t).toFixed(1)},${Y(s.of(r)).toFixed(1)}`).join(' '), class: 'line', style: `stroke:${s.color}` }));
    const last = rows.at(-1);
    svg.append(S('circle', { cx: X(last.t), cy: Y(s.of(last)), r: 4.5, class: 'dot', style: `fill:${s.color}` }));
    ends.push({ x: X(last.t) + 10, y: Y(s.of(last)) + 4, s, last });
  }
  // 名札が重なる時は上下に離す
  ends.sort((a, b) => a.y - b.y);
  if (ends[1] && ends[1].y - ends[0].y < 17) { const m = (ends[0].y + ends[1].y) / 2; ends[0].y = m - 8.5; ends[1].y = m + 8.5; }
  for (const e of ends) svg.append(S('text', { x: e.x, y: e.y, class: 'name' }, `${e.s.name} ${pct(e.s.of(e.last), e.s.d ?? 0)}`));
  const cross = S('line', { y1: 14, y2: height - 30, class: 'cross' });
  cross.style.display = 'none';
  svg.append(cross);
  svg.addEventListener('pointermove', (ev) => {
    const b = svg.getBoundingClientRect(), x = ((ev.clientX - b.left) / b.width) * W;
    const r = rows.reduce((p, q) => (Math.abs(X(q.t) - x) < Math.abs(X(p.t) - x) ? q : p));
    cross.style.display = ''; cross.setAttribute('x1', X(r.t)); cross.setAttribute('x2', X(r.t));
    onhover(r);
  });
  svg.addEventListener('pointerleave', () => { cross.style.display = 'none'; onhover(null); });
  return el('figure', null, el('figcaption', null, title), svg);
}

function demo() {
  let bet = 0.5, game, rows;
  const box = el('div.panel.demo');
  const read = el('p.read', { role: 'status' });
  const reset = () => { game = toy(bet); rows = []; run(1); };
  const run = (n) => { for (let i = 0; i < n && rows.length < MAX; i++) { game.step(); rows.push(game.state()); } draw(); };
  const tell = (r) => { read.textContent = `${r.t} 回目: ブラフ ${pct(r.bluff)}、コール ${pct(r.call)}、計算誤差 ポットの ${pct(r.error, 2)}`; };
  const draw = () => {
    const goal = { bluff: bet / (1 + bet), call: 1 / (1 + bet) };
    const at = rows.at(-1), full = rows.length >= MAX;
    const hover = (r) => tell(r || at);
    const early = rows.filter((r) => [1, 2, 5, 10, 20, 50, 100, 200, 500, 1000].includes(r.t));
    box.replaceChildren(
      el('p', null, '場に 5 枚とも開いた、最後の 1 回のベットだけのゲームです。攻める側の手は「必ず勝つ手」か「必ず負ける手」が半分ずつ。受ける側は、負ける手にだけ勝てる中間の手を持っています。負ける手で何割ブラフし、受ける側は何割コールすればよいでしょうか。'),
      el('div.row', null, el('span', null, 'ベットの大きさ'), [[0.33, 'ポットの 33%'], [0.5, '50%'], [1, '100%']].map(([v, n]) => el('button', { 'aria-pressed': String(v === bet), onclick: () => { bet = v; reset(); } }, n))),
      el('div.row', null, el('span', null, '繰り返す'), [1, 10, 100].map((n) => el('button', { disabled: full, onclick: () => run(n) }, `+${n} 回`)), el('button.main', { disabled: full, onclick: () => run(MAX) }, '1000 回まで'), el('button', { onclick: reset }, '最初から')),
      chart(rows, { title: '作戦の変化 (点線は、数式で求めた正解)', height: 230, top: 1, ticks: [0, 0.25, 0.5, 0.75, 1], onhover: hover, series: [
        { name: 'ブラフ', color: 'var(--series1)', of: (r) => r.bluff, goal: goal.bluff }, { name: 'コール', color: 'var(--series2)', of: (r) => r.call, goal: goal.call }] }),
      chart(rows, { title: '計算誤差 (ポット比)。0 に近いほど正解に近い', height: 150, top: 0.15, ticks: [0, 0.05, 0.1, 0.15], onhover: hover, series: [{ name: '誤差', color: 'var(--dim)', of: (r) => r.error, d: 1 }] }),
      read,
      el('p', null, `正解は、負ける手のうち ${pct(goal.bluff, 0)} をブラフし、受ける側が ${pct(goal.call, 0)} コールすること。プログラムはこの式を教わっていません。損得を数えて直すことを繰り返すだけで近づきます。`),
      el('details', null, el('summary', null, '数字を表で見る'), el('table', null, el('tr', null, ['繰り返し', 'ブラフ', 'コール', '計算誤差'].map((x) => el('th', null, x))),
        early.map((r) => el('tr', null, el('td', null, r.t + ' 回'), el('td', null, pct(r.bluff)), el('td', null, pct(r.call)), el('td', null, pct(r.error, 2)))))),
    );
    tell(at);
  };
  reset();
  return box;
}

const p = (t) => el('p', null, withTerms(t));
const ul = (...v) => el('ul', null, v.map((t) => el('li', null, t)));
const table = (head, rows) => el('table', null, el('tr', null, head.map((x) => el('th', null, x))), rows.map((r) => el('tr', null, r.map((x) => el('td', null, x)))));
const more = (...kids) => el('details.more', null, el('summary', null, 'もっと詳しく'), kids);
const part = (title, ...kids) => el('section', null, el('h2', null, title), kids);

export function initHow(root) {
  root.replaceChildren(el('article.how', null,
    el('h1', null, '計算のしくみ'),
    p('このアプリは、答えの一覧を持っているのではなく、その場面の答えを自分で計算しています。どう計算し、どこまで信用できるのかをまとめました。'),

    part('1. 探しているもの',
      p('探しているのは均衡戦略です。お互いに相手の作戦を知っていても、「打ち方を変えればもっと得をする」という余地がなくなった組み合わせを指します。'),
      p('相手がどう打ってきても大きくは損をしない打ち方なので、判断の基準に使えます。相手のミスから一番多く取る打ち方とは別のものです。'),
      more(ul(
        '2 人で奪い合い、手数料もないゲームでは、これから説明する方法で均衡 (ナッシュ均衡) に近づくことが数学的に証明されています。',
        'レーキや賞金の計算 (ICM) が入ると 2 人の損得の合計が 0 でなくなり、この証明はそのまま使えません。そのためこのアプリは、近づいたはずだと決めつけず、3 の方法で誤差を毎回測ります。'))),

    part('2. 探し方: 後悔を減らす',
      p('最初は、どの手でも適当に打つところから始めます。そこから次の 3 つを何十回、何百回と繰り返します。'),
      el('ol', null, [
        '今の作戦どうしで対戦し、すべての手について「別の行動ならいくら得だったか」を数えます。この差を後悔と呼びます。',
        '後悔が大きい行動ほど、次から多く選びます。',
        '相手も同じように直してくるので、また数え直します。',
      ].map((t) => el('li', null, t))),
      p('毎回の作戦は行き過ぎたり戻ったりしますが、全体の平均をとると均衡に近づきます。小さなゲームで、実際に試せます。'),
      demo(),
      more(ul(
        '方法の名前は CFR (Counterfactual Regret Minimization) です。フロップ以降は、古い後悔を少しずつ忘れる Discounted CFR を使います。正の後悔には回数の 1.5 乗に応じた割引、負の後悔には毎回 0.5 倍、平均には 3 乗の重みを掛けます。平均は 4 の累乗回ごとに取り直し、序盤の粗い作戦を捨てます。',
        '配られ方をくじ引きで試すのではなく、両者が持ちうるすべての手をまとめて計算します。自分の手と場のカードを相手が持てないことも、1 組ずつ反映します。',
        'スートを入れ替えても同じになる場面は 1 度だけ計算し、入れ替えると同じになる手には同じ作戦を使います。',
        'メモリを節約するため、後悔と作戦は 16 ビットに縮めて保存します。',
        '上のゲームも同じ割引で計算しています。省いているのは、平均の取り直しだけです。'))),

    part('3. 正解への近さの測り方',
      p('答えが合っているかは、「相手がこちらの作戦をすべて知り、最善の対策をしてきたら、どれだけ取られるか」で測ります。これが計算誤差です。0 なら均衡そのもので、ポットの 0.5% なら、10BB のポットで 0.05BB しか取られません。'),
      table(['計算の優先', '目標の誤差', 'フロップの最長時間'], [['速さ優先', '1.5%', '3 秒'], ['標準', '0.7%', '7 秒'], ['正確さ優先', '0.3%', '25 秒']]),
      p('両者のレンジがとても広いフロップ (リンプで始まったポットなど) は計算が重いので、最長時間を 1.4 倍まで延ばします。速さ優先の時は、ターンとリバーのカードを 1 回の反復で 3 分の 1 ずつ、順番に通ります。1 周すればすべてのカードを同じ回数だけ通るので、向かう先の均衡は変わりません。その分、反復の回数を増やせます。'),
      p('この目標はフロップのものです。ターンは 0.4 倍、リバーは 0.1 倍まで詰めます。目標に届くか、時間が来たところで止めます。時間切れの時は目標より誤差が残るので、実際の値を分析画面に毎回表示します。EV の差がこの誤差より小さい行動どうしには、優劣を付けません。'),
      more(
        ul('計算誤差 = ((相手が自分だけ最善に変えた時の得) + (自分だけが最善に変えた時の得)) ÷ 2。最善の打ち方は近似せず、作れる選択肢をすべて調べて求めます。',
          'この数字は場面全体の平均です。めったに来ない分岐では、個々のハンドの誤差がこれより大きく残ることがあります。その目印になるのが、頻度と EV の食い違いです。均衡で混ぜて使う行動の EV は、本来等しいはずだからです。食い違いが大きいハンドでは「差とみなせる目安」を広げ、均衡が 1 割以上使う行動は損に数えません。',
          'これは「選べるベットサイズとレンジを決めた、そのゲームの中での誤差」です。サイズを絞ったことやレンジの見積もりのずれは含みません。'),
        el('p', null, '開発に使った PC での計測例 (K♥ 7♥ 2♣、広いレンジどうし、100BB)'),
        table(['ベットサイズの種類', '時間', '計算誤差'], [['1 種類', '5.6 秒', '0.29%'], ['1 種類', '9.5 秒', '0.12%'], ['1 種類', '20 秒', '0.04%'], ['2 種類', '13 秒', '2.1%'], ['2 種類', '36 秒', '0.47%']]))),

    part('4. プリフロップは近似',
      p('プリフロップからリバーまでを丸ごと解くには、家庭用の PC では大きすぎます。そこでプリフロップは、形を単純にしたゲームとして解いています。フロップ以降より精度が低いので、境目のハンドは目安として見てください。'),
      more(ul(
        'オープンした人と、最初に参加した 1 人だけの勝負とみなします。3 人以上がフロップを見る展開は扱いません。',
        'オールインの勝率は、169 種類どうしの組み合わせをすべて数えた正確な値です。',
        'フロップ以降の価値は「勝率 + 位置の有利さ + 手の強さや打ちやすさ」で見積もります。補正の式は、このアプリのフロップ以降の計算で代表的な局面を解き、各ハンドが実際にポットの何割を取れたかに当てはめて決めました。',
        'コールした人の後ろにまだ人がいる時は、その人たちがレイズしたり加わったりする割合も、計算しながら見積もって差し引きます。',
        'オープンを 1BB にした時はリンプ (BB と同額で参加) として解きます。後ろの席はレイズか降りるか、BB はチェックかレイズを選びます。',
        '計算には、後悔が負になったら 0 に戻す CFR+ を使います。',
        'オープン、3ベット、4ベットの大きさは 1 種類ずつで、25BB 以下ではいきなりオールインする選択肢も加わります。'))),

    part('5. 対戦中の計算',
      p('フロップ、ターン、リバーに進むたびに、そこから先を計算し直します。今のストリートは選べるサイズを多めに、先のストリートは少なめにして、短い時間に収めています。'),
      p('あなたが考えている間に、選びそうな行動のその先を裏で計算しておくので、相手の番で待つ時間が短くなります。'),
      more(ul(
        '次のストリートのレンジは、それまでの行動を均衡どおりに選んだ場合の割合で絞り込みます。',
        '巻き戻した時は、記録した行動をその場面までやり直してから、続きを計算し直します。',
        'フロップに進むのは 2 人までです。あなたが参加していないポットは、勝率だけで簡単に決着させます。',
        'S&G と MTT では、チップを賞金の期待値に直して計算します (Malmuth-Harville 方式の ICM)。MTT の他の卓は、平均スタックの集まりとして扱います。入賞まで遠い間はチップの量で計算します。'))),

    part('6. 相手の性格と、合わせた打ち方',
      p('相手は、均衡戦略を癖の向きに崩した打ち方をします。例えば粘り屋は、降りる割合を減らし、その分コールを増やします。採点の基準は、相手の性格に関係なく均衡戦略です。'),
      p('分析に出る「合わせた打ち方」は、相手がその癖で打ち続けるとした時に一番得をする行動です。読みが外れていれば逆に損をするので、均衡とは分けて表示します。'),
      more(ul(
        '対戦で実際に使う崩し方と、「合わせた打ち方」の計算で仮定する崩し方は、同じ式です。',
        '計算できるのはフロップ以降だけで、各ストリートの始まりのレンジには均衡のものを使います。'))),

    part('7. 理由を後付けにしないために',
      p('計算が出すのは「どの行動がいくら得か」だけで、理由は出てきません。もっともらしい理由を後から付けると間違えやすいので、「バリューになっている」「ブロッカーが効いている」といった理由の候補を 1 つずつ数値で確かめ、支持・否定・判断不能に分けています。'),
      p('Claude に渡すデータにもこの判定が入っていて、否定された理由は使わないように頼んでいます。それでも Claude の解説が間違うことはあるので、数値と見比べてください。')),

    part('8. 確かめたことと、確かめていないこと',
      p('計算の正しさは、作った AI とは別の AI が、独立に書いた検算プログラムで調べました。'),
      el('h3', null, '一致を確かめたもの'),
      ul('計算誤差とゲームの価値 (レーキ、ICM、引き分けの多いボードを含む)', '役の判定 (5 枚と 7 枚の全組み合わせ)', 'ICM (400 通り) と、プリフロップの勝率表', '2 人戦のオールインかフォールドかの答え (3、5、8BB)'),
      el('h3', null, '見つかって直したもの'),
      ul('同じスートが多いボードを長時間計算すると、表示する誤差が実際より小さくなる不具合。他に 3 件。直した後に同じプログラムで調べ直し、表示と実際の値が一致しました。'),
      el('h3', null, '公開されている数値と比べたもの'),
      p('プリフロップだけは、公開記事に載っている GTO Wizard の解析値と、降りる割合を比べました。あちらは 8〜9 人卓の値を含み、条件がそろっていないので、おおよその比較です。'),
      table(['場面', 'このアプリ', '公開値'], [
        ['40BB、BTN の 2.3BB オープンに SB', '72%', '71%'],
        ['40BB、CO の 2.3BB オープンに SB', '78%', '73%'],
        ['100BB、UTG の 2.1BB オープンに BB', '41%', '37%'],
        ['100BB、UTG の 3BB オープンに BB', '77%', '73%'],
        ['100BB、UTG の 2.1BB オープンに BTN', '83%', '75%'],
        ['100BB、CO の 3BB オープンに BB', '63%', '47%']]),
      p('多くは差が 10 ポイント以内ですが、最後の例のように大きくずれる場面もあります。BTN の小さなオープンに対しては、BB が守りすぎる傾向も残っています。'),
      el('h3', null, 'まだ確かめていないもの'),
      ul('フロップ以降の答えが、GTO Wizard など他のソフトとどれくらい一致するか', '6 人戦のプリフロップの答えを、別のプログラムで解いた場合との差'))));
}
