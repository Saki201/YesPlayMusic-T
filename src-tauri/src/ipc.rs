//! IPC 调度中心
//!
//! 前端 tauriBridge.js 把所有 Electron `ipcRenderer.send(channel, ...args)`
//! 转发为 `ipc_send` 命令，这里按 channel 分发，对照 src/electron/ipcMain.js。
//!
//! Linux/macOS 专用 channel（seeked、metadata、sendLyrics 等 mpris 系）直接 no-op。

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

use crate::settings::Settings;
#[cfg(desktop)]
use crate::{osd, shortcuts, tray};

/// 记录进入全屏前窗口是否处于最大化状态，退出全屏时恢复
#[cfg(desktop)]
static WAS_MAXIMIZED: AtomicBool = AtomicBool::new(false);
#[cfg(desktop)]
static PLAYER_SYNC: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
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
        "updateTrayPlayState" => {
            if let Some(playing) = args.first().and_then(|v| v.as_bool()) {
                tray::set_playing(&app, playing);
                // 播放/暂停即时同步到桌面歌词，不等 1s 周期推送
                if app.get_webview_window("lyrics").is_some() {
                    let _ = app.emit_to("lyrics", "osd-playing", playing);
                }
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
        "seeked" => {
            if let Some(sec) = args.first().and_then(|v| v.as_f64()) {
                if app.get_webview_window("lyrics").is_some() {
                    let _ = app.emit_to("lyrics", "osd-seek", sec);
                }
            }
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
            if let Some(action) = args.first().and_then(|v| v.as_str()) {
                let cmd = match action {
                    "play" => "toggle",
                    "previous" => "previous",
                    "next" => "next",
                    "like" => "like",
                    other => other,
                }
                .to_string();
                crate::dispatch_after_resume(&app, move |app| {
                    if let Some(win) = app.get_webview_window("main") {
                        let _ = win.emit(
                            "media-control",
                            serde_json::json!([{ "action": cmd }]),
                        );
                    }
                });
            }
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

fn merge_player_state(previous: &mut Value, incoming: Value) {
    let Value::Object(incoming) = incoming else {
        return;
    };
    if !previous.is_object() {
        *previous = Value::Object(incoming);
        return;
    }
    previous.as_object_mut().expect("播放状态为对象").extend(incoming);
}

#[cfg(any(target_os = "windows", test))]
pub(crate) fn player_is_busy(state: &Value) -> bool {
    state.get("playing") == Some(&Value::Bool(true))
        || state.get("loading") == Some(&Value::Bool(true))
}

/// 保存增量播放状态供 /player 查询，桌面媒体控件和歌词窗口使用合并后的状态。
#[tauri::command]
pub async fn update_player_state(app: AppHandle, state: Value) {
    #[cfg(desktop)]
    let _sync = PLAYER_SYNC.lock().await;
    let mut previous = crate::server::PLAYER_STATE
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    #[cfg(desktop)]
    let track_changed = state
        .get("currentTrack")
        .is_some_and(|track| previous.get("currentTrack") != Some(track));
    #[cfg(target_os = "windows")]
    let was_busy = player_is_busy(&previous);
    merge_player_state(&mut previous, state);
    #[cfg(desktop)]
    {
        let state = previous.clone();
        drop(previous);
        #[cfg(target_os = "windows")]
        {
            let is_busy = player_is_busy(&state);
            if was_busy && !is_busy {
                crate::schedule_tray_suspend(&app);
            }
        }
        if app.get_webview_window("lyrics").is_some() {
            let _ = app.emit_to("lyrics", "osd-state", &state);
        }
        crate::taskbar::update_track(&app, &state, track_changed);
        crate::smtc::update(&state, track_changed);
    }
    #[cfg(not(desktop))]
    let _ = &app;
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
}
