//! IPC 调度中心
//!
//! 前端 tauriBridge.js 把所有 Electron `ipcRenderer.send(channel, ...args)`
//! 转发为 `ipc_send` 命令，这里按 channel 分发，对照 src/electron/ipcMain.js。
//!
//! Linux/macOS 专用 channel（seeked、metadata、sendLyrics 等 mpris 系）直接 no-op。

use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Emitter, Manager, WebviewWindow};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};

use crate::settings::Settings;
use crate::{osd, shortcuts, tray};

/// 记录进入全屏前窗口是否处于最大化状态，退出全屏时恢复
static WAS_MAXIMIZED: AtomicBool = AtomicBool::new(false);

/// 校验并规范化代理 URL（白名单协议 + 合法 host:port，拒绝空白/控制字符，
/// 防止恶意配置注入 WebView2 `--proxy-server=` 启动参数）。
pub(crate) fn sanitize_proxy_url(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if s.chars()
        .any(|c| c.is_whitespace() || c.is_control() || matches!(c, '"' | '\'' | '`' | ';' | '&' | '|' | '\\' | '<' | '>'))
    {
        return None;
    }
    let parsed = url::Url::parse(s).ok()?;
    if !matches!(
        parsed.scheme(),
        "http" | "https" | "socks" | "socks4" | "socks5"
    ) {
        return None;
    }
    if !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
        || (!parsed.path().is_empty() && parsed.path() != "/")
    {
        return None;
    }
    let host = parsed.host_str()?;
    let port = parsed.port()?;
    if host.is_empty() || port == 0 {
        return None;
    }
    Some(format!("{}://{}:{}", parsed.scheme(), host, port))
}

/// 处理关闭请求（标题栏关闭按钮 + Alt+F4 共用）。
/// 返回 true 表示阻止默认关闭。
///
/// 对照 ipcMain.js 的 'close' handler：
/// - exit            → 直接退出
/// - minimizeToTray  → 隐藏窗口
/// - 其他（未设置）  → 弹询问对话框（回车=最小化到托盘，"直接退出"按钮退出）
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
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.hide();
                crate::set_webview_memory_low(&win, true);
                crate::trim_host_memory();
            }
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
                        if let Some(win) = app2.get_webview_window("main") {
                            let _ = win.hide();
                            crate::set_webview_memory_low(&win, true);
                            crate::trim_host_memory();
                        }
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
    match channel.as_str() {
        // ---- 窗口控制（Win32Titlebar.vue）----
        "minimize" => {
            let _ = window.minimize();
            crate::set_webview_memory_low(&window, true);
            crate::trim_host_memory();
        }
        "maximizeOrUnmaximize" => {
            let maximized = window.is_maximized().unwrap_or(false);
            if maximized {
                let _ = window.unmaximize();
            } else {
                let _ = window.maximize();
            }
            let _ = window.emit("isMaximized", serde_json::json!([!maximized]));
        }
        "enterFullscreen" => {
            // 记住进入全屏前是否最大化，退出全屏时恢复
            let maximized = window.is_maximized().unwrap_or(false);
            WAS_MAXIMIZED.store(maximized, Ordering::Relaxed);
            // 最大化状态下直接 set_fullscreen 会导致任务栏区域黑条。
            // 先取消最大化再进入全屏，确保窗口状态干净过渡。
            if maximized {
                let _ = window.unmaximize();
            }
            let _ = window.set_fullscreen(true);
            let _ = window.emit("isFullscreen", serde_json::json!([true]));
        }
        "exitFullscreen" => {
            let _ = window.set_fullscreen(false);
            // 退出全屏后恢复之前的最大化状态
            let restore_max = WAS_MAXIMIZED.swap(false, Ordering::Relaxed);
            if restore_max {
                let _ = window.maximize();
            }
            let _ = window.emit("isFullscreen", serde_json::json!([false]));
            let _ = window.emit("isMaximized", serde_json::json!([restore_max]));
        }
        "close" => {
            handle_close(&app);
        }
        "exitApp" => {
            app.exit(0);
        }
        // Win11 Snap Layouts：上报自绘最大化按钮物理像素矩形
        "setMaxButtonRect" => {
            let x = args.first().and_then(Value::as_i64).unwrap_or(0) as i32;
            let y = args.get(1).and_then(Value::as_i64).unwrap_or(0) as i32;
            let w = args.get(2).and_then(Value::as_i64).unwrap_or(0) as i32;
            let h = args.get(3).and_then(Value::as_i64).unwrap_or(0) as i32;
            crate::taskbar::set_max_button_rect(x, y, w, h);
        }
        // Win11 Mica / Acrylic / Mica Alt 背景材质 + 深浅色同步
        "setWindowBackdrop" => {
            let mode = args.first().and_then(Value::as_str).unwrap_or("none");
            let dark = args.get(1).and_then(Value::as_bool).unwrap_or(false);
            crate::taskbar::apply_backdrop(&app, mode, dark);
        }
        // 任务栏播放进度条开关
        "setTaskbarProgressEnabled" => {
            let enabled = args.first().and_then(Value::as_bool).unwrap_or(true);
            crate::taskbar::set_progress_enabled(&app, enabled);
        }
        // 开机自启动（tauri-plugin-autostart）
        "getAutostart" => {
            use tauri_plugin_autostart::ManagerExt;
            let enabled = app.autolaunch().is_enabled().unwrap_or(false);
            return Ok(Value::Bool(enabled));
        }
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
            if let Some(settings) = args.first() {
                let enable_shortcut = settings
                    .get("enableGlobalShortcut")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                let enable_tb_progress = settings
                    .get("enableTaskbarProgress")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true);
                app.state::<Settings>().update_settings(settings.clone());
                crate::taskbar::set_progress_enabled(&app, enable_tb_progress);
                if enable_shortcut {
                    shortcuts::re_register(&app);
                } else {
                    shortcuts::unregister_all(&app);
                }
            }
        }

        // ---- 托盘（Player.js / settings.vue）----
        "updateTrayTooltip" => {
            if let Some(title) = args.first().and_then(|v| v.as_str()) {
                tray::set_tooltip(title);
            }
        }
        "updateTrayPlayState" => {
            if let Some(playing) = args.first().and_then(|v| v.as_bool()) {
                tray::set_playing(&app, playing);
                // 播放/暂停即时同步到桌面歌词，不等 1s 周期推送
                if app.get_webview_window("lyrics").is_some() {
                    let _ = app.emit_to("lyrics", "osd-playing", playing);
                }
            }
        }
        "updateTrayLikeState" => {
            if let Some(liked) = args.first().and_then(|v| v.as_bool()) {
                tray::set_liked(&app, liked);
            }
        }
        "updateTrayIcon" => {
            tray::update_icon(&app);
        }

        // ---- 代理（settings.vue）----
        // API 请求的代理由前端 request.js 以 proxy 参数逐请求携带（ncm-api-rs 支持）；
        // 这里持久化代理配置，供下次启动时注入 WebView2 启动参数（媒体/图片流量）。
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

        // ---- 全局快捷键（settings.vue）----
        "switchGlobalShortcutStatusTemporary" => {
            match args.first().and_then(|v| v.as_str()) {
                Some("disable") => shortcuts::unregister_all(&app),
                _ => shortcuts::re_register(&app),
            }
        }
        "updateShortcut" => {
            // payload: { id, type: 'shortcut' | 'globalShortcut', shortcut }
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
        "restoreDefaultShortcuts" => {
            app.state::<Settings>()
                .set_setting("shortcuts", shortcuts::default_shortcuts_json());
            shortcuts::re_register(&app);
        }

        // ---- Discord RPC ----
        "playDiscordPresence" => {
            if let Some(track) = args.first().cloned() {
                tauri::async_runtime::spawn_blocking(move || crate::discord::play(&track));
            }
        }
        "pauseDiscordPresence" => {
            if let Some(track) = args.first().cloned() {
                tauri::async_runtime::spawn_blocking(move || crate::discord::pause(&track));
            }
        }

        // ---- 外部链接（对照 background.js new-window → shell.openExternal）----
        // 仅允许 http/https，拒绝 file://、ms-msdt: 等危险协议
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

        // ---- 桌面歌词（osd.rs / public/osd-lyrics.html）----
        // Player.js 拖动进度条时发送当前秒数，转发给歌词窗口即时校准
        "seeked" => {
            if let Some(sec) = args.first().and_then(|v| v.as_f64()) {
                if app.get_webview_window("lyrics").is_some() {
                    let _ = app.emit_to("lyrics", "osd-seek", sec);
                }
            }
        }
        // 以下由歌词窗口页面调用
        "osdLock" => {
            let locked = args.first().and_then(|v| v.as_bool()).unwrap_or(true);
            osd::set_locked(&app, locked);
        }
        "osdClose" => {
            // 页面关闭按钮 = 关闭窗口并持久化 enabled=false（与托盘开关同一逻辑）。
            // 加窗口存在性判断，防连点竞态下 toggle 反向重开
            if app.get_webview_window("lyrics").is_some() {
                osd::toggle(&app);
            }
        }
        // 主界面播放条 / 托盘共用：切换桌面歌词开关
        "osdToggle" => {
            osd::toggle(&app);
        }
        // 主界面查询桌面歌词是否开启（用于按钮高亮）
        "osdIsOpen" => {
            return Ok(Value::Bool(osd::is_open(&app)));
        }
        "osdFontSize" => {
            if let Some(px) = args.first().and_then(|v| v.as_f64()) {
                osd::set_font_size(&app, px);
            }
        }
        "osdHeight" => {
            // 页面按字号计算所需高度自适应，宽度保持用户手动调整的值
            if let Some(h) = args.first().and_then(|v| v.as_f64()) {
                if let Some(win) = app.get_webview_window("lyrics") {
                    if let (Ok(size), Ok(scale)) = (win.inner_size(), win.scale_factor()) {
                        let w = size.width as f64 / scale;
                        let _ = win.set_size(tauri::LogicalSize::new(w, h));
                    }
                }
            }
        }
        "osdGetConfig" => {
            return Ok(osd::config(&app));
        }
        // 桌面歌词外观：颜色模式 / 自定义色 / 逐字开关
        "osdUpdateConfig" => {
            if let Some(patch) = args.first() {
                osd::update_config(&app, patch);
            }
        }

        // ---- Linux mpris / macOS 专用，Windows 版 no-op ----
        "player" | "metadata" | "sendLyrics" | "playerCurrentTrackTime"
        | "switchRepeatMode" | "switchShuffle" => {}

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
pub fn log_error(app: AppHandle, message: String) {
    use std::fs::OpenOptions;
    use std::io::Write;
    use std::time::{SystemTime, UNIX_EPOCH};

    let Some(dir) = app.path().app_config_dir().ok() else {
        return;
    };
    let _ = std::fs::create_dir_all(&dir);
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if let Ok(mut f) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("error.log"))
    {
        let _ = writeln!(f, "[{stamp}] {message}");
    }
}

/// 前端每秒推送播放状态，缓存给 /player 对外接口；
/// 桌面歌词窗口开着时顺带以 osd-state 事件转发（页面据此插值进度、检测切歌）
#[tauri::command]
pub async fn update_player_state(app: AppHandle, state: Value) {
    if app.get_webview_window("lyrics").is_some() {
        let _ = app.emit_to("lyrics", "osd-state", &state);
    }
    // 任务栏缩略图 + 进度条：播放按钮图标 + 封面 + 标题 + 进度
    crate::taskbar::update_track(&app, &state);
    // Windows 原生 SMTC 媒体卡片与系统多媒体按键
    crate::smtc::update(&state);
    *crate::server::PLAYER_STATE.lock().unwrap() = state;
}

#[cfg(test)]
mod tests {
    use super::sanitize_proxy_url;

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
}
