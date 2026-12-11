//! 本地 HTTP 服务（127.0.0.1:27232）
//!
//! 1:1 复刻 Electron 版 background.js 的 Express 拓扑：
//! - `/`        前端静态资源（rust-embed 内嵌 dist）
//! - `/api/*`   网易云 API（ncm-api-rs，替代 Node 版 @neteaseapireborn/api）
//! - `/player`  对外播放状态接口（供桌面歌词等第三方工具查询）

use axum::{
    body::Body,
    extract::{Query, Request},
    http::{header, HeaderMap, StatusCode, Uri},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::get,
    Json, Router,
};
use rust_embed::RustEmbed;
use serde::Deserialize;
use serde_json::Value;
use std::{
    net::ToSocketAddrs,
    sync::{Mutex, OnceLock},
};
use tauri::{AppHandle, Emitter, Manager};
use tokio::io::{AsyncReadExt, AsyncSeekExt};

const SERVER_ADDR: &str = "127.0.0.1:27232";
const LOCAL_READ_CHUNK: usize = 64 * 1024;

static APP_HANDLE: OnceLock<AppHandle> = OnceLock::new();
static NCM_CLIENT: OnceLock<ncm_api_rs::ApiClient> = OnceLock::new();

pub(crate) fn ncm_client() -> &'static ncm_api_rs::ApiClient {
    NCM_CLIENT.get_or_init(|| ncm_api_rs::create_client(None))
}

/// 发布时嵌入 beforeBuildCommand 生成的 dist，开发页面由 Vite 开发服务器提供。
#[cfg(not(target_os = "android"))]
#[derive(RustEmbed)]
#[folder = "../dist/"]
#[cfg_attr(debug_assertions, allow_missing = true)]
struct Dist;

#[cfg(target_os = "android")]
#[derive(RustEmbed)]
#[folder = "../dist/"]
#[exclude = "osd-lyrics.html"]
#[cfg_attr(debug_assertions, allow_missing = true)]
struct Dist;

/// 当前播放状态缓存，由前端每秒推送（tauriBridge.js → update_player_state 命令）
pub static PLAYER_STATE: Mutex<Value> = Mutex::new(Value::Null);

async fn player_handler() -> Json<Value> {
    Json(
        PLAYER_STATE
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone(),
    )
}

/// 拦截来自外部网页的跨站访问/CSRF，仅放行同源与本地开发代理请求
async fn reject_cross_site(req: Request, next: Next) -> Response {
    let headers = req.headers();
    let origin = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok());
    let origin_allowed = origin.map(|o| {
        o == "http://127.0.0.1:27232"
            || o == "http://localhost:27232"
            || o.starts_with("http://localhost:2020")
            || o.starts_with("http://127.0.0.1:2020")
            || o == "null"
    });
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

fn merge_cookies(headers: &HeaderMap, fallback: Option<&str>) -> String {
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
            Json(serde_json::json!({ "code": 400, "accepted": false, "msg": "invalid play duration" })),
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
    let app_proxy = APP_HANDLE.get().and_then(|app| {
        app.state::<crate::settings::Settings>()
            .get_root("proxy")
            .and_then(|v| v.as_str().map(String::from))
            .and_then(|raw| crate::net_guard::sanitize_proxy_url(&raw))
    });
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
    if let Some(app) = APP_HANDLE.get() {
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

#[derive(Deserialize)]
struct LocalIdQuery {
    id: Option<String>,
}

fn parse_byte_range(range_header: &str, total: u64) -> Option<(u64, u64)> {
    if total == 0 {
        return None;
    }
    let spec = range_header.trim().strip_prefix("bytes=")?;
    let first = spec.split(',').next()?.trim();
    let (start_str, end_str) = first.split_once('-')?;
    if start_str.is_empty() {
        let suffix: u64 = end_str.parse().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = total.saturating_sub(suffix);
        return Some((start, total - 1));
    }
    let start: u64 = start_str.parse().ok()?;
    if start >= total {
        return None;
    }
    let end = if end_str.is_empty() {
        total - 1
    } else {
        end_str.parse::<u64>().ok()?.min(total - 1)
    };
    if end < start {
        return None;
    }
    Some((start, end))
}

/// 本地音频文件流（仅限扫描白名单 ID，支持 HTTP 206 Range 拖动进度）
async fn local_audio_handler(
    Query(q): Query<LocalIdQuery>,
    headers: HeaderMap,
) -> impl IntoResponse {
    let Some(id) = q.id.as_deref() else {
        return (StatusCode::BAD_REQUEST, "missing id").into_response();
    };
    let Some(entry) = crate::local_music::get_entry(id) else {
        return (StatusCode::NOT_FOUND, "track not found").into_response();
    };
    let Ok(file) = tokio::fs::File::open(&entry.path).await else {
        return (StatusCode::NOT_FOUND, "file open failed").into_response();
    };
    let Ok(meta) = file.metadata().await else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "stat failed").into_response();
    };
    let total = meta.len();
    let mime = match entry.ext.as_str() {
        "mp3" => "audio/mpeg",
        "flac" => "audio/flac",
        "wav" => "audio/wav",
        "m4a" | "aac" => "audio/mp4",
        "ogg" => "audio/ogg",
        "opus" => "audio/opus",
        _ => "application/octet-stream",
    };

    local_audio_response(file, total, mime, &headers).await
}

async fn local_audio_response(
    mut file: tokio::fs::File,
    total: u64,
    mime: &str,
    headers: &HeaderMap,
) -> Response {
    let range = if let Some(header) = headers.get(header::RANGE) {
        let Some(range) = header
            .to_str()
            .ok()
            .and_then(|value| parse_byte_range(value, total))
        else {
            return (
                StatusCode::RANGE_NOT_SATISFIABLE,
                [(header::CONTENT_RANGE, format!("bytes */{total}"))],
            )
                .into_response();
        };
        Some(range)
    } else {
        None
    };

    let mut response = Response::builder()
        .header(header::CONTENT_TYPE, mime)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    let len = if let Some((start, end)) = range {
        if file.seek(std::io::SeekFrom::Start(start)).await.is_err() {
            return (StatusCode::INTERNAL_SERVER_ERROR, "seek failed").into_response();
        }
        response = response.status(StatusCode::PARTIAL_CONTENT).header(
            header::CONTENT_RANGE,
            format!("bytes {start}-{end}/{total}"),
        );
        end - start + 1
    } else {
        total
    };
    file.set_max_buf_size(LOCAL_READ_CHUNK);
    response
        .header(header::CONTENT_LENGTH, len)
        .body(Body::from_stream(LocalAudioStream {
            reader: file.take(len),
            buffer: Vec::new(),
        }))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

struct LocalAudioStream {
    reader: tokio::io::Take<tokio::fs::File>,
    buffer: Vec<u8>,
}

impl futures_core::Stream for LocalAudioStream {
    type Item = Result<axum::body::Bytes, std::io::Error>;

    fn poll_next(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        use std::task::{ready, Poll};
        use tokio::io::{AsyncRead, ReadBuf};
        let stream = self.get_mut();
        let len = stream.reader.limit().min(LOCAL_READ_CHUNK as u64) as usize;
        if len == 0 {
            return Poll::Ready(None);
        }
        stream.buffer.resize(len, 0);
        let mut buf = ReadBuf::new(&mut stream.buffer);
        match ready!(std::pin::Pin::new(&mut stream.reader).poll_read(cx, &mut buf)) {
            Ok(()) if !buf.filled().is_empty() => {
                let filled = buf.filled().len();
                stream.buffer.truncate(filled);
                Poll::Ready(Some(Ok(std::mem::take(&mut stream.buffer).into())))
            }
            result => {
                stream.reader.set_limit(0);
                let err = result.err().unwrap_or_else(|| {
                    std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "本地音频文件已截断")
                });
                Poll::Ready(Some(Err(err)))
            }
        }
    }
}

/// 本地音频内嵌封面图（按需从音频文件提取，避免在宿主内存常驻全部本地歌曲封面字节）
async fn local_cover_handler(Query(q): Query<LocalIdQuery>) -> impl IntoResponse {
    let Some(id) = q.id.filter(|s| !s.is_empty()) else {
        return StatusCode::BAD_REQUEST.into_response();
    };
    let cover = tauri::async_runtime::spawn_blocking(move || crate::local_music::read_cover(&id))
        .await
        .ok()
        .flatten();
    let Some((bytes, mime)) = cover else {
        return StatusCode::NOT_FOUND.into_response();
    };
    (
        [
            (header::CONTENT_TYPE, mime),
            (header::CACHE_CONTROL, "public, max-age=86400".to_string()),
        ],
        bytes,
    )
        .into_response()
}

/// 本地音频歌词（优先外挂同目录 .lrc，回退音频内嵌歌词标签；返回与网易云一致的 JSON 结构）
async fn local_lyric_handler(Query(q): Query<LocalIdQuery>) -> impl IntoResponse {
    let Some(id) = q.id.filter(|s| !s.is_empty()) else {
        return (
            StatusCode::OK,
            Json(serde_json::json!({ "code": 200, "lrc": { "lyric": "" }, "tlyric": { "lyric": "" } })),
        )
            .into_response();
    };
    let lrc = tauri::async_runtime::spawn_blocking(move || crate::local_music::read_lyric(&id))
        .await
        .ok()
        .flatten()
        .unwrap_or_default();
    (
        StatusCode::OK,
        Json(serde_json::json!({
            "code": 200,
            "lrc": { "lyric": lrc },
            "tlyric": { "lyric": "" }
        })),
    )
        .into_response()
}

/// 本地自定义背景图片（来自配置目录 custom-bg.*，同源提供避免把大图塞进 localStorage / JS 堆）
async fn local_custom_bg_handler() -> impl IntoResponse {
    let Some(app) = APP_HANDLE.get().cloned() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let image = tauri::async_runtime::spawn_blocking(move || {
        crate::ipc::read_custom_background_file(&app)
    })
    .await
    .ok()
    .flatten();
    let Some((bytes, mime)) = image else {
        return StatusCode::NOT_FOUND.into_response();
    };
    (
        [
            (header::CONTENT_TYPE, mime.to_string()),
            (
                header::CACHE_CONTROL,
                "public, max-age=31536000, immutable".to_string(),
            ),
        ],
        bytes,
    )
        .into_response()
}

#[derive(Deserialize)]
struct AudioProxyQuery {
    url: Option<String>,
    token: Option<String>,
}

/// 同源流式音频代理：
/// - 支持短期音频凭据 `?token=...`（用于 LX 自定义源或携带定制请求头的受控外链）
/// - 兼容旧版 `?url=...`（启用 Web Audio 10 段均衡器时绕过外部音频 CDN CORS 限制）
/// - 全程经 `net_guard` 逐跳验证公网 IP 与重定向，并拒绝 HTML/JS/JSON 等非音频同源回显
async fn audio_proxy_handler(
    Query(q): Query<AudioProxyQuery>,
    headers: HeaderMap,
) -> impl IntoResponse {
    use crate::net_guard::AudioProxyRoute;
    let (target_url, mut extra_headers, proxy) =
        if let Some(tok) = q.token.as_deref().filter(|s| !s.is_empty()) {
            let Some(grant) = crate::net_guard::lookup_audio_grant(tok) else {
                return (StatusCode::FORBIDDEN, "expired or invalid audio token").into_response();
            };
            (grant.url, grant.headers, grant.proxy)
        } else if let Some(raw_url) = q.url.as_deref().filter(|s| !s.is_empty()) {
            let Ok(parsed) = crate::net_guard::validate_public_url(raw_url) else {
                return (StatusCode::FORBIDDEN, "forbidden url").into_response();
            };
            let host_lower = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
            let mut hdrs = Vec::new();
            if host_lower.ends_with("bilivideo.com") || host_lower.ends_with("hdslb.com") {
                hdrs.push((
                    "Referer".to_string(),
                    "https://www.bilibili.com/".to_string(),
                ));
            }
            (parsed.to_string(), hdrs, AudioProxyRoute::Configured)
        } else {
            return (StatusCode::BAD_REQUEST, "missing url or token").into_response();
        };

    let client_range_start: Option<u64> = headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|r| {
            let trimmed = r.trim();
            extra_headers.push(("Range".to_string(), trimmed.to_string()));
            // 仅解析单一标准 bytes=<start>-[end] 请求起始偏移
            let spec = trimmed.strip_prefix("bytes=")?;
            if spec.contains(',') {
                return None;
            }
            let (start_s, _) = spec.split_once('-')?;
            start_s.trim().parse::<u64>().ok()
        });

    let proxy_uri = match proxy {
        AudioProxyRoute::Explicit(proxy) => proxy,
        AudioProxyRoute::Configured => APP_HANDLE.get().and_then(|app| {
            app.state::<crate::settings::Settings>()
                .get_root("proxy")
                .and_then(|v| v.as_str().map(String::from))
                .filter(|s| !s.trim().is_empty())
        }),
    };

    // 使用流式空闲超时（30s read_timeout，无总时长截断），避免慢速长无损流被中途掐断
    let spec = crate::net_guard::SafeRequestSpec::streaming(target_url, extra_headers, proxy_uri);

    let Ok((mut resp, _final_url)) = crate::net_guard::execute_safe_request(spec).await else {
        return StatusCode::BAD_GATEWAY.into_response();
    };

    let status_u16 = resp.status().as_u16();
    if status_u16 == 416 {
        return StatusCode::RANGE_NOT_SATISFIABLE.into_response();
    }
    if !(status_u16 == 200 || status_u16 == 206) {
        return (StatusCode::BAD_GATEWAY, "unexpected upstream audio status").into_response();
    }

    // 严格白名单 MIME：仅放行 audio/*、application/ogg 或通用二进制（随后再校验音频魔数）
    let ct_raw = resp
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let ct_lower = ct_raw
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let is_audio_mime = ct_lower.starts_with("audio/") || ct_lower == "application/ogg";
    let is_generic_bin = ct_lower.is_empty()
        || ct_lower == "application/octet-stream"
        || ct_lower == "binary/octet-stream";
    if !is_audio_mime && !is_generic_bin {
        return (StatusCode::BAD_GATEWAY, "non-audio upstream content-type").into_response();
    }

    let status = StatusCode::from_u16(status_u16).unwrap_or(StatusCode::BAD_GATEWAY);
    let content_length = resp.headers().get(header::CONTENT_LENGTH).cloned();
    let content_range = resp.headers().get(header::CONTENT_RANGE).cloned();
    let mut final_ct = if is_audio_mime {
        Some(ct_raw.to_string())
    } else {
        None
    };

    // 根据客户端请求 Range 与上游实际状态/Content-Range 联合校验：
    // - 客户端未发 Range 却返回 206，或 206 起始偏移与客户端请求不符 -> 直接拒绝（杜绝伪造非零 206 绕过魔数嗅探）；
    // - HTTP 200 或 206 start==0 -> 强制预读并做音频容器魔数校验；
    // - 仅当客户端显式请求非 0 起始 Range 且上游 206 起始偏移精确匹配时才跳过首部魔数嗅探。
    let needs_magic_sniff = if status_u16 == 206 {
        let Some(req_start) = client_range_start else {
            return (StatusCode::BAD_GATEWAY, "unexpected 206 without client range").into_response();
        };
        let Some((start, _end, _total)) = content_range
            .as_ref()
            .and_then(|v| v.to_str().ok())
            .and_then(crate::download::parse_content_range_strict)
        else {
            return (StatusCode::BAD_GATEWAY, "invalid upstream content-range").into_response();
        };
        if start != req_start {
            return (StatusCode::BAD_GATEWAY, "upstream content-range mismatch").into_response();
        }
        start == 0
    } else {
        true
    };

    let mut prefix_chunks: Vec<axum::body::Bytes> = Vec::new();
    if needs_magic_sniff {
        let mut sniff = Vec::with_capacity(2048);
        while sniff.len() < 64 {
            match resp.chunk().await {
                Ok(Some(c)) => {
                    if !c.is_empty() {
                        let take = (2048usize.saturating_sub(sniff.len())).min(c.len());
                        sniff.extend_from_slice(&c[..take]);
                        prefix_chunks.push(c);
                    }
                }
                Ok(None) => break,
                Err(_) => return StatusCode::BAD_GATEWAY.into_response(),
            }
        }
        if sniff.len() >= 12 {
            match crate::download::probe_audio_container(&sniff) {
                Ok(probed) => {
                    if final_ct.is_none() {
                        final_ct = Some(probed.mime.to_string());
                    }
                }
                Err(_) => {
                    return (StatusCode::BAD_GATEWAY, "invalid audio container").into_response();
                }
            }
        } else {
            return (StatusCode::BAD_GATEWAY, "empty audio response").into_response();
        }
    }

    let mut builder = Response::builder()
        .status(status)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(
            header::CONTENT_TYPE,
            final_ct.as_deref().unwrap_or("application/octet-stream"),
        );
    if let Some(v) = content_length {
        builder = builder.header(header::CONTENT_LENGTH, v);
    }
    if let Some(v) = content_range {
        builder = builder.header(header::CONTENT_RANGE, v);
    }

    // 通过有界通道拼接预读首块与后续流，且将上游读错误原样透传给流消费者而非误报 EOF
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<axum::body::Bytes, std::io::Error>>(8);
    tauri::async_runtime::spawn(async move {
        for c in prefix_chunks {
            if tx.send(Ok(c)).await.is_err() {
                return;
            }
        }
        loop {
            match resp.chunk().await {
                Ok(Some(c)) => {
                    if tx.send(Ok(c)).await.is_err() {
                        return;
                    }
                }
                Ok(None) => return,
                Err(e) => {
                    let _ = tx
                        .send(Err(std::io::Error::new(
                            std::io::ErrorKind::BrokenPipe,
                            format!("upstream audio stream error: {e}"),
                        )))
                        .await;
                    return;
                }
            }
        }
    });

    let stream = futures_stream_from_mpsc(rx);
    builder
        .body(Body::from_stream(stream))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

struct MpscByteStream(tokio::sync::mpsc::Receiver<Result<axum::body::Bytes, std::io::Error>>);

impl futures_core::Stream for MpscByteStream {
    type Item = Result<axum::body::Bytes, std::io::Error>;
    fn poll_next(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        self.0.poll_recv(cx)
    }
}

fn futures_stream_from_mpsc(
    rx: tokio::sync::mpsc::Receiver<Result<axum::body::Bytes, std::io::Error>>,
) -> MpscByteStream {
    MpscByteStream(rx)
}

async fn static_handler(uri: Uri) -> impl IntoResponse {
    let path = uri.path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };

    match Dist::get(path) {
        Some(file) => {
            if path == "index.html" {
                (
                    [
                        (header::CONTENT_TYPE, content_type(path)),
                        (header::CACHE_CONTROL, "no-store".to_string()),
                    ],
                    file.data,
                )
                    .into_response()
            } else if is_hashed_asset(path) {
                (
                    [
                        (header::CONTENT_TYPE, content_type(path)),
                        (
                            header::CACHE_CONTROL,
                            "public, max-age=31536000, immutable".to_string(),
                        ),
                    ],
                    file.data,
                )
                    .into_response()
            } else {
                ([(header::CONTENT_TYPE, content_type(path))], file.data).into_response()
            }
        }
        // SPA 路由（无扩展名，如直接访问 /library）回退到 index.html
        None if is_spa_route(path) => match Dist::get("index.html") {
            Some(file) => (
                [
                    (header::CONTENT_TYPE, "text/html; charset=utf-8".to_string()),
                    (header::CACHE_CONTROL, "no-store".to_string()),
                ],
                file.data,
            )
                .into_response(),
            None => (StatusCode::NOT_FOUND, "前端资源未构建").into_response(),
        },
        // 带扩展名的资源（/js/*.js、/css/*.css 等）未命中直接 404。
        // 旧实现统一回退 index.html：浏览器把 HTML 当 JS 解析立即抛语法错误，
        // 在 release（windows_subsystem 无控制台）下表现为白屏。
        None => (StatusCode::NOT_FOUND, "资源不存在").into_response(),
    }
}

fn is_hashed_asset(path: &str) -> bool {
    path.strip_prefix("assets/")
        .and_then(|path| path.rsplit_once('.'))
        .is_some_and(|(stem, _)| {
            let bytes = stem.as_bytes();
            let Some(start) = bytes.len().checked_sub(9) else {
                return false;
            };
            bytes[start] == b'-'
                && bytes[start + 1..]
                    .iter()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        })
}

/// 按扩展名返回 Content-Type。.js/.css 显式指定，避免 mime_guess 版本差异
/// （不同 feature 下 .js 可能返回 application/javascript 或 text/javascript）。
fn content_type(path: &str) -> String {
    match path.rsplit('.').next() {
        Some("js") | Some("mjs") => "text/javascript; charset=utf-8".to_string(),
        Some("css") => "text/css; charset=utf-8".to_string(),
        Some("html") | Some("htm") => "text/html; charset=utf-8".to_string(),
        Some("json") => "application/json; charset=utf-8".to_string(),
        Some("svg") => "image/svg+xml".to_string(),
        Some("woff") => "font/woff".to_string(),
        Some("woff2") => "font/woff2".to_string(),
        Some("png") => "image/png".to_string(),
        Some("ico") => "image/x-icon".to_string(),
        Some("webmanifest") => "application/manifest+json".to_string(),
        _ => mime_guess::from_path(path)
            .first_or_octet_stream()
            .as_ref()
            .to_string(),
    }
}

/// 是否为 SPA 路由路径（无文件扩展名），用于决定是否回退 index.html。
/// /api、/player 由上游 nest/route 处理，不会走到这里。
fn is_spa_route(path: &str) -> bool {
    !path.contains('.')
}

/// 登录接口响应兼容层：抹平 ncm-api-rs 与 Node 版 NeteaseCloudMusicApi 的结构差异
///
/// 1. Node 版登录系模块会把 Set-Cookie 以 `';;'` 连接塞进响应体 `cookie` 字段，
///    前端 setCookies() 依赖它持久化 MUSIC_U（utils/auth.js）
/// 2. Node 版 /login/qr/key、/login/qr/create 会把原始响应包进 `{code, data}` 一层，
///    前端取 `result.data.unikey`（loginAccount.vue）
async fn login_compat(req: Request, next: Next) -> Response {
    let path = req.uri().path().to_string();
    let is_login = path.starts_with("/login") || path.starts_with("/logout");
    let resp = next.run(req).await;
    if !is_login {
        return resp;
    }

    let cookies: Vec<String> = resp
        .headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok().map(String::from))
        .collect();

    let (mut parts, body) = resp.into_parts();
    let bytes = match axum::body::to_bytes(body, 10 * 1024 * 1024).await {
        Ok(b) => b,
        Err(_) => return (StatusCode::BAD_GATEWAY, "login_compat 读取响应失败").into_response(),
    };

    let mut json: Value = match serde_json::from_slice(&bytes) {
        Ok(v) => v,
        // 非 JSON 响应原样透传
        Err(_) => return Response::from_parts(parts, Body::from(bytes)),
    };

    if !cookies.is_empty() && json.get("cookie").is_none() {
        json["cookie"] = Value::String(cookies.join(";;"));
    }

    if path == "/login/qr/key" || path == "/login/qr/create" {
        json = serde_json::json!({ "code": 200, "data": json });
    }

    let new_bytes = serde_json::to_vec(&json).unwrap_or_else(|_| bytes.to_vec());
    parts.headers.remove(header::CONTENT_LENGTH);
    Response::from_parts(parts, Body::from(new_bytes))
}

fn bind_std_listener(addr: impl ToSocketAddrs) -> Result<std::net::TcpListener, String> {
    let listener = std::net::TcpListener::bind(addr).map_err(|e| format!("端口绑定失败: {e}"))?;
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("设置非阻塞监听失败: {e}"))?;
    Ok(listener)
}

#[cfg(test)]
fn bind_listener_for_test(
    addr: std::net::SocketAddr,
) -> Result<std::net::TcpListener, String> {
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

        let ncm = ncm_api_rs::server::build_app(ncm_client().clone())
            .layer(middleware::from_fn(login_compat));

        let protected = Router::new()
            .route("/scrobble-eapi", axum::routing::post(scrobble_post_handler))
            .route("/local/audio", get(local_audio_handler))
            .route("/local/cover", get(local_cover_handler))
            .route("/local/lyric", get(local_lyric_handler))
            .route("/local/custom-bg", get(local_custom_bg_handler))
            .route("/audio-proxy", get(audio_proxy_handler))
            .nest("/api", ncm)
            .layer(middleware::from_fn(reject_cross_site));

        let router = Router::new()
            .route("/player", get(player_handler))
            .route("/lastfm/callback", get(lastfm_callback_handler))
            .merge(protected)
            .fallback(static_handler);

        println!("[server] listening on http://{SERVER_ADDR}");
        if let Err(e) = axum::serve(listener, router).await {
            eprintln!("[server] 服务异常退出: {e}");
        }
    });

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{bind_listener_for_test, local_audio_response, merge_cookies, LOCAL_READ_CHUNK};
    use axum::http::{header, HeaderMap, HeaderValue};

    #[test]
    fn bind_listener_reports_port_conflict() {
        let occupied = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = occupied.local_addr().unwrap();

        let err = bind_listener_for_test(addr).expect_err("端口占用时应返回错误");

        assert!(
            err.contains("绑定失败") || err.contains("Address already in use"),
            "错误信息应说明绑定失败，实际为: {err}"
        );
    }

    #[tokio::test]
    async fn local_audio_streams_full_file_and_range_in_bounded_chunks() {
        use axum::http::StatusCode;
        let path =
            std::env::temp_dir().join(format!("ypm-audio-{:016x}.flac", rand::random::<u64>()));
        let bytes: Vec<_> = (0..(LOCAL_READ_CHUNK * 3 + 9))
            .map(|index| (index % 251) as u8)
            .collect();
        tokio::fs::write(&path, &bytes).await.unwrap();

        for span in [
            None,
            Some("bytes=7-"),
            Some("bytes=3-130000"),
            Some("bytes=-19"),
        ] {
            let mut headers = HeaderMap::new();
            let (start, end) = if let Some(span) = span {
                headers.insert(header::RANGE, HeaderValue::from_static(span));
                let (start, end) = super::parse_byte_range(span, bytes.len() as u64).unwrap();
                (start as usize, end as usize)
            } else {
                (0, bytes.len() - 1)
            };
            let file = tokio::fs::File::open(&path).await.unwrap();
            let res = local_audio_response(file, bytes.len() as u64, "audio/flac", &headers).await;
            assert_eq!(res.headers()[header::ACCEPT_RANGES], "bytes");
            assert_eq!(
                res.headers()[header::CONTENT_LENGTH],
                (end - start + 1).to_string()
            );
            if span.is_some() {
                assert_eq!(res.status(), StatusCode::PARTIAL_CONTENT);
                assert_eq!(
                    res.headers()[header::CONTENT_RANGE],
                    format!("bytes {start}-{end}/{}", bytes.len())
                );
            } else {
                assert_eq!(res.status(), StatusCode::OK);
                assert!(res.headers().get(header::CONTENT_RANGE).is_none());
            }
            let mut stream = res.into_body().into_data_stream();
            let mut offset = start;
            while let Some(chunk) = std::future::poll_fn(|cx| {
                futures_core::Stream::poll_next(std::pin::Pin::new(&mut stream), cx)
            })
            .await
            {
                let chunk = chunk.unwrap();
                assert!(!chunk.is_empty() && chunk.len() <= LOCAL_READ_CHUNK);
                assert_eq!(&chunk[..], &bytes[offset..offset + chunk.len()]);
                offset += chunk.len();
            }
            assert_eq!(offset, end + 1);
        }

        let mut headers = HeaderMap::new();
        headers.insert(header::RANGE, HeaderValue::from_static("bytes=-0"));
        let file = tokio::fs::File::open(&path).await.unwrap();
        let res = local_audio_response(file, bytes.len() as u64, "audio/flac", &headers).await;
        assert_eq!(res.status(), StatusCode::RANGE_NOT_SATISFIABLE);
        assert_eq!(
            res.headers()[header::CONTENT_RANGE],
            format!("bytes */{}", bytes.len())
        );
        tokio::fs::remove_file(path).await.unwrap();
    }

    #[test]
    fn immutable_caching_matches_vite_hashes() {
        assert!(super::is_hashed_asset("assets/index-x7-3BW_2.js"));
        assert!(!super::is_hashed_asset("assets/unhashed.css"));
        assert!(!super::is_hashed_asset("index.html"));
        assert!(!super::is_hashed_asset("img/icons/icon-9bWcE73p.png"));
    }

    #[test]
    fn merge_cookies_prefers_header_and_preserves_fallback() {
        let mut headers = HeaderMap::new();
        headers.insert(header::COOKIE, HeaderValue::from_static("MUSIC_U=from_hdr"));
        let merged = merge_cookies(&headers, Some("MUSIC_U=from_fb; __csrf=abc"));
        let parsed = crate::ncbl::parse_cookie_map(&merged);
        assert_eq!(parsed.get("MUSIC_U").map(String::as_str), Some("from_hdr"));
        assert_eq!(parsed.get("__csrf").map(String::as_str), Some("abc"));

        let empty = HeaderMap::new();
        let fb_only = merge_cookies(&empty, Some("MUSIC_U=only_fb"));
        let parsed_fb = crate::ncbl::parse_cookie_map(&fb_only);
        assert_eq!(
            parsed_fb.get("MUSIC_U").map(String::as_str),
            Some("only_fb")
        );
    }
}
