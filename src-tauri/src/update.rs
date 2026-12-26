//! アプリの更新。GitHub のリリースに置いた latest.json を読み、開発元の署名が合うファイルだけを入れる。
//! つなぐのは、画面から頼まれた時だけ。
use crate::{lock, Res};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;
use tauri_plugin_updater::{Error, Update, UpdaterExt};

#[derive(Default)]
pub struct Updates {
    found: Mutex<Option<Update>>,
    /// 受け取ったバイト数と、全体のバイト数 (分からない時は 0)
    got: AtomicU64,
    total: AtomicU64,
    busy: AtomicBool,
}

#[derive(Serialize)]
pub struct News {
    version: String,
    date: Option<String>,
    notes: String,
}

#[derive(Serialize)]
pub struct Got {
    got: u64,
    total: u64,
}

fn words(e: Error) -> String {
    match e {
        Error::Reqwest(e) if e.is_decode() => "更新の情報を読めませんでした。時間をおいて、もう一度試してください。".into(),
        Error::Reqwest(_) | Error::Network(_) => "GitHub につながりませんでした。インターネットの接続を確かめて、もう一度試してください。".into(),
        Error::ReleaseNotFound | Error::Serialization(_) | Error::Semver(_) => "更新の情報が見つかりませんでした。リリースのページで確かめてください。".into(),
        Error::TargetNotFound(_) | Error::TargetsNotFound(_) => "この OS 用の更新が見つかりませんでした。リリースのページで確かめてください。".into(),
        Error::Minisign(_) | Error::Base64(_) | Error::SignatureUtf8(_) | Error::SignedVersionMismatch { .. } | Error::MissingSignedVersion { .. } => {
            "受け取ったファイルが KINKO の開発元のものだと確かめられなかったので、更新をやめました。今の版はそのまま使えます。".into()
        }
        e if cfg!(target_os = "macos") => format!("更新できませんでした。KINKO を「アプリケーション」に入れて開いているか確かめてください。({e})"),
        e => format!("更新できませんでした。今の版はそのまま使えます。({e})"),
    }
}

/// 新しい版があれば、その番号と変わったことを返す
#[tauri::command]
pub async fn update_check(app: AppHandle, state: State<'_, Updates>) -> Res<Option<News>> {
    let updater = app
        .updater_builder()
        .timeout(Duration::from_secs(20))
        // 途中で通信が止まった時に、待ち続けない
        .configure_client(|c| c.connect_timeout(Duration::from_secs(15)).read_timeout(Duration::from_secs(30)))
        .build()
        .map_err(words)?;
    let found = updater.check().await.map_err(words)?;
    let news = found.as_ref().map(|u| News {
        version: u.version.clone(),
        date: u.date.map(|d| format!("{}/{}/{}", d.year(), u8::from(d.month()), d.day())),
        notes: u.body.clone().unwrap_or_default(),
    });
    *lock(&state.found) = found;
    Ok(news)
}

#[tauri::command]
pub fn update_progress(state: State<Updates>) -> Got {
    Got { got: state.got.load(SeqCst), total: state.total.load(SeqCst) }
}

/// 受け取り、署名を確かめ、入れ替えて開き直す。うまくいくと、このアプリはここで閉じる
#[tauri::command]
pub async fn update_install(app: AppHandle, state: State<'_, Updates>) -> Res<()> {
    let update = lock(&state.found).clone().ok_or("先に「更新を確認」を押してください")?;
    if state.busy.swap(true, SeqCst) {
        return Err("もう更新を始めています".into());
    }
    state.got.store(0, SeqCst);
    state.total.store(0, SeqCst);
    let progress = |n: usize, total: Option<u64>| {
        state.got.fetch_add(n as u64, SeqCst);
        state.total.store(total.unwrap_or(0), SeqCst);
    };
    let done = update.download_and_install(progress, || {}).await;
    state.busy.store(false, SeqCst);
    done.map_err(|e| match e {
        Error::Reqwest(_) => "受け取りの途中で、通信が切れました。今の版はそのまま使えます。接続を確かめて、もう一度試してください。".into(),
        e => words(e),
    })?;
    // Windows ではインストーラーが開き直す
    app.restart()
}

/// 行き先は固定
#[tauri::command]
pub fn open_releases(app: AppHandle) -> Res<()> {
    app.opener().open_url("https://github.com/WVYYYVW/kinko-poker-trainer/releases", None::<&str>).map_err(|e| e.to_string())
}
