//! 計算の進み具合。計算する側が書き、画面が待っている間に読む。
use serde::Serialize;
use std::sync::Mutex;
use std::time::Instant;

struct Step {
    id: u32,
    label: &'static str,
    begin: Instant,
    /// 終わるまでの時間の見込み (秒)
    total: f32,
    /// これより長くはかからない時間。無ければ total は見込みだけ
    limit: Option<f32>,
}

#[derive(Default)]
pub struct Progress(Mutex<(u32, Option<Step>)>);

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Status {
    /// 計算ごとに変わる番号
    pub id: u32,
    pub label: &'static str,
    pub spent: f32,
    pub total: f32,
    /// total が見込みではなく上限の時間か
    pub capped: bool,
}

impl Progress {
    fn lock(&self) -> std::sync::MutexGuard<'_, (u32, Option<Step>)> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// 新しい計算を始める。戻り値は、この計算の番号
    pub fn start(&self, label: &'static str, total: f32) -> u32 {
        let mut s = self.lock();
        s.0 += 1;
        let id = s.0;
        s.1 = Some(Step { id, label, begin: Instant::now(), total, limit: None });
        id
    }
    /// 上限の時間が決まったら知らせる
    pub fn cap(&self, id: u32, limit: f32) {
        if let Some(s) = self.lock().1.as_mut().filter(|s| s.id == id) {
            (s.total, s.limit) = (limit, Some(limit));
        }
    }
    /// 見込みを書き換える。別の計算が始まっていたら何もしない
    pub fn estimate(&self, id: u32, total: f32) {
        if let Some(s) = self.lock().1.as_mut().filter(|s| s.id == id) {
            s.total = s.limit.map_or(total, |l| total.min(l));
        }
    }
    pub fn finish(&self, id: u32) {
        let mut s = self.lock();
        if s.1.as_ref().is_some_and(|x| x.id == id) {
            s.1 = None;
        }
    }
    pub fn status(&self) -> Option<Status> {
        self.lock().1.as_ref().map(|s| Status { id: s.id, label: s.label, spent: s.begin.elapsed().as_secs_f32(), total: s.total, capped: s.limit.is_some_and(|l| s.total >= l) })
    }
}
