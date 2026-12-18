//! 本地 HTTP 服务（127.0.0.1:27232）
//!
//! 1:1 复刻 Electron 版 background.js 的 Express 拓扑，并按领域拆分到 `src-tauri/src/server/`：
//! - `router`        路由装配、来源/跨站安全中间件、`/player`、`/scrobble-eapi`、`/lastfm/callback`
//! - `static_assets` 内嵌静态资源（rust-embed dist）、OSD 入口隔离与缓存头策略
//! - `local_media`   `/local/*` 媒体接口及共享 Range/ETag/会话撤销文件流基元
//! - `audio_proxy`   `/audio-proxy` 流式音频代理、魔数嗅探与播放缓存协同
//! - `auth_compat`   `/api` 登录/登出响应兼容层（精确路由与零无关全缓冲）

mod audio_proxy;
mod auth_compat;
mod local_media;
mod router;
mod static_assets;

#[cfg(test)]
mod tests;

use serde_json::Value;
use std::{
    net::ToSocketAddrs,
    sync::{Mutex, OnceLock},
};
use tauri::AppHandle;

const SERVER_ADDR: &str = "127.0.0.1:27232";
pub(crate) const LOCAL_ORIGIN: &str = "http://127.0.0.1:27232";
pub(crate) const INDEX_HTML_PATH: &str = "index.html";
pub(crate) const OSD_HTML_PATH: &str = "osd-lyrics.html";

static APP_HANDLE: OnceLock<AppHandle> = OnceLock::new();
static NCM_CLIENT: OnceLock<ncm_api_rs::ApiClient> = OnceLock::new();

pub(crate) fn ncm_client() -> &'static ncm_api_rs::ApiClient {
    NCM_CLIENT.get_or_init(|| ncm_api_rs::create_client(None))
}

pub(self) fn app_handle() -> Option<&'static AppHandle> {
    APP_HANDLE.get()
}

/// 由应用级平台投影增量更新，供本地播放状态查询使用。
pub static PLAYER_STATE: Mutex<Value> = Mutex::new(Value::Null);

fn bind_std_listener(addr: impl ToSocketAddrs) -> Result<std::net::TcpListener, String> {
    let listener = std::net::TcpListener::bind(addr).map_err(|e| format!("端口绑定失败: {e}"))?;
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("设置非阻塞监听失败: {e}"))?;
    Ok(listener)
}

#[cfg(test)]
fn bind_listener_for_test(addr: std::net::SocketAddr) -> Result<std::net::TcpListener, String> {
    bind_std_listener(addr)
}

pub fn start(app: AppHandle) -> Result<(), String> {
    let _ = APP_HANDLE.set(app);
    // 纯 std 绑定：不依赖 Tokio reactor，可在 setup() 同步上下文里安全调用。
    // 端口冲突在此被 ? 捕获，中止启动（与原行为一致）。
    let std_listener = bind_std_listener(SERVER_ADDR)?;

    tauri::async_runtime::spawn(async move {
        // from_std 需在 Tokio 运行时上下文内调用。debug 构建下 setup 主线程
        // 可能恰好命中 reactor，但 release（单线程 runtime）主线程无 reactor，
        // 在 setup 同步上下文调 from_std 会 panic：
        //   "there is no reactor running, must be called from the context of a Tokio 1.x runtime"
        // 表现为安装版双击无反应（进程在 setup 阶段 panic 静默退出）。
        // 搬进 spawn 的 async 块即处于 reactor 上下文，问题消除。
        let listener = match tokio::net::TcpListener::from_std(std_listener) {
            Ok(l) => l,
            Err(e) => {
                eprintln!("[server] 创建 tokio 监听器失败: {e}");
                return;
            }
        };

        let router = router::build_router();

        println!("[server] listening on http://{SERVER_ADDR}");
        if let Err(e) = axum::serve(listener, router).await {
            eprintln!("[server] 服务异常退出: {e}");
        }
    });

    Ok(())
}
