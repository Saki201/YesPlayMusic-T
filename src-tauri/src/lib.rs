mod discord;
mod ipc;
mod local_music;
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
use tauri::{Emitter, Manager};

/// 全部 WebView 共用的浏览器启动参数（None = wry 默认）。
/// WebView2 同一 user-data-folder 只有一个浏览器进程，后创建的 WebView
/// 参数若与首个不一致，环境初始化会失败（桌面歌词窗口复用，见 osd::open）。
pub struct BrowserArgs(pub Option<String>);

pub fn run() {
    tauri::Builder::default()
        // 单实例：再次启动时唤起已有窗口（对应 Electron requestSingleInstanceLock + second-instance）
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            if let Some(win) = app.get_webview_window("main") {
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
            let browser_args = (!proxy.is_empty()).then(|| {
                format!(
                    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --proxy-server={proxy}"
                )
            });
            if let Some(args) = &browser_args {
                builder = builder.additional_browser_args(args);
            }
            // 供后续创建的 WebView（桌面歌词）复用相同参数
            app.manage(BrowserArgs(browser_args));

            let win = builder.build()?;

            // 最大化状态变化时通知前端（Win32Titlebar 切换最大化/还原图标）
            let w = win.clone();
            win.on_window_event(move |event| match event {
                tauri::WindowEvent::Resized(_) => {
                    let _ = w.emit(
                        "isMaximized",
                        serde_json::json!([w.is_maximized().unwrap_or(false)]),
                    );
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
