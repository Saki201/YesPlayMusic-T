//! 本地媒体与共享 Range/ETag 文件流交付域
//!
//! 职责边界：
//! - `/local/audio`：按本地白名单 ID 流式输出音频（支持 HTTP 206 Range / 416 / If-Range / ETag）
//! - `/local/cover`：按需提取本地内嵌封面图
//! - `/local/lyric`：返回与在线歌词同构的多通道歌词 JSON
//! - `/local/custom-bg`：提供同源本地自定义背景图
//! - 对 `server::audio_proxy` 共享 `range_validator_matches` 与 `local_audio_response_with_guard`，
//!   使播放缓存命中与本地曲目遵循完全一致的 Range、ETag 与会话撤销语义

use axum::{
    body::Body,
    extract::Query,
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use serde::Deserialize;
use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncSeekExt};

use super::app_handle;

pub(super) const LOCAL_READ_CHUNK: usize = 64 * 1024;

#[derive(Deserialize)]
pub(super) struct LocalIdQuery {
    pub(super) id: Option<String>,
}

pub(super) fn parse_byte_range(range_header: &str, total: u64) -> Option<(u64, u64)> {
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

pub(super) fn range_validator_matches(headers: &HeaderMap, etag: Option<&str>) -> bool {
    headers.get(header::IF_RANGE).is_none_or(|requested| {
        etag.is_some_and(|current| requested.as_bytes() == current.as_bytes())
    })
}

pub(super) fn local_audio_mime(ext: &str) -> &'static str {
    match ext {
        "mp3" => "audio/mpeg",
        "flac" => "audio/flac",
        "wav" => "audio/wav",
        "m4a" | "aac" => "audio/mp4",
        "ogg" => "audio/ogg",
        "opus" => "audio/opus",
        _ => "application/octet-stream",
    }
}

/// 本地音频文件流（仅限扫描白名单 ID，支持 HTTP 206 Range 拖动进度）
pub(super) async fn local_audio_handler(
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
    let mime = local_audio_mime(entry.ext.as_str());

    local_audio_response(file, total, mime, &headers, None).await
}

pub(super) async fn local_audio_response(
    file: tokio::fs::File,
    total: u64,
    mime: &str,
    headers: &HeaderMap,
    etag: Option<&str>,
) -> Response {
    local_audio_response_with_guard(file, total, mime, headers, etag, None).await
}

pub(super) async fn local_audio_response_with_guard(
    mut file: tokio::fs::File,
    total: u64,
    mime: &str,
    headers: &HeaderMap,
    etag: Option<&str>,
    session_guard: Option<crate::playback::cache::Media>,
) -> Response {
    let range = if let Some(header) = headers
        .get(header::RANGE)
        .filter(|_| range_validator_matches(headers, etag))
    {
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
    if let Some(etag) = etag {
        response = response.header(header::ETAG, etag);
    }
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
            session_guard,
        }))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

struct LocalAudioStream {
    reader: tokio::io::Take<tokio::fs::File>,
    buffer: Vec<u8>,
    session_guard: Option<crate::playback::cache::Media>,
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
        if stream
            .session_guard
            .as_ref()
            .is_some_and(|media| !media.active())
        {
            stream.reader.set_limit(0);
            return Poll::Ready(Some(Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "playback session revoked",
            ))));
        }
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
pub(super) async fn local_cover_handler(Query(q): Query<LocalIdQuery>) -> impl IntoResponse {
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

pub(super) fn local_lyric_payload(lyric: Option<Value>) -> Value {
    lyric.unwrap_or_else(|| crate::lyrics::read(""))
}

/// 本地歌词与在线歌词共用同一套通道格式。
pub(super) async fn local_lyric_handler(Query(q): Query<LocalIdQuery>) -> Json<Value> {
    let lyric = match (app_handle(), q.id) {
        (Some(app), Some(id)) => crate::local_music::read_lyric(app, &id).await,
        _ => None,
    };
    Json(local_lyric_payload(lyric))
}

/// 本地自定义背景图片（来自配置目录 custom-bg.*，同源提供避免把大图塞进 localStorage / JS 堆）
pub(super) async fn local_custom_bg_handler() -> impl IntoResponse {
    let Some(app) = app_handle().cloned() else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let image =
        tauri::async_runtime::spawn_blocking(move || crate::ipc::read_custom_background_file(&app))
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
