#[cfg(target_os = "android")]
mod android_bridge;
mod audio;
#[cfg(desktop)]
mod discord;
mod download;
mod extensions;
mod ipc;
mod local_music;
mod lx_source;
mod lyrics;
mod ncbl;
mod net_guard;
#[cfg(desktop)]
mod osd;
mod playback;
mod server;
mod settings;
#[cfg(desktop)]
mod shortcuts;
#[cfg(desktop)]
mod smtc;
#[cfg(desktop)]
mod taskbar;
#[cfg(desktop)]
mod tray;
mod unm;
mod update;

#[cfg(desktop)]
use serde_json::Value;
#[cfg(desktop)]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(target_os = "windows")]
use std::sync::atomic::AtomicU64;
#[cfg(desktop)]
use tauri::{Emitter, Manager};
#[cfg(not(desktop))]
use tauri::Manager;

const DEFAULT_DEV_URL: &str = "http://127.0.0.1:20201";

fn use_dev_frontend() -> bool {
    cfg!(any(debug_assertions, feature = "audio-benchmark"))
}

fn resolve_frontend_base_url(dev_url: Option<&tauri::Url>, use_dev: bool) -> tauri::Url {
    if use_dev {
        dev_url
            .cloned()
            .unwrap_or_else(|| DEFAULT_DEV_URL.parse().expect("默认开发地址合法"))
    } else {
        server::LOCAL_ORIGIN.parse().expect("本地服务地址合法")
    }
}

/// 主窗口与桌面歌词窗口共用的前端基址（Windows、Android 与开发/基准构建保持一致）。
pub(crate) fn frontend_base_url(app: &tauri::AppHandle) -> tauri::Url {
    resolve_frontend_base_url(app.config().build.dev_url.as_ref(), use_dev_frontend())
}

#[cfg(any(desktop, test))]
pub(crate) fn resolve_osd_url(base_url: &tauri::Url) -> tauri::Url {
    let mut url = base_url.clone();
    url.set_path(&format!("/{}", server::OSD_HTML_PATH));
    url.set_query(None);
    url.set_fragment(None);
    url
}

#[cfg(desktop)]
pub(crate) fn osd_url(app: &tauri::AppHandle) -> tauri::Url {
    resolve_osd_url(&frontend_base_url(app))
}

/// 全部 WebView 共用的浏览器启动参数（仅桌面端）。
#[cfg(desktop)]
pub struct BrowserArgs(pub Option<String>);

#[cfg(desktop)]
const BASE_WEBVIEW_ARGS: &str = "\
--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,Translate,OptimizationHints,MediaRouter,AutofillServerCommunication,BackForwardCache,LiveCaption,msEdgeAccountConsistency \
--disable-background-networking \
--disable-component-update \
--disable-domain-reliability \
--disable-sync \
--disable-extensions \
--disable-spell-checking \
--disk-cache-size=33554432 \
--media-cache-size=16777216 \
--js-flags=\"--max-old-space-size=256\"";

#[cfg(desktop)]
static LAST_MAXIMIZED: AtomicBool = AtomicBool::new(false);
#[cfg(target_os = "windows")]
static HIDDEN_TO_TRAY: AtomicBool = AtomicBool::new(false);
#[cfg(target_os = "windows")]
static WEBVIEW_SUSPENDED: AtomicBool = AtomicBool::new(false);
#[cfg(target_os = "windows")]
static WEBVIEW_SUSPEND_PENDING: AtomicBool = AtomicBool::new(false);
#[cfg(target_os = "windows")]
static WEBVIEW_CONTROLLER_HIDDEN: AtomicBool = AtomicBool::new(false);
#[cfg(target_os = "windows")]
static MAIN_WEBVIEW_MEMORY_LOW: AtomicBool = AtomicBool::new(false);
#[cfg(target_os = "windows")]
static SUSPEND_GENERATION: AtomicU64 = AtomicU64::new(0);
#[cfg(target_os = "windows")]
static LOW_MEM_GENERATION: AtomicU64 = AtomicU64::new(0);
/// 窗口最小化或隐藏至托盘后延迟进入低内存回收的等待秒数，避开 DWM 动画与短时切屏抖动
#[cfg(target_os = "windows")]
const LOW_MEM_DELAY_SECS: u64 = 8;
#[cfg(target_os = "windows")]
type WakeAction = Box<dyn FnOnce(&tauri::AppHandle) + Send>;
#[cfg(target_os = "windows")]
static PENDING_WAKE_ACTIONS: std::sync::Mutex<Vec<WakeAction>> = std::sync::Mutex::new(Vec::new());

#[cfg(desktop)]
fn emit_maximized(win: &tauri::WebviewWindow, maximized: bool) {
    if LAST_MAXIMIZED.swap(maximized, Ordering::Relaxed) != maximized {
        let _ = win.emit("isMaximized", serde_json::json!([maximized]));
    }
}

/// 整理 Rust 宿主进程默认堆（不再调用 SetProcessWorkingSetSize 强制驱逐活跃 Axum 页，避免后台 API 请求触发硬缺页）。
#[cfg(target_os = "windows")]
pub fn trim_host_memory() {
    use windows::Win32::System::Memory::{GetProcessHeap, HeapCompact, HEAP_FLAGS};

    unsafe {
        if let Ok(heap) = GetProcessHeap() {
            let _ = HeapCompact(heap, HEAP_FLAGS(0));
        }
    }
}

#[cfg(not(target_os = "windows"))]
#[allow(dead_code)]
pub fn trim_host_memory() {}

#[cfg(desktop)]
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

#[cfg(all(desktop, not(target_os = "windows")))]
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

#[cfg(all(desktop, not(target_os = "windows")))]
pub fn set_webview_memory_low(_win: &tauri::WebviewWindow, _low: bool) {}

/// 幂等切换主窗口 WebView2 内存占用目标：状态未变化时跳过 COM 调用，避免频繁聚焦/还原卡顿
#[cfg(target_os = "windows")]
fn set_main_webview_memory_low(win: &tauri::WebviewWindow, low: bool) {
    if MAIN_WEBVIEW_MEMORY_LOW.swap(low, Ordering::Relaxed) != low {
        set_webview_memory_low(win, low);
    }
}

#[cfg(all(desktop, not(target_os = "windows")))]
fn set_main_webview_memory_low(_win: &tauri::WebviewWindow, _low: bool) {}

/// 取消尚未触发的延迟低内存回收任务（窗口还原、聚焦或从托盘显示时调用）
#[cfg(target_os = "windows")]
fn cancel_main_low_memory() {
    LOW_MEM_GENERATION.fetch_add(1, Ordering::Relaxed);
}

#[cfg(all(desktop, not(target_os = "windows")))]
fn cancel_main_low_memory() {}

/// 最小化/隐藏托盘后延迟执行低内存目标切换与宿主工作集修剪：
/// 避免在 WM_SIZE 最小化动画瞬间同步触发 V8/Skia 缓存回收、HeapCompact 堆锁与热页驱逐导致卡顿。
#[cfg(target_os = "windows")]
fn schedule_main_low_memory(app: &tauri::AppHandle) {
    let generation = LOW_MEM_GENERATION.fetch_add(1, Ordering::Relaxed) + 1;
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(LOW_MEM_DELAY_SECS)).await;
        if LOW_MEM_GENERATION.load(Ordering::Relaxed) != generation {
            return;
        }
        let main = app.clone();
        let _ = app.run_on_main_thread(move || {
            if LOW_MEM_GENERATION.load(Ordering::Relaxed) != generation {
                return;
            }
            let Some(win) = main.get_webview_window("main") else {
                return;
            };
            let still_inactive = HIDDEN_TO_TRAY.load(Ordering::Relaxed)
                || win.is_minimized().unwrap_or(false)
                || !win.is_visible().unwrap_or(true);
            if !still_inactive {
                return;
            }
            set_main_webview_memory_low(&win, true);
            tauri::async_runtime::spawn_blocking(trim_host_memory);
        });
    });
}

#[cfg(all(desktop, not(target_os = "windows")))]
fn schedule_main_low_memory(_app: &tauri::AppHandle) {}

/// 从主线程调用，确保在发送播放指令前同步恢复 WebView2。
#[cfg(target_os = "windows")]
fn resume_webview(app: &tauri::AppHandle) {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_3;
    use windows_core::Interface;

    SUSPEND_GENERATION.fetch_add(1, Ordering::Relaxed);
    let Some(win) = app.get_webview_window("main") else {
        return;
    };
    let visible = !HIDDEN_TO_TRAY.load(Ordering::Relaxed) || win.is_visible().unwrap_or(false);
    if visible {
        HIDDEN_TO_TRAY.store(false, Ordering::Relaxed);
    }
    // 仅在 WebView2 真正处于挂起或隐藏控制器态时才执行 COM 恢复，常规聚焦/还原走 O(1) 原子快路径
    let resume = WEBVIEW_SUSPENDED.load(Ordering::Relaxed);
    let restore_visible = visible && WEBVIEW_CONTROLLER_HIDDEN.load(Ordering::Relaxed);
    if resume || restore_visible {
        let main = app.clone();
        let _ = win.with_webview(move |webview| unsafe {
            let controller = webview.controller();
            if resume {
                if let Ok(core) = controller
                    .CoreWebView2()
                    .and_then(|core| core.cast::<ICoreWebView2_3>())
                {
                    if core.Resume().is_ok() {
                        WEBVIEW_SUSPENDED.store(false, Ordering::Relaxed);
                        notify_audio_resumed(&main);
                    }
                }
            }
            if restore_visible && controller.SetIsVisible(true).is_ok() {
                WEBVIEW_CONTROLLER_HIDDEN.store(false, Ordering::Relaxed);
            }
        });
        if !visible {
            schedule_tray_suspend(app);
        }
    }
}

#[cfg(all(desktop, not(target_os = "windows")))]
fn resume_webview(_app: &tauri::AppHandle) {}

#[cfg(desktop)]
fn dispatch_after_resume(
    app: &tauri::AppHandle,
    action: impl FnOnce(&tauri::AppHandle) + Send + 'static,
) {
    let main = app.clone();
    let _ = app.run_on_main_thread(move || {
        #[cfg(target_os = "windows")]
        if WEBVIEW_SUSPEND_PENDING.load(Ordering::Relaxed) {
            PENDING_WAKE_ACTIONS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(Box::new(action));
            return;
        }
        #[cfg(target_os = "windows")]
        if WEBVIEW_SUSPENDED.load(Ordering::Relaxed) {
            resume_webview(&main);
        }
        action(&main);
    });
}

#[cfg(target_os = "windows")]
fn drain_pending_wake_actions(app: &tauri::AppHandle) {
    let actions = std::mem::take(
        &mut *PENDING_WAKE_ACTIONS
            .lock()
            .unwrap_or_else(|e| e.into_inner()),
    );
    if !actions.is_empty() {
        for action in actions {
            action(app);
        }
        schedule_tray_suspend(app);
    }
}

#[cfg(target_os = "windows")]
fn notify_audio_resumed(app: &tauri::AppHandle) {
    let _ = app.emit_to(
        "main",
        "native-audio-event",
        serde_json::json!({"type": "resumed"}),
    );
}

#[cfg(target_os = "windows")]
fn can_suspend_webview(app: &tauri::AppHandle) -> bool {
    HIDDEN_TO_TRAY.load(Ordering::Relaxed)
        && !download::has_active_tasks()
        && ipc::can_suspend_playback(app)
}

#[cfg(target_os = "windows")]
fn try_suspend_webview(app: &tauri::AppHandle, generation: u64) {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2_3;
    use webview2_com::TrySuspendCompletedHandler;
    use windows_core::Interface;

    if SUSPEND_GENERATION.load(Ordering::Relaxed) != generation
        || !can_suspend_webview(app)
        || WEBVIEW_SUSPENDED.load(Ordering::Relaxed)
        || WEBVIEW_SUSPEND_PENDING.load(Ordering::Relaxed)
    {
        return;
    }
    let Some(win) = app.get_webview_window("main") else {
        return;
    };
    if !matches!(win.is_visible(), Ok(false)) {
        return;
    }
    let main = app.clone();
    let window = win.clone();
    let _ = win.with_webview(move |webview| unsafe {
        let controller = webview.controller();
        let Ok(core) = controller
            .CoreWebView2()
            .and_then(|core| core.cast::<ICoreWebView2_3>())
        else {
            return;
        };
        if controller.SetIsVisible(false).is_err() {
            return;
        }
        WEBVIEW_CONTROLLER_HIDDEN.store(true, Ordering::Relaxed);
        let on_complete = TrySuspendCompletedHandler::create(Box::new({
            let core = core.clone();
            let controller = controller.clone();
            let main = main.clone();
            let window = window.clone();
            move |result, suspended| {
                let visible = !HIDDEN_TO_TRAY.load(Ordering::Relaxed)
                    || window.is_visible().unwrap_or(false);
                let needs_wake = visible
                    || SUSPEND_GENERATION.load(Ordering::Relaxed) != generation
                    || !can_suspend_webview(&main)
                    || !PENDING_WAKE_ACTIONS.lock().unwrap().is_empty();
                let mut suspended = result.is_ok() && suspended;
                if needs_wake {
                    if core.Resume().is_ok() {
                        if suspended {
                            notify_audio_resumed(&main);
                        }
                        suspended = false;
                    }
                    if visible && controller.SetIsVisible(true).is_ok() {
                        WEBVIEW_CONTROLLER_HIDDEN.store(false, Ordering::Relaxed);
                    }
                }
                WEBVIEW_SUSPENDED.store(suspended, Ordering::Relaxed);
                WEBVIEW_SUSPEND_PENDING.store(false, Ordering::Relaxed);
                drain_pending_wake_actions(&main);
                Ok(())
            }
        }));
        WEBVIEW_SUSPEND_PENDING.store(true, Ordering::Relaxed);
        if core.TrySuspend(&on_complete).is_err() {
            if (!HIDDEN_TO_TRAY.load(Ordering::Relaxed) || window.is_visible().unwrap_or(false))
                && controller.SetIsVisible(true).is_ok()
            {
                WEBVIEW_CONTROLLER_HIDDEN.store(false, Ordering::Relaxed);
            }
            WEBVIEW_SUSPENDED.store(false, Ordering::Relaxed);
            WEBVIEW_SUSPEND_PENDING.store(false, Ordering::Relaxed);
            drain_pending_wake_actions(&main);
        }
    });
}

#[cfg(target_os = "windows")]
fn schedule_tray_suspend(app: &tauri::AppHandle) {
    if !HIDDEN_TO_TRAY.load(Ordering::Relaxed) {
        return;
    }
    let generation = SUSPEND_GENERATION.fetch_add(1, Ordering::Relaxed) + 1;
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_secs(20)).await;
        let main = app.clone();
        let _ = app.run_on_main_thread(move || try_suspend_webview(&main, generation));
    });
}

#[cfg(desktop)]
fn show_main_window(app: &tauri::AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        cancel_main_low_memory();
        #[cfg(target_os = "windows")]
        HIDDEN_TO_TRAY.store(false, Ordering::Relaxed);
        let _ = win.show();
        resume_webview(app);
        set_main_webview_memory_low(&win, false);
        let _ = win.unminimize();
        let _ = win.set_focus();
    }
}

#[cfg(desktop)]
fn hide_main_window(app: &tauri::AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        if win.hide().is_ok() {
            #[cfg(target_os = "windows")]
            HIDDEN_TO_TRAY.store(true, Ordering::Relaxed);
            schedule_main_low_memory(app);
            #[cfg(target_os = "windows")]
            schedule_tray_suspend(app);
        }
    }
}

#[cfg(not(desktop))]
#[tauri::command]
async fn set_taskbar_cover(url: String, data_base64: String) -> bool {
    let _ = (url, data_base64);
    true
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    #[cfg(all(windows, feature = "audio-benchmark"))]
    let run_at = std::time::Instant::now();
    // 合理配置 Tokio 线程数：2 个工作线程处理本地异步 I/O，16 个阻塞线程避免下载写标签/封面解码/曲库扫描互锁饥饿
    let _slim_rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .max_blocking_threads(16)
        .thread_keep_alive(std::time::Duration::from_secs(15))
        .enable_all()
        .build()
        .ok();
    if let Some(rt) = &_slim_rt {
        tauri::async_runtime::set(rt.handle().clone());
    }

    let mut builder = tauri::Builder::default();

    #[cfg(desktop)]
    {
        builder = builder
            // 单实例：再次启动时唤起已有窗口
            .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
                show_main_window(app);
            }))
            // 窗口大小/位置持久化（排除 FULLSCREEN 标志，避免退出全屏后下次启动还原为全屏状态）
            .plugin(
                tauri_plugin_window_state::Builder::default()
                    .with_state_flags(
                        tauri_plugin_window_state::StateFlags::all()
                            & !tauri_plugin_window_state::StateFlags::FULLSCREEN,
                    )
                    .build(),
            )
            .plugin(tauri_plugin_global_shortcut::Builder::new().build())
            .plugin(tauri_plugin_autostart::init(
                tauri_plugin_autostart::MacosLauncher::LaunchAgent,
                None,
            ));
    }

    builder = builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init());

    #[cfg(desktop)]
    use taskbar::set_taskbar_cover;

    builder = builder.invoke_handler(tauri::generate_handler![
        ipc::ipc_send,
        ipc::update_player_state,
        ipc::log_error,
        ipc::pick_custom_background,
        ipc::clear_custom_background,
        unm::unblock_music,
        set_taskbar_cover,
        local_music::pick_local_music_dir,
        local_music::scan_local_music,
        local_music::get_local_music,
        local_music::get_local_tracks,
        lx_source::lx_get_state,
        lx_source::lx_import_file,
        lx_source::lx_import_url,
        lx_source::lx_import_text,
        lx_source::lx_select_script,
        lx_source::lx_set_enabled,
        lx_source::lx_reload_active,
        lx_source::lx_delete_script,
        lx_source::lx_clear_logs,
        lx_source::lx_resolve_music_url,
        lx_source::lx_test_resolve,
        download::download_get_state,
        download::download_update_config,
        download::download_pick_dir,
        download::download_enqueue,
        download::download_pause_task,
        download::download_resume_task,
        download::download_cancel_task,
        download::download_remove_task,
        download::download_pause_all,
        download::download_resume_all,
        download::download_retry_failed,
        download::download_clear_completed,
        download::download_open_folder,
        download::download_confirm_android_publish,
        download::download_replay_android_publishes,
        playback::playback_open,
        playback::playback_refresh,
        playback::playback_reset,
        playback::playback_save,
        playback::playback_claim_writer,
        playback::playback_resolve,
        playback::cache::playback_cache,
        playback::cache::playback_cache_verify,
        extensions::ext_get_state,
        extensions::ext_read_theme_assets,
        extensions::ext_pick_and_preview,
        extensions::ext_install_package,
        extensions::ext_set_enabled,
        extensions::ext_update_permissions,
        extensions::ext_select_slot,
        extensions::ext_set_safe_mode,
        extensions::ext_set_scripts_enabled,
        extensions::ext_runtime_dispatch,
        extensions::ext_runtime_stop,
        extensions::ext_runtime_stats,
        extensions::ext_mark_healthy,
        extensions::ext_restore_defaults,
        extensions::ext_uninstall_package,
        extensions::ext_set_config,
        audio::audio_get_capabilities,
        audio::audio_list_devices,
        audio::audio_get_signal_chain,
        audio::audio_preopen,
        audio::audio_cancel_preopen,
        audio::audio_prepare,
        audio::audio_cancel_prepare,
        audio::audio_start,
        audio::audio_schedule_transition,
        audio::audio_cancel_transition,
        audio::audio_pause,
        audio::audio_seek,
        audio::audio_set_range_loop,
        audio::audio_set_gain,
        audio::audio_configure_dsp,
        audio::audio_select_device,
        audio::audio_read_clock,
        audio::audio_read_spectrum,
        audio::audio_dispose,
    ]);

    builder
        .setup(move |app| {
            #[cfg(all(windows, feature = "audio-benchmark"))]
            let setup_at = std::time::Instant::now();
            // 全局设置（由前端 'settings' channel 推送，对应 electron-store）
            app.manage(settings::Settings::load(app.handle()));
            playback::init(app.handle());
            extensions::init(app.handle());
            audio::init(app.handle());

            // 本地服务：静态资源 + /api（网易云 API）+ /player + /local + /lastfm/callback + /audio-proxy
            if let Err(e) = server::start(app.handle().clone()) {
                eprintln!("[server] {e}");
                return Err(std::io::Error::new(std::io::ErrorKind::AddrInUse, e).into());
            }

            // 启动 LX 自定义音源 QuickJS 沙箱与多线程批量下载队列调度器
            lx_source::init(app.handle());
            download::init(app.handle());

            let url = frontend_base_url(app.handle());

            #[cfg(desktop)]
            {
                let mut win_builder = tauri::WebviewWindowBuilder::new(
                    app,
                    "main",
                    tauri::WebviewUrl::External(url.clone()),
                )
                .title("YesPlayMusic-T")
                .inner_size(1440.0, 840.0)
                .min_inner_size(1080.0, 720.0)
                // Windows 上隐藏系统标题栏，由前端 Win32Titlebar 组件自绘
                .decorations(false);

                let proxy = app
                    .state::<settings::Settings>()
                    .get_root("proxy")
                    .and_then(|v| v.as_str().map(String::from))
                    .and_then(|raw| net_guard::sanitize_proxy_url(&raw))
                    .unwrap_or_default();
                let browser_args = Some(build_browser_args(&proxy));
                if let Some(args) = &browser_args {
                    win_builder = win_builder.additional_browser_args(args);
                }
                if let Some(portable_dir) = settings::portable_data_dir() {
                    win_builder = win_builder.data_directory(portable_dir.join("webview2"));
                }
                app.manage(BrowserArgs(browser_args));

                #[cfg(windows)]
                {
                    let script = include_str!("audio/webview.js")
                        .replace("__YPM_ORIGIN__", &url.origin().ascii_serialization())
                        .replace("__YPM_KEY__", app.invoke_key());
                    win_builder = win_builder.initialization_script(script);
                }
                #[cfg(all(windows, feature = "audio-benchmark"))]
                let build_at = std::time::Instant::now();
                let win = win_builder.build()?;
                #[cfg(all(windows, feature = "audio-benchmark"))]
                app.manage(StartupTimes {
                    run_to_setup_us: (setup_at - run_at).as_micros() as u64,
                    setup_to_build_us: (build_at - setup_at).as_micros() as u64,
                    webview_build_us: build_at.elapsed().as_micros() as u64,
                });
                enable_local_notifications(&win);

                let w = win.clone();
                let minimized = AtomicBool::new(false);
                win.on_window_event(move |event| match event {
                    tauri::WindowEvent::Resized(_) => {
                        let is_minimized = w.is_minimized().unwrap_or(false);
                        if minimized.swap(is_minimized, Ordering::Relaxed) != is_minimized {
                            if is_minimized {
                                schedule_main_low_memory(w.app_handle());
                            } else {
                                cancel_main_low_memory();
                                set_main_webview_memory_low(&w, false);
                            }
                        }
                        // 最小化态下 IsZoomed 返回 false，跳过 emit_maximized 避免最大化窗口最小化时误发状态翻转 IPC
                        if !is_minimized {
                            if let Ok(maximized) = w.is_maximized() {
                                emit_maximized(&w, maximized);
                            }
                        }
                    }
                    tauri::WindowEvent::Focused(true) => {
                        cancel_main_low_memory();
                        resume_webview(w.app_handle());
                        set_main_webview_memory_low(&w, false);
                        #[cfg(target_os = "windows")]
                        taskbar::refresh_visible_progress(w.app_handle());
                    }
                    tauri::WindowEvent::CloseRequested { api, .. } => {
                        let app = w.app_handle();
                        if ipc::handle_close(app) {
                            api.prevent_close();
                        }
                    }
                    _ => {}
                });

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

                smtc::init(app.handle());
                tray::init(app.handle())?;
                osd::init(app.handle());

                let enable_shortcut = app
                    .state::<settings::Settings>()
                    .get_setting("enableGlobalShortcut")
                    != Some(Value::Bool(false));
                if enable_shortcut {
                    shortcuts::register_all(app.handle());
                }
            }

            #[cfg(not(desktop))]
            {
                let _win = tauri::WebviewWindowBuilder::new(
                    app,
                    "main",
                    tauri::WebviewUrl::External(url),
                )
                .build()?;
            }

            update::check(app.handle());

            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while running tauri application")
        .run(|app, event| {
            if let tauri::RunEvent::Exit = event {
                download::flush_on_exit_best_effort();
                app.state::<settings::Settings>().flush_sync();
            }
        });
}

#[cfg(all(windows, feature = "audio-benchmark"))]
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct StartupTimes {
    run_to_setup_us: u64,
    setup_to_build_us: u64,
    webview_build_us: u64,
}

#[cfg(all(test, desktop))]
mod tests {
    use super::{build_browser_args, BASE_WEBVIEW_ARGS};

    #[test]
    fn frontend_and_osd_urls_share_origin_and_match_tauri_config() {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let conf_dev = conf["build"]["devUrl"].as_str().unwrap();
        let conf_dist = conf["build"]["frontendDist"].as_str().unwrap();
        assert_eq!(conf_dev, super::DEFAULT_DEV_URL);
        assert_eq!(conf_dist, super::server::LOCAL_ORIGIN);
        assert_eq!(
            super::use_dev_frontend(),
            cfg!(any(debug_assertions, feature = "audio-benchmark"))
        );

        let parsed_dev = tauri::Url::parse(conf_dev).unwrap();
        let dev_base = super::resolve_frontend_base_url(Some(&parsed_dev), true);
        let fallback_dev_base = super::resolve_frontend_base_url(None, true);
        assert_eq!(dev_base, fallback_dev_base);
        assert_eq!(dev_base.as_str(), "http://127.0.0.1:20201/");
        let dev_osd = super::resolve_osd_url(&dev_base);
        assert_eq!(dev_osd.as_str(), "http://127.0.0.1:20201/osd-lyrics.html");
        assert_eq!(dev_osd.origin(), dev_base.origin());

        let custom_dev = tauri::Url::parse("http://localhost:20202/sub/path?open=1#hash").unwrap();
        let custom_base = super::resolve_frontend_base_url(Some(&custom_dev), true);
        let custom_osd = super::resolve_osd_url(&custom_base);
        assert_eq!(custom_osd.as_str(), "http://localhost:20202/osd-lyrics.html");
        assert_eq!(custom_osd.origin(), custom_base.origin());

        let prod_base = super::resolve_frontend_base_url(Some(&parsed_dev), false);
        assert_eq!(prod_base.as_str(), "http://127.0.0.1:27232/");
        let prod_osd = super::resolve_osd_url(&prod_base);
        assert_eq!(prod_osd.as_str(), "http://127.0.0.1:27232/osd-lyrics.html");
        assert_eq!(prod_osd.origin(), prod_base.origin());

        let capability: serde_json::Value =
            serde_json::from_str(include_str!("../capabilities/default.json")).unwrap();
        let patterns: Vec<tauri::utils::url::UrlPattern> =
            serde_json::from_value(capability["remote"]["urls"].clone()).unwrap();
        for url in [&dev_base, &dev_osd, &prod_base, &prod_osd] {
            assert!(
                patterns.iter().any(|p| p.test(url)),
                "capability 缺少来源放行: {url}"
            );
        }
    }

    #[test]
    fn desktop_capability_preserves_loopback_origins() {
        // Tauri 为每条命令分别解析来源模式。合并端口后仍应覆盖原有的七个来源。
        let capability: serde_json::Value =
            serde_json::from_str(include_str!("../capabilities/default.json")).unwrap();
        let patterns: Vec<tauri::utils::url::UrlPattern> =
            serde_json::from_value(capability["remote"]["urls"].clone()).unwrap();
        for host in ["127.0.0.1", "localhost"] {
            for port in [20200, 20201, 20202, 20203, 20204, 27231, 27232, 27233] {
                let url = format!("http://{host}:{port}/osd-lyrics.html?open=1");
                let expected =
                    (20201..=20203).contains(&port) || (host == "127.0.0.1" && port == 27232);
                let url = tauri::Url::parse(&url).unwrap();
                assert_eq!(patterns.iter().any(|p| p.test(&url)), expected, "{url}");
            }
        }
    }

    #[test]
    fn browser_args_include_memory_flags_and_optional_proxy() {
        let base = build_browser_args("");
        assert_eq!(base, BASE_WEBVIEW_ARGS);
        assert!(!base.contains("--process-per-site"));
        assert!(!base.contains("--renderer-process-limit=1"));
        assert!(base.contains("--disk-cache-size=33554432"));
        assert!(base.contains("--media-cache-size=16777216"));
        assert!(base.contains("--max-old-space-size=256"));
        assert!(!base.contains("--optimize-for-size"));

        let with_proxy = build_browser_args("http://127.0.0.1:7890");
        assert!(with_proxy.starts_with(BASE_WEBVIEW_ARGS));
        assert!(with_proxy.ends_with("--proxy-server=http://127.0.0.1:7890"));
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn cancel_main_low_memory_advances_generation_and_delay_is_nonzero() {
        use super::{cancel_main_low_memory, LOW_MEM_DELAY_SECS, LOW_MEM_GENERATION};
        use std::sync::atomic::Ordering;

        assert!(LOW_MEM_DELAY_SECS >= 5);
        let before = LOW_MEM_GENERATION.load(Ordering::Relaxed);
        cancel_main_low_memory();
        let after = LOW_MEM_GENERATION.load(Ordering::Relaxed);
        assert!(after > before);
    }
}
