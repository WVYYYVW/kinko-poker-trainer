//! 先読みつきの対戦。人が考えている間に、各選択肢を選んだ後の展開を裏で計算しておく。
//! 乱数ごと複製して進めるので、先読みの結果と普通に進めた結果は同じになる。
use crate::explain::Explain;
use crate::play::{Past, Record, Save, Session, View};
use crate::progress::Progress;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

/// 先へ進む操作
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Key {
    Act(usize),
    /// 好きな額で上げる (0.01BB 単位)
    Raise(u32),
    Next,
}
use Key::*;

fn cents(x: f32) -> u32 {
    (x * 100.0).round() as u32
}

type Outcome = Result<(Session, View), String>;

/// 行動する前に見るヒント
#[derive(Clone, Debug, Serialize)]
pub struct Hint {
    pub best: Option<Record>,
    #[serde(flatten)]
    pub explain: Explain,
}

struct State {
    session: Session,
    turn: u64,
    done: HashMap<Key, Outcome>,
    running: Option<Key>,
    cancel: Arc<AtomicBool>,
    /// このハンドで人が判断する直前の局面。すぐ巻き戻せるように残す
    before: Vec<Session>,
}

struct Inner {
    state: Mutex<State>,
    changed: Condvar,
}

pub struct Table(Arc<Inner>);

fn advance(mut s: Session, key: Key) -> Outcome {
    let v = match key {
        Next => s.next_hand()?,
        Act(a) => s.act(a)?,
        Raise(c) => s.raise_to(c as f32 / 100.0)?,
    };
    Ok((s, v))
}

impl Table {
    pub fn new(mut session: Session) -> Result<(Table, View), String> {
        let v = session.next_hand()?;
        Ok((Table::with(session), v))
    }

    fn with(session: Session) -> Table {
        let state = State { session, turn: 0, done: HashMap::new(), running: None, cancel: Default::default(), before: vec![] };
        let t = Table(Arc::new(Inner { state: Mutex::new(state), changed: Condvar::new() }));
        t.read_ahead(&mut t.lock());
        t
    }

    /// 記録から、past の分だけ進めた局面を作り直して始める。
    /// done = もう終わったハンドで、続き (次のハンド) だけが必要。計算の精度は要らない
    pub fn resume(save: &Save, past: Vec<Past>, redraw: Option<(usize, u64)>, done: bool, seed: u64, progress: Arc<Progress>) -> Result<(Table, View), String> {
        let mut s = Session::restore(save)?;
        s.progress = progress;
        s.time_scale = if done { 0.0 } else { 1.0 };
        let v = s.replay(past, redraw, seed)?;
        s.time_scale = 1.0;
        Ok((Table::with(s), v))
    }

    /// 今のハンドを、最初の upto 個の行動が済んだところまで巻き戻す
    pub fn rewind(&self, upto: usize, redraw: Option<(usize, u64)>, seed: u64) -> Result<View, String> {
        let mut st = self.lock();
        st.cancel.store(true, SeqCst);
        st.turn += 1;
        let (save, mut past) = st.session.record().ok_or("ハンドがありません")?;
        past.truncate(upto);
        // 途中の局面が残っていれば、計算をやり直さずに済む
        let r = match st.before.iter().rev().find(|s| s.steps() <= upto) {
            Some(s) => Ok(s.clone()),
            None => Session::restore(&save),
        };
        let r = r.and_then(|mut s| {
            s.time_scale = st.session.time_scale;
            s.progress = st.session.progress.clone();
            s.cancel = Default::default();
            let v = s.replay(past, redraw, seed)?;
            Ok((s, v))
        });
        let v = r.map(|(s, v)| {
            // 引き直した後は、前の局面の相手の手札が古くなる
            if redraw.is_some() { st.before.clear() } else { st.before.retain(|b| b.steps() < s.steps()) }
            st.session = s;
            v
        });
        self.read_ahead(&mut st);
        v
    }

    /// 今のハンドの保存データ
    pub fn save(&self) -> Option<Save> {
        self.lock().session.record().map(|r| r.0)
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn read_ahead(&self, st: &mut State) {
        st.turn += 1;
        st.done.clear();
        st.running = None;
        st.cancel = Default::default();
        // 均衡でよく選ばれる順に調べる
        let keys: Vec<Key> = if st.session.can_deal() {
            vec![Next]
        } else {
            // 決まったサイズの後に、1 回で打てる額も調べる
            let times = st.session.quick().into_iter().map(|x| Raise(cents(x)));
            st.session.likely_actions().into_iter().map(Act).chain(times).collect()
        };
        if keys.is_empty() {
            return;
        }
        let (turn, cancel, inner) = (st.turn, st.cancel.clone(), self.0.clone());
        std::thread::spawn(move || {
            for k in keys {
                let mut s = {
                    let mut st = inner.state.lock().unwrap_or_else(|e| e.into_inner());
                    if st.turn != turn {
                        return;
                    }
                    st.running = Some(k);
                    st.session.clone()
                };
                s.cancel = cancel.clone();
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| advance(s, k))).unwrap_or_else(|_| Err("計算に失敗しました".into()));
                let mut st = inner.state.lock().unwrap_or_else(|e| e.into_inner());
                if st.turn != turn {
                    return;
                }
                st.running = None;
                st.done.insert(k, r);
                inner.changed.notify_all();
            }
        });
    }

    fn go(&self, key: Key) -> Result<View, String> {
        let mut st = self.lock();
        while st.running == Some(key) {
            st = self.0.changed.wait(st).unwrap_or_else(|e| e.into_inner());
        }
        let r = match st.done.remove(&key) {
            Some(r) => r,
            None => {
                // 別の手の先読みを止めて、選ばれた手に集中する
                st.cancel.store(true, SeqCst);
                st.turn += 1;
                let mut s = st.session.clone();
                s.cancel = Default::default();
                advance(s, key)
            }
        };
        // 失敗しても元の局面が残るので、続きから打てる
        let v = r.map(|(s, v)| {
            let old = std::mem::replace(&mut st.session, s);
            if key == Next { st.before.clear() } else { st.before.push(old) }
            v
        });
        st.cancel.store(true, SeqCst);
        self.read_ahead(&mut st);
        v
    }

    pub fn act(&self, a: usize) -> Result<View, String> {
        self.go(Act(a))
    }

    /// 決まったサイズに無い額で上げる。よく使う倍率は先読みしてあり、それ以外はその場で計算する
    pub fn raise_to(&self, to: f32) -> Result<View, String> {
        if !(0.0..1e5).contains(&to) {
            return Err("その額では上げられません".into());
        }
        self.go(Raise(cents(to)))
    }

    pub fn next_hand(&self) -> Result<View, String> {
        self.go(Next)
    }

    /// 今の判断の説明と、良し悪しを決められる場面なら、一番良い手を採点と同じ形にまとめたもの
    pub fn explain(&self) -> Result<Hint, String> {
        let s = self.lock().session.clone();
        Ok(Hint { best: s.hint()?, explain: s.explain(None)? })
    }
}

impl Drop for Table {
    fn drop(&mut self) {
        let mut st = self.lock();
        st.turn += 1;
        st.cancel.store(true, SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::play::*;
    use std::time::{Duration, Instant};

    fn session(seed: u64) -> Session {
        let r = Rules { format: Format::Ring, players: 3, stack: 40.0, open: 2.5, raise: 0.0, ante: 0.0, chip: 0.0, rake: 0.05, rake_cap: 3.0, entrants: 0, level_hands: 10, stage: Stage::Start, opponent: "mixed".into(), custom: Default::default(), target: 1.5, limit: 3.0, two_sizes: false, skip_easy: true, focus: None, bb_ante: false, multiway: false, levels: vec![], seats: 0, prizes: vec![], paid: 0 };
        let mut s = Session::new(r, seed).unwrap();
        s.time_scale = 0.2;
        s
    }

    /// 考えている時間があれば、次の手番はほぼ即座に返る
    #[test]
    fn answers_instantly_after_thinking() {
        let (t, mut v) = Table::new(session(4)).unwrap();
        let mut worst = Duration::ZERO;
        let mut post = 0;
        for _ in 0..14 {
            let until = Instant::now() + Duration::from_secs(10);
            loop {
                let n = v.decision.as_ref().map_or(1, |d| d.actions.len());
                if (0..n).all(|a| t.lock().done.contains_key(&Act(a))) || t.lock().done.contains_key(&Next) || Instant::now() > until {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            let s = Instant::now();
            v = match &v.decision {
                Some(d) => t.act(1.min(d.actions.len() - 1)).unwrap(),
                None => t.next_hand().unwrap(),
            };
            worst = worst.max(s.elapsed());
            post += (v.street != "preflop") as usize;
        }
        assert!(post > 0);
        assert!(worst < Duration::from_millis(60), "{worst:?}");
    }

    /// 先読みを待たずに打っても、途中で取り消した計算が結果に混ざらない
    #[test]
    fn rapid_play_is_consistent() {
        let (t, mut v) = Table::new(session(9)).unwrap();
        for i in 0..12 {
            v = match &v.decision {
                Some(d) => t.act((i * 7) % d.actions.len()).unwrap(),
                None => t.next_hand().unwrap(),
            };
        }
        assert!(t.act(50).is_err());
        assert!(v.decision.is_some() || v.result.is_some());
    }

    /// 1 回で打てる額は、考えている間に先読みが済んでいて、その額のまま場に出る
    #[test]
    fn quick_raises_are_ready() {
        let (t, mut v) = Table::new(session(21)).unwrap();
        let (mut tried, mut slow) = (0, 0);
        for _ in 0..40 {
            v = match v.decision.as_ref().map(|d| d.quick.clone()) {
                Some(q) if !q.is_empty() && tried < 6 => {
                    std::thread::sleep(Duration::from_millis(5000));
                    let (n, to) = (v.log.len(), q[tried % q.len()]);
                    let at = Instant::now();
                    let w = t.raise_to(to).unwrap();
                    slow += (at.elapsed() > Duration::from_millis(200)) as usize;
                    assert!((w.log[n].amount - to).abs() < 0.011, "{} {to}", w.log[n].amount);
                    tried += 1;
                    w
                }
                Some(_) => t.act(0).unwrap(),
                None => t.next_hand().unwrap(),
            };
        }
        println!("{tried} 回中、待った回数 {slow}");
        assert!(tried == 6 && slow <= 2, "{tried} {slow}");
    }

    /// 同じハンドの中なら、計算をやり直さずに巻き戻して別の手を選べる
    #[test]
    fn rewinds_within_a_hand() {
        let tried: usize = (4..10).map(rewinds).sum();
        assert!(tried > 80, "{tried}");
    }
    fn rewinds(seed: u64) -> usize {
        let (t, mut v) = Table::new(session(seed)).unwrap();
        let mut tried = 0;
        for _ in 0..12 {
            let mut stops = vec![];
            while v.decision.is_some() {
                stops.push((v.log.len(), v.board.len(), v.decision.as_ref().unwrap().actions.len()));
                v = t.act(1.min(v.decision.as_ref().unwrap().actions.len() - 1)).unwrap();
            }
            for (i, &(n, b, k)) in stops.iter().enumerate().rev() {
                let at = Instant::now();
                let w = t.rewind(n, None, 5).unwrap();
                assert!(at.elapsed() < Duration::from_millis(150), "{:?}", at.elapsed());
                // 選択肢が 1 つしか無かった判断は、records ではなく loose に入る
                assert_eq!((w.log.len(), w.board.len(), w.decision.as_ref().unwrap().actions.len(), w.records.len() + w.loose.len()), (n, b, k, i));
                assert!(w.loose.iter().all(|x| x.why == "only"));
                tried += 1;
            }
            if !stops.is_empty() {
                // 一番初めまで戻って、違う手 (降りる) を選ぶ
                v = t.act(0).unwrap();
                while v.decision.is_some() {
                    v = t.act(0).unwrap();
                }
            }
            v = t.next_hand().unwrap();
        }
        tried
    }
}
