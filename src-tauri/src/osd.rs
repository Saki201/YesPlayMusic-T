//! 桌面歌词窗口（Tauri 版新增，Electron 版在 Windows 无对应实现）
//!
//! 窗口：无边框、透明、置顶、不进任务栏，加载本地服务的 /osd-lyrics.html
//! （dev 与 audio-benchmark 模式随主窗口共用前端基址，默认 Vite dev server）。
//!
//! 歌词窗口订阅 osd-state 后调用 osdSync 获取完整播放状态。
//! 主窗口通过 update_player_state 同步时钟，切歌时附曲目信息，显式定位时附 seeked。
//! 歌词文本由页面自行请求同源接口并解析。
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

// 队列只影响当前会话内的可见性，绝不改变桌面歌词开关、位置或锁定设置。
#[derive(Default)]
struct QueueBounds(std::sync::Mutex<Option<[f64; 4]>>);

fn intersects_queue(
    [left, top, right, bottom]: [f64; 4],
    [x, y, w, h]: [f64; 4],
    [lx, ly, lw, lh]: [f64; 4],
) -> bool {
    0.0 <= left
        && left < right
        && right <= 1.0
        && 0.0 <= top
        && top < bottom
        && bottom <= 1.0
        && x + left * w < lx + lw
        && x + right * w > lx
        && y + top * h < ly + lh
        && y + bottom * h > ly
}

fn sync_queue_visibility(app: &AppHandle, rect: Option<[f64; 4]>) {
    let Some(lyrics) = app.get_webview_window(LABEL) else {
        return;
    };
    let overlaps = |rect| {
        let main = app.get_webview_window("main")?;
        if !main.is_visible().ok()? || main.is_minimized().ok()? {
            return None;
        }
        let p = main.inner_position().ok()?;
        let s = main.inner_size().ok()?;
        let lp = lyrics.outer_position().ok()?;
        let ls = lyrics.outer_size().ok()?;
        Some(intersects_queue(
            rect,
            [p.x.into(), p.y.into(), s.width.into(), s.height.into()],
            [lp.x.into(), lp.y.into(), ls.width.into(), ls.height.into()],
        ))
    };
    match (rect.and_then(overlaps).unwrap_or(false), lyrics.is_visible()) {
        (true, Ok(true)) => {
            let _ = lyrics.hide();
        }
        (false, Ok(false)) => {
            let _ = lyrics.show();
        }
        _ => {}
    }
}

pub fn set_queue_bounds(app: &AppHandle, rect: Option<[f64; 4]>) {
    let state = app.state::<QueueBounds>();
    *state.0.lock().unwrap() = rect;
    sync_queue_visibility(app, rect);
}

fn refresh_queue_bounds(app: &AppHandle) {
    let rect = *app.state::<QueueBounds>().0.lock().unwrap();
    if rect.is_some() {
        sync_queue_visibility(app, rect);
    }
}

#[test]
fn queue_avoids_only_overlapping_lyrics_in_physical_coordinates() {
    let rect = [0.75, 0.05, 0.99, 0.9];
    let main = [-2160.0, 0.0, 2160.0, 1260.0];
    assert!(intersects_queue(rect, main, [-800.0, 100.0, 700.0, 180.0]));
    for osd in [
        [0.0, 100.0, 700.0, 180.0],
        [-800.0, 1134.0, 700.0, 90.0],
        [-1240.0, 100.0, 700.0, 180.0],
    ] {
        assert!(!intersects_queue(rect, main, osd));
    }
}

#[cfg(target_os = "windows")]
mod taskbar_visibility {
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongW, SetWindowLongW, GWL_EXSTYLE, STYLESTRUCT, WM_NCDESTROY, WM_STYLECHANGING,
        WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
    };

    fn tool_style(style: u32) -> u32 {
        (style & !WS_EX_APPWINDOW.0) | WS_EX_TOOLWINDOW.0
    }

    unsafe extern "system" fn keep_tool_style(
        hwnd: HWND,
        msg: u32,
        wp: WPARAM,
        lp: LPARAM,
        id: usize,
        _: usize,
    ) -> LRESULT {
        if msg == WM_STYLECHANGING && wp.0 as i32 == GWL_EXSTYLE.0 {
            // Tao 在锁定/解锁歌词时会重算扩展样式，保留它更新的点击穿透等标志。
            let change = &mut *(lp.0 as *mut STYLESTRUCT);
            change.styleNew = tool_style(change.styleNew);
        } else if msg == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(hwnd, Some(keep_tool_style), id);
        }
        DefSubclassProc(hwnd, msg, wp, lp)
    }

    pub fn install(win: tauri::WebviewWindow) -> tauri::Result<()> {
        let window = win.clone();
        win.run_on_main_thread(move || {
            let Ok(raw) = window.hwnd() else { return };
            let hwnd = HWND(raw.0);
            unsafe {
                if !SetWindowSubclass(hwnd, Some(keep_tool_style), 1, 0).as_bool() {
                    eprintln!("[osd] 无法固定桌面歌词的工具窗口样式");
                }
                let style = GetWindowLongW(hwnd, GWL_EXSTYLE);
                SetWindowLongW(hwnd, GWL_EXSTYLE, tool_style(style as u32) as i32);
            }
            // 若 Explorer 在创建窗口时已注册缩略图，也一并移除。
            let _ = window.set_skip_taskbar(true);
        })
    }

    #[test]
    fn changing_click_through_preserves_tool_window() {
        use windows::core::w;
        use windows::Win32::UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
        };

        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_APPWINDOW, w!("STATIC"), None, WS_POPUP, 0, 0, 1, 1,
                None, None, None, None,
            ).unwrap();
            assert!(SetWindowSubclass(hwnd, Some(keep_tool_style), 1, 0).as_bool());
            for pass_through in [0, WS_EX_TRANSPARENT.0, 0] {
                let requested = WS_EX_APPWINDOW.0 | WS_EX_TOPMOST.0 | pass_through;
                SetWindowLongW(hwnd, GWL_EXSTYLE, requested as i32);
                let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
                assert_eq!(style & WS_EX_APPWINDOW.0, 0);
                assert_ne!(style & WS_EX_TOOLWINDOW.0, 0);
                assert_eq!(style & WS_EX_TRANSPARENT.0, pass_through);
            }
            DestroyWindow(hwnd).unwrap();
        }
    }
}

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
    app.manage(QueueBounds::default());
    if let Some(main) = app.get_webview_window("main") {
        let handle = app.clone();
        main.on_window_event(move |event| {
            if matches!(
                event,
                tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_)
            ) {
                refresh_queue_bounds(&handle);
            }
        });
    }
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

    let url = crate::osd_url(app);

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
    #[cfg(target_os = "windows")]
    taskbar_visibility::install(win.clone())?;
    // 事件循环侧创建失败时 build() 仍返回 Ok（僵尸窗口）：探测一次窗口通信，
    // 失败则显式报错并清理，避免 enabled 被误持久化、托盘卡在"关闭桌面歌词"
    if let Err(e) = win.is_visible() {
        eprintln!("[osd] 歌词窗口创建异常（事件循环侧失败）: {e}");
        let _ = win.destroy();
        return Err(e);
    }
    // 恢复上次的锁定（点击穿透）状态；严禁对桌面歌词调用 SetMemoryUsageTargetLevel(LOW)，
    // 否则在 WebView2 同环境下会连带压低主窗口缓存并触发持续 GC 卡顿
    let _ = win.set_ignore_cursor_events(is_locked(app));

    let app2 = app.clone();
    win.on_window_event(move |event| match event {
        tauri::WindowEvent::Moved(_) | tauri::WindowEvent::Resized(_) => {
            refresh_queue_bounds(&app2);
        }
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
    let rect = *app.state::<QueueBounds>().0.lock().unwrap();
    sync_queue_visibility(app, rect);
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
