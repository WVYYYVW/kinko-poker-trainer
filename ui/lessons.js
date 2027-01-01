import { tr, trn } from './i18n.js';
import { invoke, el, pc, high, store, fail, askClaude } from './common.js';
import { withTerms } from './terms.js';
import { practice } from './play.js';
import { share, weakest } from './measure.js';
import { useKeys } from './drill.js';
import { bluffFig, cardRows, comboFig, defendFig, icmFig, luckFig, oddsFig, openFig, orderFig, outsFig } from './figures.js';

const LEVELS = [tr('入門'), tr('初級'), tr('中級'), tr('上級')];
const NEED = 4, COUNT = 5;

/* 本文: 文字列は段落、['見出し', ...] は節、関数は図を作るもの。数値例は計算で確かめられるものだけを書く。
   spot: 成績の「場面別」のうち、この内容が効くもの */
const LESSONS = [
  { id: 'hands', level: 0, title: tr('勝負の決まり方と役'), quiz: ['showdown'], goal: tr('どちらの手が勝つかを見分けられる'), body: [
    tr('自分だけの 2 枚と、全員で使う場の 5 枚。この 7 枚から一番強い 5 枚を選んで比べます。場の 5 枚だけを使っても構いません。'),
    [tr('覚える順番'), tr('役の強さは、出にくさの順です。上から、ストレートフラッシュ、フォーカード、フルハウス、フラッシュ、ストレート、スリーカード、ツーペア、ワンペア、役なし。'), tr('初めのうちに間違えやすいのは「フラッシュはストレートより強い」「フルハウスはフラッシュより強い」の 2 つです。')],
    [tr('同じ役の時'), tr('役を作っている数字が大きいほうが勝ちます。そこも同じなら、残りのカードを大きい順に比べます。スートに強弱はありません。5 枚がすべて同じ強さなら引き分けで、ポットを分けます。')],
    cardRows(tr('場が A♠ K♦ 7♣ 7♥ 2♠ の時、強い順に並べると'), [[tr('フルハウス'), 'Ks Kh', tr('K が 3 枚と 7 が 2 枚')], [tr('スリーカード'), 'Qc 7s', tr('7 が 3 枚。残りは A と K')], [tr('ツーペア'), 'Ah Qd', tr('A と 7 のペア。残りは K')], [tr('ツーペア'), 'Kc Qh', tr('K と 7 のペア。上の手とは、A と K の差で負ける')]])],
    play: [{}, tr('最後まで残った手を見比べ、どちらがなぜ勝ったかを言葉にしてみましょう。')] },
  { id: 'seats', level: 0, title: tr('ハンドの流れと席の有利'), quiz: ['position'], goal: tr('後から行動できる席がなぜ有利かを説明できる'), body: [
    tr('1 回の勝負は、プリフロップ、フロップ、ターン、リバーの順に進み、それぞれでベットの機会があります。'),
    [tr('後から行動する強み'), tr('相手がチェックしたかベットしたかを見てから決められるので、同じカードでも後の席のほうが得をしやすくなります。弱い時は無料で次のカードを見られ、強い時はポットの大きさを決められます。'), tr('BTN はフロップ以降ずっと最後に行動できるため、一番多くのハンドで参加できます。')],
    [tr('SB と BB'), tr('先にチップを払わされ、しかもフロップ以降は先に行動します。長い目で見れば負けやすい席で、目標は「負けを小さくすること」です。')], orderFig],
    play: [{}, tr('自分の席と、フロップ以降で先に動くか後に動くかを毎回確かめましょう。')] },
  { id: 'ev', level: 0, title: tr('結果ではなく判断を見る'), quiz: ['equity'], goal: tr('1 回の勝ち負けと、判断の良し悪しを分けて考えられる'), body: [
    tr('勝率 80% の勝負でも、5 回に 1 回は負けます。負けたから判断が悪かった、勝ったから良かった、とは言えません。'),
    [tr('EV という物差し'), tr('同じ場面を何度も繰り返した時の平均の損益が EV です。このアプリの採点は、勝ったかどうかではなく EV で行います。'), tr('例: 10BB を失うか 10BB を得るかの勝負で勝率が 60% なら、平均は 0.6 × 10 − 0.4 × 10 = +2BB。4 割は負けますが、続けるべき勝負です。')], luckFig,
    [tr('勝率の感覚をつかむ'), tr('全額を入れた時の勝率は、組み合わせの形でおおよそ決まります。大きいペア対小さいペアは約 80%。ペア対、それより高い 2 枚の札は半々に近い勝負です。確認問題で形ごとの勝率に慣れましょう。')]],
    play: [{}, tr('採点の「EV ロス」と、ハンドの勝ち負けが一致しない場面を探しましょう。')] },
  { id: 'open', level: 1, title: tr('参加するハンドを選ぶ'), quiz: ['open'], spot: ['rfi'], goal: tr('席に合わせて、レイズするか降りるかを決められる'), body: [
    tr('最初に参加する時は、コールではなくレイズが基本です。全員が降りてその場で勝てる可能性が加わるからです。'),
    [tr('後ろの人数で決まる'), tr('後ろに 5 人いる UTG では、誰かが強い手を持っている可能性が高いので、参加を絞ります。後ろが 2 人だけの BTN では、広く参加できます。')], openFig,
    [tr('ハンドの伸びしろ'), tr('同じスートの 2 枚や、数字が近い 2 枚は、強い役に育つことがあるので、見た目の数字より価値があります。逆に、スートが違って数字も離れた手は、高い札が 1 枚あっても苦しくなりがちです。')],
    [tr('境目の手'), tr('レイズでもフォールドでも EV がほとんど同じ手があります。そこで悩みすぎる必要はありません。まずは、はっきり得な手と損な手を区別しましょう。')]],
    play: [{ focus: 'rfi', opponent: 'theory' }, tr('全員が降りて自分に回ってくる場面だけを配ります。席ごとの広さの違いに注目しましょう。')] },
  { id: 'odds', level: 1, title: tr('コールに必要な勝率'), quiz: ['potodds'], spot: ['facing'], goal: tr('ベットの大きさから必要勝率を計算できる'), body: [
    tr('相手のベットにコールするかどうかは「勝てそうか」ではなく、「必要な勝率に足りるか」で考えます。'),
    [tr('計算'), tr('必要勝率 = コールする額 ÷ コールした後のポット。ポット 10 に 5 のベットなら、5 ÷ (10 + 5 + 5) = 25%。4 回に 1 回勝てば損をしません。'), tr('ポットと同じ額のベットなら 10 ÷ 30 = 約 33%。大きなベットほど、高い勝率が要ります。')], oddsFig,
    [tr('勝率どおりに行かない時'), tr('この計算がそのまま使えるのは、これ以上ベットがない時です。途中のストリートでは、後でまたベットされて降ろされることがあるので、勝率が足りていてもコールが損になることがあります。逆に、完成すれば大きく取れる手は、少し足りなくても得になることがあります。')]],
    play: [{ focus: 'postflop' }, tr('ベットされるたびに、必要勝率を先に計算してから選びましょう。分析の「なぜ」で答え合わせができます。')] },
  { id: 'outs', level: 1, title: tr('逆転の可能性を数える'), quiz: ['outs'], goal: tr('完成していない手の勝率を見積もれる'), body: [
    tr('今は負けていても、次のカードで逆転できる手があります。逆転できるカードの枚数を数えると、勝率を見積もれます。'),
    [tr('4 倍と 2 倍の目安'), tr('残り 2 枚なら枚数 × 4%、残り 1 枚なら枚数 × 2% がおおよその完成率です。フラッシュまであと 1 枚なら残りは 9 枚なので、フロップでは約 36%。両面で待つストレートは 8 枚で約 32%、真ん中を待つ形は 4 枚で約 16%です。')], outsFig,
    [tr('注意'), tr('完成しても負けることがあります。また「残り 2 枚で 4 倍」は、最後までカードを見られる場合の数字です。フロップでコールしても、ターンでまたベットされるかもしれません。')]],
    play: [{ focus: 'postflop' }, tr('自分のドローの枚数を数え、必要勝率と比べてから選びましょう。')] },
  { id: 'defend', level: 1, title: tr('オープンされた時の対応'), quiz: ['defend'], spot: ['vs_open'], goal: tr('降りる・コール・3ベットを使い分けられる'), body: [
    tr('誰かがオープンした後の選択肢は、降りる、コール、3ベットの 3 つです。'),
    [tr('相手の席を見る'), tr('前の席の人ほど強い手に絞って参加しています。同じ手でも、UTG のオープンには降り、BTN のオープンには参加する、ということがよくあります。')],
    [tr('BB は特別'), tr('1BB をもう払っていて、自分が最後に決めるので、他の席より安くコールできます。そのぶん広く守れます。ただしフロップ以降は先に行動するので、弱い手まで全部守れるわけではありません。どこまで守れるかは、相手の席で大きく変わります。')], defendFig,
    [tr('3ベットの 2 つの役割'), tr('強い手でポットを大きくすることと、相手を降ろすこと。相手が降りる分と、コールされた時の戦いやすさの両方が利益になります。')]],
    play: [{ focus: 'vs_open', opponent: 'theory' }, tr('オープンされた場面だけを配ります。相手の席によって答えが変わることを確かめましょう。')] },
  { id: 'range', level: 2, title: tr('手ではなくレンジで考える'), quiz: ['advantage'], spot: ['first'], goal: tr('ボードがどちらのレンジに合うかを判断できる'), body: [
    tr('「相手は AK だろう」と 1 つに決めると、外れた時に大きく間違えます。ここまでの行動から考えられる手の集まり、レンジで考えます。'),
    [tr('ボードとの相性'), tr('BTN のオープンに BB がコールした場面を考えます。BTN は AA や AK などの強い手を含みますが、BB は強い手の多くを 3ベットしたので、残りは中くらいの手が中心です。'), tr('そのため A や K の高いボードでは BTN のレンジが有利になりやすく、数字の低い、つながったボードでは差が縮まります。')],
    [tr('ベットへのつながり'), tr('レンジ全体で有利なら、小さなベットを多くの手で打てます。とても強い手を自分だけが持てるなら、大きなベットも使えます。1 つの手の強さだけでなく、どちらのレンジが有利かを先に考えましょう。')]],
    play: [{ focus: 'postflop' }, tr('フロップが開いたら、まずレンジ全体の有利不利を予想し、分析の「理由を数字で確かめる」にある「レンジ全体の有利」と比べましょう。')] },
  { id: 'combos', level: 2, title: tr('組み合わせの数で考える'), quiz: ['combos'], goal: tr('相手の手が何通りあるかを数えられる'), body: [
    tr('相手のレンジの中身は、組み合わせの数で比べます。'),
    [tr('基本の数'), tr('ペアは 6 通り。ペアでない手は 16 通りで、うち同じスートが 4 通り、違うスートが 12 通りです。つまり AK は AA より 2 倍以上多く配られます。')],
    [tr('見えているカードで減る'), tr('場に A が 1 枚あると、相手の AA は 3 通り、AK は 12 通りに減ります。自分も A を持っていれば、AA は 1 通り、AK は 8 通りです。')], comboFig,
    [tr('使い方'), tr('相手のベットに対して「勝っている組み合わせ」と「負けている組み合わせ」を数え、その比率を必要勝率と比べます。なんとなくの印象が、数字に変わります。')]],
    play: [{ focus: 'postflop' }, tr('リバーでベットされたら、相手の強い手とブラフの組み合わせを数えてみましょう。')] },
  { id: 'bluff', level: 2, title: tr('ベットの目的と損益分岐'), quiz: ['breakeven'], spot: ['first'], goal: tr('ブラフが成り立つ条件を計算できる'), body: [
    tr('ベットの利益は 2 つの道から来ます。弱い手にコールしてもらうこと (バリュー) と、強い手に降りてもらうこと (ブラフ) です。'),
    [tr('バリューの基準'), tr('大事なのは「レンジ全体に勝っているか」ではなく「コールしてくる手に勝っているか」です。全体に 70% 勝っていても、コールするのが強い手だけなら、ベットは得にならないことがあります。')],
    [tr('ブラフの基準'), tr('必要な成功率 = ベット額 ÷ (ベット額 + ポット)。ポット 10 に 5 なら約 33%、10 なら 50% です。'), tr('ただし、成功率が足りていても、チェックのほうがもっと良ければベットは最善ではありません。必ず他の選択肢と比べます。')], bluffFig,
    [tr('目的のないベットを避ける'), tr('強い手しかコールせず、弱い手しか降りないベットは、どちらの道からも利益が出ません。中くらいの手でよく起きる間違いです。')]],
    play: [{ focus: 'postflop' }, tr('ベットする前に「どの手がコールし、どの手が降りるか」を言葉にしてみましょう。')] },
  { id: 'polar', level: 2, title: tr('ブラフを混ぜる割合'), quiz: ['polar'], goal: tr('ベットサイズに合うブラフの割合が分かる'), body: [
    tr('強い手だけでベットすると、相手は毎回降ります。ブラフが多すぎると、毎回コールされます。ちょうど良い割合があります。'),
    [tr('釣り合う点'), tr('リバーで、相手が「ブラフにだけ勝てる手」を持っているとします。ブラフの割合が相手の必要勝率と同じなら、相手はどちらを選んでも損得なし。これが均衡です。'), tr('ポットと同じ額のベットなら必要勝率は 33% なので、バリュー 2 に対してブラフ 1。サイズが小さいほど、混ぜられるブラフは減ります。')],
    [tr('無差別は「どうでもいい」ではない'), tr('均衡で混ざっている手は、相手が均衡どおりなら、どちらでも EV が同じです。しかし相手が偏っていれば、どちらかがはっきり得になります。上級のレッスンで扱います。')]],
    play: [{ focus: 'postflop', opponent: 'theory' }, tr('リバーでベットする時、同じ打ち方をするブラフが自分のレンジにあるかを考えましょう。')] },
  { id: 'defend_bets', level: 2, title: tr('ブロッカーで選ぶ'), quiz: ['blocker'], spot: ['facing'], goal: tr('持っているカードが相手の手をどう減らすかを使える'), body: [
    tr('自分が持つカードは、相手が持てません。強さが同じくらいの手から 1 つを選ぶ時、この差が決め手になることがあります。'),
    [tr('ブラフの時'), tr('相手がコールする強い手を減らすカードを持っていると、成功しやすくなります。同じスートが 3 枚あるボードで、そのスートの A を持っている場合が典型です。')],
    [tr('コールの時'), tr('逆に、相手のバリューの手を減らし、ブラフの手を減らさないカードが役に立ちます。')],
    [tr('大きさを確かめる'), tr('効果は多くの場合、数 % です。必要な成功率に全く足りないブラフを、ブロッカーだけで正当化することはできません。このアプリでは、同じくらいの勝率の手と比べて何ポイント変わるかを表示しています。')]],
    play: [{ focus: 'postflop' }, tr('分析の「理由を数字で確かめる」にある「持っているカードの影響」を見て、実際に何ポイント動くかを確かめましょう。')] },
  { id: 'read', level: 3, title: tr('計算結果を正しく読む'), quiz: ['noise'], goal: tr('頻度と EV 差から、言えることと言えないことを分けられる'), body: [
    tr('ソルバーの答えは、そのままでは理由を教えてくれません。後から理由を付けると、もっともらしい間違いをしがちです。'),
    [tr('見る順番'), tr('1. EV の差が計算誤差より大きいか。小さければ優劣はつけられません。'), tr('2. その手だけでなく、似た手も同じ動きをしているか。1 つの手だけの例外に意味を付けないようにします。'), tr('3. 考えた理由から予想されることが、数字に表れているか。「バリューだから」と言うなら、コールしてくる手への勝率が 50% を超えているはずです。')],
    [tr('頻度は理由ではない'), tr('「70% ベットだから良い手」ではありません。頻度は、レンジ全体の釣り合いを取るために決まります。EV が同じ範囲では、細かい頻度は計算のたびに変わることもあります。')],
    [tr('前提を忘れない'), tr('結果は、入力したレンジ、選べるベットサイズ、相手が均衡どおりに打つという前提の上にあります。前提が違えば、答えも変わります。')]],
    play: [{ focus: 'postflop' }, tr('判断の後、理由を自分で先に言ってから分析の「なぜ」を読みましょう。食い違った所こそ学びどころです。')] },
  { id: 'push', level: 3, title: tr('短いスタックの戦い方'), quiz: ['pushfold'], spot: ['vs_jam'], goal: tr('10BB 以下で、全額を入れるか降りるかを選べる'), body: [
    tr('スタックが短くなると、小さくレイズしても、残りで降りる余地がほとんどありません。8BB ほどになると、全額を入れるか降りるかの 2 択が基本になります。'),
    [tr('広く攻められる理由'), tr('ブラインドとアンティだけで 2BB 以上あり、8BB の人には大きな金額です。全員が降りれば、それがそのまま増えます。'), tr('さらに、全額を入れれば最後までカードを見られるので、勝率を取りこぼしません。')],
    [tr('受ける側は狭い'), tr('攻める側には「相手が降りる」利益がありますが、コールする側にはそれがありません。同じ手でも、攻めるなら良く、受けるなら悪いことがあります。')]],
    play: [{ stack: 8, ante: 0.125, rake: 0, opponent: 'theory' }, tr('全員 8BB で打ちます。「攻める時」と「受ける時」の広さの違いを感じましょう。')] },
  { id: 'icm', level: 3, title: tr('賞金を考える (ICM)'), quiz: ['icm'], goal: tr('入賞が近い場面で、必要勝率が上がる理由を説明できる'), body: [
    tr('トーナメントでは、チップを 2 倍にしても賞金の期待値は 2 倍になりません。飛べば 0 になるのに、です。'),
    [tr('必要勝率が上がる'), tr('チップだけなら 50% 弱で良いコールでも、入賞の手前では 60% 以上が必要になることがあります。差が大きいのは、自分より短いスタックの人が他にいる時です。その人が先に飛ぶのを待てるからです。')], icmFig,
    [tr('立場で変わる'), tr('一番大きいスタックの人は、負けても飛びません。飛びたくない人に圧力をかけられます。逆に中くらいのスタックの人は、大きいスタックとぶつかるのが一番の損になります。')],
    [tr('使いすぎない'), tr('入賞まで遠いうちは、影響は小さくなります。慎重になりすぎると、ブラインドに削られて不利になります。')]],
    play: [{ format: 'sng', stage: 'bubble', opponent: 'theory' }, tr('S&G の入賞直前から始めます。スタックの順位を確かめてから、全額の勝負を受けるかを決めましょう。')] },
  { id: 'exploit', level: 3, title: tr('相手に合わせて変える'), quiz: ['exploit', 'bluffcatch'], goal: tr('相手の偏りに応じて、どちらに寄せるかを決められる'), body: [
    tr('均衡戦略は、誰が相手でも大きく負けない打ち方です。しかし相手に偏りがあれば、合わせて変えるほうが利益は増えます。'),
    [tr('寄せる方向'), tr('降りない相手: ブラフを減らし、バリューのベットを増やします。'), tr('すぐ降りる相手: ブラフを増やします。その相手が強く出てきたら、素直に降ります。'), tr('ブラフが多い相手: 中くらいの手でも広くコールします。'), tr('自分から攻めない相手がベットしたら、強い手を疑います。')],
    [tr('実際の人に多い偏り'), tr('公開されている記録を数えると、初心者は配られた手の約 6 割で参加し、レイズされても降りるのは約 4 割でした。上級者は約 2 割で参加し、レイズには 8 割以上降ります。広く参加して降りない相手には、強い手で大きめに打つのが効きます。'), tr('中級者と上級者は、フロップのベットに 55% ほど降りていました。AI と打ったプロは 44% です。降りすぎる相手には、小さめのブラフが通りやすくなります。'), tr('これは平均の話です。同じ強さでも、降りない人とすぐ降りる人がいるので、目の前の相手の行動で確かめます。')],
    [tr('根拠の量を考える'), tr('5 回や 10 回見ただけでは、偏りか偶然かは分かりません。はっきりするまでは均衡に近く打ち、観察が増えるほど大きく寄せます。'), tr('寄せれば、自分にも隙ができます。相手が気づいて変えてきたら、戻しましょう。')]],
    play: [{ opponent: 'mixed' }, tr('相手の性格は見えません。「相手 1」のような番号は対戦中ずっと同じ相手を指すので、番号ごとに打ち方を覚えて予想し、ハンドの後の分析で答え合わせをしましょう。慣れたら、実践の「相手の強さ」で、記録から作った相手とも打ってみてください。')] },
];

let root, open = null;
const done = () => store.get('lessons', {});

/** ほかの場面よりはっきり損をしている場面と、それを扱うレッスン。まだのものがあればそちらを先に */
function weak() {
  const w = weakest(store.get('stats', []).filter((r) => !r.h && !r.r).map((r) => ({ k: r.k, x: share(r.l, r.p) })));
  const list = w ? LESSONS.filter((l) => l.spot?.includes(w.k)) : [], d = done();
  return list.length ? { l: list.find((l) => !d[l.id]) || list[0], loss: w.mean, n: w.n } : null;
}

/** まだ終えていないレッスンのうち、最初のもの */
export const nextLesson = () => LESSONS.find((l) => !done()[l.id]);

export function initLessons(r) {
  root = r;
  if (open) return;
  const d = done();
  const next = LESSONS.find((l) => !d[l.id]);
  const w = weak();
  const card = (l) => el('button' + (d[l.id] ? '.done' : ''), { onclick: () => show(l) }, el('b', null, l.title), el('span.dim', null, l.goal));
  root.replaceChildren(el('h1', null, tr('レッスン')),
    el('p', null, tr`短い解説を読み、確認問題を解き、その内容が出る場面で実戦練習をします。${Object.keys(d).length} / ${LESSONS.length} 完了`),
    el('div.lessons', null,
      next && el('div', null, el('h2', null, tr('次のおすすめ')), card(next)),
      w && el('div', null, el('h2', null, tr('成績から見た苦手')), card(w.l), el('p.dim', null, tr`この内容の場面 ${w.n} 回で、平均してポットの ${(w.loss * 100).toFixed(1)}% を損しています。ほかの場面より、はっきり大きい損です。`))),
    ...LEVELS.flatMap((t, i) => [el('h2', { style: 'margin-top:24px' }, t), el('div.lessons', null, LESSONS.filter((l) => l.level === i).map(card))]));
}

/** 分析やほかのページから、レッスンを直接開く */
export const openLesson = (id) => { const l = LESSONS.find((x) => x.id === id); if (l) show(l); };

const back = () => { open = null; initLessons(root); root.scrollTop = 0; };

function show(l) {
  open = l;
  root.scrollTop = 0;
  root.replaceChildren(el('div.lesson', null, el('button', { onclick: back }, tr('一覧に戻る')), el('h1', { style: 'margin-top:16px' }, l.title), el('p.dim', null, tr`目標: ${l.goal}`),
    l.body.map((b) => (typeof b === 'function' ? b() : typeof b === 'string' ? el('p', null, withTerms(b)) : [el('h2', null, b[0]), b.slice(1).map((t) => el('p', null, withTerms(t)))])),
    el('div.row', { style: 'margin:26px 0' }, el('button.main', { onclick: () => quiz(l, 1, 0) }, tr`確認問題へ (${COUNT} 問)`), el('button', { onclick: () => start(l) }, tr('すぐ実戦練習')))));
}

function start(l) {
  document.dispatchEvent(new CustomEvent('goto', { detail: 'play' }));
  practice(l.play[0], { title: tr`練習: ${l.title}`, focus: l.play[1] });
}

/** miss = 間違えた問題 [{ q, i }] */
async function quiz(l, n, right, miss = []) {
  root.scrollTop = 0;
  if (n > COUNT) {
    const pass = right >= NEED;
    if (pass) store.set('lessons', { ...done(), [l.id]: Date.now() });
    const following = LESSONS[LESSONS.indexOf(l) + 1];
    return root.replaceChildren(el('div.lesson', null, el('h1', null, tr`${COUNT} 問中 ${right} 問正解`),
      el('p', null, pass ? tr('このレッスンは完了です。実戦で使って、自分のものにしましょう。') : tr`${NEED} 問以上の正解で完了です。解説を読み直すか、新しい問題でもう一度試してください。`),
      miss.length > 0 && el('section', null, el('h2', null, tr`間違えた問題 (${miss.length} 問)`), miss.map(({ q, i }) => el('div.panel.missed', null, el('p', null, withTerms(q.question)), q.cards.length > 0 && el('div.cards', null, q.cards.map(([t, v]) => el('div', null, el('small.dim', null, t), el('div.row', null, v.map((c) => pc(c)))))),
        el('p', null, trn`あなたの答え: ${q.choices[i]}　→　正解: ${el('b', null, q.choices[q.answer])}`), el('p.dim', null, withTerms(q.why))))),
      el('p.note', null, l.play[1]),
      el('div.row', null, el('button.main', { onclick: () => start(l) }, l.play[0].focus === 'postflop' ? tr('フロップから始めて実戦練習') : tr('この内容で実戦練習')), el('button', { onclick: () => quiz(l, 1, 0) }, tr('新しい問題でもう一度')), el('button', { onclick: () => show(l) }, tr('解説を読む')),
        pass && following && el('button', { onclick: () => show(following) }, tr`次へ: ${following.title}`), el('button', { onclick: back }, tr('一覧に戻る')))));
  }
  let q;
  const wait = setTimeout(() => root.replaceChildren(el('p.dim', null, tr('問題を作っています…'))), 200);
  try { q = await invoke('lesson_quiz', { kind: l.quiz[(n - 1) % l.quiz.length] }); } catch (e) { fail(e); return show(l); } finally { clearTimeout(wait); }
  if (open !== l) return;
  const after = el('div');
  const buttons = q.choices.map((c, i) => el('button', { onclick: (e) => {
    buttons.forEach((b, k) => { b.disabled = true; if (k === q.answer) b.classList.add('right'); });
    if (i !== q.answer) buttons[i].classList.add('wrong');
    const go = el('button.main', { onclick: () => quiz(l, n + 1, right + (i === q.answer), i === q.answer ? miss : [...miss, { q, i }]) }, n === COUNT ? tr('結果を見る') : tr('次の問題へ'), el('kbd', null, 'Space'));
    const board = q.cards.map(([t, v]) => `${t}: ${v.map((c) => pc(c).textContent).join(' ')}`).join('\n');
    const prompt = tr`ポーカーを学んでいます。次の問題の考え方を、初心者にも分かるように日本語で説明してください。正解と計算は下のとおりで、計算ソフトが求めたものです。書かれていない数値は作らず、一般論は一般論と断ってください。\n\n問題: ${q.question}\n${board}\n選択肢: ${q.choices.join(' / ')}\n正解: ${q.choices[q.answer]}\n計算: ${q.why}\n私の答え: ${q.choices[i]}\n\n最後に、似た場面で自分で考えるための手順を 3 つ以内でまとめてください。`;
    after.replaceChildren(el('p', null, el('b.' + (i === q.answer ? 'good' : 'mistake'), null, i === q.answer ? tr('正解') : tr('不正解')), tr('　'), withTerms(q.why)), el('p', null, go), el('details', null, el('summary.dim', null, tr('もっと詳しく Claude に聞く')), askClaude(prompt)));
    e.currentTarget?.blur();
    useKeys(after, [], go);
    go.scrollIntoView({ block: 'nearest' });
  } }, c, el('kbd', null, i + 1)));
  root.replaceChildren(el('div.lesson.quiz', null, el('div.row', { style: 'justify-content:space-between' }, el('span.dim', null, tr`${l.title}　問題 ${n} / ${COUNT}`), el('button', { onclick: () => show(l) }, tr('やめる'))),
    el('h2', null, withTerms(q.question)), q.cards.length > 0 && el('div.cards', null, q.cards.map(([t, v]) => el('div', null, el('small.dim', null, t), el('div.row', null, (v.length === 2 ? high(v) : v).map((c) => pc(c, true)))))),
    el('div.choices', null, buttons), after));
  useKeys(after, buttons);
}
