//! 路由装配、跨站来源防护与轻量级本地接口域
//!
//! 拓扑边界：
//! - 公开路由（不经 `reject_cross_site`）：
//!   - `/player`：对外播放状态查询接口（供第三方桌面歌词工具轮询）
//!   - `/lastfm/callback`：外部浏览器 Last.fm OAuth 授权回调
//! - 受保护路由（经 `reject_cross_site` 拦截跨站与非法 Origin）：
//!   - `/scrobble-eapi`：官方桌面端 NCBL 播放日志上报
//!   - `/local/*`：本地音频、封面、歌词与自定义背景（`local_media`）
//!   - `/audio-proxy`：同源流式音频代理（`audio_proxy`）
//!   - `/api/*`：网易云 API（`ncm-api-rs` + `auth_compat::login_compat`）
//! - Fallback：内嵌前端静态资源与 SPA/OSD 入口（`static_assets`）

use axum::{
    extract::{Query, Request},
    http::{header, HeaderMap, StatusCode},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::Value;
use tauri::{Emitter, Manager};

use super::{
    app_handle, audio_proxy, auth_compat, local_media, ncm_client, static_assets, PLAYER_STATE,
};

async fn player_handler() -> Json<Value> {
    Json(
        PLAYER_STATE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone(),
    )
}

pub(super) fn is_allowed_origin(origin: &str) -> bool {
    if matches!(
        origin,
        "http://127.0.0.1:27232" | "http://localhost:27232" | "null"
    ) {
        return true;
    }
    ["http://localhost:2020", "http://127.0.0.1:2020"]
        .into_iter()
        .any(|prefix| {
            origin
                .strip_prefix(prefix)
                .is_some_and(|rest| rest.bytes().all(|b| b.is_ascii_digit()))
        })
}

/// 拦截来自外部网页的跨站访问/CSRF，仅放行同源与本地开发代理请求
pub(super) async fn reject_cross_site(req: Request, next: Next) -> Response {
    let headers = req.headers();
    let origin = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok());
    let origin_allowed = origin.map(is_allowed_origin);
    if origin_allowed == Some(false) {
        return (StatusCode::FORBIDDEN, "forbidden origin").into_response();
    }
    if origin_allowed != Some(true) {
        if let Some(site) = headers.get("sec-fetch-site").and_then(|v| v.to_str().ok()) {
            if site.eq_ignore_ascii_case("cross-site") {
                return (StatusCode::FORBIDDEN, "cross-site request rejected").into_response();
            }
        }
    }
    next.run(req).await
}

fn de_opt_stringish<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct StringishVisitor;
    impl<'de> serde::de::Visitor<'de> for StringishVisitor {
        type Value = Option<String>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("an optional string or integer")
        }
        fn visit_none<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_unit<E>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_some<D2: serde::Deserializer<'de>>(
            self,
            deserializer: D2,
        ) -> Result<Self::Value, D2::Error> {
            deserializer.deserialize_any(self)
        }
        fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
            Ok(Some(v.to_string()))
        }
        fn visit_string<E: serde::de::Error>(self, v: String) -> Result<Self::Value, E> {
            Ok(Some(v))
        }
        fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<Self::Value, E> {
            Ok(Some(v.to_string()))
        }
        fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Self::Value, E> {
            Ok(Some(v.to_string()))
        }
        fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<Self::Value, E> {
            Ok(Some((v as i64).to_string()))
        }
    }
    deserializer.deserialize_option(StringishVisitor)
}

#[derive(Deserialize)]
struct ScrobbleReportPayload {
    id: i64,
    #[serde(default, deserialize_with = "de_opt_stringish")]
    sourceid: Option<String>,
    #[serde(default)]
    time: Option<i64>,
    #[serde(default)]
    total: Option<i64>,
    #[serde(default)]
    action: Option<String>,
    #[serde(default)]
    end: Option<String>,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    bitrate: Option<i64>,
    #[serde(default)]
    level: Option<String>,
    #[serde(default)]
    fee: Option<i64>,
    #[serde(default, rename = "vipType", deserialize_with = "de_opt_stringish")]
    vip_type: Option<String>,
    #[serde(default)]
    cookie: Option<String>,
}

pub(super) fn merge_cookies(headers: &HeaderMap, fallback: Option<&str>) -> String {
    let header_cookie = headers
        .get(header::COOKIE)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let fallback_cookie = fallback.map(str::trim).filter(|s| !s.is_empty());
    // 浏览器 Cookie 优先，仅当缺 MUSIC_U 或 __csrf 时由 fallback 补齐（parse_cookie_map 后写覆盖，故把 fallback 放前面）
    match (fallback_cookie, header_cookie) {
        (Some(fb), Some(hc)) => format!("{fb}; {hc}"),
        (Some(fb), None) => fb.to_string(),
        (None, Some(hc)) => hc.to_string(),
        (None, None) => String::new(),
    }
}

/// 官方桌面端 NCBL 加密播放日志上报通道：
/// - action = "startplay" / "_plv" → 上传 _plv（写入「最近播放」）
/// - action = "play" / "_pld"      → 上传 _pld（计入「听歌时长 / 累计听歌数 / 听歌排行」）
async fn handle_scrobble_upload(headers: HeaderMap, q: ScrobbleReportPayload) -> Response {
    if q.id <= 0 {
        return (
            StatusCode::BAD_REQUEST,
            Json(serde_json::json!({ "code": 400, "accepted": false, "msg": "invalid track id" })),
        )
            .into_response();
    }

    let action_raw = q.action.as_deref().unwrap_or("play").trim();
    let event = if action_raw.eq_ignore_ascii_case("startplay")
        || action_raw.eq_ignore_ascii_case("_plv")
    {
        crate::ncbl::PlaybackEvent::Plv
    } else {
        crate::ncbl::PlaybackEvent::Pld
    };

    let played_sec = q.time.unwrap_or(0).max(0);
    if event == crate::ncbl::PlaybackEvent::Pld && played_sec <= 0 {
        return (
            StatusCode::BAD_REQUEST,
            Json(
                serde_json::json!({ "code": 400, "accepted": false, "msg": "invalid play duration" }),
            ),
        )
            .into_response();
    }

    let merged_cookie = merge_cookies(&headers, q.cookie.as_deref());
    let total_sec = q.total.unwrap_or(0).max(0);
    let completed = !q
        .end
        .as_deref()
        .unwrap_or("playend")
        .eq_ignore_ascii_case("interrupt");

    let report = crate::ncbl::PlaybackReport {
        id: q.id,
        source_id: q.sourceid.unwrap_or_default(),
        source: q.source.unwrap_or_else(|| "list".to_string()),
        event,
        played_sec,
        total_sec: if total_sec > 0 { total_sec } else { played_sec },
        completed,
        bitrate_kbps: q.bitrate.unwrap_or(0).max(0),
        level: q.level.unwrap_or_default(),
        fee: q.fee.unwrap_or(0).max(0),
        vip_type: q.vip_type.unwrap_or_default(),
    };

    // 安全策略：忽略外部请求体中的 proxy 字段，强制读取应用内已校验的代理设置
    let app_proxy = app_handle()
        .and_then(crate::settings::current_proxy_uri)
        .and_then(|raw| crate::net_guard::sanitize_proxy_url(&raw));
    match crate::ncbl::upload_playback_report(&report, &merged_cookie, app_proxy.as_deref()).await {
        Ok(res) => {
            if !res.accepted {
                eprintln!(
                    "[ncbl] 播放日志未被服务端接收 event={} id={} file={} remote={}",
                    res.event, report.id, res.file_name, res.remote
                );
            }
            (StatusCode::OK, Json(res)).into_response()
        }
        Err(e) if e.contains("MUSIC_U") => (
            StatusCode::UNAUTHORIZED,
            Json(serde_json::json!({ "code": 401, "accepted": false, "msg": e })),
        )
            .into_response(),
        Err(e) => {
            eprintln!("[ncbl] 上传播放日志失败 id={}: {e}", report.id);
            (
                StatusCode::BAD_GATEWAY,
                Json(serde_json::json!({ "code": 502, "accepted": false, "msg": e })),
            )
                .into_response()
        }
    }
}

async fn scrobble_post_handler(
    headers: HeaderMap,
    Json(q): Json<ScrobbleReportPayload>,
) -> Response {
    handle_scrobble_upload(headers, q).await
}

#[derive(Deserialize)]
struct LastfmQuery {
    token: Option<String>,
}

/// Last.fm 浏览器授权回调：收到 token 后通知主窗口换取 session 并拉起主窗口
async fn lastfm_callback_handler(Query(q): Query<LastfmQuery>) -> impl IntoResponse {
    let token = q.token.unwrap_or_default().trim().to_string();
    if token.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            Html(
                "<!doctype html><meta charset=utf-8><title>Last.fm 授权失败</title>\
                 <body style='font-family:system-ui;padding:40px;text-align:center'>\
                 <h2>未收到授权令牌（token）</h2><p>请回到 YesPlayMusic-T 重新发起授权。</p></body>",
            ),
        );
    }
    if let Some(app) = app_handle() {
        let main = app.clone();
        let _ = app.run_on_main_thread(move || {
            #[cfg(desktop)]
            crate::show_main_window(&main);
            if let Some(win) = main.get_webview_window("main") {
                let _ = win.emit("lastfm-callback", serde_json::json!([token]));
            }
        });
    }
    (
        StatusCode::OK,
        Html(
            "<!doctype html><meta charset=utf-8><title>Last.fm 授权成功</title>\
             <body style='font-family:system-ui;padding:40px;text-align:center;color:#222'>\
             <h2>Last.fm 授权成功</h2><p>已同步回 YesPlayMusic-T，现在可以安全关闭此页面。</p>\
             <script>setTimeout(function(){window.close()},1500);</script></body>",
        ),
    )
}

/// 组装完整本地服务路由树（允许在离线测试中替换 `/api` 子路由器）。
pub(super) fn build_router_with_ncm(ncm: Router) -> Router {
    let ncm = ncm
        .route("/login/cellphone/sms", post(auth_compat::login_sms))
        .layer(middleware::from_fn(auth_compat::login_compat));

    let protected = Router::new()
        .route("/scrobble-eapi", post(scrobble_post_handler))
        .route("/local/audio", get(local_media::local_audio_handler))
        .route("/local/cover", get(local_media::local_cover_handler))
        .route("/local/lyric", get(local_media::local_lyric_handler))
        .route(
            "/local/custom-bg",
            get(local_media::local_custom_bg_handler),
        )
        .route("/audio-proxy", get(audio_proxy::audio_proxy_handler))
        .nest("/api", ncm)
        .layer(middleware::from_fn(reject_cross_site));

    Router::new()
        .route("/player", get(player_handler))
        .route("/lastfm/callback", get(lastfm_callback_handler))
        .merge(protected)
        .fallback(static_assets::static_handler)
}

pub(super) fn build_router() -> Router {
    build_router_with_ncm(ncm_api_rs::server::build_app(ncm_client().clone()))
}
