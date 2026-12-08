//! Windows 原生 SMTC（System Media Transport Controls）集成
//!
//! 基于 souvlaki 绑定主窗口 HWND，接管系统锁屏/Win11 控制中心媒体卡片、
//! 键盘/蓝牙耳机多媒体按键及系统进度条拖动。

use serde_json::Value;
use tauri::AppHandle;

#[cfg(windows)]
mod win {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use serde_json::Value;
    use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig};
    use tauri::{AppHandle, Manager};

    struct SmtcState {
        controls: MediaControls,
        last_track_id: Value,
        last_playing: Option<bool>,
        last_sync_at: Instant,
        last_sync_progress: f64,
    }

    // SAFETY: MediaControls 内部操作 WinRT SMTC，仅在持 Mutex 锁时访问
    unsafe impl Send for SmtcState {}

    static SMTC: Mutex<Option<SmtcState>> = Mutex::new(None);

    fn eval_player(app: &AppHandle, js: &str) {
        let js = js.to_string();
        crate::dispatch_after_resume(app, move |app| {
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.eval(&js);
            }
        });
    }

    pub fn init(app: &AppHandle) {
        let Some(win) = app.get_webview_window("main") else {
            return;
        };
        let Ok(hwnd) = win.hwnd() else {
            return;
        };
        let config = PlatformConfig {
            dbus_name: "yesplaymusic_t",
            display_name: "YesPlayMusic-T",
            hwnd: Some(hwnd.0 as *mut std::ffi::c_void),
        };
        let mut controls = match MediaControls::new(config) {
            Ok(c) => c,
            Err(e) => {
                eprintln!("[smtc] 初始化失败: {e:?}");
                return;
            }
        };

        let app2 = app.clone();
        if let Err(e) = controls.attach(move |event: MediaControlEvent| match event {
            MediaControlEvent::Play => {
                eval_player(
                    &app2,
                    r#"try{var p=window.yesplaymusic&&window.yesplaymusic.player;if(p&&!p.playing)p.play()}catch(e){}"#,
                );
            }
            MediaControlEvent::Pause | MediaControlEvent::Stop => {
                eval_player(
                    &app2,
                    r#"try{var p=window.yesplaymusic&&window.yesplaymusic.player;if(p&&p.playing)p.pause()}catch(e){}"#,
                );
            }
            MediaControlEvent::Toggle => {
                eval_player(
                    &app2,
                    r#"try{var p=window.yesplaymusic&&window.yesplaymusic.player;if(p)p.playOrPause()}catch(e){}"#,
                );
            }
            MediaControlEvent::Next => {
                eval_player(
                    &app2,
                    r#"try{var p=window.yesplaymusic&&window.yesplaymusic.player;if(p){if(p.isPersonalFM)p.playNextFMTrack();else p.playNextTrack()}}catch(e){}"#,
                );
            }
            MediaControlEvent::Previous => {
                eval_player(
                    &app2,
                    r#"try{var p=window.yesplaymusic&&window.yesplaymusic.player;if(p)p.playPrevTrack()}catch(e){}"#,
                );
            }
            MediaControlEvent::SetPosition(MediaPosition(dur)) => {
                let sec = dur.as_secs_f64();
                let js = format!(
                    r#"try{{var p=window.yesplaymusic&&window.yesplaymusic.player;if(p)p.progress={sec:.3}}}catch(e){{}}"#
                );
                eval_player(&app2, &js);
            }
            _ => {}
        }) {
            eprintln!("[smtc] 绑定事件失败: {e:?}");
            return;
        }

        let _ = controls.set_playback(MediaPlayback::Stopped);
        *SMTC.lock().unwrap() = Some(SmtcState {
            controls,
            last_track_id: Value::Null,
            last_playing: None,
            last_sync_at: Instant::now(),
            last_sync_progress: 0.0,
        });
    }

    fn normalize_cover(pic: &str) -> String {
        if pic.is_empty() {
            return String::new();
        }
        if pic.starts_with('/') {
            return format!("http://127.0.0.1:27232{pic}");
        }
        let base = pic.split('?').next().unwrap_or(pic);
        let base = base
            .strip_prefix("http://")
            .map(|r| format!("https://{r}"))
            .unwrap_or_else(|| base.to_string());
        format!("{base}?param=512y512")
    }

    pub fn update(state: &Value, metadata_changed: bool) {
        let mut guard = SMTC.lock().unwrap();
        let Some(st) = guard.as_mut() else { return };

        let playing = state
            .get("playing")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let progress = state
            .get("progress")
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
            .max(0.0);
        let track = state.get("currentTrack").unwrap_or(&Value::Null);

        let Some(title) = track
            .get("name")
            .and_then(Value::as_str)
            .filter(|title| !title.is_empty())
        else {
            if st.last_playing.take().is_some() {
                let _ = st.controls.set_playback(MediaPlayback::Stopped);
            }
            st.last_track_id = Value::Null;
            return;
        };
        let track_id = track.get("id").unwrap_or(&Value::Null);
        let track_changed =
            metadata_changed || &st.last_track_id != track_id || st.last_playing.is_none();
        if track_changed {
            st.last_track_id = track_id.clone();
            let artist = track
                .get("ar")
                .or_else(|| track.get("artists"))
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|artist| artist.get("name").and_then(Value::as_str))
                        .collect::<Vec<_>>()
                        .join(" / ")
                })
                .unwrap_or_default();
            let album = track.get("al").or_else(|| track.get("album"));
            let album_name = album
                .and_then(|album| album.get("name"))
                .and_then(Value::as_str);
            let cover = normalize_cover(
                album
                    .and_then(|album| album.get("picUrl"))
                    .and_then(Value::as_str)
                    .unwrap_or(""),
            );
            let dt_ms = track.get("dt").and_then(Value::as_u64).unwrap_or(0);
            let meta = MediaMetadata {
                title: Some(title),
                artist: (!artist.is_empty()).then_some(artist.as_str()),
                album: album_name.filter(|name| !name.is_empty()),
                cover_url: (!cover.is_empty()).then_some(cover.as_str()),
                duration: (dt_ms > 0).then(|| Duration::from_millis(dt_ms)),
            };
            let _ = st.controls.set_metadata(meta);
        }

        // WinRT SMTC 在播放中会自动推进进度，仅在切歌/启停/显著 seek/每 10s 漂移校准时推送，
        // 避免每 500ms 做跨进程 WinRT RPC 拖慢界面
        let now = Instant::now();
        let elapsed = now.duration_since(st.last_sync_at).as_secs_f64();
        let playing_changed = st.last_playing != Some(playing);
        let expected = if st.last_playing == Some(true) {
            st.last_sync_progress + elapsed
        } else {
            st.last_sync_progress
        };
        let seeked = (progress - expected).abs() > 1.5;
        let periodic_sync = playing && elapsed >= 10.0;

        if track_changed || playing_changed || seeked || periodic_sync {
            let pos = Some(MediaPosition(Duration::from_secs_f64(progress)));
            let pb = if playing {
                MediaPlayback::Playing { progress: pos }
            } else {
                MediaPlayback::Paused { progress: pos }
            };
            st.last_playing = Some(playing);
            st.last_sync_at = now;
            st.last_sync_progress = progress;
            let _ = st.controls.set_playback(pb);
        }
    }
}

pub fn init(app: &AppHandle) {
    #[cfg(windows)]
    win::init(app);
    #[cfg(not(windows))]
    let _ = app;
}

pub fn update(state: &Value, metadata_changed: bool) {
    #[cfg(windows)]
    win::update(state, metadata_changed);
    #[cfg(not(windows))]
    let _ = (state, metadata_changed);
}
