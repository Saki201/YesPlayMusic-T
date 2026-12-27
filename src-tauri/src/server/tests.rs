use axum::{
    body::Body,
    extract::Query,
    http::{header, HeaderMap, HeaderValue, StatusCode},
    response::IntoResponse,
    routing::get,
    Json, Router,
};
use futures_core::Stream;
use serde_json::{json, Value};
use std::{
    borrow::Cow,
    future::poll_fn,
    io::{BufRead, BufReader, Write},
    pin::Pin,
    sync::Arc,
    time::{Duration, Instant},
};

use super::{
    audio_proxy::{
        audio_proxy_handler, audio_proxy_request, futures_stream_from_mpsc,
        validated_upstream_range, AudioProxyQuery,
    },
    auth_compat::{classify_path, LoginCompatAction, MAX_LOGIN_COMPAT_BODY_BYTES},
    bind_listener_for_test,
    local_media::{
        local_audio_response, local_audio_response_with_guard, local_lyric_payload,
        parse_byte_range, LOCAL_READ_CHUNK,
    },
    router::{build_router_with_ncm, is_allowed_origin, merge_cookies},
    static_assets::{content_type, is_hashed_asset, static_response, NON_DESKTOP_OSD_EXCLUDES},
    INDEX_HTML_PATH, LOCAL_ORIGIN, OSD_HTML_PATH, PLAYER_STATE, SERVER_ADDR,
};

async fn spawn_router(app: Router) -> (String, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let handle = tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    (base, handle)
}

#[tokio::test]
async fn media_stream_stops_after_the_session_is_revoked() {
    let root =
        std::env::temp_dir().join(format!("ypm-revoked-stream-{:016x}", rand::random::<u64>()));
    let (_cache, media, session) =
        crate::playback::cache::proxy_fixture(root.clone(), b"fLaC test audio");
    let (sender, receiver) = tokio::sync::mpsc::channel(1);
    sender
        .send(Ok(axum::body::Bytes::from_static(b"old audio")))
        .await
        .unwrap();
    let mut stream = futures_stream_from_mpsc(receiver, Some(media));

    session.revoke();
    let error = poll_fn(|context| Pin::new(&mut stream).poll_next(context))
        .await
        .unwrap()
        .unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn rejects_partial_responses_with_inconsistent_length_or_total() {
    let content_range = HeaderValue::from_static("bytes 16-127/128");
    let correct_length = HeaderValue::from_static("112");
    let short_length = HeaderValue::from_static("20");
    assert_eq!(
        validated_upstream_range(Some(&content_range), 16, Some(&correct_length), Some(128),),
        Some((16, 127, 128))
    );
    assert_eq!(
        validated_upstream_range(Some(&content_range), 16, Some(&short_length), Some(128)),
        None
    );
    assert_eq!(
        validated_upstream_range(Some(&content_range), 16, None, Some(129)),
        None
    );
    assert_eq!(
        validated_upstream_range(Some(&content_range), 15, None, Some(128)),
        None
    );
}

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
    let path = std::env::temp_dir().join(format!("ypm-audio-{:016x}.flac", rand::random::<u64>()));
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
            let (start, end) = parse_byte_range(span, bytes.len() as u64).unwrap();
            (start as usize, end as usize)
        } else {
            (0, bytes.len() - 1)
        };
        let file = tokio::fs::File::open(&path).await.unwrap();
        let res =
            local_audio_response(file, bytes.len() as u64, "audio/flac", &headers, None).await;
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
        while let Some(chunk) = poll_fn(|cx| Stream::poll_next(Pin::new(&mut stream), cx)).await {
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
    let res = local_audio_response(file, bytes.len() as u64, "audio/flac", &headers, None).await;
    assert_eq!(res.status(), StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(
        res.headers()[header::CONTENT_RANGE],
        format!("bytes */{}", bytes.len())
    );
    tokio::fs::remove_file(path).await.unwrap();
}

#[tokio::test]
async fn local_audio_range_and_if_range_etag_semantics() {
    assert_eq!(parse_byte_range("bytes=0-10", 0), None);
    assert_eq!(parse_byte_range("bytes=10-5", 100), None);
    assert_eq!(parse_byte_range("bytes=100-110", 100), None);
    assert_eq!(parse_byte_range("bytes=90-999", 100), Some((90, 99)));
    assert_eq!(parse_byte_range("bytes=-500", 100), Some((0, 99)));
    assert_eq!(parse_byte_range("items=0-10", 100), None);

    let path = std::env::temp_dir().join(format!(
        "ypm-etag-range-{:016x}.flac",
        rand::random::<u64>()
    ));
    let payload: Vec<u8> = (0..128u8).collect();
    tokio::fs::write(&path, &payload).await.unwrap();

    // 匹配 If-Range 与 ETag -> 206 Partial Content
    let mut headers = HeaderMap::new();
    headers.insert(header::RANGE, HeaderValue::from_static("bytes=16-31"));
    headers.insert(header::IF_RANGE, HeaderValue::from_static("\"etag-v1\""));
    let file = tokio::fs::File::open(&path).await.unwrap();
    let res = local_audio_response(
        file,
        payload.len() as u64,
        "audio/flac",
        &headers,
        Some("\"etag-v1\""),
    )
    .await;
    assert_eq!(res.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(res.headers()[header::ETAG], "\"etag-v1\"");
    assert_eq!(res.headers()[header::CONTENT_RANGE], "bytes 16-31/128");
    let body = axum::body::to_bytes(res.into_body(), 1024).await.unwrap();
    assert_eq!(&body[..], &payload[16..32]);

    // If-Range 与 ETag 不匹配 -> 200 OK 返回完整文件
    headers.insert(header::IF_RANGE, HeaderValue::from_static("\"etag-stale\""));
    let file = tokio::fs::File::open(&path).await.unwrap();
    let res = local_audio_response(
        file,
        payload.len() as u64,
        "audio/flac",
        &headers,
        Some("\"etag-v1\""),
    )
    .await;
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()[header::ETAG], "\"etag-v1\"");
    assert!(res.headers().get(header::CONTENT_RANGE).is_none());
    let body = axum::body::to_bytes(res.into_body(), 1024).await.unwrap();
    assert_eq!(&body[..], &payload[..]);

    // 无 ETag 但客户端携带 If-Range -> 200 OK 降级完整文件
    let file = tokio::fs::File::open(&path).await.unwrap();
    let res = local_audio_response(file, payload.len() as u64, "audio/flac", &headers, None).await;
    assert_eq!(res.status(), StatusCode::OK);
    assert!(res.headers().get(header::ETAG).is_none());

    // 越界 Range -> 416 Range Not Satisfiable
    let mut oob = HeaderMap::new();
    oob.insert(header::RANGE, HeaderValue::from_static("bytes=128-"));
    let file = tokio::fs::File::open(&path).await.unwrap();
    let res = local_audio_response(file, payload.len() as u64, "audio/flac", &oob, None).await;
    assert_eq!(res.status(), StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(res.headers()[header::CONTENT_RANGE], "bytes */128");

    // 撤销会话后 LocalAudioStream 立即停止读取
    let root = std::env::temp_dir().join(format!("ypm-local-guard-{:016x}", rand::random::<u64>()));
    let (_cache, media, session) = crate::playback::cache::proxy_fixture(root.clone(), &payload);
    let file = tokio::fs::File::open(&path).await.unwrap();
    let res = local_audio_response_with_guard(
        file,
        payload.len() as u64,
        "audio/flac",
        &HeaderMap::new(),
        Some("\"etag-v1\""),
        Some(media),
    )
    .await;
    session.revoke();
    let mut stream = res.into_body().into_data_stream();
    let err = poll_fn(|cx| Stream::poll_next(Pin::new(&mut stream), cx))
        .await
        .unwrap()
        .unwrap_err();
    assert!(err.to_string().contains("playback session revoked"));

    let _ = std::fs::remove_dir_all(root);
    tokio::fs::remove_file(path).await.unwrap();
}

#[tokio::test]
async fn audio_proxy_preserves_range_validators_and_raw_bytes() {
    use crate::net_guard::{register_audio_grant_with_proxy, AudioProxyRoute};

    let upstream = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let proxy = format!("http://{}", upstream.local_addr().unwrap());
    let bytes = [b"fLaC".as_slice(), &[7; 124]].concat();
    let expected = bytes.clone();
    let worker = std::thread::spawn(move || {
        for offset in [0, 16] {
            let (mut socket, _) = upstream.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut lines = BufReader::new(&socket).lines().map(Result::unwrap);
            assert_eq!(
                lines.next().unwrap(),
                "GET http://cdn.example.com/audio HTTP/1.1"
            );
            let headers: Vec<_> = lines.take_while(|line| !line.is_empty()).collect();
            assert!(headers
                .iter()
                .any(|line| line.eq_ignore_ascii_case("accept-encoding: identity")));
            assert!(headers
                .iter()
                .any(|line| line.eq_ignore_ascii_case(&format!("range: bytes={offset}-"))));
            let validators: Vec<_> = headers
                .iter()
                .filter(|line| line.starts_with("if-range:"))
                .collect();
            if offset == 0 {
                assert!(validators.is_empty());
            } else {
                assert_eq!(validators, [&String::from("if-range: \"audio-v1\"")]);
            }
            write!(
                socket,
                "HTTP/1.1 206 Partial Content\r\nContent-Type: audio/flac\r\nContent-Length: {}\r\nContent-Range: bytes {offset}-127/128\r\nETag: \"audio-v1\"\r\nLast-Modified: Wed, 16 Dec 2026 00:00:00 GMT\r\nConnection: close\r\n\r\n",
                bytes.len() - offset
            )
            .unwrap();
            socket.write_all(&bytes[offset..]).unwrap();
        }
    });
    let token = register_audio_grant_with_proxy(
        "http://cdn.example.com/audio".to_string(),
        vec![
            ("Range".into(), "bytes=99-".into()),
            ("If-Range".into(), "\"old\"".into()),
        ],
        AudioProxyRoute::Explicit(Some(proxy)),
    );
    let app = Router::new().route("/audio-proxy", get(audio_proxy_handler));
    let (base, server) = spawn_router(app).await;
    let url = format!("{base}/audio-proxy?token={token}");
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    for offset in [0, 16] {
        let mut request = client
            .get(&url)
            .header(header::RANGE, format!("bytes={offset}-"));
        if offset > 0 {
            request = request.header(header::IF_RANGE, "\"audio-v1\"");
        }
        let response = request.send().await.unwrap();
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(response.headers()[header::ETAG], "\"audio-v1\"");
        assert_eq!(
            response.headers()[header::LAST_MODIFIED],
            "Wed, 16 Dec 2026 00:00:00 GMT"
        );
        assert_eq!(
            response.bytes().await.unwrap().as_ref(),
            &expected[offset..]
        );
    }
    server.abort();
    worker.join().unwrap();
}

#[tokio::test]
async fn cache_hit_keeps_the_stream_validator_and_decides_if_range_locally() {
    use crate::net_guard::{register_audio_grant_with_proxy, AudioProxyRoute};

    let upstream = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let proxy = format!("http://{}", upstream.local_addr().unwrap());
    let bytes = [b"fLaC".as_slice(), &[7; 124]].concat();
    let expected = bytes.clone();
    let worker = std::thread::spawn(move || {
        for (offset, ranged, validator) in [
            (0, false, None),
            (16, true, Some("\"cdn-1\"")),
            (0, false, None),
        ] {
            let (mut socket, _) = upstream.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let headers: Vec<_> = BufReader::new(&socket)
                .lines()
                .map(Result::unwrap)
                .take_while(|line| !line.is_empty())
                .collect();
            assert!(headers
                .iter()
                .any(|line| line.eq_ignore_ascii_case("accept-encoding: identity")));
            assert_eq!(
                headers.iter().any(|line| line.starts_with("range:")),
                ranged
            );
            if let Some(expected) = validator {
                assert!(headers
                    .iter()
                    .any(|line| line.eq_ignore_ascii_case(&format!("if-range: {expected}"))));
            } else {
                assert!(!headers.iter().any(|line| line.starts_with("if-range:")));
            }
            if ranged {
                write!(
                    socket,
                    "HTTP/1.1 206 Partial Content\r\nContent-Type: audio/flac\r\nContent-Length: {}\r\nContent-Range: bytes 16-127/128\r\nETag: \"cdn-1\"\r\nConnection: close\r\n\r\n",
                    bytes.len() - offset
                )
                .unwrap();
            } else {
                write!(
                    socket,
                    "HTTP/1.1 200 OK\r\nContent-Type: audio/flac\r\nContent-Length: {}\r\nETag: \"cdn-1\"\r\nConnection: close\r\n\r\n",
                    bytes.len()
                )
                .unwrap();
            }
            socket.write_all(&bytes[offset..]).unwrap();
        }
    });
    let root = std::env::temp_dir().join(format!("ypm-proxy-cache-{:016x}", rand::random::<u64>()));
    let (cache, media, _session_sender) =
        crate::playback::cache::proxy_fixture(root.clone(), &expected);
    cache.set_test_enabled(false);
    let etag = media.etag();
    let cache = Arc::new(cache);
    let token = register_audio_grant_with_proxy(
        "http://cdn.example.com/audio".into(),
        vec![
            ("Range".into(), "bytes=99-".into()),
            ("If-Range".into(), "\"old\"".into()),
        ],
        AudioProxyRoute::Playback(media.clone()),
    );
    let route_cache = cache.clone();
    let route_proxy = proxy.clone();
    let app = Router::new().route(
        "/audio-proxy",
        get(
            move |Query(q): Query<AudioProxyQuery>, headers: HeaderMap| {
                let cache = route_cache.clone();
                let proxy = route_proxy.clone();
                async move { audio_proxy_request(q, headers, Some(cache), Some(proxy)).await }
            },
        ),
    );
    let (base, server) = spawn_router(app).await;
    let url = format!("{base}/audio-proxy?token={token}");
    let client = reqwest::Client::builder().no_proxy().build().unwrap();

    let first = client.get(&url).send().await.unwrap();
    assert_eq!(first.status(), StatusCode::OK);
    assert_eq!(first.headers()[header::ETAG], etag);
    assert_eq!(first.bytes().await.unwrap().as_ref(), expected.as_slice());

    let ranged = client
        .get(&url)
        .header(header::RANGE, "bytes=16-")
        .header(header::IF_RANGE, &etag)
        .send()
        .await
        .unwrap();
    assert_eq!(ranged.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(ranged.headers()[header::ETAG], etag);
    assert_eq!(ranged.bytes().await.unwrap().as_ref(), &expected[16..]);

    cache.set_test_enabled(true);
    let filled = client.get(&url).send().await.unwrap();
    assert_eq!(filled.status(), StatusCode::OK);
    assert_eq!(filled.headers()[header::ETAG], etag);
    assert_eq!(filled.bytes().await.unwrap().as_ref(), expected.as_slice());
    worker.join().unwrap();

    let deadline = Instant::now() + Duration::from_secs(5);
    while cache.open(&media).is_none() {
        assert!(Instant::now() < deadline, "完整播放流应提交缓存");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    for (validator, offset, status) in [
        (etag.as_str(), 16, StatusCode::PARTIAL_CONTENT),
        ("\"other-content\"", 0, StatusCode::OK),
    ] {
        let response = client
            .get(&url)
            .header(header::RANGE, "bytes=16-")
            .header(header::IF_RANGE, validator)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), status);
        assert_eq!(response.headers()[header::ETAG], etag);
        assert_eq!(
            response.bytes().await.unwrap().as_ref(),
            &expected[offset..]
        );
    }
    server.abort();
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn audio_proxy_rejects_bad_inputs_forged_content_and_probes_generic_binary() {
    use crate::net_guard::{register_audio_grant_with_proxy, AudioProxyRoute};

    // 1. 缺参、无效 token、私有环回 URL 均被拒绝
    let missing = audio_proxy_request(
        AudioProxyQuery {
            url: None,
            token: None,
        },
        HeaderMap::new(),
        None,
        None,
    )
    .await;
    assert_eq!(missing.status(), StatusCode::BAD_REQUEST);

    let invalid_token = audio_proxy_request(
        AudioProxyQuery {
            url: None,
            token: Some("nonexistent-token".into()),
        },
        HeaderMap::new(),
        None,
        None,
    )
    .await;
    assert_eq!(invalid_token.status(), StatusCode::FORBIDDEN);

    let loopback_url = audio_proxy_request(
        AudioProxyQuery {
            url: Some("http://127.0.0.1:27232/player".into()),
            token: None,
        },
        HeaderMap::new(),
        None,
        None,
    )
    .await;
    assert_eq!(loopback_url.status(), StatusCode::FORBIDDEN);

    // 2. 通过本地代理模拟 5 种上游响应，全离线验证安全与魔数探测契约
    let upstream = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let proxy = format!("http://{}", upstream.local_addr().unwrap());
    let flac_bytes = [b"fLaC".as_slice(), &[3; 92]].concat();
    let expected_flac = flac_bytes.clone();
    let worker = std::thread::spawn(move || {
        let responses: Vec<Vec<u8>> = vec![
            // case 0: 非音频 MIME (text/html)
            b"HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: 16\r\nConnection: close\r\n\r\n<html>xss</html>".to_vec(),
            // case 1: 通用二进制但魔数非法
            b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: 32\r\nConnection: close\r\n\r\nnot-an-audio-container-payload!!".to_vec(),
            // case 2: 客户端无 Range 却伪造 206
            b"HTTP/1.1 206 Partial Content\r\nContent-Type: audio/flac\r\nContent-Range: bytes 16-47/128\r\nContent-Length: 32\r\nConnection: close\r\n\r\n0123456789abcdef0123456789abcdef".to_vec(),
            // case 3: 上游 416 透传
            b"HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */128\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
            // case 4: 通用二进制 + 合法 fLaC 魔数 -> 探测补全 audio/flac
            [
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    flac_bytes.len()
                )
                .into_bytes(),
                flac_bytes,
            ]
            .concat(),
        ];

        for raw in responses {
            let (mut socket, _) = upstream.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let _headers: Vec<_> = BufReader::new(&socket)
                .lines()
                .map(Result::unwrap)
                .take_while(|line| !line.is_empty())
                .collect();
            socket.write_all(&raw).unwrap();
        }
    });

    let token = register_audio_grant_with_proxy(
        "http://cdn.example.com/check".to_string(),
        vec![],
        AudioProxyRoute::Explicit(Some(proxy)),
    );

    let html_res = audio_proxy_request(
        AudioProxyQuery {
            url: None,
            token: Some(token.clone()),
        },
        HeaderMap::new(),
        None,
        None,
    )
    .await;
    assert_eq!(html_res.status(), StatusCode::BAD_GATEWAY);

    let bad_magic = audio_proxy_request(
        AudioProxyQuery {
            url: None,
            token: Some(token.clone()),
        },
        HeaderMap::new(),
        None,
        None,
    )
    .await;
    assert_eq!(bad_magic.status(), StatusCode::BAD_GATEWAY);

    let forged_206 = audio_proxy_request(
        AudioProxyQuery {
            url: None,
            token: Some(token.clone()),
        },
        HeaderMap::new(),
        None,
        None,
    )
    .await;
    assert_eq!(forged_206.status(), StatusCode::BAD_GATEWAY);

    let upstream_416 = audio_proxy_request(
        AudioProxyQuery {
            url: None,
            token: Some(token.clone()),
        },
        HeaderMap::new(),
        None,
        None,
    )
    .await;
    assert_eq!(upstream_416.status(), StatusCode::RANGE_NOT_SATISFIABLE);

    let probed_flac = audio_proxy_request(
        AudioProxyQuery {
            url: None,
            token: Some(token),
        },
        HeaderMap::new(),
        None,
        None,
    )
    .await;
    assert_eq!(probed_flac.status(), StatusCode::OK);
    assert_eq!(probed_flac.headers()[header::CONTENT_TYPE], "audio/flac");
    assert_eq!(
        probed_flac.headers()[header::X_CONTENT_TYPE_OPTIONS],
        "nosniff"
    );
    let body = axum::body::to_bytes(probed_flac.into_body(), 1024)
        .await
        .unwrap();
    assert_eq!(body.as_ref(), expected_flac.as_slice());

    worker.join().unwrap();
}

#[tokio::test]
async fn audio_proxy_rejects_upstream_etag_drift_for_playback_media() {
    use crate::net_guard::{register_audio_grant_with_proxy, AudioProxyRoute};

    let upstream = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let proxy = format!("http://{}", upstream.local_addr().unwrap());
    let bytes = [b"fLaC".as_slice(), &[9; 124]].concat();
    let worker = std::thread::spawn(move || {
        for (etag, offset) in [("\"upstream-v1\"", 0usize), ("\"upstream-v2\"", 16usize)] {
            let (mut socket, _) = upstream.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let _headers: Vec<_> = BufReader::new(&socket)
                .lines()
                .map(Result::unwrap)
                .take_while(|line| !line.is_empty())
                .collect();
            if offset == 0 {
                write!(
                    socket,
                    "HTTP/1.1 200 OK\r\nContent-Type: audio/flac\r\nContent-Length: {}\r\nETag: {etag}\r\nConnection: close\r\n\r\n",
                    bytes.len()
                )
                .unwrap();
            } else {
                write!(
                    socket,
                    "HTTP/1.1 206 Partial Content\r\nContent-Type: audio/flac\r\nContent-Length: {}\r\nContent-Range: bytes 16-127/128\r\nETag: {etag}\r\nConnection: close\r\n\r\n",
                    bytes.len() - offset
                )
                .unwrap();
            }
            socket.write_all(&bytes[offset..]).unwrap();
        }
    });

    let root = std::env::temp_dir().join(format!("ypm-etag-drift-{:016x}", rand::random::<u64>()));
    let (cache, media, _session) = crate::playback::cache::proxy_fixture(
        root.clone(),
        &[b"fLaC".as_slice(), &[9; 124]].concat(),
    );
    cache.set_test_enabled(false);
    let cache = Arc::new(cache);
    let etag = media.etag();
    let token = register_audio_grant_with_proxy(
        "http://cdn.example.com/drift".into(),
        vec![],
        AudioProxyRoute::Playback(media),
    );

    let first = audio_proxy_request(
        AudioProxyQuery {
            url: None,
            token: Some(token.clone()),
        },
        HeaderMap::new(),
        Some(cache.clone()),
        Some(proxy.clone()),
    )
    .await;
    assert_eq!(first.status(), StatusCode::OK);
    let _ = axum::body::to_bytes(first.into_body(), 1024).await.unwrap();

    let mut range_headers = HeaderMap::new();
    range_headers.insert(header::RANGE, HeaderValue::from_static("bytes=16-"));
    range_headers.insert(header::IF_RANGE, HeaderValue::from_str(&etag).unwrap());
    let second = audio_proxy_request(
        AudioProxyQuery {
            url: None,
            token: Some(token),
        },
        range_headers,
        Some(cache),
        Some(proxy),
    )
    .await;
    assert_eq!(second.status(), StatusCode::BAD_GATEWAY);

    worker.join().unwrap();
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn login_compat_path_classification_is_exact() {
    assert_eq!(
        classify_path("/login/qr/key"),
        LoginCompatAction::WrapQrAndInjectCookie
    );
    assert_eq!(
        classify_path("/login/qr/create/"),
        LoginCompatAction::WrapQrAndInjectCookie
    );
    for exact in [
        "/login",
        "/login/",
        "/login/cellphone",
        "/login/cellphone/sms",
        "/login/qr/check",
        "/login/refresh",
        "/login/status",
        "/logout",
    ] {
        assert_eq!(
            classify_path(exact),
            LoginCompatAction::InjectCookieOnly,
            "{exact}"
        );
    }
    for passthrough in [
        "/",
        "/login-extra",
        "/login/custom",
        "/login/qr/key/extra",
        "/logout/extra",
        "/song/url",
        "/playlist/detail",
    ] {
        assert_eq!(
            classify_path(passthrough),
            LoginCompatAction::PassThrough,
            "{passthrough}"
        );
    }
}

#[tokio::test]
async fn sms_route_accepts_only_same_origin_post_without_mixed_credentials() {
    let (base, server) = spawn_router(build_router_with_ncm(Router::new())).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let url = format!("{base}/api/login/cellphone/sms");
    let invalid = json!({
        "phone": "12345678", "countrycode": "852", "captcha": "001234", "password": "invalid"
    });
    for (origin, expected) in [
        ("https://example.com", StatusCode::FORBIDDEN),
        (LOCAL_ORIGIN, StatusCode::UNPROCESSABLE_ENTITY),
    ] {
        let response = client
            .post(&url)
            .header(header::ORIGIN, origin)
            .json(&invalid)
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), expected);
    }
    let response = client.get(&url).send().await.unwrap();
    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
    server.abort();
}

#[tokio::test]
async fn login_compat_rewrites_auth_responses_and_avoids_buffering_unrelated_streams() {
    let (non_login_tx, non_login_rx) =
        tokio::sync::mpsc::channel::<Result<axum::body::Bytes, std::io::Error>>(2);
    let non_login_rx = Arc::new(tokio::sync::Mutex::new(Some(non_login_rx)));

    let (poll_tx, poll_rx) =
        tokio::sync::mpsc::channel::<Result<axum::body::Bytes, std::io::Error>>(2);
    let poll_rx = Arc::new(tokio::sync::Mutex::new(Some(poll_rx)));

    let (err_tx, err_rx) =
        tokio::sync::mpsc::channel::<Result<axum::body::Bytes, std::io::Error>>(2);
    let err_rx = Arc::new(tokio::sync::Mutex::new(Some(err_rx)));

    let stub_ncm = Router::new()
        .route(
            "/login",
            get(|| async {
                let mut res = Json(json!({ "code": 200, "account": { "id": 42 } })).into_response();
                res.headers_mut()
                    .append(header::SET_COOKIE, HeaderValue::from_static("MUSIC_U=tok1; Path=/"));
                res.headers_mut()
                    .append(header::SET_COOKIE, HeaderValue::from_static("__csrf=csrf1; Path=/"));
                res
            }),
        )
        .route(
            "/login/cellphone",
            get(|| async {
                let mut res =
                    Json(json!({ "code": 200, "cookie": "PRESERVED=1" })).into_response();
                res.headers_mut()
                    .append(header::SET_COOKIE, HeaderValue::from_static("MUSIC_U=ignored"));
                res
            }),
        )
        .route(
            "/login/qr/key",
            get(|| async { Json(json!({ "code": 200, "unikey": "qr-key-123" })) }),
        )
        .route(
            "/login/qr/create",
            get(|| async {
                Json(json!({
                    "code": 200,
                    "data": { "qrurl": "https://music.163.com/login?codekey=qr-key-123", "qrimg": "" }
                }))
            }),
        )
        .route(
            "/login/qr/check",
            get({
                let poll_rx = poll_rx.clone();
                move || {
                    let poll_rx = poll_rx.clone();
                    async move {
                        let rx = poll_rx.lock().await.take().unwrap();
                        let stream = futures_stream_from_mpsc(rx, None);
                        axum::response::Response::builder()
                            .status(StatusCode::OK)
                            .header(header::CONTENT_TYPE, "application/json")
                            .body(Body::from_stream(stream))
                            .unwrap()
                    }
                }
            }),
        )
        .route(
            "/logout",
            get({
                let err_rx = err_rx.clone();
                move || {
                    let err_rx = err_rx.clone();
                    async move {
                        let rx = err_rx.lock().await.take().unwrap();
                        let stream = futures_stream_from_mpsc(rx, None);
                        axum::response::Response::builder()
                            .status(StatusCode::INTERNAL_SERVER_ERROR)
                            .header(header::CONTENT_TYPE, "application/json")
                            .header(header::SET_COOKIE, "MUSIC_U=; Max-Age=0")
                            .body(Body::from_stream(stream))
                            .unwrap()
                    }
                }
            }),
        )
        .route(
            "/login/refresh",
            get(|| async {
                let oversize = "a".repeat(MAX_LOGIN_COMPAT_BODY_BYTES + 32);
                let payload = format!(r#"{{"code":200,"pad":"{oversize}"}}"#);
                axum::response::Response::builder()
                    .status(StatusCode::OK)
                    .header(header::CONTENT_TYPE, "application/json")
                    .header(header::CONTENT_LENGTH, payload.len())
                    .header(header::SET_COOKIE, "MUSIC_U=oversize")
                    .body(Body::from(payload))
                    .unwrap()
            }),
        )
        .route(
            "/login-extra",
            get(|| async {
                let mut res = Json(json!({ "code": 200 })).into_response();
                res.headers_mut()
                    .append(header::SET_COOKIE, HeaderValue::from_static("MUSIC_U=nope"));
                res
            }),
        )
        .route(
            "/song/stream",
            get({
                let non_login_rx = non_login_rx.clone();
                move || {
                    let non_login_rx = non_login_rx.clone();
                    async move {
                        let rx = non_login_rx.lock().await.take().unwrap();
                        let stream = futures_stream_from_mpsc(rx, None);
                        axum::response::Response::builder()
                            .status(StatusCode::OK)
                            .header(header::CONTENT_TYPE, "application/json")
                            .body(Body::from_stream(stream))
                            .unwrap()
                    }
                }
            }),
        );

    let (base, server) = spawn_router(build_router_with_ncm(stub_ncm)).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();

    // 1. /api/login 合并 Set-Cookie 到 JSON cookie 字段
    let login_json: Value = client
        .get(format!("{base}/api/login"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        login_json["cookie"],
        "MUSIC_U=tok1; Path=/;;__csrf=csrf1; Path=/"
    );

    // 2. 已有 cookie 字段时保持原值不被覆盖
    let phone_json: Value = client
        .get(format!("{base}/api/login/cellphone"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(phone_json["cookie"], "PRESERVED=1");

    // 3. /api/login/qr/key 包装为 { code: 200, data: { ... } }
    let qr_key: Value = client
        .get(format!("{base}/api/login/qr/key"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(qr_key["code"], 200);
    assert_eq!(qr_key["data"]["unikey"], "qr-key-123");

    // 4. /api/login/qr/create 若上游已含 data 字段则不双重嵌套
    let qr_create: Value = client
        .get(format!("{base}/api/login/qr/create"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(qr_create["code"], 200);
    assert_eq!(
        qr_create["data"]["qrurl"],
        "https://music.163.com/login?codekey=qr-key-123"
    );

    // 5. 非精确白名单前缀路径 /api/login-extra 不应注入 cookie
    let extra_json: Value = client
        .get(format!("{base}/api/login-extra"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(extra_json.get("cookie").is_none());

    // 6. 无关路径流式响应不能被中间件全缓冲（通道未关闭即可立即收到响应头与首块）
    non_login_tx
        .send(Ok(axum::body::Bytes::from_static(br#"{"part":1,"#)))
        .await
        .unwrap();
    let mut non_login_resp = tokio::time::timeout(
        Duration::from_secs(2),
        client.get(format!("{base}/api/song/stream")).send(),
    )
    .await
    .expect("非登录路径不应等待全缓冲")
    .unwrap();
    let first_chunk = tokio::time::timeout(Duration::from_secs(2), non_login_resp.chunk())
        .await
        .expect("应立即流式收到首块")
        .unwrap()
        .unwrap();
    assert_eq!(&first_chunk[..], br#"{"part":1,"#);
    non_login_tx
        .send(Ok(axum::body::Bytes::from_static(br#""done":true}"#)))
        .await
        .unwrap();
    drop(non_login_tx);
    let second_chunk = non_login_resp.chunk().await.unwrap().unwrap();
    assert_eq!(&second_chunk[..], br#""done":true}"#);

    // 7. 无 Set-Cookie 的 /api/login/qr/check 轮询响应零缓冲流式直出
    poll_tx
        .send(Ok(axum::body::Bytes::from_static(br#"{"code":801"#)))
        .await
        .unwrap();
    let mut poll_resp = tokio::time::timeout(
        Duration::from_secs(2),
        client.get(format!("{base}/api/login/qr/check")).send(),
    )
    .await
    .expect("无 Set-Cookie 轮询不应全缓冲")
    .unwrap();
    let poll_first = tokio::time::timeout(Duration::from_secs(2), poll_resp.chunk())
        .await
        .expect("轮询应流式透传首块")
        .unwrap()
        .unwrap();
    assert_eq!(&poll_first[..], br#"{"code":801"#);
    poll_tx
        .send(Ok(axum::body::Bytes::from_static(br#"}"#)))
        .await
        .unwrap();
    drop(poll_tx);
    let _ = poll_resp.chunk().await.unwrap();

    // 8. 非 2xx 登录错误响应不缓冲、不改写
    err_tx
        .send(Ok(axum::body::Bytes::from_static(br#"{"code":500"#)))
        .await
        .unwrap();
    let mut err_resp = tokio::time::timeout(
        Duration::from_secs(2),
        client.get(format!("{base}/api/logout")).send(),
    )
    .await
    .expect("非 2xx 响应不应全缓冲")
    .unwrap();
    assert_eq!(err_resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let err_first = tokio::time::timeout(Duration::from_secs(2), err_resp.chunk())
        .await
        .expect("错误响应应直接流式透传")
        .unwrap()
        .unwrap();
    assert_eq!(&err_first[..], br#"{"code":500"#);
    drop(err_tx);

    // 9. Content-Length 超过上限的响应直接透传，保留 Set-Cookie 且不改写 body
    let oversize_resp = client
        .get(format!("{base}/api/login/refresh"))
        .send()
        .await
        .unwrap();
    assert_eq!(oversize_resp.status(), StatusCode::OK);
    assert_eq!(
        oversize_resp.headers()[header::SET_COOKIE],
        "MUSIC_U=oversize"
    );
    let oversize_json: Value = oversize_resp.json().await.unwrap();
    assert!(oversize_json.get("cookie").is_none());

    server.abort();
}

#[tokio::test]
async fn router_enforces_origin_security_and_public_route_contracts() {
    assert!(is_allowed_origin("http://127.0.0.1:27232"));
    assert!(is_allowed_origin("http://localhost:27232"));
    assert!(is_allowed_origin("http://localhost:2020"));
    assert!(is_allowed_origin("http://localhost:20201"));
    assert!(is_allowed_origin("http://127.0.0.1:2020"));
    assert!(is_allowed_origin("http://127.0.0.1:20208"));
    assert!(is_allowed_origin("null"));
    assert!(!is_allowed_origin("http://localhost:2020.evil.com"));
    assert!(!is_allowed_origin("https://evil.example"));

    let stub_ncm = Router::new().route("/ping", get(|| async { Json(json!({ "ok": true })) }));
    let (base, server) = spawn_router(build_router_with_ncm(stub_ncm)).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();

    // 受保护路由拒绝跨站 Origin 与伪造前缀域名
    for bad_origin in ["https://evil.example", "http://localhost:2020.evil.example"] {
        let res = client
            .get(format!("{base}/api/ping"))
            .header(header::ORIGIN, bad_origin)
            .send()
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::FORBIDDEN, "{bad_origin}");
    }

    // 无 Origin 但 Sec-Fetch-Site: cross-site -> 拒绝
    let cross_site = client
        .get(format!("{base}/local/lyric?id=abc"))
        .header("Sec-Fetch-Site", "cross-site")
        .send()
        .await
        .unwrap();
    assert_eq!(cross_site.status(), StatusCode::FORBIDDEN);

    // 合法本地 Origin 放行
    let allowed = client
        .get(format!("{base}/api/ping"))
        .header(header::ORIGIN, LOCAL_ORIGIN)
        .send()
        .await
        .unwrap();
    assert_eq!(allowed.status(), StatusCode::OK);

    // 公开路由 /player 即使带外部 Origin 仍可查询
    {
        let mut state = PLAYER_STATE.lock().unwrap_or_else(|e| e.into_inner());
        *state = json!({ "playing": true, "progress": 12.5 });
    }
    let player_res = client
        .get(format!("{base}/player"))
        .header(header::ORIGIN, "https://external-tool.example")
        .send()
        .await
        .unwrap();
    assert_eq!(player_res.status(), StatusCode::OK);
    let player_json: Value = player_res.json().await.unwrap();
    assert_eq!(player_json["playing"], true);

    // 公开路由 /lastfm/callback 校验空 token 与有效 token
    let lastfm_bad = client
        .get(format!("{base}/lastfm/callback"))
        .header("Sec-Fetch-Site", "cross-site")
        .send()
        .await
        .unwrap();
    assert_eq!(lastfm_bad.status(), StatusCode::BAD_REQUEST);

    let lastfm_ok = client
        .get(format!("{base}/lastfm/callback?token=demo-token"))
        .header("Sec-Fetch-Site", "cross-site")
        .send()
        .await
        .unwrap();
    assert_eq!(lastfm_ok.status(), StatusCode::OK);
    assert!(lastfm_ok.text().await.unwrap().contains("Last.fm 授权成功"));

    // /scrobble-eapi 参数门禁
    let bad_id = client
        .post(format!("{base}/scrobble-eapi"))
        .header(header::ORIGIN, LOCAL_ORIGIN)
        .json(&json!({ "id": 0, "time": 30 }))
        .send()
        .await
        .unwrap();
    assert_eq!(bad_id.status(), StatusCode::BAD_REQUEST);

    let bad_duration = client
        .post(format!("{base}/scrobble-eapi"))
        .header(header::ORIGIN, LOCAL_ORIGIN)
        .json(&json!({ "id": 12345, "action": "play", "time": 0 }))
        .send()
        .await
        .unwrap();
    assert_eq!(bad_duration.status(), StatusCode::BAD_REQUEST);

    server.abort();
}

#[tokio::test]
async fn local_lyric_route_and_structured_channels_keep_online_schema() {
    // 1. 路由层在未命中本地歌词时仍返回与在线接口同构的空通道对象
    let (base, server) = spawn_router(build_router_with_ncm(Router::new())).await;
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let res = client
        .get(format!("{base}/local/lyric?id=missing-track"))
        .header(header::ORIGIN, LOCAL_ORIGIN)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let fallback: Value = res.json().await.unwrap();
    assert_eq!(fallback["code"], 200);
    assert_eq!(fallback["lrc"]["lyric"], "");
    assert_eq!(fallback["tlyric"]["lyric"], "");
    server.abort();

    // 2. 多通道本地歌词（lrc / tlyric / romalrc / yrc / ytlrc / yromalrc）读回保持完整结构
    let raw = json!({
        "lrc": { "lyric": "[00:05.00]Hello" },
        "tlyric": { "lyric": "[00:05.00]你好" },
        "romalrc": { "lyric": "[00:05.00]he lo" },
        "yrc": { "lyric": "[5000,400](5000,400,0)Hello" },
        "ytlrc": { "lyric": "[00:05.00]你好" },
        "yromalrc": { "lyric": "[00:05.00]he lo" }
    });
    let exported = crate::lyrics::export(&raw, true).unwrap();
    let parsed = crate::lyrics::read(&exported);
    let payload = local_lyric_payload(Some(parsed));
    assert_eq!(payload["code"], 200);
    for channel in ["lrc", "tlyric", "romalrc", "yrc", "ytlrc", "yromalrc"] {
        assert_eq!(payload[channel], raw[channel], "channel={channel}");
    }

    let empty = local_lyric_payload(None);
    assert_eq!(empty["code"], 200);
    assert_eq!(empty["lrc"]["lyric"], "");
    assert_eq!(empty["tlyric"]["lyric"], "");
}

#[test]
fn immutable_caching_matches_vite_hashes() {
    assert!(is_hashed_asset("assets/index-x7-3BW_2.js"));
    assert!(is_hashed_asset("assets/osd-lyrics-B4WumX6Z.js"));
    assert!(!is_hashed_asset("assets/unhashed.css"));
    assert!(!is_hashed_asset("index.html"));
    assert!(!is_hashed_asset("osd-lyrics.html"));
    assert!(!is_hashed_asset("img/icons/icon-9bWcE73p.png"));
}

#[test]
fn static_entries_disable_caching_and_missing_osd_returns_404() {
    assert_eq!(LOCAL_ORIGIN, format!("http://{SERVER_ADDR}"));

    let desktop_lookup = |path: &str| match path {
        "index.html" => Some(Cow::Borrowed(b"<!doctype html>main".as_slice())),
        "osd-lyrics.html" => Some(Cow::Borrowed(b"<!doctype html>osd".as_slice())),
        "assets/osd-lyrics-B4WumX6Z.js" => Some(Cow::Borrowed(b"console.log(1)".as_slice())),
        "favicon.ico" => Some(Cow::Borrowed(b"ico".as_slice())),
        _ => None,
    };
    for entry in [INDEX_HTML_PATH, OSD_HTML_PATH] {
        let res = static_response(entry, desktop_lookup);
        assert_eq!(res.status(), StatusCode::OK, "{entry}");
        assert_eq!(
            res.headers()[header::CONTENT_TYPE],
            "text/html; charset=utf-8"
        );
        assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
    }
    let chunk = static_response("assets/osd-lyrics-B4WumX6Z.js", desktop_lookup);
    assert_eq!(chunk.status(), StatusCode::OK);
    assert_eq!(
        chunk.headers()[header::CONTENT_TYPE],
        "text/javascript; charset=utf-8"
    );
    assert_eq!(
        chunk.headers()[header::CACHE_CONTROL],
        "public, max-age=31536000, immutable"
    );
    let icon = static_response("favicon.ico", desktop_lookup);
    assert_eq!(icon.status(), StatusCode::OK);
    assert_eq!(icon.headers()[header::CONTENT_TYPE], "image/x-icon");
    assert!(icon.headers().get(header::CACHE_CONTROL).is_none());

    let android_lookup = |path: &str| match path {
        "index.html" => Some(Cow::Borrowed(b"<!doctype html>main".as_slice())),
        _ => None,
    };
    assert_eq!(
        static_response(OSD_HTML_PATH, android_lookup).status(),
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        static_response("assets/osd-lyrics-B4WumX6Z.js", android_lookup).status(),
        StatusCode::NOT_FOUND
    );
    let spa = static_response("library", android_lookup);
    assert_eq!(spa.status(), StatusCode::OK);
    assert_eq!(spa.headers()[header::CACHE_CONTROL], "no-store");

    let nested_spa = static_response("playlist/12345", android_lookup);
    assert_eq!(nested_spa.status(), StatusCode::OK);
    assert_eq!(nested_spa.headers()[header::CACHE_CONTROL], "no-store");

    // 缺少 index.html 时 SPA 路由明确返回 404
    let empty_lookup = |_path: &str| None;
    assert_eq!(
        static_response("library", empty_lookup).status(),
        StatusCode::NOT_FOUND
    );

    // 显式 Content-Type 映射回归
    assert_eq!(content_type("app.mjs"), "text/javascript; charset=utf-8");
    assert_eq!(content_type("style.css"), "text/css; charset=utf-8");
    assert_eq!(content_type("data.json"), "application/json; charset=utf-8");
    assert_eq!(content_type("logo.svg"), "image/svg+xml");
    assert_eq!(content_type("font.woff2"), "font/woff2");
    assert_eq!(
        content_type("site.webmanifest"),
        "application/manifest+json"
    );
}

#[test]
fn non_desktop_embed_excludes_osd_html_and_assets_only() {
    let matcher = rust_embed::utils::PathMatcher::new(&[], NON_DESKTOP_OSD_EXCLUDES);
    for excluded in [
        "osd-lyrics.html",
        "assets/osd-lyrics-B4WumX6Z.js",
        "assets/osd-lyrics-B4WumX6Z.css",
        "assets/osd-lyrics-B4WumX6Z.js.map",
    ] {
        assert!(!matcher.is_path_included(excluded), "应排除 {excluded}");
    }
    for included in [
        "index.html",
        "assets/index-C5bLBjT7.js",
        "assets/lyrics-BnKcDHEz.js",
        "favicon.ico",
    ] {
        assert!(matcher.is_path_included(included), "不应误排除 {included}");
    }

    let source = include_str!("static_assets.rs");
    for pattern in NON_DESKTOP_OSD_EXCLUDES {
        let attr = format!("#[exclude = \"{pattern}\"]");
        assert!(source.contains(&attr), "Dist 缺少属性 {attr}");
    }
    assert!(
        source.contains("include_bytes!(\"../../../dist/index.html\")"),
        "static_assets.rs 应维护相对 dist/index.html 的 Release 断言路径"
    );
    assert!(
        source.contains("include_bytes!(\"../../../dist/osd-lyrics.html\")"),
        "static_assets.rs 应维护相对 dist/osd-lyrics.html 的 Release 断言路径"
    );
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
