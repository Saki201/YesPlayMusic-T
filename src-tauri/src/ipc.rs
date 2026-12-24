//! IPC 调度中心
//!
//! 前端 tauriBridge.js 把所有 Electron `ipcRenderer.send(channel, ...args)`
//! 转发为 `ipc_send` 命令，这里按 channel 分发，对照 src/electron/ipcMain.js。
//!
//! Linux/macOS 专用 channel（metadata、sendLyrics 等 mpris 系）直接 no-op。

use serde_json::Value;
#[cfg(desktop)]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(desktop)]
use std::sync::OnceLock;
#[cfg(desktop)]
use tauri::Emitter;
use tauri::{AppHandle, Manager, WebviewWindow};
use tauri_plugin_dialog::DialogExt;
#[cfg(desktop)]
use tauri_plugin_dialog::MessageDialogButtons;

use crate::playback::{self, command as playback_command};
use crate::settings::Settings;
#[cfg(desktop)]
use crate::{osd, shortcuts, tray};

/// 记录进入全屏前窗口是否处于最大化状态，退出全屏时恢复
#[cfg(desktop)]
static WAS_MAXIMIZED: AtomicBool = AtomicBool::new(false);
#[cfg(desktop)]
// 投影锁内保留前端确认的后台槽位，避免在 /player 快照暴露内部标识。
static PLAYER_SYNC: tokio::sync::Mutex<Option<String>> = tokio::sync::Mutex::const_new(None);
static SETTINGS_SYNC: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub(crate) use crate::net_guard::sanitize_proxy_url;

/// 串行化主窗口全屏切换，避免快速连点时多个 Tokio 工作线程与 tao/DWM 异步窗口位姿变更交错
#[cfg(desktop)]
static FULLSCREEN_LOCK: OnceLock<tokio::sync::Mutex<()>> = OnceLock::new();

/// 在 Win32 UI 主线程上串行执行全屏切换，以真实的 `window.is_fullscreen()` 为唯一权威状态源。
/// `desired == None` 表示按真实状态取反（toggle），`Some(bool)` 表示幂等切到目标态。
/// 不使用 `WM_SETREDRAW(0)`（该消息会临时清除 `WS_VISIBLE`，在部分 Windows 10/11 驱动下会
/// 导致 `ShowWindow` / `set_fullscreen` 丢失状态）。
#[cfg(desktop)]
async fn set_fullscreen_serialized(
    app: &AppHandle,
    window: &WebviewWindow,
    desired: Option<bool>,
) -> bool {
    let _guard = FULLSCREEN_LOCK
        .get_or_init(|| tokio::sync::Mutex::new(()))
        .lock()
        .await;

    let win = window.clone();
    let (tx, rx) = tokio::sync::oneshot::channel();
    let dispatched = app.run_on_main_thread(move || {
        let cur_fs = win.is_fullscreen().unwrap_or(false);
        let target = desired.unwrap_or(!cur_fs);
        let mut changed = false;
        if target != cur_fs {
            changed = true;
            if target {
                let maximized = win.is_maximized().unwrap_or(false);
                WAS_MAXIMIZED.store(maximized, Ordering::Relaxed);
                // 最大化状态下先还原再进入全屏，避免任务栏区域留黑条
                if maximized {
                    let _ = win.unmaximize();
                }
                let _ = win.set_fullscreen(true);
                crate::taskbar::set_fullscreen_frame(&win, true);
            } else {
                let restore_max = WAS_MAXIMIZED.swap(false, Ordering::Relaxed);
                let _ = win.set_fullscreen(false);
                if restore_max {
                    let _ = win.maximize();
                }
                crate::taskbar::set_fullscreen_frame(&win, false);
                crate::emit_maximized(&win, restore_max);
            }
        }
        let actual_fs = win.is_fullscreen().unwrap_or(target);
        let _ = win.emit("isFullscreen", serde_json::json!([actual_fs]));
        let _ = tx.send((actual_fs, changed));
    });

    let (actual_fs, changed) = if dispatched.is_ok() {
        rx.await
            .unwrap_or_else(|_| (window.is_fullscreen().unwrap_or(false), false))
    } else {
        (window.is_fullscreen().unwrap_or(false), false)
    };

    // tao 在 Windows 上使用 SWP_ASYNCWINDOWPOS；留出一小段 DWM 消化窗口，避免下一次连点撞在半途
    if changed {
        tokio::time::sleep(std::time::Duration::from_millis(80)).await;
    }
    actual_fs
}

/// 处理关闭请求（标题栏关闭按钮 + Alt+F4 共用）。
/// 返回 true 表示阻止默认关闭。
///
/// 对照 ipcMain.js 的 'close' handler：
/// - exit            → 直接退出
/// - minimizeToTray  → 隐藏窗口
/// - 其他（未设置）  → 弹询问对话框（回车=最小化到托盘，"直接退出"按钮退出）
#[cfg(desktop)]
pub fn handle_close(app: &AppHandle) -> bool {
    let close_opt = app
        .state::<Settings>()
        .get_setting_str("closeAppOption")
        .unwrap_or_default();

    match close_opt.as_str() {
        "exit" => {
            app.exit(0);
            false
        }
        "minimizeToTray" => {
            let main = app.clone();
            let _ = app.run_on_main_thread(move || crate::hide_main_window(&main));
            true
        }
        _ => {
            let app2 = app.clone();
            app.dialog()
                .message("确定要关闭吗？")
                .title("Information")
                .buttons(MessageDialogButtons::OkCancelCustom(
                    "最小化到托盘".into(),
                    "直接退出".into(),
                ))
                .show(move |minimize| {
                    if minimize {
                        let main = app2.clone();
                        let _ = app2.run_on_main_thread(move || crate::hide_main_window(&main));
                    } else {
                        app2.exit(0);
                    }
                });
            true
        }
    }
}

#[tauri::command]
pub async fn ipc_send(
    app: AppHandle,
    window: WebviewWindow,
    channel: String,
    args: Vec<Value>,
) -> Result<Value, String> {
    #[cfg(not(desktop))]
    let _ = &window;

    match channel.as_str() {
        // ---- 窗口控制（仅桌面端生效）----
        #[cfg(desktop)]
        "minimize" => {
            // 投递到 Win32 主线程异步执行最小化，避免占用 Tokio 工作线程或跨线程同步等待 WM_SIZE
            let win = window.clone();
            let _ = app.run_on_main_thread(move || {
                let _ = win.minimize();
            });
        }
        #[cfg(desktop)]
        "maximizeOrUnmaximize" => {
            if window.is_fullscreen().unwrap_or(false) {
                let actual = set_fullscreen_serialized(&app, &window, Some(false)).await;
                return Ok(Value::Bool(actual));
            }
            let win = window.clone();
            let (tx, rx) = tokio::sync::oneshot::channel();
            if app
                .run_on_main_thread(move || {
                    let maximized = win.is_maximized().unwrap_or(false);
                    if maximized {
                        let _ = win.unmaximize();
                    } else {
                        let _ = win.maximize();
                    }
                    let next = win.is_maximized().unwrap_or(!maximized);
                    crate::emit_maximized(&win, next);
                    let _ = tx.send(next);
                })
                .is_ok()
            {
                let _ = rx.await;
            }
        }
        "getFullscreen" => {
            #[cfg(desktop)]
            {
                let actual = window.is_fullscreen().unwrap_or(false);
                return Ok(Value::Bool(actual));
            }
            #[cfg(not(desktop))]
            return Ok(Value::Bool(false));
        }
        "toggleFullscreen" => {
            #[cfg(desktop)]
            {
                let actual = set_fullscreen_serialized(&app, &window, None).await;
                return Ok(Value::Bool(actual));
            }
            #[cfg(not(desktop))]
            return Ok(Value::Bool(false));
        }
        "enterFullscreen" => {
            #[cfg(desktop)]
            {
                let actual = set_fullscreen_serialized(&app, &window, Some(true)).await;
                return Ok(Value::Bool(actual));
            }
            #[cfg(not(desktop))]
            return Ok(Value::Bool(false));
        }
        "exitFullscreen" => {
            #[cfg(desktop)]
            {
                let actual = set_fullscreen_serialized(&app, &window, Some(false)).await;
                return Ok(Value::Bool(actual));
            }
            #[cfg(not(desktop))]
            return Ok(Value::Bool(false));
        }
        #[cfg(desktop)]
        "close" => {
            handle_close(&app);
        }
        "exitApp" => {
            app.exit(0);
        }
        #[cfg(desktop)]
        "restoreWindow" => {
            let main = app.clone();
            let _ = app.run_on_main_thread(move || crate::show_main_window(&main));
        }
        // Win11 Snap Layouts：上报自绘最大化按钮物理像素矩形
        #[cfg(desktop)]
        "setMaxButtonRect" => {
            let x = args.first().and_then(Value::as_i64).unwrap_or(0) as i32;
            let y = args.get(1).and_then(Value::as_i64).unwrap_or(0) as i32;
            let w = args.get(2).and_then(Value::as_i64).unwrap_or(0) as i32;
            let h = args.get(3).and_then(Value::as_i64).unwrap_or(0) as i32;
            crate::taskbar::set_max_button_rect(x, y, w, h);
        }
        // Win11 Mica / Acrylic / Mica Alt 背景材质 + 深浅色同步
        #[cfg(desktop)]
        "setWindowBackdrop" => {
            let mode = args.first().and_then(Value::as_str).unwrap_or("none");
            let dark = args.get(1).and_then(Value::as_bool).unwrap_or(false);
            crate::taskbar::apply_backdrop(&app, mode, dark);
        }
        // 任务栏播放进度条开关
        #[cfg(desktop)]
        "setTaskbarProgressEnabled" => {
            let enabled = args.first().and_then(Value::as_bool).unwrap_or(true);
            crate::taskbar::set_progress_enabled(&app, enabled);
        }
        // 开机自启动（tauri-plugin-autostart，仅桌面端）
        "getAutostart" => {
            #[cfg(desktop)]
            {
                use tauri_plugin_autostart::ManagerExt;
                let enabled = app.autolaunch().is_enabled().unwrap_or(false);
                return Ok(Value::Bool(enabled));
            }
            #[cfg(not(desktop))]
            return Ok(Value::Bool(false));
        }
        #[cfg(desktop)]
        "setAutostart" => {
            use tauri_plugin_autostart::ManagerExt;
            let enable = args.first().and_then(Value::as_bool).unwrap_or(false);
            let res = if enable {
                app.autolaunch().enable()
            } else {
                app.autolaunch().disable()
            };
            if let Err(e) = res {
                return Err(e.to_string());
            }
            return Ok(Value::Bool(enable));
        }

        // ---- 设置同步（store/plugins/sendSettings.js → ipcMain.js 'settings'）----
        "settings" => {
            if let Some(settings) = args.first().cloned() {
                let _sync = SETTINGS_SYNC.lock().await;
                let settings_app = app.clone();
                #[cfg(desktop)]
                let incoming = settings.clone();
                let _previous = tokio::task::spawn_blocking(move || {
                    settings_app.state::<Settings>().update_settings(settings)
                })
                .await
                .map_err(|err| err.to_string())?;
                #[cfg(desktop)]
                {
                    let enabled = |value: &Value, key: &str| {
                        value.get(key).and_then(Value::as_bool).unwrap_or(true)
                    };
                    let shortcuts_on = enabled(&incoming, "enableGlobalShortcut");
                    let progress_on = enabled(&incoming, "enableTaskbarProgress");
                    if progress_on != enabled(&_previous, "enableTaskbarProgress") {
                        crate::taskbar::set_progress_enabled(&app, progress_on);
                    }
                    if shortcuts_on != enabled(&_previous, "enableGlobalShortcut")
                        || incoming.get("shortcuts") != _previous.get("shortcuts")
                    {
                        if shortcuts_on {
                            shortcuts::re_register(&app);
                        } else {
                            shortcuts::unregister_all(&app);
                        }
                    }
                }
            }
        }

        // ---- 托盘（仅桌面端）----
        #[cfg(desktop)]
        "updateTrayTooltip" => {
            if let Some(title) = args.first().and_then(|v| v.as_str()) {
                tray::set_tooltip(title);
            }
        }
        #[cfg(desktop)]
        "updateTrayLikeState" => {
            if let Some(liked) = args.first().and_then(|v| v.as_bool()) {
                tray::set_liked(&app, liked);
            }
        }
        #[cfg(desktop)]
        "updateTrayIcon" => {
            tray::update_icon(&app);
        }

        // ---- 代理（settings.vue）----
        "setProxy" => {
            if let Some(config) = args.first() {
                let protocol = config.get("protocol").and_then(|v| v.as_str()).unwrap_or("");
                let server = config.get("server").and_then(|v| v.as_str()).unwrap_or("");
                let port = config
                    .get("port")
                    .map(|v| match v {
                        Value::Number(n) => n.to_string(),
                        Value::String(s) => s.clone(),
                        _ => String::new(),
                    })
                    .unwrap_or_default();
                let raw_rules = format!("{protocol}://{server}:{port}");
                if let Some(safe) = sanitize_proxy_url(&raw_rules) {
                    app.state::<Settings>()
                        .set_root("proxy", Value::String(safe));
                } else {
                    eprintln!("[ipc] 拒绝非法代理配置: {raw_rules}");
                }
            }
        }
        "removeProxy" => {
            app.state::<Settings>()
                .set_root("proxy", Value::String(String::new()));
        }

        // ---- 全局快捷键（仅桌面端）----
        #[cfg(desktop)]
        "switchGlobalShortcutStatusTemporary" => {
            match args.first().and_then(|v| v.as_str()) {
                Some("disable") => shortcuts::unregister_all(&app),
                _ => shortcuts::re_register(&app),
            }
        }
        #[cfg(desktop)]
        "updateShortcut" => {
            if let Some(payload) = args.first() {
                let id = payload.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let kind = payload.get("type").and_then(|v| v.as_str()).unwrap_or("");
                let accel = payload
                    .get("shortcut")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if !id.is_empty() && !kind.is_empty() {
                    app.state::<Settings>().update_shortcut(id, kind, accel);
                    shortcuts::re_register(&app);
                }
            }
        }
        #[cfg(desktop)]
        "restoreDefaultShortcuts" => {
            app.state::<Settings>()
                .set_setting("shortcuts", shortcuts::default_shortcuts_json());
            shortcuts::re_register(&app);
        }

        // ---- Discord RPC（仅桌面端）----
        #[cfg(desktop)]
        "playDiscordPresence" => {
            if let Some(track) = args.first().cloned() {
                tauri::async_runtime::spawn_blocking(move || crate::discord::play(&track));
            }
        }
        #[cfg(desktop)]
        "pauseDiscordPresence" => {
            if let Some(track) = args.first().cloned() {
                tauri::async_runtime::spawn_blocking(move || crate::discord::pause(&track));
            }
        }

        // ---- 外部链接（对照 background.js new-window → shell.openExternal）----
        "openExternal" => {
            if let Some(url) = args.first().and_then(|v| v.as_str()) {
                if let Ok(parsed) = url::Url::parse(url) {
                    if matches!(parsed.scheme(), "http" | "https") {
                        use tauri_plugin_opener::OpenerExt;
                        let _ = app.opener().open_url(url, None::<&str>);
                    } else {
                        #[cfg(debug_assertions)]
                        eprintln!("[ipc] openExternal 拒绝非 http(s) URL: {url}");
                    }
                }
            }
        }

        // ---- 桌面歌词（仅桌面端）----
        #[cfg(desktop)]
        "osdSync" => {
            // 从托盘重开时先恢复主窗，浮窗将向它索取当前曲的歌词文档。
            crate::dispatch_after_resume(&app, |app| {
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    let _sync = PLAYER_SYNC.lock().await;
                    let playback = DesktopPlayback::current();
                    let _ = app.emit_to("lyrics", "osd-state", &playback);
                    #[cfg(target_os = "windows")]
                    crate::schedule_tray_suspend(&app);
                });
            });
        }
        #[cfg(desktop)]
        "osdQueueBounds" if window.label() == "main" => {
            let rect = serde_json::from_value::<Option<[f64; 4]>>(
                args.first().cloned().unwrap_or(Value::Null),
            )
            .map_err(|_| "INVALID_ARGUMENT: 无效的队列区域")?;
            let handle = app.clone();
            app.run_on_main_thread(move || osd::set_queue_bounds(&handle, rect))
                .map_err(|e| e.to_string())?;
        }
        #[cfg(desktop)]
        "osdLock" => {
            let locked = args.first().and_then(|v| v.as_bool()).unwrap_or(true);
            osd::set_locked(&app, locked);
        }
        #[cfg(desktop)]
        "osdClose" => {
            if app.get_webview_window("lyrics").is_some() {
                osd::toggle(&app);
            }
        }
        #[cfg(desktop)]
        "osdToggle" => {
            osd::toggle(&app);
        }
        "osdIsOpen" => {
            #[cfg(desktop)]
            return Ok(Value::Bool(osd::is_open(&app)));
            #[cfg(not(desktop))]
            return Ok(Value::Bool(false));
        }
        #[cfg(desktop)]
        "osdFontSize" => {
            if let Some(px) = args.first().and_then(|v| v.as_f64()) {
                osd::set_font_size(&app, px);
            }
        }
        #[cfg(desktop)]
        "osdHeight" => {
            if let Some(h) = args.first().and_then(|v| v.as_f64()) {
                let force = args.get(1).and_then(|v| v.as_bool()).unwrap_or(false);
                if let Some(win) = app.get_webview_window("lyrics") {
                    if let (Ok(size), Ok(scale)) = (win.inner_size(), win.scale_factor()) {
                        let w = size.width as f64 / scale;
                        let cur_h = size.height as f64 / scale;
                        if force || cur_h + 1.0 < h {
                            let _ = win.set_size(tauri::LogicalSize::new(w, h));
                        }
                    }
                }
            }
        }
        #[cfg(desktop)]
        "osdStartResize" => {
            #[cfg(target_os = "windows")]
            if let Some(ht) = args
                .first()
                .and_then(|v| v.as_str())
                .and_then(parse_resize_hit_test)
            {
                if let Some(win) = app.get_webview_window("lyrics") {
                    if let Ok(hwnd) = win.hwnd() {
                        let hwnd_raw = hwnd.0 as isize;
                        let _ = app.run_on_main_thread(move || unsafe {
                            use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
                            use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
                            use windows::Win32::UI::WindowsAndMessaging::{
                                GetCursorPos, PostMessageW, WM_NCLBUTTONDOWN,
                            };
                            let mut pt = POINT::default();
                            let _ = GetCursorPos(&mut pt);
                            let lparam = LPARAM(
                                (((pt.y as i16 as u16 as usize) << 16)
                                    | (pt.x as i16 as u16 as usize)) as isize,
                            );
                            let _ = ReleaseCapture();
                            let _ = PostMessageW(
                                HWND(hwnd_raw as *mut _),
                                WM_NCLBUTTONDOWN,
                                WPARAM(ht as usize),
                                lparam,
                            );
                        });
                    }
                }
            }
        }
        #[cfg(desktop)]
        "osdGetConfig" => {
            return Ok(osd::config(&app));
        }
        #[cfg(desktop)]
        "osdUpdateConfig" => {
            if let Some(patch) = args.first() {
                osd::update_config(&app, patch.clone()).await;
            }
        }
        // 桌面歌词等副窗口控制主播放器：必须经 dispatch_after_resume 唤醒可能挂起的主 WebView2
        #[cfg(desktop)]
        "mediaControl" => {
            if let Some(payload) = normalize_media_control_payload(&args, window.label())? {
                crate::dispatch_after_resume(&app, move |app| {
                    if let Some(win) = app.get_webview_window("main") {
                        let _ = win.emit("media-control", serde_json::json!([payload]));
                    }
                });
            }
        }
        "playbackGetCommandResult"
        | "playbackListCommandResults"
        | "playbackRecordCommandResult"
        | "playbackClearCommandResults" => {
            // 查询和写盘共用档案锁，等待锁时让出异步执行线程。
            let handler = match channel.as_str() {
                "playbackGetCommandResult" | "playbackListCommandResults" => {
                    handle_playback_command_read
                }
                _ => handle_playback_command_write,
            };
            let label = window.label().to_owned();
            let handle = app.clone();
            return tokio::task::spawn_blocking(move || {
                handler(
                    &handle.state::<playback::Playback>(),
                    &label,
                    &channel,
                    &args,
                )
            })
            .await
            .map_err(|err| err.to_string())?;
        }

        other => {
            #[cfg(debug_assertions)]
            eprintln!("[ipc] 未处理的 channel: {other}, args: {args:?}");
            let _ = other;
        }
    }

    Ok(Value::Null)
}

/// 前端启动期未捕获错误落盘（对照 tauriBridge.js 的 error/unhandledrejection 监听）。
/// release 为 windows_subsystem 无控制台，借此把排查线索留存到
/// `%APPDATA%/com.qier222.yesplaymusic-t/error.log`。
#[tauri::command]
pub async fn log_error(app: AppHandle, message: String) {
    let _ = tokio::task::spawn_blocking(move || {
        use std::fs::OpenOptions;
        use std::io::Write;
        use std::time::{SystemTime, UNIX_EPOCH};

        let dir = crate::settings::app_data_dir(&app);
        let log_path = dir.join("error.log");
        // 单文件上限 512 KB，超限轮转覆盖 error.log.old 避免无限膨胀
        if let Ok(meta) = std::fs::metadata(&log_path) {
            if meta.len() >= 512 * 1024 {
                let _ = std::fs::rename(&log_path, dir.join("error.log.old"));
            }
        }
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        if let Ok(mut f) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)
        {
            let _ = writeln!(f, "[{stamp}] {message}");
        }
    })
    .await;
}

const CUSTOM_BG_EXTS: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "gif"];
const MAX_CUSTOM_BG_BYTES: u64 = 25 * 1024 * 1024;

fn remove_existing_custom_bg(dir: &std::path::Path) {
    for ext in CUSTOM_BG_EXTS {
        let p = dir.join(format!("custom-bg.{ext}"));
        if p.exists() {
            let _ = std::fs::remove_file(p);
        }
    }
}

fn custom_bg_mime(ext: &str) -> &'static str {
    match ext {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "gif" => "image/gif",
        _ => "application/octet-stream",
    }
}

/// 读取持久化在配置目录的自定义背景图片（供 /local/custom-bg 同源静态接口使用）
pub fn read_custom_background_file(app: &AppHandle) -> Option<(Vec<u8>, &'static str)> {
    let dir = crate::settings::app_data_dir(app);
    let configured = app
        .state::<Settings>()
        .get_root("customBgFile")
        .and_then(|v| v.as_str().map(String::from));

    if let Some(name) = configured {
        if !name.contains('/') && !name.contains('\\') && name.starts_with("custom-bg.") {
            let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
            if CUSTOM_BG_EXTS.contains(&ext.as_str()) {
                let path = dir.join(&name);
                if let Ok(bytes) = std::fs::read(path) {
                    return Some((bytes, custom_bg_mime(&ext)));
                }
            }
        }
    }

    for ext in CUSTOM_BG_EXTS {
        let path = dir.join(format!("custom-bg.{ext}"));
        if let Ok(bytes) = std::fs::read(path) {
            return Some((bytes, custom_bg_mime(ext)));
        }
    }
    None
}

/// 打开系统文件选择器挑选自定义背景图片，复制到配置目录并持久化
#[tauri::command]
pub async fn pick_custom_background(app: AppHandle) -> Result<Value, String> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_title("选择自定义背景图片")
        .add_filter("图片文件", CUSTOM_BG_EXTS)
        .pick_file(move |file| {
            let path = file.and_then(|f| f.into_path().ok());
            let _ = tx.send(path);
        });

    let Some(src_path) = rx.await.ok().flatten() else {
        return Ok(Value::Null);
    };

    let ext = src_path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .filter(|e| CUSTOM_BG_EXTS.contains(&e.as_str()))
        .ok_or_else(|| "仅支持 PNG / JPG / WebP / BMP / GIF 图片".to_string())?;

    let meta = std::fs::metadata(&src_path).map_err(|e| format!("读取图片失败: {e}"))?;
    if meta.len() == 0 || meta.len() > MAX_CUSTOM_BG_BYTES {
        return Err("图片大小需在 25MB 以内".to_string());
    }

    let orig_name = src_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("自定义图片")
        .to_string();

    let dir = crate::settings::app_data_dir(&app);

    let dest_name = format!("custom-bg.{ext}");
    let dest_path = dir.join(&dest_name);
    let src_clone = src_path.clone();
    let dir_clone = dir.clone();
    let dest_clone = dest_path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        remove_existing_custom_bg(&dir_clone);
        std::fs::copy(&src_clone, &dest_clone)
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| format!("保存背景图片失败: {e}"))?;

    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);

    let settings = app.state::<Settings>();
    settings.set_root("customBgFile", Value::String(dest_name));
    settings.set_root("customBgName", Value::String(orig_name.clone()));

    Ok(serde_json::json!({
        "url": format!("/local/custom-bg?v={ts}"),
        "name": orig_name,
    }))
}

/// 清除已保存的自定义背景图片
#[tauri::command]
pub async fn clear_custom_background(app: AppHandle) -> Result<Value, String> {
    let dir = crate::settings::app_data_dir(&app);
    let _ = tauri::async_runtime::spawn_blocking(move || remove_existing_custom_bg(&dir)).await;
    let settings = app.state::<Settings>();
    settings.set_root("customBgFile", Value::String(String::new()));
    settings.set_root("customBgName", Value::String(String::new()));
    Ok(Value::Bool(true))
}

fn is_playback_command_writer(window_label: &str) -> bool {
    window_label == "main"
}

fn handle_playback_command_read(
    playback: &playback::Playback,
    window_label: &str,
    channel: &str,
    args: &[Value],
) -> Result<Value, String> {
    match channel {
        "playbackGetCommandResult" => {
            let req = playback_command::QueryCommandRequest::from_value(
                args.first().ok_or("INVALID_ARGUMENT")?,
            )?;
            let include_record = req.include_record;
            match playback.get_command_result(req)? {
                None => Ok(Value::Null),
                Some(record) if include_record => {
                    serde_json::to_value(record).map_err(|e| e.to_string())
                }
                Some(record) => serde_json::to_value(record.result).map_err(|e| e.to_string()),
            }
        }
        "playbackListCommandResults" => {
            if !is_playback_command_writer(window_label) {
                return Err("FORBIDDEN".into());
            }
            let req = playback_command::ListCommandsRequest::from_opt_value(args.first())?;
            let include_records = req.include_records;
            let records = playback.list_command_results(req)?;
            if include_records {
                serde_json::to_value(records).map_err(|e| e.to_string())
            } else {
                let results: Vec<_> = records.into_iter().map(|r| r.result).collect();
                serde_json::to_value(results).map_err(|e| e.to_string())
            }
        }
        _ => Err("UNSUPPORTED".into()),
    }
}

fn handle_playback_command_write(
    playback: &playback::Playback,
    window_label: &str,
    channel: &str,
    args: &[Value],
) -> Result<Value, String> {
    if !is_playback_command_writer(window_label) {
        return Err("FORBIDDEN".into());
    }
    match channel {
        "playbackRecordCommandResult" => {
            let req = playback_command::RecordCommandRequest::from_value(
                args.first().ok_or("INVALID_ARGUMENT")?,
            )?;
            let committed = playback.record_command_result(req)?;
            serde_json::to_value(committed).map_err(|e| e.to_string())
        }
        "playbackClearCommandResults" => {
            let req = playback_command::ClearCommandsRequest::from_opt_value(args.first())?;
            let cleared = playback.clear_command_results(req)?;
            Ok(serde_json::json!({ "cleared": cleared }))
        }
        _ => Err("UNSUPPORTED".into()),
    }
}

#[cfg(desktop)]
fn normalize_media_control_payload(
    args: &[Value],
    window_label: &str,
) -> Result<Option<Value>, String> {
    let Some(first) = args.first() else {
        return Ok(None);
    };
    if let Some(action) = first.as_str() {
        return Ok(Some(serde_json::json!({
            "action": if action == "play" { "toggle" } else { action },
        })));
    }
    let Some(obj) = first.as_object() else {
        return Ok(None);
    };
    let action = obj
        .get("action")
        .and_then(Value::as_str)
        .filter(|value| playback_command::valid_command_type(value))
        .ok_or_else(|| "INVALID_ARGUMENT".to_string())?;
    let mut payload = serde_json::Map::new();
    payload.insert("action".into(), Value::String(action.to_owned()));
    if let Some(position) = obj.get("position") {
        let secs = position
            .as_f64()
            .filter(|value| value.is_finite() && *value >= 0.0)
            .ok_or_else(|| "INVALID_ARGUMENT".to_string())?;
        payload.insert("position".into(), serde_json::json!(secs));
    }
    let mut has_envelope = false;
    if let Some(raw_ver) = obj.get("protocolVersion") {
        let ver = playback_command::parse_protocol_version(Some(raw_ver), false)?;
        payload.insert("protocolVersion".into(), serde_json::json!(ver));
        has_envelope = true;
    }
    for field in ["sessionId", "clientId", "commandId"] {
        if let Some(raw_id) = obj.get(field) {
            let id = raw_id
                .as_str()
                .filter(|value| playback_command::valid_id(value))
                .ok_or_else(|| "INVALID_ARGUMENT".to_string())?;
            payload.insert(field.into(), Value::String(id.to_owned()));
            has_envelope = true;
        }
    }
    if let Some(raw_rev) = obj.get("revision") {
        let rev = playback_command::parse_safe_u64(raw_rev)
            .ok_or_else(|| "INVALID_ARGUMENT".to_string())?;
        payload.insert("revision".into(), serde_json::json!(rev));
        has_envelope = true;
    }
    if has_envelope {
        if !payload.contains_key("sessionId") || !payload.contains_key("commandId") {
            return Err("INVALID_ARGUMENT".into());
        }
        payload
            .entry("protocolVersion".to_owned())
            .or_insert_with(|| serde_json::json!(playback_command::PROTOCOL_VERSION));
        let client = format!("window:{window_label}");
        if !playback_command::valid_id(&client) {
            return Err("INVALID_ARGUMENT".into());
        }
        payload.insert("clientId".into(), Value::String(client));
    }
    Ok(Some(Value::Object(payload)))
}

fn merge_player_state(previous: &mut Value, incoming: Value) -> bool {
    let Value::Object(mut incoming) = incoming else {
        return false;
    };
    // 定位是一次性校准信号，不能写入 /player 或在重连时重放。
    let seeked = incoming.remove("seeked") == Some(Value::Bool(true));
    if let Some(state) = previous.as_object_mut() {
        state.extend(incoming);
    } else {
        *previous = Value::Object(incoming);
    }
    seeked
}

#[cfg(any(target_os = "windows", test))]
pub(crate) fn player_is_busy(state: &Value) -> bool {
    state.get("playing") == Some(&Value::Bool(true))
        || state.get("loading") == Some(&Value::Bool(true))
}

#[cfg(target_os = "windows")]
pub(crate) fn can_suspend_playback(app: &AppHandle) -> bool {
    let Ok(background_slot) = PLAYER_SYNC.try_lock() else {
        return false;
    };
    let state = crate::server::PLAYER_STATE.lock().unwrap();
    if !player_is_busy(&state) {
        return true;
    }
    if state["loading"] == true {
        return false;
    }
    drop(state);
    background_slot.as_deref().is_some_and(|id| {
        !osd::is_open(app)
            && app
                .state::<crate::audio::engine::NativeAudioEngine>()
                .can_run_in_background(id)
    })
}

#[cfg(desktop)]
fn update_background_slot(current: &mut Option<String>, state: &mut Value) -> bool {
    let Some(fields) = state.as_object_mut() else {
        return false;
    };
    let incoming = fields.remove("backgroundSlotId");
    if incoming.is_none() && !fields.contains_key("playing") {
        return false;
    }
    let next = match incoming {
        Some(Value::String(id)) => Some(id),
        _ => None,
    };
    let armed = next.is_some() && next != *current;
    *current = next;
    armed
}

/// 元数据只在切歌、详情更新及歌词窗口首次同步时复制。None 表示沿用，Some(null) 表示清空。
#[cfg(desktop)]
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DesktopPlayback {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
    pub progress: f64,
    pub playing: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub seeked: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_track: Option<Value>,
}

#[cfg(desktop)]
impl DesktopPlayback {
    pub fn current() -> Self {
        let state = crate::server::PLAYER_STATE
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        Self::snapshot(&state, true, false)
    }

    fn snapshot(state: &Value, include_track: bool, seeked: bool) -> Self {
        Self {
            session_id: state["sessionId"].as_str().map(str::to_owned),
            revision: state["revision"].as_u64(),
            progress: state
                .get("progress")
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
                .max(0.0),
            playing: state.get("playing") == Some(&Value::Bool(true)),
            seeked,
            current_track: include_track.then(|| state["currentTrack"].clone()),
        }
    }

    fn apply(state: &mut Value, incoming: Value) -> Self {
        let track_changed = incoming
            .get("currentTrack")
            .is_some_and(|track| state.get("currentTrack") != Some(track));
        let seeked = merge_player_state(state, incoming);
        Self::snapshot(state, track_changed, seeked)
    }
}

/// /player 保留完整快照，系统控件仅处理时钟和变化的曲目信息。
#[tauri::command]
pub(crate) async fn update_player_state(
    app: AppHandle,
    window: WebviewWindow,
    state: Value,
    projection: Option<playback::projection::ProjectionStamp>,
) -> Result<(), &'static str> {
    if window.label() != "main" {
        return Err("FORBIDDEN");
    }
    #[cfg(desktop)]
    let mut background_slot = PLAYER_SYNC.lock().await;
    let mut previous = crate::server::PLAYER_STATE
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    app.state::<playback::Playback>()
        .accept_projection(projection.as_ref(), &state)?;
    #[cfg(desktop)]
    {
        let mut state = state;
        let _armed = update_background_slot(&mut background_slot, &mut state);
        #[cfg(target_os = "windows")]
        let was_busy = player_is_busy(&previous);
        let was_playing = previous.get("playing") == Some(&Value::Bool(true));
        let playback = DesktopPlayback::apply(&mut previous, state);
        #[cfg(target_os = "windows")]
        let became_idle = was_busy && !player_is_busy(&previous);
        drop(previous);

        #[cfg(target_os = "windows")]
        if became_idle || _armed {
            crate::schedule_tray_suspend(&app);
        }
        if was_playing != playback.playing {
            tray::set_playing(&app, playback.playing);
        }
        if app.get_webview_window("lyrics").is_some() {
            let _ = app.emit_to("lyrics", "osd-state", &playback);
        }
        crate::taskbar::update_track(&app, &playback);
        crate::smtc::update(&playback);
    }
    #[cfg(not(desktop))]
    {
        merge_player_state(&mut previous, state);
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn parse_resize_hit_test(dir: &str) -> Option<u32> {
    use windows::Win32::UI::WindowsAndMessaging::{
        HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT,
    };
    match dir {
        "North" => Some(HTTOP),
        "South" => Some(HTBOTTOM),
        "East" => Some(HTRIGHT),
        "West" => Some(HTLEFT),
        "NorthEast" => Some(HTTOPRIGHT),
        "NorthWest" => Some(HTTOPLEFT),
        "SouthEast" => Some(HTBOTTOMRIGHT),
        "SouthWest" => Some(HTBOTTOMLEFT),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{custom_bg_mime, sanitize_proxy_url};

    #[test]
    fn sanitize_proxy_accepts_valid_rules() {
        assert_eq!(
            sanitize_proxy_url("HTTP://127.0.0.1:7890"),
            Some("http://127.0.0.1:7890".to_string())
        );
        assert_eq!(
            sanitize_proxy_url("socks5://[::1]:1080"),
            Some("socks5://[::1]:1080".to_string())
        );
    }

    #[test]
    fn sanitize_proxy_rejects_injection_and_invalid_schemes() {
        assert_eq!(
            sanitize_proxy_url("http://127.0.0.1:7890 --disable-web-security"),
            None
        );
        assert_eq!(sanitize_proxy_url("file:///etc/passwd"), None);
        assert_eq!(sanitize_proxy_url("http://127.0.0.1"), None);
        assert_eq!(sanitize_proxy_url(""), None);
    }

    #[test]
    fn player_state_preserves_omitted_track_and_clears_explicit_null() {
        use serde_json::json;
        let mut state = serde_json::Value::Null;
        super::merge_player_state(
            &mut state,
            json!({"progress": 1, "currentTrack": {"id": 1}}),
        );
        super::merge_player_state(&mut state, json!({"progress": 2, "playing": true}));
        assert_eq!(state["currentTrack"]["id"], 1);
        assert_eq!(state["progress"], 2);
        assert_eq!(state["playing"], true);
        super::merge_player_state(&mut state, json!({"currentTrack": null, "playing": false}));
        assert_eq!(state.get("currentTrack"), Some(&serde_json::Value::Null));
        assert_eq!(state["progress"], 2);
        assert_eq!(state["playing"], false);
        super::merge_player_state(&mut state, json!({"currentTrack": {"id": 2}}));
        assert_eq!(state["currentTrack"]["id"], 2);
    }

    #[cfg(desktop)]
    #[test]
    fn background_slot_is_private_and_cleared_on_fresh_projection() {
        use super::update_background_slot;
        use serde_json::json;

        let mut slot = None;
        let mut message = json!({"playing": true, "backgroundSlotId": "native-1"});
        assert!(update_background_slot(&mut slot, &mut message));
        assert_eq!(message, json!({"playing": true}));
        assert!(!update_background_slot(&mut slot, &mut json!({"progress": 2})));
        assert_eq!(slot.as_deref(), Some("native-1"));
        assert!(!update_background_slot(&mut slot, &mut json!({"playing": true})));
        assert!(slot.is_none());
    }

    #[cfg(desktop)]
    #[test]
    fn desktop_playback_sends_only_changed_metadata_and_transient_seek() {
        use super::DesktopPlayback;
        use serde_json::json;

        let mut state = serde_json::Value::Null;
        let track = json!({"id": 1, "name": "A", "al": {"picUrl": "/cover"}});
        let initial = json!({"currentTrack": track, "playing": true, "progress": 0.0});
        assert_eq!(
            json!(DesktopPlayback::apply(&mut state, initial.clone())),
            initial
        );
        let seek = DesktopPlayback::apply(&mut state, json!({"progress": 2.0, "seeked": true}));
        assert_eq!(
            json!(seek),
            json!({"progress": 2.0, "playing": true, "seeked": true})
        );
        assert!(state.get("seeked").is_none());
        let tick = DesktopPlayback::apply(&mut state, json!({"progress": 3.0}));
        assert_eq!(json!(tick), json!({"progress": 3.0, "playing": true}));
        let paused =
            DesktopPlayback::apply(&mut state, json!({"playing": false, "currentTrack": track}));
        assert!(paused.current_track.is_none());
        let reconnected = DesktopPlayback::snapshot(&state, true, false);
        assert_eq!(json!(reconnected), state);
        let cleared = DesktopPlayback::apply(&mut state, json!({"currentTrack": null}));
        assert_eq!(cleared.current_track, Some(serde_json::Value::Null));
    }

    #[test]
    fn player_state_preserves_loading_until_explicitly_cleared() {
        use super::{merge_player_state, player_is_busy};
        use serde_json::json;

        let mut state = json!({"playing": true});
        merge_player_state(&mut state, json!({"playing": false, "loading": true}));
        assert!(player_is_busy(&state));
        merge_player_state(&mut state, json!({"progress": 2}));
        assert_eq!(state["loading"], true);
        assert!(player_is_busy(&state));
        merge_player_state(&mut state, json!({"loading": false}));
        assert!(!player_is_busy(&state));
        merge_player_state(&mut state, json!({"playing": true, "loading": null}));
        assert!(state["loading"].is_null());
        assert!(player_is_busy(&state));
    }

    #[test]
    fn custom_bg_mime_maps_allowed_extensions() {
        assert_eq!(custom_bg_mime("png"), "image/png");
        assert_eq!(custom_bg_mime("jpg"), "image/jpeg");
        assert_eq!(custom_bg_mime("jpeg"), "image/jpeg");
        assert_eq!(custom_bg_mime("webp"), "image/webp");
        assert_eq!(custom_bg_mime("unknown"), "application/octet-stream");
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn parse_resize_hit_test_covers_all_directions() {
        use super::parse_resize_hit_test;
        for dir in [
            "North",
            "South",
            "East",
            "West",
            "NorthEast",
            "NorthWest",
            "SouthEast",
            "SouthWest",
        ] {
            assert!(parse_resize_hit_test(dir).is_some(), "missing {dir}");
        }
        assert_eq!(parse_resize_hit_test("Invalid"), None);
    }

    #[test]
    fn playback_command_ipc_enforces_window_isolation_tokens_and_reconnect_persistence() {
        use super::{handle_playback_command_read, handle_playback_command_write};
        use crate::playback::Playback;
        use serde_json::json;

        let dir = std::env::temp_dir().join(format!("ypm-ipc-cmd-{:016x}", rand::random::<u64>()));
        let playback = Playback::new(dir.clone());
        playback.set_session_for_test("tok-1", "account-42");

        let record_arg = json!({
            "protocolVersion": 1,
            "token": "tok-1",
            "fingerprint": "md5:0123456789abcdef0123456789abcdef",
            "result": {
                "protocolVersion": 1,
                "sessionId": "s-1",
                "clientId": "lyrics-window",
                "commandId": "cmd-1",
                "revision": 3,
                "queueRevision": 2,
                "status": "completed"
            }
        });

        // 副窗口禁止写入、列举或清空，仅可按精确三元组查询结果。
        assert_eq!(
            handle_playback_command_write(
                &playback,
                "lyrics",
                "playbackRecordCommandResult",
                std::slice::from_ref(&record_arg),
            )
            .unwrap_err(),
            "FORBIDDEN"
        );
        assert_eq!(
            handle_playback_command_read(&playback, "lyrics", "playbackListCommandResults", &[])
                .unwrap_err(),
            "FORBIDDEN"
        );
        assert_eq!(
            handle_playback_command_write(&playback, "lyrics", "playbackClearCommandResults", &[])
                .unwrap_err(),
            "FORBIDDEN"
        );

        // 写入必须绑定当前档案，缺失或过期的令牌均不可提交。
        let mut missing = record_arg.clone();
        missing.as_object_mut().unwrap().remove("token");
        assert_eq!(
            handle_playback_command_write(
                &playback,
                "main",
                "playbackRecordCommandResult",
                &[missing]
            )
            .unwrap_err(),
            "STALE_SESSION"
        );
        let mut stale = record_arg.clone();
        stale["token"] = json!("tok-expired");
        assert_eq!(
            handle_playback_command_write(
                &playback,
                "main",
                "playbackRecordCommandResult",
                &[stale],
            )
            .unwrap_err(),
            "STALE_SESSION"
        );
        let committed = handle_playback_command_write(
            &playback,
            "main",
            "playbackRecordCommandResult",
            std::slice::from_ref(&record_arg),
        )
        .unwrap();
        assert_eq!(committed["status"], "completed");
        assert_eq!(committed["revision"], 3);

        // 副窗口可查询，且 includeRecord 控制是否返回完整记录。
        let query = json!({
            "sessionId": "s-1",
            "clientId": "lyrics-window",
            "commandId": "cmd-1"
        });
        let found = handle_playback_command_read(
            &playback,
            "lyrics",
            "playbackGetCommandResult",
            std::slice::from_ref(&query),
        )
        .unwrap();
        assert_eq!(found["commandId"], "cmd-1");
        assert!(found.get("fingerprint").is_none());

        let mut query_record = query.clone();
        query_record["includeRecord"] = json!(true);
        let full = handle_playback_command_read(
            &playback,
            "lyrics",
            "playbackGetCommandResult",
            &[query_record],
        )
        .unwrap();
        assert_eq!(full["fingerprint"], "md5:0123456789abcdef0123456789abcdef");

        // 重连后重建 Playback 并在同一档案绑定，仍可查回结果；切到其他档案则隔离。
        let reconnected = Playback::new(dir.clone());
        reconnected.set_session_for_test("tok-2", "account-42");
        let after = handle_playback_command_read(
            &reconnected,
            "main",
            "playbackGetCommandResult",
            std::slice::from_ref(&query),
        )
        .unwrap();
        assert_eq!(after["status"], "completed");

        reconnected.set_session_for_test("tok-3", "account-99");
        let isolated = handle_playback_command_read(
            &reconnected,
            "main",
            "playbackGetCommandResult",
            std::slice::from_ref(&query),
        )
        .unwrap();
        assert!(isolated.is_null());

        // 清空指定会话后不再可查。
        reconnected.set_session_for_test("tok-4", "account-42");
        let cleared = handle_playback_command_write(
            &reconnected,
            "main",
            "playbackClearCommandResults",
            &[json!({ "sessionId": "s-1", "token": "tok-4" })],
        )
        .unwrap();
        assert_eq!(cleared["cleared"], 1);
        assert!(handle_playback_command_read(
            &reconnected,
            "main",
            "playbackGetCommandResult",
            &[query],
        )
        .unwrap()
        .is_null());

        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(desktop)]
    #[test]
    fn media_control_keeps_legacy_string_and_normalizes_envelope_metadata() {
        use super::normalize_media_control_payload;
        use serde_json::json;

        assert_eq!(
            normalize_media_control_payload(&[json!("play")], "lyrics").unwrap(),
            Some(json!({ "action": "toggle" }))
        );
        let play =
            json!({"action": "play", "sessionId": "s-1", "commandId": "c-1", "clientId": "ui"});
        let command = normalize_media_control_payload(&[play], "lyrics")
            .unwrap()
            .unwrap();
        assert_eq!(command["action"], "play");
        assert_eq!(command["clientId"], "window:lyrics");
        assert_eq!(
            normalize_media_control_payload(&[json!("next")], "lyrics").unwrap(),
            Some(json!({ "action": "next" }))
        );
        assert_eq!(
            normalize_media_control_payload(
                &[json!({
                    "action": "seek",
                    "position": 12.5,
                    "sessionId": "s-1",
                    "commandId": "c-9",
                    "revision": 4
                })],
                "lyrics",
            )
            .unwrap(),
            Some(json!({
                "action": "seek",
                "position": 12.5,
                "protocolVersion": 1,
                "sessionId": "s-1",
                "clientId": "window:lyrics",
                "commandId": "c-9",
                "revision": 4
            }))
        );
        assert_eq!(
            normalize_media_control_payload(
                &[json!({ "action": "next", "protocolVersion": 2 })],
                "lyrics",
            )
            .unwrap_err(),
            "INCOMPATIBLE_VERSION"
        );
        assert_eq!(
            normalize_media_control_payload(
                &[json!({ "action": "next", "commandId": "   " })],
                "lyrics",
            )
            .unwrap_err(),
            "INVALID_ARGUMENT"
        );
    }
}
