//! Windows 任务栏集成：缩略图工具栏（上一首/播放暂停/下一首）+ 专辑封面缩略图
//!
//! 对照 MSDN 规范流程：
//! - setup 阶段（窗口线程）先 SetWindowSubclass 主窗口；
//! - 收到 Explorer 广播的 TaskbarButtonCreated 再挂按钮。托盘隐藏后重显、
//!   Explorer 重启都会重建任务栏按钮并重发该消息，必须每次重新
//!   ThumbBarAddButtons——旧实现只挂一次，回一趟托盘按钮就永久消失；
//! - 按钮点击以 WM_COMMAND + THBN_CLICKED 到达，主线程 eval 直调
//!   `window.yesplaymusic.player`，避免 emit 事件链路丢消息；
//! - 封面缩略图：DWM iconic bitmap——有封面时开启
//!   DWMWA_FORCE_ICONIC_REPRESENTATION / DWMWA_HAS_ICONIC_BITMAP，
//!   响应 WM_DWMSENDICONICTHUMBNAIL 提交任务栏卡片专辑封面；
//!   响应 WM_DWMSENDICONICLIVEPREVIEWBITMAP 提交 1x1 全透明无边框位图，
//!   避免 Win11 悬停任务栏缩略图时在屏幕左上角弹出封面或灰底框；
//! - 悬停缩略图（DWM 要图）后短时间内点击缩略图（WA_CLICKACTIVE）→
//!   show 主窗口并打开播放/歌词页。纯点任务栏图标不强制开播放页。

use serde_json::Value;
use tauri::AppHandle;

#[cfg(windows)]
mod win {
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Mutex, OnceLock};

    use image::{imageops, RgbaImage};
    use serde_json::Value;
    use tauri::{AppHandle, Emitter, Manager};

    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows::Win32::Graphics::Dwm::{
        DwmExtendFrameIntoClientArea, DwmInvalidateIconicBitmaps, DwmSetIconicLivePreviewBitmap,
        DwmSetIconicThumbnail, DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_DISALLOW_PEEK,
        DWMWA_FORCE_ICONIC_REPRESENTATION, DWMWA_HAS_ICONIC_BITMAP, DWMWA_SYSTEMBACKDROP_TYPE,
        DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    };
    use windows::Win32::Graphics::Gdi::{
        CreateDIBSection, DeleteObject, GetMonitorInfoW, MonitorFromWindow, ScreenToClient,
        BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, MONITORINFO,
        MONITOR_DEFAULTTONEAREST,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Controls::MARGINS;
    use windows::Win32::UI::Shell::{
        DefSubclassProc, ITaskbarList3, RemoveWindowSubclass, SetWindowSubclass, TaskbarList,
        TBPF_NOPROGRESS, TBPF_NORMAL, TBPF_PAUSED, THUMBBUTTON, THUMBBUTTONFLAGS,
        THUMBBUTTONMASK, THB_FLAGS, THB_ICON, THB_TOOLTIP, THBF_ENABLED, THBN_CLICKED,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        ChangeWindowMessageFilterEx, GetSystemMetrics, GetWindowLongW, LoadImageW,
        RegisterWindowMessageW, SetWindowLongW, SetWindowPos, GWL_STYLE, HICON, HTMAXBUTTON,
        IMAGE_ICON, LR_DEFAULTCOLOR, LR_LOADFROMFILE, MSGFLT_ALLOW, SM_CXSMICON, STYLESTRUCT,
        SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WA_CLICKACTIVE,
        WM_ACTIVATE, WM_COMMAND, WM_DWMSENDICONICLIVEPREVIEWBITMAP, WM_DWMSENDICONICTHUMBNAIL,
        WM_NCDESTROY, WM_NCHITTEST, WM_NCLBUTTONDOWN, WM_NCLBUTTONUP, WM_STYLECHANGING,
        WS_SYSMENU,
    };

    const ID_PREV: u32 = 9001;
    const ID_PLAY: u32 = 9002;
    const ID_NEXT: u32 = 9003;
    const SUBCLASS_ID: usize = 0x59504D54; // 'YPMT'
    /// 封面缓存边长（NetEase ?param= 让 CDN 直接出该尺寸；256 足够缩略图且下载更快）
    const COVER_SIDE: u32 = 256;
    /// 无封面时的纯色占位
    const PLACEHOLDER_SIDE: u32 = 256;
    /// 悬停缩略图后，在此时间内点击视为「点缩略图封面」
    const THUMB_CLICK_WINDOW_MS: u64 = 4000;
    /// 打开播放页防抖
    const OPEN_PLAYER_DEBOUNCE_MS: u64 = 800;

    struct Icons {
        prev: isize,
        play: isize,
        pause: isize,
        next: isize,
    }
    static ICONS: OnceLock<Icons> = OnceLock::new();
    /// Explorer 广播的 TaskbarButtonCreated 消息号
    static MSG_TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();

    struct State {
        /// 当前任务栏按钮生命周期内是否已挂上按钮（TaskbarButtonCreated 时复位重挂）
        added: bool,
        playing: bool,
        last_track_id: Value,
        last_title: String,
        /// 当前生效的封面 URL（去重 + 异步下载竞态判定）
        cover_url: String,
        /// 任务栏播放进度条开关与最新进度（毫秒 / 0.5% 量化步进）
        enable_progress: bool,
        progress_ms: u64,
        duration_ms: u64,
        last_progress_step: u64,
        /// 上次 SetProgressState 的状态（0=未知, 1=NOPROGRESS, 2=NORMAL, 3=PAUSED），未变时跳过冗余 COM 调用
        last_progress_state: u8,
        /// 上次提交给 explorer.exe 的 SetProgressValue (completed, total)，未变时跳过冗余跨进程 COM
        last_pushed_value: Option<(u64, u64)>,
        has_track: bool,
    }
    static STATE: Mutex<State> = Mutex::new(State {
        added: false,
        playing: false,
        last_track_id: Value::Null,
        last_title: String::new(),
        cover_url: String::new(),
        enable_progress: true,
        progress_ms: 0,
        duration_ms: 0,
        last_progress_step: u64::MAX,
        last_progress_state: 0,
        last_pushed_value: None,
        has_track: false,
    });
    // 主窗口 STA 线程本地缓存 ITaskbarList3，避免每次更新进度都跨进程 CoCreateInstance + HrInit
    thread_local! {
        static TASKBAR_LIST: RefCell<Option<ITaskbarList3>> = const { RefCell::new(None) };
    }

    fn with_taskbar_list<F: FnOnce(&ITaskbarList3)>(f: F) {
        TASKBAR_LIST.with(|cell| {
            let mut slot = cell.borrow_mut();
            if slot.is_none() {
                unsafe {
                    if let Ok(tb) =
                        CoCreateInstance::<_, ITaskbarList3>(&TaskbarList, None, CLSCTX_INPROC_SERVER)
                    {
                        if tb.HrInit().is_ok() {
                            *slot = Some(tb);
                        }
                    }
                }
            }
            let taskbar = slot.clone();
            drop(slot);
            if let Some(taskbar) = taskbar {
                f(&taskbar);
            }
        });
    }

    fn reset_taskbar_list_cache() {
        TASKBAR_LIST.with(|cell| {
            *cell.borrow_mut() = None;
        });
    }
    /// 前端回报的最大化按钮客户区物理像素矩形 (left, top, right, bottom)，供 Win11 Snap Layouts 命中测试
    static MAX_BTN_RECT: Mutex<Option<(i32, i32, i32, i32)>> = Mutex::new(None);
    /// 当前是否启用 Mica / Acrylic / Mica Alt 透明材质（启用时移除 WS_SYSMENU 防止 DWM 在半透明顶栏后重绘原生按钮）
    static BACKDROP_ACTIVE: AtomicBool = AtomicBool::new(false);
    /// 当前是否处于全屏态（全屏时关闭 Win11 圆角与 DWM 外边框，避免高分屏四周出现圆角缺口或 1-2px 亮缝）
    static FULLSCREEN_FRAME_ACTIVE: AtomicBool = AtomicBool::new(false);
    /// 解码后的封面（RGBA 方图），DWM 请求缩略图时在主线程转 HBITMAP
    static COVER: Mutex<Option<RgbaImage>> = Mutex::new(None);
    /// 最近一次 DWM 请求缩略图的时间（无锁原子量，消除 Win32 回调内锁竞争）
    static LAST_THUMB_REQUEST_MS: std::sync::atomic::AtomicU64 =
        std::sync::atomic::AtomicU64::new(0);
    static LAST_OPEN_PLAYER_MS: std::sync::atomic::AtomicU64 =
        std::sync::atomic::AtomicU64::new(0);

    fn as_hicon(v: isize) -> HICON {
        HICON(v as *mut _)
    }

    fn now_ms() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }

    fn icons_dir(app: &AppHandle) -> Option<PathBuf> {
        #[cfg(debug_assertions)]
        {
            let dev = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("icons/taskbar");
            if dev.join("prev.ico").exists() {
                return Some(dev);
            }
        }
        let candidates = [
            app.path().resource_dir().ok().map(|p| p.join("icons/taskbar")),
            std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.join("icons/taskbar"))),
        ];
        candidates
            .into_iter()
            .flatten()
            .find(|p| p.join("prev.ico").exists())
    }

    fn load_icon(path: &std::path::Path, size: i32) -> Option<HICON> {
        let wide: Vec<u16> = path
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            LoadImageW(
                None,
                PCWSTR(wide.as_ptr()),
                IMAGE_ICON,
                size,
                size,
                LR_LOADFROMFILE | LR_DEFAULTCOLOR,
            )
            .ok()
            .map(|h| HICON(h.0))
        }
    }

    fn main_hwnd(app: &AppHandle) -> Option<HWND> {
        let win = app.get_webview_window("main")?;
        win.hwnd().ok().map(|h| HWND(h.0 as *mut _))
    }

    fn make_button(id: u32, icon: HICON, tip: &str) -> THUMBBUTTON {
        let mut btn = THUMBBUTTON::default();
        btn.dwMask = THUMBBUTTONMASK(THB_ICON.0 | THB_TOOLTIP.0 | THB_FLAGS.0);
        btn.iId = id;
        btn.hIcon = icon;
        btn.dwFlags = THUMBBUTTONFLAGS(THBF_ENABLED.0);
        let tip_wide: Vec<u16> = tip.encode_utf16().chain(std::iter::once(0)).collect();
        for (i, ch) in tip_wide.iter().take(259).enumerate() {
            btn.szTip[i] = *ch;
        }
        btn
    }

    /// 直接在前端执行播放控制（比 emit 更可靠）
    fn run_player_cmd(app: &AppHandle, action: &str) {
        let js = match action {
            "play" => {
                r#"try{var p=window.yesplaymusic&&window.yesplaymusic.player;if(p)p.playOrPause()}catch(e){console.error(e)}"#
            }
            "previous" => {
                r#"try{var p=window.yesplaymusic&&window.yesplaymusic.player;if(p)p.playPrevTrack()}catch(e){console.error(e)}"#
            }
            "next" => {
                r#"try{var p=window.yesplaymusic&&window.yesplaymusic.player;if(p){if(p.isPersonalFM)p.playNextFMTrack();else p.playNextTrack()}}catch(e){console.error(e)}"#
            }
            _ => return,
        };
        crate::dispatch_after_resume(app, move |app| {
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.eval(js);
            }
        });
    }

    /// 显示主窗口并打开播放/歌词页（点击缩略图封面时）
    fn show_and_open_player(app: &AppHandle, reason: &str) {
        let now = now_ms();
        let last = LAST_OPEN_PLAYER_MS.load(Ordering::Relaxed);
        if now.saturating_sub(last) < OPEN_PLAYER_DEBOUNCE_MS {
            return;
        }
        LAST_OPEN_PLAYER_MS.store(now, Ordering::Relaxed);
        // 消费悬停标记，避免随后误触
        LAST_THUMB_REQUEST_MS.store(0, Ordering::Relaxed);
        #[cfg(debug_assertions)]
        eprintln!("[taskbar] show_and_open_player ({reason})");
        let _ = reason;
        let app2 = app.clone();
        let _ = app2.clone().run_on_main_thread(move || {
            crate::show_main_window(&app2);
            crate::dispatch_after_resume(&app2, |app| {
                if let Some(win) = app.get_webview_window("main") {
                    let _ = win.emit("openLyrics", serde_json::json!([]));
                    let _ = win.eval(
                        r#"try{var s=window.__YPM_STORE__;if(s)s.commit('setShowLyrics',true)}catch(e){console.error('[taskbar] openLyrics',e)}"#,
                    );
                }
            });
        });
    }

    /// 是否刚悬停过缩略图（DWM 要过封面图）
    fn recently_hovered_thumbnail() -> bool {
        let last = LAST_THUMB_REQUEST_MS.load(Ordering::Relaxed);
        last > 0 && now_ms().saturating_sub(last) < THUMB_CLICK_WINDOW_MS
    }

    fn mark_thumb_request() {
        LAST_THUMB_REQUEST_MS.store(now_ms(), Ordering::Relaxed);
    }

    /// setup 阶段调用（窗口线程）：注册 TaskbarButtonCreated、加载图标、子类化主窗口。
    pub fn init(app: &AppHandle) {
        let Some(hwnd) = main_hwnd(app) else {
            eprintln!("[taskbar] 主窗口未就绪，跳过任务栏集成");
            return;
        };

        let msg = unsafe { RegisterWindowMessageW(w!("TaskbarButtonCreated")) };
        let _ = MSG_TASKBAR_CREATED.set(msg);
        unsafe {
            let _ = ChangeWindowMessageFilterEx(hwnd, msg, MSGFLT_ALLOW, None);
        }

        match icons_dir(app) {
            Some(dir) => {
                let size = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16);
                let icons = (
                    load_icon(&dir.join("prev.ico"), size),
                    load_icon(&dir.join("play.ico"), size),
                    load_icon(&dir.join("pause.ico"), size),
                    load_icon(&dir.join("next.ico"), size),
                );
                if let (Some(prev), Some(play), Some(pause), Some(next)) = icons {
                    let _ = ICONS.set(Icons {
                        prev: prev.0 as isize,
                        play: play.0 as isize,
                        pause: pause.0 as isize,
                        next: next.0 as isize,
                    });
                } else {
                    eprintln!("[taskbar] 图标加载失败: {}", dir.display());
                }
            }
            None => {
                eprintln!("[taskbar] icons/taskbar 缺失，缩略图按钮不可用（封面缩略图不受影响）")
            }
        }

        let ptr = Box::into_raw(Box::new(app.clone())) as usize;
        unsafe {
            if SetWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID, ptr)
                .ok()
                .is_err()
            {
                eprintln!("[taskbar] SetWindowSubclass 失败");
                drop(Box::from_raw(ptr as *mut AppHandle));
                return;
            }
        }

        add_buttons(app);
        apply_win11_rounded_corners(hwnd);
        unsafe {
            let disallow = BOOL(1);
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_DISALLOW_PEEK,
                &disallow as *const BOOL as *const core::ffi::c_void,
                std::mem::size_of::<BOOL>() as u32,
            );
        }

        let app2 = app.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            if !STATE.lock().unwrap().added {
                eprintln!("[taskbar] 未收到 TaskbarButtonCreated，兜底补挂按钮");
                let app3 = app2.clone();
                let _ = app2.run_on_main_thread(move || add_buttons(&app3));
            }
        });
    }

    /// Win11 原生窗口圆角与边框切换（Win10 上 DwmSetWindowAttribute 静默返回错误，安全无副作用）
    fn apply_win11_rounded_corners(hwnd: HWND) {
        const DWMWCP_ROUND: u32 = 2;
        const DWMWA_COLOR_DEFAULT: u32 = 0xFFFF_FFFF;
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &DWMWCP_ROUND as *const u32 as *const core::ffi::c_void,
                std::mem::size_of::<u32>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                &DWMWA_COLOR_DEFAULT as *const u32 as *const core::ffi::c_void,
                std::mem::size_of::<u32>() as u32,
            );
        }
    }

    /// 进入/退出全屏时同步 Win11 DWM 圆角、边框与物理显示器贴边矩形（必须在主线程调用）。
    /// - 全屏：DWMWCP_DONOTROUND + DWMWA_COLOR_NONE + 去除非材质 1px 阴影底边 + 同步贴齐 rcMonitor，
    ///   消除 2K/4K 高 DPI（125%/150%）下的四角圆角缺口与四周 1-2px 边缝。
    /// - 退出全屏：恢复 Win11 圆角、默认边框与窗口阴影边距。
    pub fn set_fullscreen_frame(win: &tauri::WebviewWindow, fullscreen: bool) {
        FULLSCREEN_FRAME_ACTIVE.store(fullscreen, Ordering::Relaxed);
        let Ok(raw_hwnd) = win.hwnd() else {
            return;
        };
        let hwnd = HWND(raw_hwnd.0 as *mut _);
        const DWMWCP_DONOTROUND: u32 = 1;
        const DWMWCP_ROUND: u32 = 2;
        const DWMWA_COLOR_NONE: u32 = 0xFFFF_FFFE;
        const DWMWA_COLOR_DEFAULT: u32 = 0xFFFF_FFFF;

        let corner = if fullscreen {
            DWMWCP_DONOTROUND
        } else {
            DWMWCP_ROUND
        };
        let border = if fullscreen {
            DWMWA_COLOR_NONE
        } else {
            DWMWA_COLOR_DEFAULT
        };
        let backdrop_active = BACKDROP_ACTIVE.load(Ordering::Relaxed);
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &corner as *const u32 as *const core::ffi::c_void,
                std::mem::size_of::<u32>() as u32,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                &border as *const u32 as *const core::ffi::c_void,
                std::mem::size_of::<u32>() as u32,
            );
            if !backdrop_active {
                let margins = if fullscreen {
                    MARGINS {
                        cxLeftWidth: 0,
                        cxRightWidth: 0,
                        cyTopHeight: 0,
                        cyBottomHeight: 0,
                    }
                } else {
                    MARGINS {
                        cxLeftWidth: 0,
                        cxRightWidth: 0,
                        cyTopHeight: 0,
                        cyBottomHeight: 1,
                    }
                };
                let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
            }
            if fullscreen {
                let hmon = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
                let mut mi = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                    let rc = mi.rcMonitor;
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        rc.left,
                        rc.top,
                        rc.right - rc.left,
                        rc.bottom - rc.top,
                        SWP_NOZORDER | SWP_FRAMECHANGED,
                    );
                }
            }
        }
    }

    /// 应用 Win11 Mica / Acrylic / Mica Alt 背景材质与深浅色窗口框架同步
    pub fn apply_backdrop(app: &AppHandle, mode: &str, dark: bool) {
        let mode = mode.to_string();
        let app2 = app.clone();
        let _ = app.run_on_main_thread(move || {
            let Some(win) = app2.get_webview_window("main") else {
                return;
            };
            let Some(hwnd) = main_hwnd(&app2) else {
                return;
            };
            let backdrop: u32 = match mode.as_str() {
                "mica" => 2,    // DWMSBT_MAINWINDOW
                "acrylic" => 3, // DWMSBT_TRANSIENTWINDOW
                "tabbed" => 4,  // DWMSBT_TABBEDWINDOW (Mica Alt)
                _ => 1,         // DWMSBT_NONE
            };
            let active = backdrop != 1;
            BACKDROP_ACTIVE.store(active, Ordering::Relaxed);
            let dark_flag = BOOL(dark as i32);
            let margins = if active {
                MARGINS {
                    cxLeftWidth: -1,
                    cxRightWidth: -1,
                    cyTopHeight: -1,
                    cyBottomHeight: -1,
                }
            } else if FULLSCREEN_FRAME_ACTIVE.load(Ordering::Relaxed) {
                MARGINS {
                    cxLeftWidth: 0,
                    cxRightWidth: 0,
                    cyTopHeight: 0,
                    cyBottomHeight: 0,
                }
            } else {
                MARGINS {
                    cxLeftWidth: 0,
                    cxRightWidth: 0,
                    cyTopHeight: 0,
                    cyBottomHeight: 1,
                }
            };
            unsafe {
                // Mica/Acrylic 扩展帧到客户区时，tao 保留的 WS_SYSMENU 会导致 Win11 DWM 在右上角
                // 叠画一套浅灰原生标题栏按钮；剥离 WS_SYSMENU 即可彻底消除重叠（保留圆角/贴靠/Snap Layouts）
                let cur_style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
                let new_style = if active {
                    cur_style & !WS_SYSMENU.0
                } else {
                    cur_style | WS_SYSMENU.0
                };
                if new_style != cur_style {
                    SetWindowLongW(hwnd, GWL_STYLE, new_style as i32);
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        0,
                        0,
                        0,
                        0,
                        SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                let _ = DwmExtendFrameIntoClientArea(hwnd, &margins);
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_USE_IMMERSIVE_DARK_MODE,
                    &dark_flag as *const BOOL as *const core::ffi::c_void,
                    std::mem::size_of::<BOOL>() as u32,
                );
                let _ = DwmSetWindowAttribute(
                    hwnd,
                    DWMWA_SYSTEMBACKDROP_TYPE,
                    &backdrop as *const u32 as *const core::ffi::c_void,
                    std::mem::size_of::<u32>() as u32,
                );
            }
            if active {
                let _ = win.set_background_color(Some(tauri::window::Color(0, 0, 0, 0)));
            } else if dark {
                let _ = win.set_background_color(Some(tauri::window::Color(34, 34, 34, 255)));
            } else {
                let _ = win.set_background_color(Some(tauri::window::Color(255, 255, 255, 255)));
            }
        });
    }

    pub fn set_max_button_rect(x: i32, y: i32, w: i32, h: i32) {
        let mut rect = MAX_BTN_RECT.lock().unwrap();
        if w > 0 && h > 0 {
            *rect = Some((x, y, x + w, y + h));
        } else {
            *rect = None;
        }
    }

    pub fn set_progress_enabled(app: &AppHandle, enabled: bool) {
        {
            let mut st = STATE.lock().unwrap();
            st.enable_progress = enabled;
            st.last_progress_step = u64::MAX;
            st.last_progress_state = 0;
            st.last_pushed_value = None;
        }
        let app2 = app.clone();
        let _ = app.run_on_main_thread(move || refresh_progress_bar(&app2));
    }

    fn refresh_progress_bar(app: &AppHandle) {
        let Some(win) = app.get_webview_window("main") else {
            return;
        };
        if !win.is_visible().unwrap_or(false) {
            let mut st = STATE.lock().unwrap();
            st.last_progress_state = 0;
            st.last_pushed_value = None;
            return;
        }
        let Ok(hwnd) = win.hwnd() else { return };
        let hwnd = HWND(hwnd.0);
        let (enabled, has_track, playing, completed_ms, duration_ms, need_state, need_value) = {
            let mut st = STATE.lock().unwrap();
            let desired: u8 = if !st.enable_progress || !st.has_track || st.duration_ms == 0 {
                1
            } else if st.playing {
                2
            } else {
                3
            };
            let need_state = st.last_progress_state != desired;
            st.last_progress_state = desired;
            let completed_ms = st.progress_ms.min(st.duration_ms);
            let need_value = if desired == 1 {
                st.last_pushed_value = None;
                false
            } else {
                let target = Some((completed_ms, st.duration_ms));
                let changed = st.last_pushed_value != target;
                st.last_pushed_value = target;
                changed
            };
            (
                st.enable_progress,
                st.has_track,
                st.playing,
                completed_ms,
                st.duration_ms,
                need_state,
                need_value,
            )
        };
        if !need_state && !need_value {
            return;
        }
        with_taskbar_list(|taskbar| unsafe {
            if !enabled || !has_track || duration_ms == 0 {
                if need_state {
                    let _ = taskbar.SetProgressState(hwnd, TBPF_NOPROGRESS);
                }
            } else {
                if need_state {
                    let flag = if playing { TBPF_NORMAL } else { TBPF_PAUSED };
                    let _ = taskbar.SetProgressState(hwnd, flag);
                }
                if need_value {
                    let _ = taskbar.SetProgressValue(hwnd, completed_ms, duration_ms);
                }
            }
        });
    }

    fn add_buttons(app: &AppHandle) {
        let Some(hwnd) = main_hwnd(app) else { return };
        let Some(icons) = ICONS.get() else { return };
        let playing = STATE.lock().unwrap().playing;
        let (play_icon, play_tip) = if playing {
            (icons.pause, "暂停")
        } else {
            (icons.play, "播放")
        };
        with_taskbar_list(|taskbar| unsafe {
            let buttons = [
                make_button(ID_PREV, as_hicon(icons.prev), "上一首"),
                make_button(ID_PLAY, as_hicon(play_icon), play_tip),
                make_button(ID_NEXT, as_hicon(icons.next), "下一首"),
            ];
            match taskbar.ThumbBarAddButtons(hwnd, &buttons) {
                Ok(()) => {
                    STATE.lock().unwrap().added = true;
                    eprintln!("[taskbar] thumbbar 挂载完成");
                }
                Err(e) => eprintln!("[taskbar] ThumbBarAddButtons: {e}"),
            }
        });
    }

    unsafe extern "system" fn subclass_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        _id: usize,
        ref_data: usize,
    ) -> LRESULT {
        // 必须在 WM_NCDESTROY（而非 WM_DESTROY）解除子类化并释放 ref_data，
        // 避免 WM_DESTROY 之后到达的收尾消息解引用已释放的 AppHandle（UAF）。
        if msg == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(hwnd, Some(subclass_proc), SUBCLASS_ID);
            if ref_data != 0 {
                drop(Box::from_raw(ref_data as *mut AppHandle));
            }
            return DefSubclassProc(hwnd, msg, wparam, lparam);
        }
        if ref_data != 0 {
            let app = &*(ref_data as *const AppHandle);

            if MSG_TASKBAR_CREATED.get() == Some(&msg) {
                eprintln!("[taskbar] TaskbarButtonCreated → 挂缩略图按钮");
                reset_taskbar_list_cache();
                {
                    let mut st = STATE.lock().unwrap_or_else(|e| e.into_inner());
                    st.last_progress_state = 0;
                    st.last_pushed_value = None;
                }
                add_buttons(app);
                refresh_progress_bar(app);
            }

            match msg {
                // 防止 tao 在最大化/还原更新窗口样式时把 WS_SYSMENU 加回来导致幽灵按钮重现
                WM_STYLECHANGING
                    if (wparam.0 as i32) == GWL_STYLE.0
                        && BACKDROP_ACTIVE.load(Ordering::Relaxed)
                        && lparam.0 != 0 =>
                {
                    let ss = &mut *(lparam.0 as *mut STYLESTRUCT);
                    ss.styleNew &= !WS_SYSMENU.0;
                }
                // Win11 Snap Layouts：悬停自绘最大化按钮时返回 HTMAXBUTTON 弹出系统贴靠菜单
                WM_NCHITTEST => {
                    if let Some((l, t, r, b)) = *MAX_BTN_RECT
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                    {
                        let sx = (lparam.0 & 0xffff) as i16 as i32;
                        let sy = ((lparam.0 >> 16) & 0xffff) as i16 as i32;
                        let mut pt = POINT { x: sx, y: sy };
                        if ScreenToClient(hwnd, &mut pt).as_bool()
                            && pt.x >= l
                            && pt.x <= r
                            && pt.y >= t
                            && pt.y <= b
                        {
                            return LRESULT(HTMAXBUTTON as isize);
                        }
                    }
                }
                WM_NCLBUTTONDOWN if (wparam.0 as u32) == HTMAXBUTTON => {
                    return LRESULT(0);
                }
                WM_NCLBUTTONUP if (wparam.0 as u32) == HTMAXBUTTON => {
                    if let Some(win) = app.get_webview_window("main") {
                        let maximized = win.is_maximized().unwrap_or(false);
                        if maximized {
                            let _ = win.unmaximize();
                        } else {
                            let _ = win.maximize();
                        }
                        crate::emit_maximized(&win, !maximized);
                    }
                    return LRESULT(0);
                }
                WM_COMMAND => {
                    let wp = wparam.0 as u32;
                    let id = wp & 0xffff;
                    let notify = (wp >> 16) & 0xffff;
                    if matches!(id, ID_PREV | ID_PLAY | ID_NEXT)
                        && (notify == THBN_CLICKED || notify == 0)
                    {
                        let action = match id {
                            ID_PREV => "previous",
                            ID_PLAY => "play",
                            _ => "next",
                        };
                        eprintln!("[taskbar] WM_COMMAND id={id} notify={notify:#x} -> {action}");
                        run_player_cmd(app, action);
                        return LRESULT(0);
                    }
                }
                // 点击缩略图封面：先悬停（DWM 要图）再点，才打开播放页
                WM_ACTIVATE => {
                    let active = (wparam.0 as u32) & 0xffff;
                    if active == WA_CLICKACTIVE as u32 && recently_hovered_thumbnail() {
                        show_and_open_player(app, "thumbnail-click");
                    }
                }
                // 任务栏小缩略图：提交专辑封面（不打开窗口）
                WM_DWMSENDICONICTHUMBNAIL => {
                    mark_thumb_request();
                    let lp = lparam.0 as usize;
                    let maxw = (((lp >> 16) & 0xffff) as u32).max(16);
                    let maxh = ((lp & 0xffff) as u32).max(16);
                    if send_cover_thumbnail(hwnd, maxw, maxh) {
                        return LRESULT(0);
                    }
                }
                // 悬停任务栏缩略图触发 Live Preview（Peek）时提交 1x1 全透明无边框位图：
                // Win11 即使设置 DWMWA_DISALLOW_PEEK 仍会派发该消息；若交封面会把方图贴在屏幕左上角 (0,0)，
                // 若忽略不回应则会画出灰色空框；提交 1x1 全透明 DIB 可彻底消除左上角封面且不影响任务栏卡片封面。
                WM_DWMSENDICONICLIVEPREVIEWBITMAP => {
                    mark_thumb_request();
                    let _ = send_transparent_live_preview(hwnd);
                    return LRESULT(0);
                }
                _ => {}
            }
        }
        DefSubclassProc(hwnd, msg, wparam, lparam)
    }

    fn refresh_play_button(app: &AppHandle) {
        let Some(icons) = ICONS.get() else { return };
        let Some(hwnd) = main_hwnd(app) else { return };
        let (added, playing) = {
            let st = STATE.lock().unwrap();
            (st.added, st.playing)
        };
        if !added {
            return;
        }
        let (icon, tip) = if playing {
            (icons.pause, "暂停")
        } else {
            (icons.play, "播放")
        };
        let btn = make_button(ID_PLAY, as_hicon(icon), tip);
        with_taskbar_list(|taskbar| unsafe {
            let _ = taskbar.ThumbBarUpdateButtons(hwnd, &[btn]);
        });
    }

    pub fn refresh_visible_progress(app: &AppHandle) {
        refresh_progress_bar(app);
    }

    pub fn update_track(app: &AppHandle, state: &Value, metadata_changed: bool) {
        let playing = state
            .get("playing")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let track = state.get("currentTrack").unwrap_or(&Value::Null);
        let track_id = track.get("id").unwrap_or(&Value::Null);
        let name = track
            .get("name")
            .and_then(Value::as_str)
            .filter(|name| !name.is_empty());
        let progress_sec = state
            .get("progress")
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
            .max(0.0);
        let progress_ms = (progress_sec * 1000.0) as u64;
        let duration_ms = track.get("dt").and_then(Value::as_u64).unwrap_or(0);
        let has_track = name.is_some();

        let (playing_changed, title_changed, cover_changed, progress_changed) = {
            let mut st = STATE.lock().unwrap();
            let playing_changed = st.playing != playing;
            let mut title_changed = None;
            let mut cover_changed = false;
            if metadata_changed || &st.last_track_id != track_id || st.last_title.is_empty() {
                st.last_track_id = track_id.clone();
                let artists = track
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
                let title = match name {
                    None => "YesPlayMusic-T".to_string(),
                    Some(name) if artists.is_empty() => format!("{name} - YesPlayMusic-T"),
                    Some(name) => format!("{name} - {artists} - YesPlayMusic-T"),
                };
                if st.last_title != title {
                    st.last_title = title.clone();
                    title_changed = Some(title);
                }
                let cover = cover_url_from(track).unwrap_or_default();
                if st.cover_url != cover {
                    cover_changed = true;
                    *COVER.lock().unwrap() = cover.is_empty().then(placeholder_cover);
                    st.cover_url = cover;
                }
            }

            let step = if duration_ms > 0 {
                progress_ms.min(duration_ms).saturating_mul(200) / duration_ms
            } else {
                u64::MAX
            };
            let progress_changed = st.enable_progress
                && (playing_changed
                    || st.has_track != has_track
                    || st.duration_ms != duration_ms
                    || st.last_progress_step != step);
            st.playing = playing;
            st.has_track = has_track;
            st.duration_ms = duration_ms;
            st.progress_ms = progress_ms;
            if progress_changed {
                st.last_progress_step = step;
            }
            (
                playing_changed,
                title_changed,
                cover_changed,
                progress_changed,
            )
        };

        if playing_changed {
            let app2 = app.clone();
            let _ = app.run_on_main_thread(move || refresh_play_button(&app2));
        }
        if progress_changed {
            let app2 = app.clone();
            let _ = app.run_on_main_thread(move || refresh_progress_bar(&app2));
        }
        if let Some(title) = title_changed {
            if let Some(win) = app.get_webview_window("main") {
                let _ = win.set_title(&title);
            }
        }
        if cover_changed {
            invalidate_cover(app);
        }
    }

    fn placeholder_cover() -> RgbaImage {
        RgbaImage::from_pixel(
            PLACEHOLDER_SIDE,
            PLACEHOLDER_SIDE,
            image::Rgba([0x22, 0x22, 0x28, 0xff]),
        )
    }

    pub(super) fn cover_url_from(track: &Value) -> Option<String> {
        let pic = ["al", "album"]
            .into_iter()
            .filter_map(|key| track.get(key)?.get("picUrl")?.as_str())
            .find(|pic| !pic.is_empty())
            .or_else(|| {
                track.get("al")?.get("pic_str")?.as_str().filter(|pic| {
                    pic.starts_with("http://") || pic.starts_with("https://") || pic.starts_with('/')
                })
            })?;
        Some(normalize_cover_url(pic))
    }

    pub(super) fn normalize_cover_url(pic: &str) -> String {
        if pic.starts_with('/') {
            return pic.to_string();
        }
        let base = pic.split('?').next().unwrap_or(pic);
        let base = base
            .strip_prefix("http://")
            .map(|rest| format!("https://{rest}"))
            .unwrap_or_else(|| base.to_string());
        format!("{base}?param={COVER_SIDE}y{COVER_SIDE}")
    }

    /// 前端推送的封面位图
    pub fn set_cover_bytes(app: &AppHandle, url: &str, bytes: &[u8]) -> bool {
        let url = normalize_cover_url(url);
        if STATE.lock().unwrap().cover_url != url {
            return false;
        }
        let img = match image::load_from_memory(bytes) {
            Ok(i) => i,
            Err(e) => {
                eprintln!("[taskbar] 封面解码失败: {e}");
                return false;
            }
        };
        let rgba = img.to_rgba8();
        let rgba = if rgba.width() == COVER_SIDE && rgba.height() == COVER_SIDE {
            rgba
        } else {
            imageops::resize(
                &rgba,
                COVER_SIDE,
                COVER_SIDE,
                imageops::FilterType::Triangle,
            )
        };
        let (w, h) = rgba.dimensions();
        eprintln!("[taskbar] 封面就绪 {w}x{h} (from frontend)");
        {
            let state = STATE.lock().unwrap();
            if state.cover_url != url {
                return false;
            }
            *COVER.lock().unwrap() = Some(rgba);
        }
        invalidate_cover(app);
        true
    }

    fn invalidate_cover(app: &AppHandle) {
        let app2 = app.clone();
        let _ = app.run_on_main_thread(move || {
            if let Some(hwnd) = main_hwnd(&app2) {
                unsafe {
                    // set_iconic_mode 内部已调用 DwmInvalidateIconicBitmaps，避免重复触发重绘
                    set_iconic_mode(hwnd, true);
                }
            }
        });
    }

    unsafe fn set_iconic_mode(hwnd: HWND, on: bool) {
        let v = BOOL(on as i32);
        let p = &v as *const BOOL as *const core::ffi::c_void;
        let sz = std::mem::size_of::<BOOL>() as u32;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_HAS_ICONIC_BITMAP, p, sz);
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_FORCE_ICONIC_REPRESENTATION, p, sz);
        // 禁止悬停本窗口缩略图触发 Peek 大图（不设 DWMWA_EXCLUDED_FROM_PEEK，避免干扰“显示桌面”）
        let disallow = BOOL(1);
        let pd = &disallow as *const BOOL as *const core::ffi::c_void;
        let _ = DwmSetWindowAttribute(hwnd, DWMWA_DISALLOW_PEEK, pd, sz);
        let _ = DwmInvalidateIconicBitmaps(hwnd);
    }

    fn fit_cover(img: &RgbaImage, maxw: u32, maxh: u32) -> RgbaImage {
        let maxw = maxw.max(16);
        let maxh = maxh.max(16);
        let side = maxw.min(maxh);
        let square = if img.width() == side && img.height() == side {
            img.clone()
        } else {
            imageops::resize(img, side, side, imageops::FilterType::Triangle)
        };
        if maxw == side && maxh == side {
            return square;
        }
        let mut canvas = RgbaImage::from_pixel(maxw, maxh, image::Rgba([0, 0, 0, 0]));
        let ox = ((maxw - side) / 2) as i64;
        let oy = ((maxh - side) / 2) as i64;
        imageops::overlay(&mut canvas, &square, ox, oy);
        canvas
    }

    fn send_cover_thumbnail(hwnd: HWND, maxw: u32, maxh: u32) -> bool {
        let fitted = {
            let cover = COVER.lock().unwrap();
            // DWM 请求新缩略图时，即使新封面尚未到达也提交一张占位图。
            match cover.as_ref() {
                Some(img) => fit_cover(img, maxw, maxh),
                None => fit_cover(&placeholder_cover(), maxw, maxh),
            }
        };
        unsafe {
            let Some(hbmp) = rgba_to_hbitmap(&fitted) else {
                return false;
            };
            let r = DwmSetIconicThumbnail(hwnd, hbmp, 0);
            let _ = DeleteObject(hbmp);
            if let Err(e) = &r {
                eprintln!("[taskbar] DwmSetIconicThumbnail({maxw}x{maxh}): {e}");
            }
            r.is_ok()
        }
    }

    fn transparent_live_preview_image() -> RgbaImage {
        RgbaImage::from_pixel(1, 1, image::Rgba([0, 0, 0, 0]))
    }

    fn send_transparent_live_preview(hwnd: HWND) -> bool {
        let blank = transparent_live_preview_image();
        unsafe {
            let Some(hbmp) = rgba_to_hbitmap(&blank) else {
                return false;
            };
            // dwSITFlags = 0（不带 DWM_SIT_DISPLAYFRAME 窗口边框）+ 1x1 全透明像素 => 桌面完全不可见
            let r = DwmSetIconicLivePreviewBitmap(hwnd, hbmp, None, 0);
            let _ = DeleteObject(hbmp);
            r.is_ok()
        }
    }

    unsafe fn rgba_to_hbitmap(img: &RgbaImage) -> Option<HBITMAP> {
        let (w, h) = img.dimensions();
        if w == 0 || h == 0 {
            return None;
        }
        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
        let hbmp = CreateDIBSection(None, &bmi, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        if bits.is_null() {
            let _ = DeleteObject(hbmp);
            return None;
        }
        let dst = std::slice::from_raw_parts_mut(bits.cast::<u8>(), (w * h * 4) as usize);
        for (i, px) in img.pixels().enumerate() {
            let [r, g, b, a] = px.0;
            let o = i * 4;
            dst[o] = b;
            dst[o + 1] = g;
            dst[o + 2] = r;
            dst[o + 3] = a;
        }
        Some(hbmp)
    }

    #[cfg(test)]
    pub(super) fn test_transparent_live_preview_hbitmap() {
        let img = transparent_live_preview_image();
        assert_eq!(img.dimensions(), (1, 1));
        assert_eq!(img.get_pixel(0, 0).0, [0, 0, 0, 0]);
        unsafe {
            let hbmp = rgba_to_hbitmap(&img).expect("1x1 transparent DIB must succeed");
            let _ = DeleteObject(hbmp);
        }
    }
}

pub fn init(app: &AppHandle) {
    #[cfg(windows)]
    win::init(app);
    #[cfg(not(windows))]
    let _ = app;
}

pub fn update_track(app: &AppHandle, state: &Value, metadata_changed: bool) {
    #[cfg(windows)]
    win::update_track(app, state, metadata_changed);
    #[cfg(not(windows))]
    let _ = (app, state, metadata_changed);
}

#[cfg(windows)]
pub fn refresh_visible_progress(app: &AppHandle) {
    win::refresh_visible_progress(app);
}

pub fn apply_backdrop(app: &AppHandle, mode: &str, dark: bool) {
    #[cfg(windows)]
    win::apply_backdrop(app, mode, dark);
    #[cfg(not(windows))]
    let _ = (app, mode, dark);
}

pub fn set_max_button_rect(x: i32, y: i32, w: i32, h: i32) {
    #[cfg(windows)]
    win::set_max_button_rect(x, y, w, h);
    #[cfg(not(windows))]
    let _ = (x, y, w, h);
}

pub fn set_progress_enabled(app: &AppHandle, enabled: bool) {
    #[cfg(windows)]
    win::set_progress_enabled(app, enabled);
    #[cfg(not(windows))]
    let _ = (app, enabled);
}

pub fn set_fullscreen_frame(win: &tauri::WebviewWindow, fullscreen: bool) {
    #[cfg(windows)]
    win::set_fullscreen_frame(win, fullscreen);
    #[cfg(not(windows))]
    let _ = (win, fullscreen);
}

/// 前端推送封面像素（base64 解码后的原始图片字节）
#[tauri::command]
pub async fn set_taskbar_cover(app: AppHandle, url: String, data_base64: String) -> bool {
    #[cfg(windows)]
    {
        tokio::task::spawn_blocking(move || {
            use base64::Engine as _;
            let raw = data_base64.rsplit(',').next().unwrap_or_default();
            match base64::engine::general_purpose::STANDARD.decode(raw) {
                Ok(bytes) => win::set_cover_bytes(&app, &url, &bytes),
                Err(e) => {
                    eprintln!("[taskbar] 封面 Base64 解码失败: {e}");
                    false
                }
            }
        })
        .await
        .unwrap_or(false)
    }
    #[cfg(not(windows))]
    {
        let _ = (app, url, data_base64);
        true
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::win::{cover_url_from, normalize_cover_url, test_transparent_live_preview_hbitmap};
    use serde_json::json;

    #[test]
    fn cover_keys_use_pic_url_priority_and_accept_url_pic_str() {
        let primary = "/local/cover?id=primary";
        let alternate = "https://example.test/album.jpg";
        let fallback = "http://example.test/fallback.jpg?old=1";
        assert_eq!(
            cover_url_from(&json!({"al": {"picUrl": primary, "pic_str": fallback}, "album": {"picUrl": alternate}})),
            Some(primary.to_string())
        );
        assert_eq!(
            cover_url_from(&json!({"al": {"picUrl": "", "pic_str": fallback}, "album": {"picUrl": alternate}})),
            Some(normalize_cover_url(alternate))
        );
        for url in [fallback, "https://example.test/fallback.jpg", primary] {
            assert_eq!(
                cover_url_from(&json!({"al": {"pic_str": url}})),
                Some(normalize_cover_url(url))
            );
        }
        assert_eq!(cover_url_from(&json!({"al": {"pic_str": "12345"}})), None);
        assert_eq!(cover_url_from(&json!({"al": {"pic_str": 12345}})), None);
    }

    #[test]
    fn local_cover_keys_preserve_track_id_query() {
        let first = "/local/cover?id=first%2Ftrack";
        let second = "/local/cover?id=second";
        assert_eq!(normalize_cover_url(first), first);
        assert_eq!(normalize_cover_url(second), second);
        assert_ne!(normalize_cover_url(first), normalize_cover_url(second));
    }

    #[test]
    fn transparent_live_preview_bitmap_is_1x1_zero_alpha() {
        test_transparent_live_preview_hbitmap();
    }
}
