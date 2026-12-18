//! Windows 原生 SMTC（System Media Transport Controls）集成
//!
//! 基于 souvlaki 绑定主窗口 HWND，接管系统锁屏/Win11 控制中心媒体卡片、
//! 键盘/蓝牙耳机多媒体按键及系统进度条拖动。

use crate::ipc::DesktopPlayback;
use tauri::AppHandle;

#[cfg(windows)]
mod win {
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use serde_json::{json, Value};
    use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig};
    use tauri::{AppHandle, Emitter, Manager};

    struct SmtcState {
        controls: MediaControls,
        last_playing: Option<bool>,
        last_sync_at: Instant,
        last_sync_progress: f64,
    }

    // SAFETY: MediaControls 内部操作 WinRT SMTC，仅在持 Mutex 锁时访问
    unsafe impl Send for SmtcState {}

    static SMTC: Mutex<Option<SmtcState>> = Mutex::new(None);

    fn emit_media_control(app: &AppHandle, payload: Value) {
        crate::dispatch_after_resume(app, move |app| {
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.emit("media-control", json!([payload]));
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
                emit_media_control(&app2, json!({ "action": "play" }));
            }
            MediaControlEvent::Pause | MediaControlEvent::Stop => {
                emit_media_control(&app2, json!({ "action": "pause" }));
            }
            MediaControlEvent::Toggle => {
                emit_media_control(&app2, json!({ "action": "toggle" }));
            }
            MediaControlEvent::Next => {
                emit_media_control(&app2, json!({ "action": "next" }));
            }
            MediaControlEvent::Previous => {
                emit_media_control(&app2, json!({ "action": "previous" }));
            }
            MediaControlEvent::SetPosition(MediaPosition(dur)) => {
                emit_media_control(
                    &app2,
                    json!({ "action": "seek", "position": dur.as_secs_f64() }),
                );
            }
            _ => {}
        }) {
            eprintln!("[smtc] 绑定事件失败: {e:?}");
            return;
        }

        let _ = controls.set_playback(MediaPlayback::Stopped);
        let mut guard = SMTC.lock().unwrap_or_else(|e| e.into_inner());
        let state = guard.insert(SmtcState {
            controls,
            last_playing: None,
            last_sync_at: Instant::now(),
            last_sync_progress: 0.0,
        });
        // 主窗口可能在系统控件创建前就已恢复了暂停中的歌曲。
        apply(state, &super::DesktopPlayback::current());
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

    pub fn update(state: &super::DesktopPlayback) {
        if let Some(st) = SMTC.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            apply(st, state);
        }
    }

    fn apply(st: &mut SmtcState, state: &super::DesktopPlayback) {
        let playing = state.playing;
        let progress = state.progress;
        if let Some(track) = &state.current_track {
            let Some(title) = track
                .get("name")
                .and_then(Value::as_str)
                .filter(|title| !title.is_empty())
            else {
                if st.last_playing.take().is_some() {
                    let _ = st.controls.set_playback(MediaPlayback::Stopped);
                }
                return;
            };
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
        } else if st.last_playing.is_none() {
            return;
        }

        // WinRT 自动推进进度，仅在元数据、启停、定位或漂移校准时调用系统接口。
        let now = Instant::now();
        let elapsed = now.duration_since(st.last_sync_at).as_secs_f64();
        let playing_changed = st.last_playing != Some(playing);
        let expected = if st.last_playing == Some(true) {
            st.last_sync_progress + elapsed
        } else {
            st.last_sync_progress
        };
        let seeked = state.seeked || (progress - expected).abs() > 1.5;
        let periodic_sync = playing && elapsed >= 10.0;

        if state.current_track.is_some() || playing_changed || seeked || periodic_sync {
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

pub fn update(state: &DesktopPlayback) {
    #[cfg(windows)]
    win::update(state);
    #[cfg(not(windows))]
    let _ = state;
}
