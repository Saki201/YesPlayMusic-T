mod discord;
mod ipc;
mod local_music;
mod ncbl;
mod osd;
mod server;
mod settings;
mod shortcuts;
mod smtc;
mod taskbar;
mod tray;
mod unm;
mod update;

use serde_json::Value;
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::{Emitter, Manager};

/// 全部 WebView 共用的浏览器启动参数。
/// WebView2 同一 user-data-folder 只有一个浏览器进程，后创建的 WebView
/// 参数若与首个不一致，环境初始化会失败（桌面歌词窗口复用，见 osd::open）。
pub struct BrowserArgs(pub Option<String>);

/// WebView2 轻量精简参数：关闭翻译/智能筛选/投屏/自动填充/BFCache/实时字幕等播放器无关特性，
/// 合并同源渲染进程（主窗口 + 桌面歌词共用单渲染器），限制磁盘与媒体缓存体积，
/// 并通过 V8 堆软上限与省内存优化促发早回收。
const BASE_WEBVIEW_ARGS: &str = "\
--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,Translate,OptimizationHints,MediaRouter,AutofillServerCommunication,BackForwardCache,LiveCaption,msEdgeAccountConsistency \
--disable-background-networking \
--disable-component-update \
--disable-domain-reliability \
--disable-sync \
--disable-extensions \
--disable-spell-checking \
--process-per-site \
--renderer-process-limit=1 \
--disk-cache-size=33554432 \
--media-cache-size=16777216 \
--js-flags=\"--max-old-space-size=128 --optimize-for-size\"";

static FOCUS_GEN: AtomicU64 = AtomicU64::new(0);

/// 整理 Rust 宿主进程默认堆并修剪冷工作集，释放启动期/临时页的常驻私有工作集（不丢数据）。
#[cfg(target_os = "windows")]
pub fn trim_host_memory() {
    use windows::Win32::System::Memory::{GetProcessHeap, HeapCompact, HEAP_FLAGS};
    use windows::Win32::System::Threading::{GetCurrentProcess, SetProcessWorkingSetSize};

    unsafe {
        if let Ok(heap) = GetProcessHeap() {
            let _ = HeapCompact(heap, HEAP_FLAGS(0));
        }
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
    }
}

#[cfg(not(target_os = "windows"))]
pub fn trim_host_memory() {}

fn build_browser_args(proxy: &str) -> String {
    if proxy.is_empty() {
        BASE_WEBVIEW_ARGS.to_string()
    } else {
        format!("{BASE_WEBVIEW_ARGS} --proxy-server={proxy}")
    }
}

/// 允许本地同源页面静默使用系统桌面通知（供「切歌通知」调用 Windows 原生通知中心）
#[cfg(target_os = "windows")]
fn enable_local_notifications(win: &tauri::WebviewWindow) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_PERMISSION_KIND, COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS,
        COREWEBVIEW2_PERMISSION_STATE_ALLOW,
    };
    use webview2_com::PermissionRequestedEventHandler;

    let _ = win.with_webview(|wv| unsafe {
        if let Ok(core) = wv.controller().CoreWebView2() {
            let mut token: i64 = 0;
            let handler = PermissionRequestedEventHandler::create(Box::new(|_sender, args| {
                if let Some(args) = args {
                    let mut kind = COREWEBVIEW2_PERMISSION_KIND::default();
                    if args.PermissionKind(&mut kind).is_ok()
                        && kind == COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS
                    {
                        let _ = args.SetState(COREWEBVIEW2_PERMISSION_STATE_ALLOW);
                    }
                }
                Ok(())
            }));
            let _ = core.add_PermissionRequested(&handler, &mut token);
        }
    });
}

#[cfg(not(target_os = "windows"))]
fn enable_local_notifications(_win: &tauri::WebviewWindow) {}

/// 调整 WebView2 内存占用目标（LOW 会在不中断音频播放的前提下主动回收 V8/Blink/Skia/GPU 缓存）
#[cfg(target_os = "windows")]
pub fn set_webview_memory_low(win: &tauri::WebviewWindow, low: bool) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    use windows_core::Interface;

    let _ = win.with_webview(move |wv| unsafe {
        if let Ok(core) = wv.controller().CoreWebView2() {
            if let Ok(core19) = core.cast::<ICoreWebView2_19>() {
                let level = if low {
                    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
                } else {
                    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
                };
                let _ = core19.SetMemoryUsageTargetLevel(level);
            }
        }
    });
}

#[cfg(not(target_os = "windows"))]
pub fn set_webview_memory_low(_win: &tauri::WebviewWindow, _low: bool) {}

pub fn run() {
    // 限制 Tokio 异步工作线程数量：单机桌面播放器仅处理少量本地/API 异步 I/O，
    // 在 16~32 核处理器上避免默认按核心数创建几十个空转线程与对应堆桶。
    let _slim_rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(6)
        .thread_keep_alive(std::time::Duration::from_secs(15))
        .enable_all()
        .build()
        .ok();
    if let Some(rt) = &_slim_rt {
        tauri::async_runtime::set(rt.handle().clone());
    }

    tauri::Builder::default()
        // 单实例：再次启动时唤起已有窗口（对应 Electron requestSingleInstanceLock + second-instance）
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            if let Some(win) = app.get_webview_window("main") {
                set_webview_memory_low(&win, false);
                let _ = win.show();
                let _ = win.unminimize();
                let _ = win.set_focus();
            }
        }))
        // 窗口大小/位置持久化（对应 Electron 版手写的 store.set('window', bounds)）
        // 排除 FULLSCREEN 标志，避免退出全屏后下次启动还原为全屏状态
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(
                    tauri_plugin_window_state::StateFlags::all()
                        & !tauri_plugin_window_state::StateFlags::FULLSCREEN,
                )
                .build(),
        )
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .invoke_handler(tauri::generate_handler![
            ipc::ipc_send,
            ipc::update_player_state,
            ipc::log_error,
            ipc::pick_custom_background,
            ipc::clear_custom_background,
            unm::unblock_music,
            taskbar::set_taskbar_cover,
            local_music::pick_local_music_dir,
            local_music::scan_local_music,
            local_music::get_local_music,
            local_music::export_track,
        ])
        .setup(|app| {
            // 全局设置（由前端 'settings' channel 推送，对应 electron-store）
            app.manage(settings::Settings::load(app.handle()));

            // 本地服务：静态资源 + /api（网易云 API）+ /player + /local + /lastfm/callback + /audio-proxy
            // 端口绑定失败时直接中止启动，避免窗口加载到其他本地进程暴露的页面。
            if let Err(e) = server::start(app.handle().clone()) {
                eprintln!("[server] {e}");
                return Err(std::io::Error::new(std::io::ErrorKind::AddrInUse, e).into());
            }

            // 主窗口。生产环境加载本地 axum 服务（与 Electron 版加载
            // http://localhost:27232 同构，保证同源 Cookie 行为一致）
            let url: tauri::Url = if cfg!(debug_assertions) {
                "http://localhost:20201".parse().unwrap()
            } else {
                "http://127.0.0.1:27232".parse().unwrap()
            };

            let mut builder = tauri::WebviewWindowBuilder::new(
                app,
                "main",
                tauri::WebviewUrl::External(url),
            )
            .title("YesPlayMusic-T")
            .inner_size(1440.0, 840.0)
            .min_inner_size(1080.0, 720.0)
            // Windows 上隐藏系统标题栏，由前端 Win32Titlebar 组件自绘
            .decorations(false);

            // 持久化的代理设置注入 WebView2 启动参数（运行期无法切换，重启生效）
            // 启动期再过一遍白名单校验，防止外部手动改写 settings.json 注入危险参数
            let proxy = app
                .state::<settings::Settings>()
                .get_root("proxy")
                .and_then(|v| v.as_str().map(String::from))
                .and_then(|raw| ipc::sanitize_proxy_url(&raw))
                .unwrap_or_default();
            let browser_args = Some(build_browser_args(&proxy));
            if let Some(args) = &browser_args {
                builder = builder.additional_browser_args(args);
            }
            if let Some(portable_dir) = settings::portable_data_dir() {
                builder = builder.data_directory(portable_dir.join("webview2"));
            }
            // 供后续创建的 WebView（桌面歌词）复用相同参数
            app.manage(BrowserArgs(browser_args));

            let win = builder.build()?;
            enable_local_notifications(&win);

            // 最大化状态变化时通知前端（Win32Titlebar 切换最大化/还原图标）
            // 最小化或长时间失焦时切 LOW 内存目标并修剪宿主冷页，重新聚焦时立刻恢复 NORMAL
            let w = win.clone();
            win.on_window_event(move |event| match event {
                tauri::WindowEvent::Resized(_) => {
                    if w.is_minimized().unwrap_or(false) {
                        set_webview_memory_low(&w, true);
                        trim_host_memory();
                    }
                    let _ = w.emit(
                        "isMaximized",
                        serde_json::json!([w.is_maximized().unwrap_or(false)]),
                    );
                }
                tauri::WindowEvent::Focused(true) => {
                    FOCUS_GEN.fetch_add(1, Ordering::Relaxed);
                    set_webview_memory_low(&w, false);
                }
                tauri::WindowEvent::Focused(false) => {
                    let gen = FOCUS_GEN.fetch_add(1, Ordering::Relaxed) + 1;
                    let w_bg = w.clone();
                    tauri::async_runtime::spawn(async move {
                        tokio::time::sleep(std::time::Duration::from_secs(20)).await;
                        if FOCUS_GEN.load(Ordering::Relaxed) != gen {
                            return;
                        }
                        if !w_bg.is_focused().unwrap_or(true) {
                            set_webview_memory_low(&w_bg, true);
                            trim_host_memory();
                        }
                    });
                }
                tauri::WindowEvent::CloseRequested { api, .. } => {
                    // Alt+F4 / 系统关闭请求，与标题栏关闭按钮走同一逻辑
                    let app = w.app_handle();
                    if ipc::handle_close(app) {
                        api.prevent_close();
                    }
                }
                _ => {}
            });

            // 启动稳定后做一次冷工作集修剪，随后每 3 分钟温和整理一次宿主冷页
            tauri::async_runtime::spawn(async {
                tokio::time::sleep(std::time::Duration::from_secs(12)).await;
                trim_host_memory();
                let mut ticker = tokio::time::interval(std::time::Duration::from_secs(180));
                ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                ticker.tick().await;
                loop {
                    ticker.tick().await;
                    trim_host_memory();
                }
            });

            // 任务栏缩略图工具栏（上一首/播放暂停/下一首）+ 封面图标 + 进度条 + Win11 圆角/Snap Layouts
            taskbar::init(app.handle());
            let enable_tb_progress = app
                .state::<settings::Settings>()
                .get_setting("enableTaskbarProgress")
                != Some(Value::Bool(false));
            taskbar::set_progress_enabled(app.handle(), enable_tb_progress);
            let backdrop = app
                .state::<settings::Settings>()
                .get_setting_str("windowBackdrop")
                .unwrap_or_else(|| "none".to_string());
            let dark_mode = match app
                .state::<settings::Settings>()
                .get_setting_str("appearance")
                .as_deref()
            {
                Some("dark") => true,
                Some("light") => false,
                _ => win.theme().map(|t| t == tauri::Theme::Dark).unwrap_or(false),
            };
            taskbar::apply_backdrop(app.handle(), &backdrop, dark_mode);

            // Windows 原生 SMTC 媒体控制（锁屏/控制中心/多媒体键）
            smtc::init(app.handle());

            // 系统托盘（Windows 恒启用，对应 platform.js isCreateTray）
            tray::init(app.handle())?;

            // 桌面歌词窗口：按上次退出时的开关状态恢复
            osd::init(app.handle());

            // 全局快捷键（对照 background.js:424 enableGlobalShortcut !== false）
            let enable_shortcut = app
                .state::<settings::Settings>()
                .get_setting("enableGlobalShortcut")
                != Some(Value::Bool(false));
            if enable_shortcut {
                shortcuts::register_all(app.handle());
            }

            // 检查更新（GitHub Releases，对照 background.js checkForUpdates）
            update::check(app.handle());

            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::{build_browser_args, BASE_WEBVIEW_ARGS};

    #[test]
    fn browser_args_include_memory_flags_and_optional_proxy() {
        let base = build_browser_args("");
        assert_eq!(base, BASE_WEBVIEW_ARGS);
        assert!(base.contains("--process-per-site"));
        assert!(base.contains("--renderer-process-limit=1"));
        assert!(base.contains("--disk-cache-size=33554432"));
        assert!(base.contains("--media-cache-size=16777216"));
        assert!(base.contains("--max-old-space-size=128"));
        assert!(base.contains("--optimize-for-size"));

        let with_proxy = build_browser_args("http://127.0.0.1:7890");
        assert!(with_proxy.starts_with(BASE_WEBVIEW_ARGS));
        assert!(with_proxy.ends_with("--proxy-server=http://127.0.0.1:7890"));
    }
}
