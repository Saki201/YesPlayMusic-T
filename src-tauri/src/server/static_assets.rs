//! 静态资源与 OSD 桌面歌词入口交付域
//!
//! - 桌面端嵌入完整 `dist/`（含 `index.html` 与 `osd-lyrics.html`），Release 构建在编译期断言两者非空
//! - 非桌面端（Android / iOS）通过 `rust-embed` 显式排除 `osd-lyrics.html` 与 `assets/osd-lyrics-*`
//! - HTML 入口禁用缓存（`no-store`），Vite 哈希产物启用长缓存（`immutable`），SPA 无扩展名路径回退 `index.html`

use axum::{
    http::{header, StatusCode, Uri},
    response::{IntoResponse, Response},
};
use rust_embed::RustEmbed;
use std::borrow::Cow;

use super::{INDEX_HTML_PATH, OSD_HTML_PATH};

/// 非桌面端（Android / iOS）剔除的桌面歌词构建产物，防止复用桌面 `dist/` 时误打包。
#[cfg(test)]
pub(super) const NON_DESKTOP_OSD_EXCLUDES: &[&str] = &[OSD_HTML_PATH, "assets/osd-lyrics-*"];

/// 发布时嵌入 beforeBuildCommand 生成的 dist，开发页面由 Vite 开发服务器提供。
#[cfg(desktop)]
#[derive(RustEmbed)]
#[folder = "../dist/"]
#[cfg_attr(debug_assertions, allow_missing = true)]
struct Dist;

/// 桌面端 Release 构建在编译期确认主入口与 OSD 入口均存在且非空，避免误嵌入非桌面 `dist/`。
#[cfg(all(desktop, not(debug_assertions)))]
const _: () = {
    assert!(!include_bytes!("../../../dist/index.html").is_empty());
    assert!(!include_bytes!("../../../dist/osd-lyrics.html").is_empty());
};

#[cfg(not(desktop))]
#[derive(RustEmbed)]
#[folder = "../dist/"]
#[exclude = "osd-lyrics.html"]
#[exclude = "assets/osd-lyrics-*"]
#[cfg_attr(debug_assertions, allow_missing = true)]
struct Dist;

#[cfg(all(not(desktop), not(debug_assertions)))]
const _: () = {
    assert!(!include_bytes!("../../../dist/index.html").is_empty());
};

pub(super) fn is_html_entry(path: &str) -> bool {
    matches!(path, INDEX_HTML_PATH | OSD_HTML_PATH)
}

pub(super) fn static_response(
    path: &str,
    lookup: impl Fn(&str) -> Option<Cow<'static, [u8]>>,
) -> Response {
    match lookup(path) {
        Some(data) => {
            if is_html_entry(path) {
                (
                    [
                        (header::CONTENT_TYPE, content_type(path)),
                        (header::CACHE_CONTROL, "no-store".to_string()),
                    ],
                    data,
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
                    data,
                )
                    .into_response()
            } else {
                ([(header::CONTENT_TYPE, content_type(path))], data).into_response()
            }
        }
        // SPA 路由（无扩展名，如直接访问 /library）回退到 index.html
        None if is_spa_route(path) => match lookup(INDEX_HTML_PATH) {
            Some(data) => (
                [
                    (header::CONTENT_TYPE, "text/html; charset=utf-8".to_string()),
                    (header::CACHE_CONTROL, "no-store".to_string()),
                ],
                data,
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

pub(super) async fn static_handler(uri: Uri) -> impl IntoResponse {
    let path = uri.path().trim_start_matches('/');
    let path = if path.is_empty() {
        INDEX_HTML_PATH
    } else {
        path
    };
    static_response(path, |asset| Dist::get(asset).map(|file| file.data))
}

pub(super) fn is_hashed_asset(path: &str) -> bool {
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
pub(super) fn content_type(path: &str) -> String {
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
pub(super) fn is_spa_route(path: &str) -> bool {
    !path.contains('.')
}
