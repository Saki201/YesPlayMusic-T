//! 桌面歌词窗口（Tauri 版新增，Electron 版在 Windows 无对应实现）
//!
//! 窗口：无边框、透明、置顶、不进任务栏，加载本地服务的 /osd-lyrics.html
//! （dev 模式走 webpack dev server）。
//!
//! 数据流：主窗口每秒推送播放状态（ipc::update_player_state）→ 以 `osd-state`
//! 事件转发给歌词窗口；拖动进度条时经 `seeked` channel 即时下发 `osd-seek`；
//! 歌词文本由页面自行请求同源 `/api/lyric` 并解析 LRC。
//!
//! 配置持久化在 settings.json **顶层** `osdLyrics` 键：
//! { enabled, locked, fontSize, colorMode, fontColor, fontColor2, showWordProgress }。
//! colorMode: "custom" | "cover"；showWordProgress 默认 true（yrc 逐字高亮）。
//! 不能放进 `settings` 子树——前端每次变更会整体覆写该子树，未知键会被抹掉。
//! 窗口位置/尺寸由 tauri-plugin-window-state 按 label 自动持久化，无需在此处理。

use serde_json::{json, Value};
use tauri::{AppHandle, Emitter, Manager, WebviewUrl, WebviewWindowBuilder};

use crate::settings::Settings;
use crate::tray;

const LABEL: &str = "lyrics";
const DEFAULT_WIDTH: f64 = 780.0;
const DEFAULT_HEIGHT: f64 = 150.0;

/// 读取 osdLyrics 配置对象（缺省为 {}），供 osdGetConfig 返回给页面初始化
pub fn config(app: &AppHandle) -> Value {
    app.state::<Settings>()
        .get_root("osdLyrics")
        .filter(|v| v.is_object())
        .unwrap_or_else(|| json!({}))
}

fn set_config_key(app: &AppHandle, key: &str, value: Value) {
    app.state::<Settings>().set_root_key("osdLyrics", key, value);
}

pub fn is_open(app: &AppHandle) -> bool {
    app.get_webview_window(LABEL).is_some()
}

pub fn is_locked(app: &AppHandle) -> bool {
    config(app)
        .get("locked")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

/// 启动时按持久化状态恢复窗口（在 setup 中调用）
pub fn init(app: &AppHandle) {
    let enabled = config(app)
        .get("enabled")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    if enabled {
        match open(app) {
            // 托盘此前按"未开启"状态建的菜单，恢复窗口后对齐文案
            Ok(()) => tray::rebuild(app),
            Err(e) => eprintln!("[osd] 恢复桌面歌词窗口失败: {e}"),
        }
    }
}

fn open(app: &AppHandle) -> tauri::Result<()> {
    if let Some(win) = app.get_webview_window(LABEL) {
        let _ = win.show();
        return Ok(());
    }

    let url: tauri::Url = if cfg!(debug_assertions) {
        "http://localhost:20201/osd-lyrics.html".parse().unwrap()
    } else {
        "http://127.0.0.1:27232/osd-lyrics.html".parse().unwrap()
    };

    let mut builder = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::External(url))
        .title("桌面歌词")
        .decorations(false)
        .transparent(true)
        .always_on_top(true)
        .skip_taskbar(true)
        .shadow(false)
        .resizable(true)
        .maximizable(false)
        .minimizable(false)
        // 桌面歌词不抢焦点（创建时不打断用户当前输入）
        .focused(false)
        .min_inner_size(320.0, 84.0)
        .inner_size(DEFAULT_WIDTH, DEFAULT_HEIGHT);

    // WebView2 同一 user-data-folder 只有一个浏览器进程：后创建的 WebView 若带
    // 不同启动参数，环境初始化直接失败（ERROR_INVALID_STATE），且 tauri 的
    // build() 仍返回 Ok，产生"僵尸窗口"（is_open 误判已开启、屏幕无内容）。
    // 因此这里必须与主窗口使用完全一致的参数（lib.rs 计算并 manage）。
    if let Some(args) = &app.state::<crate::BrowserArgs>().inner().0 {
        builder = builder.additional_browser_args(args);
    }
    if let Some(portable_dir) = crate::settings::portable_data_dir() {
        builder = builder.data_directory(portable_dir.join("webview2"));
    }

    // 首次打开默认停靠屏幕底部居中；此后位置由 window-state 插件恢复覆盖
    if let Ok(Some(monitor)) = app.primary_monitor() {
        let scale = monitor.scale_factor();
        let screen_w = monitor.size().width as f64 / scale;
        let screen_h = monitor.size().height as f64 / scale;
        builder = builder.position(
            (screen_w - DEFAULT_WIDTH) / 2.0,
            screen_h - DEFAULT_HEIGHT - 96.0,
        );
    }

    let win = builder.build()?;
    // 事件循环侧创建失败时 build() 仍返回 Ok（僵尸窗口）：探测一次窗口通信，
    // 失败则显式报错并清理，避免 enabled 被误持久化、托盘卡在"关闭桌面歌词"
    if let Err(e) = win.is_visible() {
        eprintln!("[osd] 歌词窗口创建异常（事件循环侧失败）: {e}");
        let _ = win.destroy();
        return Err(e);
    }
    // 恢复上次的锁定（点击穿透）状态，桌面歌词常驻低内存目标以配合主窗口后台回收
    let _ = win.set_ignore_cursor_events(is_locked(app));
    crate::set_webview_memory_low(&win, true);

    let app2 = app.clone();
    win.on_window_event(move |event| match event {
        // Alt+F4 与程序内 win.close() 都经过这里；app.exit() 不会，
        // 因此正常退出应用会保留 enabled=true，下次启动照常恢复
        tauri::WindowEvent::CloseRequested { .. } => {
            set_config_key(&app2, "enabled", Value::Bool(false));
        }
        // 窗口真正销毁后刷新托盘文案并通知主窗口同步底栏按钮状态
        tauri::WindowEvent::Destroyed => {
            tray::rebuild(&app2);
            let _ = app2.emit_to("main", "osdStateChanged", serde_json::json!([false]));
        }
        _ => {}
    });
    let _ = app.emit_to("main", "osdStateChanged", serde_json::json!([true]));
    Ok(())
}

/// 开关桌面歌词（托盘菜单与歌词窗口关闭按钮共用），并持久化 enabled
pub fn toggle(app: &AppHandle) {
    if let Some(win) = app.get_webview_window(LABEL) {
        let _ = win.close();
        set_config_key(app, "enabled", Value::Bool(false));
    } else {
        match open(app) {
            Ok(()) => set_config_key(app, "enabled", Value::Bool(true)),
            Err(e) => eprintln!("[osd] 打开桌面歌词窗口失败: {e}"),
        }
    }
    tray::rebuild(app);
}

/// 锁定 = 鼠标点击穿透。锁定后窗口不再响应任何鼠标事件，
/// 解锁的唯一入口是托盘菜单「解锁桌面歌词」。
pub fn set_locked(app: &AppHandle, locked: bool) {
    set_config_key(app, "locked", Value::Bool(locked));
    if let Some(win) = app.get_webview_window(LABEL) {
        let _ = win.set_ignore_cursor_events(locked);
        // 通知页面同步 UI（隐藏/恢复悬停控制条）
        let _ = app.emit_to(LABEL, "osd-locked", locked);
    }
    tray::rebuild(app);
}

pub fn set_font_size(app: &AppHandle, px: f64) {
    set_config_key(app, "fontSize", json!(px));
}

/// 合并写入 osdLyrics 若干键，并广播 `osd-config` 给歌词窗口即时生效
pub async fn update_config(app: &AppHandle, patch: Value) {
    let Value::Object(mut patch) = patch else {
        return;
    };
    patch.retain(|key, _| {
        matches!(
            key.as_str(),
            "fontSize"
                | "fontFamily"
                | "align"
                | "layout"
                | "strokeWidth"
                | "showTranslation"
                | "colorMode"
                | "fontColor"
                | "fontColor2"
                | "showWordProgress"
                | "locked"
                | "enabled"
        )
    });
    if patch.is_empty() {
        return;
    }
    let config_app = app.clone();
    let _ = tokio::task::spawn_blocking(move || {
        config_app
            .state::<Settings>()
            .update_root_with("osdLyrics", |current| {
                let mut config = current
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                config.extend(patch);
                Ok(Value::Object(config))
            })
    })
    .await;
    if app.get_webview_window(LABEL).is_some() {
        let _ = app.emit_to(LABEL, "osd-config", config(app));
    }
}
