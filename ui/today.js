/* 今日: 開いた時に最初に出す画面。今やるとよいことを、多くて 4 つだけ並べる */
import { el, pc, high, store, STREET, GRADE, two, fail } from './common.js';
import { mistakes, lastLive } from './record.js';
import { dueCards, startDrill } from './drill.js';
import { KINDS, drillFor } from './stats.js';
import { share, weakest } from './measure.js';
import { nextLesson } from './lessons.js';
import { results, unfinished, startExam } from './exam.js';

const go = (page) => document.dispatchEvent(new CustomEvent('goto', { detail: page }));
const midnight = () => new Date().setHours(0, 0, 0, 0);
let token = 0;

export async function initToday(root) {
  const id = ++token, again = () => initToday(root), rows = store.get('stats', []), day = midnight();
  const today = rows.filter((r) => r.t >= day).length, week = rows.filter((r) => r.t >= day - 6 * 864e5).length;
  const cards = el('div.today'), head = el('p.dim', null, today ? `今日はここまでに ${today} 回の判断を採点しました。この 7 日間では ${week} 回です。` : week ? `この 7 日間に採点した判断は ${week} 回です。` : '');
  const card = (kind, title, text, action, more) => el('section.panel' + (kind ? '.' + kind : ''), null, el('h2', null, title), text, el('div.row', null, action, more));
  root.replaceChildren(el('h1', null, '今日'), head, cards);
  const lesson = nextLesson(), exam = unfinished(), last = results().at(-1);
  if (!rows.length) {
    cards.replaceChildren(card('lead', '1. まずは打ってみる', el('p', null, '6 人のリングゲームを、おすすめの設定で始めます。選ぶたびに、良し悪しと理由が出ます。役を知らなくても、点線の付いた言葉を押せば意味が分かります。'), el('button.main', { onclick: () => go('play') }, '対戦へ')),
      card('', '2. 基本から学ぶ', el('p', null, 'ポーカーが初めてなら、役と席の話から順に進むレッスンがあります。1 つ 5 分ほどです。'), el('button', { onclick: () => document.dispatchEvent(new CustomEvent('lesson', { detail: lesson?.id })) }, `レッスン「${lesson?.title}」`)),
      card('', '3. 今の力を測る', el('p', null, '40 問の実力テストで、出発点を記録しておけます。後で受け直すと、上達したかどうかが数字で分かります。'), el('button', { onclick: () => startExam(root, again) }, exam ? `続きから (${exam.picks.length} / 40)` : '実力テストを受ける')));
    return;
  }
  let v = [], live = [];
  try { [v, ...live] = await Promise.all([mistakes(), lastLive('play'), lastLive('real')]); } catch (e) { fail(e); }
  if (id !== token) return;
  const { due } = dueCards(v), weak = weakest(rows.filter((r) => !r.h && !r.r).map((r) => ({ k: r.k, x: share(r.l, r.p) }))), open = live.filter(Boolean).sort((a, b) => b.last - a.last)[0];
  // 一番新しい対戦の中で、一番損の大きかった判断
  const fresh = v.filter((x) => x.match === v.reduce((a, b) => (b.time > a.time ? b : a), v[0])?.match).sort((a, b) => share(b.r.loss, b.r.pot) - share(a.r.loss, a.r.pot))[0];
  const list = [
    open && card('lead', '途中の対戦', el('p', null, `「${open.title || 'リングゲーム'}」を、ハンド ${open.live.view.hand_no} の途中で閉じています。`), el('button.main', { onclick: () => go(open.rules.mode || 'play') }, '続きへ')),
    due.length > 0 && card(open ? '' : 'lead', '復習ドリル', el('p', null, `前に損をした場面が ${due.length} 問たまっています。1 回に出るのは ${Math.min(10, due.length)} 問で、${Math.max(1, Math.ceil(Math.min(10, due.length) / 2))} 分ほどです。`), el('button.main', { onclick: () => startDrill(root, v, again) }, '始める')),
    fresh && card('', '前の対戦で一番大きかった損', el('p', null, `${STREET[fresh.r.street]}、`, high(fresh.r.cards).map((c) => pc(c)), `　「${GRADE[fresh.r.grade]}」で ${two(fresh.r.loss)}BB の損でした。`), el('button', { onclick: () => document.dispatchEvent(new CustomEvent('review', { detail: { match: fresh.match, seq: fresh.seq, at: fresh.i, records: true, mode: fresh.rules.mode } })) }, 'このハンドを見返す')),
    weak && card('', '直すと一番効く場面', el('p', null, `「${KINDS[weak.k]}」で、ほかの場面よりはっきり大きく損をしています。`), el('button', { onclick: () => drillFor(weak.k, v) }, 'この場面を練習')),
    lesson && card('', '次のレッスン', el('p', null, `「${lesson.title}」: ${lesson.goal}`), el('button', { onclick: () => document.dispatchEvent(new CustomEvent('lesson', { detail: lesson.id })) }, '読む')),
    exam ? card('', '実力テストの途中', el('p', null, `${exam.picks.length} 問まで解いてあります。`), el('button', { onclick: () => startExam(root, again) }, '続きから解く'))
      : (!last || Date.now() - last.t > 14 * 864e5) && rows.length >= 100 && card('', '実力テスト', el('p', null, last ? `前回 (${new Date(last.t).toLocaleDateString('ja-JP')}) は ${last.score.toFixed(0)} 点でした。2 週間たったので、受け直すと変化が見えます。` : '40 問を続けて解いて、今の力を点数にします。後で受け直すと、上達したかどうかが分かります。'), el('button', { onclick: () => startExam(root, again) }, '受ける')),
    card('', '自由に打つ', el('p', null, '対戦は採点を見ながら、実践は決着まで伏せたままで打ちます。どちらも、相手の強さを選べます。'), el('button', { onclick: () => go('play') }, '対戦'), el('button', { onclick: () => go('real') }, '実践')),
  ].filter(Boolean);
  cards.replaceChildren(...list.slice(0, 5), ...(list.length > 5 ? [list.at(-1)] : []));
}
