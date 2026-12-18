//! 同源流式音频代理域
//!
//! 职责边界：
//! - `/audio-proxy?token=...`：使用短期签名凭据代理受控外链与播放缓存命中/捕获
//! - `/audio-proxy?url=...`：兼容旧版 Web Audio 均衡器同源代理，严格经 `net_guard` 校验公网 URL
//! - 全程守住 MIME 白名单、206 Range / Content-Range / Content-Length 联合校验、首部音频魔数嗅探、
//!   上游 ETag 变化检测、播放缓存回落复用 `local_media` 流及会话撤销即时中断

use axum::{
    body::Body,
    extract::Query,
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use std::sync::Arc;
use tauri::Manager;

use super::{
    app_handle,
    local_media::{local_audio_response_with_guard, range_validator_matches},
};

#[derive(Deserialize)]
pub(super) struct AudioProxyQuery {
    pub(super) url: Option<String>,
    pub(super) token: Option<String>,
}

pub(super) fn validated_upstream_range(
    content_range: Option<&HeaderValue>,
    request_start: u64,
    content_length: Option<&HeaderValue>,
    expected_total: Option<u64>,
) -> Option<(u64, u64, u64)> {
    let (start, end, total) = content_range?
        .to_str()
        .ok()
        .and_then(crate::download::parse_content_range_strict)?;
    if start != request_start || expected_total.is_some_and(|expected| expected != total) {
        return None;
    }
    if let Some(length) = content_length {
        let length = length.to_str().ok()?.parse::<u64>().ok()?;
        if length != end - start + 1 {
            return None;
        }
    }
    Some((start, end, total))
}

/// 同源流式音频代理：
/// - 支持短期音频凭据 `?token=...`（用于 LX 自定义源或携带定制请求头的受控外链）
/// - 兼容旧版 `?url=...`（启用 Web Audio 10 段均衡器时绕过外部音频 CDN CORS 限制）
/// - 全程经 `net_guard` 逐跳验证公网 IP 与重定向，并拒绝 HTML/JS/JSON 等非音频同源回显
pub(super) async fn audio_proxy_handler(
    Query(q): Query<AudioProxyQuery>,
    headers: HeaderMap,
) -> Response {
    let app = app_handle();
    let cache = app.map(|app| {
        app.state::<Arc<crate::playback::cache::AudioCache>>()
            .inner()
            .clone()
    });
    let proxy = app.and_then(crate::settings::current_proxy_uri);
    audio_proxy_request(q, headers, cache, proxy).await
}

pub(super) async fn audio_proxy_request(
    q: AudioProxyQuery,
    mut headers: HeaderMap,
    cache: Option<Arc<crate::playback::cache::AudioCache>>,
    configured_proxy: Option<String>,
) -> Response {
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

    // 缓存授权绑定完整文件摘要，下载流与缓存命中使用同一个下游验证器。
    let local_etag = match &proxy {
        AudioProxyRoute::Playback(media) => Some(media.etag()),
        _ => None,
    };
    if local_etag.is_some() && !range_validator_matches(&headers, local_etag.as_deref()) {
        headers.remove(header::RANGE);
    }
    // Range 和 If-Range 按当前解码器的位置设置，签发音源时的旧偏移不能复用。
    extra_headers.retain(|(name, _)| {
        !name.eq_ignore_ascii_case("range") && !name.eq_ignore_ascii_case("if-range")
    });
    if let Some(value) = headers
        .get(header::RANGE)
        .and_then(|value| value.to_str().ok())
    {
        extra_headers.push(("Range".into(), value.to_owned()));
        let validator = match &proxy {
            AudioProxyRoute::Playback(media) => media.upstream_etag(),
            _ => headers
                .get(header::IF_RANGE)
                .and_then(|value| value.to_str().ok())
                .map(str::to_owned),
        };
        if let Some(validator) = validator {
            extra_headers.push(("If-Range".into(), validator));
        }
    }
    let client_range_start: Option<u64> = headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .and_then(|r| {
            let trimmed = r.trim();
            // 仅解析单一标准 bytes=<start>-[end] 请求起始偏移
            let spec = trimmed.strip_prefix("bytes=")?;
            if spec.contains(',') {
                return None;
            }
            let (start_s, _) = spec.split_once('-')?;
            start_s.trim().parse::<u64>().ok()
        });

    let mut capture = None;
    let proxy_uri = match proxy {
        AudioProxyRoute::Playback(media) => {
            let Some(cache) = cache.filter(|_| media.active()) else {
                return StatusCode::FORBIDDEN.into_response();
            };
            let reader = cache.clone();
            let lookup = media.clone();
            let cached = tokio::task::spawn_blocking(move || reader.open(&lookup)).await;
            if !media.active() {
                return StatusCode::FORBIDDEN.into_response();
            }
            if let Ok(Some((file, mime))) = cached {
                let file = tokio::fs::File::from_std(file);
                return local_audio_response_with_guard(
                    file,
                    media.size,
                    mime,
                    &headers,
                    local_etag.as_deref(),
                    Some(media),
                )
                .await;
            }
            capture = Some((cache, media));
            configured_proxy
        }
        AudioProxyRoute::Explicit(proxy) => proxy,
        AudioProxyRoute::Configured => configured_proxy,
    };

    // 使用流式空闲超时（30s read_timeout，无总时长截断），避免慢速长无损流被中途掐断
    let spec = crate::net_guard::SafeRequestSpec::streaming(target_url, extra_headers, proxy_uri);

    let Ok((mut resp, _final_url)) = crate::net_guard::execute_safe_request(spec).await else {
        return StatusCode::BAD_GATEWAY.into_response();
    };

    if let Some((_, media)) = &capture {
        let etag = resp
            .headers()
            .get(header::ETAG)
            .and_then(|value| value.to_str().ok());
        if !media.observe_upstream_etag(etag) {
            return (StatusCode::BAD_GATEWAY, "upstream audio content changed").into_response();
        }
    }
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
    let etag = local_etag
        .as_deref()
        .map(|etag| HeaderValue::from_str(etag).expect("摘要和长度组成有效 ETag"))
        .or_else(|| resp.headers().get(header::ETAG).cloned());
    let last_modified = resp.headers().get(header::LAST_MODIFIED).cloned();
    let mut final_ct = if is_audio_mime {
        Some(ct_raw.to_string())
    } else {
        None
    };

    // 根据客户端请求 Range 与上游实际状态/Content-Range 联合校验：
    // - 客户端未发 Range 却返回 206，或 206 起始偏移与客户端请求不符 -> 直接拒绝（杜绝伪造非零 206 绕过魔数嗅探）；
    // - HTTP 200 或 206 start==0 -> 强制预读并做音频容器魔数校验；
    // - 仅当客户端显式请求非 0 起始 Range 且上游 206 起始偏移精确匹配时才跳过首部魔数嗅探。
    let expected_total = capture.as_ref().map(|(_, media)| media.size);
    let needs_magic_sniff = if status_u16 == 206 {
        let Some(req_start) = client_range_start else {
            return (
                StatusCode::BAD_GATEWAY,
                "unexpected 206 without client range",
            )
                .into_response();
        };
        let Some((start, _end, _total)) = validated_upstream_range(
            content_range.as_ref(),
            req_start,
            resp.headers().get(header::CONTENT_LENGTH),
            expected_total,
        ) else {
            return (StatusCode::BAD_GATEWAY, "invalid upstream content-range").into_response();
        };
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

    // 只收完整响应。拖动进度产生的非完整 Range 直接透传。
    let stream_guard = capture.as_ref().map(|(_, media)| media.clone());
    let body_guard = stream_guard.clone();
    let mut writer = if let Some((cache, media)) = capture {
        if !media.active() {
            return StatusCode::FORBIDDEN.into_response();
        }
        let complete = if status_u16 == 206 {
            content_range
                .as_ref()
                .and_then(|v| v.to_str().ok())
                .and_then(crate::download::parse_content_range_strict)
                == Some((0, media.size - 1, media.size))
        } else {
            // 魔数嗅探可能已消费整个短流，因此完整性判断读取响应头快照。
            content_length
                .as_ref()
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.parse::<u64>().ok())
                .is_none_or(|length| length == media.size)
        };
        if complete {
            cache.capture(media)
        } else {
            None
        }
    } else {
        None
    };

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

    if let Some(v) = etag {
        builder = builder.header(header::ETAG, v);
    }
    if let Some(v) = last_modified {
        builder = builder.header(header::LAST_MODIFIED, v);
    }

    // 通过有界通道拼接预读首块与后续流，且将上游读错误原样透传给流消费者而非误报 EOF
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<axum::body::Bytes, std::io::Error>>(1);
    tauri::async_runtime::spawn(async move {
        // Bytes 共享底层缓冲区。写盘落后时放弃本次缓存，播放不等待磁盘。
        let mut prefix = prefix_chunks.into_iter();
        loop {
            if stream_guard.as_ref().is_some_and(|media| !media.active()) {
                return;
            }
            let chunk = match prefix.next() {
                Some(bytes) => Ok(Some(bytes)),
                None => match stream_guard.as_ref() {
                    Some(media) => tokio::select! {
                        biased;
                        _ = media.wait_inactive() => return,
                        chunk = resp.chunk() => chunk,
                    },
                    None => resp.chunk().await,
                },
            };
            match chunk {
                Ok(Some(c)) => {
                    if stream_guard.as_ref().is_some_and(|media| !media.active()) {
                        return;
                    }
                    if writer
                        .as_ref()
                        .is_some_and(|w| w.try_send(c.clone()).is_err())
                    {
                        writer = None;
                    }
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

    let stream = futures_stream_from_mpsc(rx, body_guard);
    builder
        .body(Body::from_stream(stream))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

pub(super) struct MpscByteStream {
    receiver: tokio::sync::mpsc::Receiver<Result<axum::body::Bytes, std::io::Error>>,
    session_guard: Option<crate::playback::cache::Media>,
}

impl futures_core::Stream for MpscByteStream {
    type Item = Result<axum::body::Bytes, std::io::Error>;
    fn poll_next(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        let stream = self.get_mut();
        if stream
            .session_guard
            .as_ref()
            .is_some_and(|media| !media.active())
        {
            return std::task::Poll::Ready(Some(Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "playback session revoked",
            ))));
        }
        stream.receiver.poll_recv(cx)
    }
}

pub(super) fn futures_stream_from_mpsc(
    rx: tokio::sync::mpsc::Receiver<Result<axum::body::Bytes, std::io::Error>>,
    session_guard: Option<crate::playback::cache::Media>,
) -> MpscByteStream {
    MpscByteStream {
        receiver: rx,
        session_guard,
    }
}
