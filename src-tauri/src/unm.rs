//! UnblockNeteaseMusic 解灰
//!
//! - 桌面端（`#[cfg(desktop)]`）：复用原 `unm_engine` 0.4（ytdl / bilibili / pyncm / kugou）。
//! - 移动端（`#[cfg(not(desktop))]`，Android/iOS）：纯 Rust `reqwest 0.12 + rustls-tls` 实现
//!   Bilibili / Kugou 双音源解灰，彻底摆脱 `native-tls-vendored` / `openssl-src` / `winapi`
//!   交叉编译负担，体积极小且编译零 C 依赖。

use base64::Engine as _;
use serde_json::Value;

const MAX_BILI_AUDIO_BYTES: usize = 100 * 1024 * 1024;
const BILI_FETCH_TIMEOUT_SECS: u64 = 30;
const UNM_SEARCH_TIMEOUT_SECS: u64 = 12;
const UNM_RETRIEVE_TIMEOUT_SECS: u64 = 10;

/// bilivideo 音频需带 Referer 拉取后转 base64（对照 getBiliVideoFile）
async fn fetch_bili_base64(url: &str, proxy_uri: Option<&str>) -> Result<String, String> {
    let mut builder = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(BILI_FETCH_TIMEOUT_SECS));
    if let Some(proxy_str) = proxy_uri.filter(|s| !s.trim().is_empty()) {
        if let Ok(proxy) = reqwest::Proxy::all(proxy_str) {
            builder = builder.proxy(proxy);
        }
    }
    let client = builder.build().map_err(|e| e.to_string())?;
    let mut resp = client
        .get(url)
        .header("Referer", "https://www.bilibili.com/")
        .header("User-Agent", "okhttp/3.4.1")
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?;

    if let Some(len) = resp.content_length() {
        if len > MAX_BILI_AUDIO_BYTES as u64 {
            return Err(format!("bilibili 音频体积超限: {len} bytes"));
        }
    }

    let mut buf = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
        if buf.len().saturating_add(chunk.len()) > MAX_BILI_AUDIO_BYTES {
            return Err("bilibili 音频体积超过 100MB 上限".to_string());
        }
        buf.extend_from_slice(&chunk);
    }
    if buf.is_empty() {
        return Err("bilibili 音频响应为空".to_string());
    }
    Ok(base64::engine::general_purpose::STANDARD.encode(&buf))
}

#[cfg(desktop)]
mod desktop_impl {
    use super::*;
    use std::sync::OnceLock;
    use unm_engine::executor::Executor;
    use unm_types::{config::ConfigManagerBuilder, Album, Artist, Context, SearchMode, Song};

    /// 支持的音源（名称 → 引擎注册名），与 Electron 版默认列表一致
    const DEFAULT_SOURCES: &[&str] = &["ytdl", "bilibili", "pyncm", "kugou"];

    fn executor() -> &'static Executor {
        static EXECUTOR: OnceLock<Executor> = OnceLock::new();
        EXECUTOR.get_or_init(|| {
            use std::borrow::Cow;
            use std::sync::Arc;
            let mut e = Executor::new();
            e.register(
                Cow::Borrowed(unm_engine_bilibili::ENGINE_ID),
                Arc::new(unm_engine_bilibili::BilibiliEngine),
            );
            e.register(
                Cow::Borrowed(unm_engine_kugou::ENGINE_ID),
                Arc::new(unm_engine_kugou::KugouEngine),
            );
            e.register(
                Cow::Borrowed(unm_engine_pyncm::ENGINE_ID),
                Arc::new(unm_engine_pyncm::PyNCMEngine),
            );
            e.register(
                Cow::Borrowed(unm_engine_ytdl::ENGINE_ID),
                Arc::new(unm_engine_ytdl::YtDlEngine),
            );
            e
        })
    }

    fn parse_sources(source_list_string: Option<&str>) -> Vec<String> {
        let available: Vec<String> = executor().list().iter().map(|s| s.to_string()).collect();
        match source_list_string {
            Some(s) if !s.trim().is_empty() => s
                .split(',')
                .map(|x| x.trim().to_lowercase())
                .filter(|x| {
                    let ok = available.contains(x);
                    if !ok {
                        eprintln!("[unm] 不支持的音源: {x}");
                    }
                    ok
                })
                .collect(),
            _ => DEFAULT_SOURCES.iter().map(|s| s.to_string()).collect(),
        }
    }

    fn ncm_track_to_song(track: &Value) -> Song {
        let to_string = |v: &Value| match v {
            Value::Number(n) => n.to_string(),
            Value::String(s) => s.clone(),
            _ => String::new(),
        };

        let mut song = Song::default();
        song.id = track.get("id").map(&to_string).unwrap_or_default();
        song.name = track
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        song.duration = track.get("dt").and_then(|v| v.as_i64());

        if let Some(al) = track.get("al") {
            let mut album = Album::default();
            album.id = al.get("id").map(&to_string).unwrap_or_default();
            album.name = al
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            song.album = Some(album);
        }

        if let Some(Value::Array(ar)) = track.get("ar") {
            song.artists = ar
                .iter()
                .map(|a| {
                    let mut artist = Artist::default();
                    artist.id = a.get("id").map(&to_string).unwrap_or_default();
                    artist.name = a
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or_default()
                        .to_string();
                    artist
                })
                .collect();
        }

        song
    }

    /// 仅允许 PATH 中的 yt-dlp / youtube-dl 等 basename，拒绝绝对路径与参数注入
    pub(super) fn sanitize_ytdl_exe(raw: &str) -> Option<String> {
        let s = raw.trim();
        if s.is_empty() {
            return None;
        }
        if s.contains('/')
            || s.contains('\\')
            || s.contains("..")
            || s.contains(|c: char| c.is_whitespace())
            || s.contains('"')
            || s.contains('\'')
            || s.contains('|')
            || s.contains(';')
            || s.contains('&')
            || (s.len() >= 2 && s.as_bytes()[1] == b':')
        {
            return None;
        }
        let name = s.to_ascii_lowercase();
        let base = name.strip_suffix(".exe").unwrap_or(&name);
        const ALLOWED: &[&str] = &["yt-dlp", "youtube-dl", "yt-dlp_x86", "yt-dlp_min"];
        if ALLOWED.contains(&base) {
            Some(s.to_string())
        } else {
            None
        }
    }

    fn build_context(js: &Value) -> Context {
        let mut ctx = Context::default();
        ctx.enable_flac = js
            .get("enableFlac")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        if let Some(proxy) = js.get("proxyUri").and_then(|v| v.as_str()) {
            if !proxy.is_empty() {
                ctx.proxy_uri = Some(std::borrow::Cow::Owned(proxy.to_string()));
            }
        }

        ctx.search_mode = match js.get("searchMode").and_then(|v| v.as_i64()) {
            Some(1) => SearchMode::OrderFirst,
            _ => SearchMode::FastFirst,
        };

        if let Some(Value::Object(config)) = js.get("config") {
            let mut builder = ConfigManagerBuilder::new();
            for (key, value) in config {
                if let Some(v) = value.as_str() {
                    if v.is_empty() {
                        continue;
                    }
                    if key == "ytdl:exe" {
                        match sanitize_ytdl_exe(v) {
                            Some(safe) => {
                                builder.set(key.clone(), safe);
                            }
                            None => {
                                eprintln!("[unm] 拒绝不安全的 ytdl:exe: {v}");
                            }
                        }
                    } else {
                        builder.set(key.clone(), v.to_string());
                    }
                }
            }
            ctx.config = Some(builder.build());
        }

        ctx
    }

    pub async fn unblock(
        source_list_string: Option<String>,
        ncm_track: Value,
        context: Value,
    ) -> Value {
        let sources = parse_sources(source_list_string.as_deref());
        if sources.is_empty() {
            return Value::Null;
        }
        eprintln!("[unm] 使用音源: {}", sources.join(", "));

        let song = ncm_track_to_song(&ncm_track);
        let ctx = build_context(&context);

        let executor = executor();
        let source_refs: Vec<std::borrow::Cow<'static, str>> = sources
            .into_iter()
            .map(std::borrow::Cow::Owned)
            .collect();

        let matched = match tokio::time::timeout(
            std::time::Duration::from_secs(UNM_SEARCH_TIMEOUT_SECS),
            executor.search(&source_refs, &song, &ctx),
        )
        .await
        {
            Ok(Ok(info)) => info,
            Ok(Err(e)) => {
                eprintln!("[unm] 搜索失败: {e}");
                return Value::Null;
            }
            Err(_) => {
                eprintln!("[unm] 搜索超时 ({UNM_SEARCH_TIMEOUT_SECS}s)");
                return Value::Null;
            }
        };

        let mut retrieved = match tokio::time::timeout(
            std::time::Duration::from_secs(UNM_RETRIEVE_TIMEOUT_SECS),
            executor.retrieve(&matched, &ctx),
        )
        .await
        {
            Ok(Ok(r)) => r,
            Ok(Err(e)) => {
                eprintln!("[unm] 取回音源失败: {e}");
                return Value::Null;
            }
            Err(_) => {
                eprintln!("[unm] 取回音源超时 ({UNM_RETRIEVE_TIMEOUT_SECS}s)");
                return Value::Null;
            }
        };

        if retrieved.url.contains("bilivideo.com") {
            match fetch_bili_base64(&retrieved.url, ctx.proxy_uri.as_deref()).await {
                Ok(b64) => retrieved.url = b64,
                Err(e) => {
                    eprintln!("[unm] bilibili 音频拉取失败: {e}");
                    return Value::Null;
                }
            }
        }

        serde_json::to_value(&retrieved).unwrap_or(Value::Null)
    }

    pub async fn unblock_stream(
        source_list_string: Option<String>,
        ncm_track: Value,
        context: Value,
    ) -> Option<UnmStreamTarget> {
        let sources = parse_sources(source_list_string.as_deref());
        if sources.is_empty() {
            return None;
        }
        let song = ncm_track_to_song(&ncm_track);
        let ctx = build_context(&context);
        let executor = executor();
        let source_refs: Vec<std::borrow::Cow<'static, str>> = sources
            .into_iter()
            .map(std::borrow::Cow::Owned)
            .collect();

        let matched = tokio::time::timeout(
            std::time::Duration::from_secs(UNM_SEARCH_TIMEOUT_SECS),
            executor.search(&source_refs, &song, &ctx),
        )
        .await
        .ok()?
        .ok()?;

        let retrieved = tokio::time::timeout(
            std::time::Duration::from_secs(UNM_RETRIEVE_TIMEOUT_SECS),
            executor.retrieve(&matched, &ctx),
        )
        .await
        .ok()?
        .ok()?;

        if retrieved.url.trim().is_empty() {
            return None;
        }
        let mut headers = Vec::new();
        if retrieved.url.contains("bilivideo.com") || retrieved.url.contains("hdslb.com") {
            headers.push(("Referer".to_string(), "https://www.bilibili.com/".to_string()));
            headers.push(("User-Agent".to_string(), "okhttp/3.4.1".to_string()));
        }
        Some(UnmStreamTarget {
            source: retrieved.source.to_string(),
            url: retrieved.url,
            headers,
        })
    }
}

#[cfg(not(desktop))]
mod mobile_impl {
    use super::*;
    use serde_json::json;

    const MOBILE_DEFAULT_SOURCES: &[&str] = &["bilibili", "kugou"];

    fn build_http_client(proxy_uri: Option<&str>) -> Option<reqwest::Client> {
        let mut builder = reqwest::Client::builder()
            .user_agent("Mozilla/5.0 (Linux; Android 14) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Mobile Safari/537.36")
            .connect_timeout(std::time::Duration::from_secs(8))
            .timeout(std::time::Duration::from_secs(UNM_SEARCH_TIMEOUT_SECS));
        if let Some(proxy_str) = proxy_uri.filter(|s| !s.trim().is_empty()) {
            if let Ok(proxy) = reqwest::Proxy::all(proxy_str) {
                builder = builder.proxy(proxy);
            }
        }
        builder.build().ok()
    }

    fn build_keyword(track: &Value) -> (String, String, Option<i64>) {
        let name = track
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .trim()
            .to_string();
        let artists: Vec<&str> = track
            .get("ar")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|a| a.get("name").and_then(|n| n.as_str()))
                    .collect()
            })
            .unwrap_or_default();
        let keyword = if artists.is_empty() {
            name.clone()
        } else {
            format!("{name} - {}", artists.join(" "))
        };
        let duration_ms = track.get("dt").and_then(|v| v.as_i64());
        (keyword, name, duration_ms)
    }

    fn duration_close(target_ms: Option<i64>, candidate_ms: Option<i64>) -> bool {
        match (target_ms, candidate_ms) {
            (Some(t), Some(c)) if t > 0 && c > 0 => (t - c).abs() <= 15_000,
            _ => true,
        }
    }

    async fn resolve_bilibili(
        client: &reqwest::Client,
        keyword: &str,
        target_name: &str,
        duration_ms: Option<i64>,
        proxy_uri: Option<&str>,
    ) -> Option<Value> {
        let search_url = url::Url::parse_with_params(
            "https://api.bilibili.com/audio/music-service-c/s",
            &[
                ("search_type", "music"),
                ("page", "1"),
                ("pagesize", "20"),
                ("keyword", keyword),
            ],
        )
        .ok()?;
        let data: Value = tokio::time::timeout(
            std::time::Duration::from_secs(UNM_SEARCH_TIMEOUT_SECS),
            async {
                client
                    .get(search_url)
                    .send()
                    .await
                    .ok()?
                    .json::<Value>()
                    .await
                    .ok()
            },
        )
        .await
        .ok()??;
        let list = data.pointer("/data/result").and_then(|v| v.as_array())?;
        let lower_target = target_name.to_lowercase();
        let chosen = list
            .iter()
            .find(|item| {
                let title = item
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_lowercase();
                let dur = item.get("duration").and_then(|v| v.as_i64()).map(|s| s * 1000);
                (title.contains(&lower_target) || lower_target.contains(&title))
                    && duration_close(duration_ms, dur)
            })
            .or_else(|| list.first())?;
        let sid = chosen
            .get("id")
            .and_then(|v| match v {
                Value::Number(n) => Some(n.to_string()),
                Value::String(s) => Some(s.clone()),
                _ => None,
            })?;

        let track_url = url::Url::parse_with_params(
            "https://www.bilibili.com/audio/music-service-c/web/url",
            &[("rivilege", "2"), ("quality", "2"), ("sid", sid.as_str())],
        )
        .ok()?;
        let track_res: Value = tokio::time::timeout(
            std::time::Duration::from_secs(UNM_RETRIEVE_TIMEOUT_SECS),
            async {
                client
                    .get(track_url)
                    .send()
                    .await
                    .ok()?
                    .json::<Value>()
                    .await
                    .ok()
            },
        )
        .await
        .ok()??;
        let raw_url = track_res
            .pointer("/data/cdns/0")
            .and_then(|v| v.as_str())?
            .to_string();

        let final_url = if raw_url.contains("bilivideo.com") {
            fetch_bili_base64(&raw_url, proxy_uri).await.ok()?
        } else {
            raw_url
        };
        Some(json!({ "source": "bilibili", "url": final_url }))
    }

    async fn resolve_kugou(
        client: &reqwest::Client,
        keyword: &str,
        duration_ms: Option<i64>,
        enable_flac: bool,
    ) -> Option<Value> {
        let search_url = url::Url::parse_with_params(
            "http://mobilecdn.kugou.com/api/v3/search/song?page=1&pagesize=10",
            &[("keyword", keyword)],
        )
        .ok()?;
        let data: Value = tokio::time::timeout(
            std::time::Duration::from_secs(UNM_SEARCH_TIMEOUT_SECS),
            async {
                client
                    .get(search_url)
                    .send()
                    .await
                    .ok()?
                    .json::<Value>()
                    .await
                    .ok()
            },
        )
        .await
        .ok()??;
        let list = data.pointer("/data/info").and_then(|v| v.as_array())?;
        let chosen = list
            .iter()
            .find(|item| {
                let dur = item.get("duration").and_then(|v| v.as_i64()).map(|s| s * 1000);
                duration_close(duration_ms, dur)
            })
            .or_else(|| list.first())?;
        let album_id = chosen
            .get("album_id")
            .and_then(|v| v.as_str())
            .unwrap_or_default();

        let keys: &[&str] = if enable_flac {
            &["sqhash", "320hash", "hash"]
        } else {
            &["320hash", "hash"]
        };
        for key_name in keys {
            let Some(hash) = chosen
                .get(*key_name)
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
            else {
                continue;
            };
            let key = format!("{hash}kgcloudv2");
            let play_url = url::Url::parse_with_params(
                "http://trackercdn.kugou.com/i/v2/?appid=1005&pid=2&cmd=25&behavior=play",
                &[("key", key.as_str()), ("hash", hash), ("album_id", album_id)],
            )
            .ok()?;
            let play_res: Option<Value> = tokio::time::timeout(
                std::time::Duration::from_secs(UNM_RETRIEVE_TIMEOUT_SECS),
                async {
                    client
                        .get(play_url)
                        .send()
                        .await
                        .ok()?
                        .json::<Value>()
                        .await
                        .ok()
                },
            )
            .await
            .ok()
            .flatten();
            if let Some(url) = play_res
                .as_ref()
                .and_then(|v| v.pointer("/url/0"))
                .and_then(|v| v.as_str())
                .filter(|s| s.starts_with("http"))
            {
                return Some(json!({ "source": "kugou", "url": url }));
            }
        }
        None
    }

    pub async fn unblock(
        source_list_string: Option<String>,
        ncm_track: Value,
        context: Value,
    ) -> Value {
        let proxy_uri = context
            .get("proxyUri")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty());
        let enable_flac = context
            .get("enableFlac")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let Some(client) = build_http_client(proxy_uri) else {
            return Value::Null;
        };
        let (keyword, name, duration_ms) = build_keyword(&ncm_track);
        if keyword.is_empty() {
            return Value::Null;
        }

        let sources: Vec<String> = match source_list_string.as_deref() {
            Some(s) if !s.trim().is_empty() => {
                let parsed: Vec<String> = s
                    .split(',')
                    .map(|x| x.trim().to_lowercase())
                    .filter(|x| matches!(x.as_str(), "bilibili" | "kugou"))
                    .collect();
                if parsed.is_empty() {
                    MOBILE_DEFAULT_SOURCES.iter().map(|x| x.to_string()).collect()
                } else {
                    parsed
                }
            }
            _ => MOBILE_DEFAULT_SOURCES.iter().map(|x| x.to_string()).collect(),
        };

        for src in sources {
            let res = match src.as_str() {
                "bilibili" => resolve_bilibili(&client, &keyword, &name, duration_ms, proxy_uri).await,
                "kugou" => resolve_kugou(&client, &keyword, duration_ms, enable_flac).await,
                _ => None,
            };
            if let Some(val) = res {
                return val;
            }
        }
        Value::Null
    }

    async fn resolve_bilibili_stream(
        client: &reqwest::Client,
        keyword: &str,
        target_name: &str,
        duration_ms: Option<i64>,
    ) -> Option<UnmStreamTarget> {
        let search_url = url::Url::parse_with_params(
            "https://api.bilibili.com/audio/music-service-c/s",
            &[
                ("search_type", "music"),
                ("page", "1"),
                ("pagesize", "20"),
                ("keyword", keyword),
            ],
        )
        .ok()?;
        let data: Value = tokio::time::timeout(
            std::time::Duration::from_secs(UNM_SEARCH_TIMEOUT_SECS),
            async { client.get(search_url).send().await.ok()?.json::<Value>().await.ok() },
        )
        .await
        .ok()??;
        let list = data.pointer("/data/result").and_then(|v| v.as_array())?;
        let lower_target = target_name.to_lowercase();
        let chosen = list
            .iter()
            .find(|item| {
                let title = item
                    .get("title")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_lowercase();
                let dur = item.get("duration").and_then(|v| v.as_i64()).map(|s| s * 1000);
                (title.contains(&lower_target) || lower_target.contains(&title))
                    && duration_close(duration_ms, dur)
            })
            .or_else(|| list.first())?;
        let sid = chosen.get("id").and_then(|v| match v {
            Value::Number(n) => Some(n.to_string()),
            Value::String(s) => Some(s.clone()),
            _ => None,
        })?;
        let track_url = url::Url::parse_with_params(
            "https://www.bilibili.com/audio/music-service-c/web/url",
            &[("rivilege", "2"), ("quality", "2"), ("sid", sid.as_str())],
        )
        .ok()?;
        let track_res: Value = tokio::time::timeout(
            std::time::Duration::from_secs(UNM_RETRIEVE_TIMEOUT_SECS),
            async { client.get(track_url).send().await.ok()?.json::<Value>().await.ok() },
        )
        .await
        .ok()??;
        let raw_url = track_res.pointer("/data/cdns/0").and_then(|v| v.as_str())?.to_string();
        let mut headers = Vec::new();
        if raw_url.contains("bilivideo.com") || raw_url.contains("hdslb.com") {
            headers.push(("Referer".to_string(), "https://www.bilibili.com/".to_string()));
            headers.push(("User-Agent".to_string(), "okhttp/3.4.1".to_string()));
        }
        Some(UnmStreamTarget {
            source: "bilibili".to_string(),
            url: raw_url,
            headers,
        })
    }

    pub async fn unblock_stream(
        source_list_string: Option<String>,
        ncm_track: Value,
        context: Value,
    ) -> Option<UnmStreamTarget> {
        let proxy_uri = context
            .get("proxyUri")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty());
        let enable_flac = context
            .get("enableFlac")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let client = build_http_client(proxy_uri)?;
        let (keyword, name, duration_ms) = build_keyword(&ncm_track);
        if keyword.is_empty() {
            return None;
        }
        let sources: Vec<String> = match source_list_string.as_deref() {
            Some(s) if !s.trim().is_empty() => {
                let parsed: Vec<String> = s
                    .split(',')
                    .map(|x| x.trim().to_lowercase())
                    .filter(|x| matches!(x.as_str(), "bilibili" | "kugou"))
                    .collect();
                if parsed.is_empty() {
                    MOBILE_DEFAULT_SOURCES.iter().map(|x| x.to_string()).collect()
                } else {
                    parsed
                }
            }
            _ => MOBILE_DEFAULT_SOURCES.iter().map(|x| x.to_string()).collect(),
        };
        for src in sources {
            match src.as_str() {
                "bilibili" => {
                    if let Some(t) = resolve_bilibili_stream(&client, &keyword, &name, duration_ms).await {
                        return Some(t);
                    }
                }
                "kugou" => {
                    if let Some(val) = resolve_kugou(&client, &keyword, duration_ms, enable_flac).await {
                        if let Some(url) = val.get("url").and_then(|v| v.as_str()) {
                            return Some(UnmStreamTarget {
                                source: "kugou".to_string(),
                                url: url.to_string(),
                                headers: Vec::new(),
                            });
                        }
                    }
                }
                _ => {}
            }
        }
        None
    }
}

#[derive(Clone, Debug)]
pub struct UnmStreamTarget {
    pub source: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
}

/// 供批量下载引擎使用的流式 UNM 解灰入口：
/// 与 `unblock_music` 的区别在于绝不把 Bilibili 等大音频转成 Base64 塞进内存，
/// 而是返回真实公网 URL 与必要请求头（如 Referer / UA），由下载引擎直接流式落盘。
pub async fn resolve_stream_target(
    source_list_string: Option<String>,
    ncm_track: Value,
    context: Value,
) -> Option<UnmStreamTarget> {
    #[cfg(desktop)]
    {
        desktop_impl::unblock_stream(source_list_string, ncm_track, context).await
    }
    #[cfg(not(desktop))]
    {
        mobile_impl::unblock_stream(source_list_string, ncm_track, context).await
    }
}

#[tauri::command]
pub async fn unblock_music(
    source_list_string: Option<String>,
    ncm_track: Value,
    context: Value,
) -> Value {
    #[cfg(desktop)]
    {
        desktop_impl::unblock(source_list_string, ncm_track, context).await
    }
    #[cfg(not(desktop))]
    {
        mobile_impl::unblock(source_list_string, ncm_track, context).await
    }
}

#[cfg(all(test, desktop))]
mod tests {
    use super::desktop_impl::sanitize_ytdl_exe;

    #[test]
    fn sanitize_ytdl_exe_allows_basename_and_rejects_paths() {
        assert_eq!(sanitize_ytdl_exe("yt-dlp"), Some("yt-dlp".to_string()));
        assert_eq!(
            sanitize_ytdl_exe("yt-dlp.exe"),
            Some("yt-dlp.exe".to_string())
        );
        assert_eq!(sanitize_ytdl_exe("C:\\tools\\yt-dlp.exe"), None);
        assert_eq!(sanitize_ytdl_exe("yt-dlp --exec calc"), None);
        assert_eq!(sanitize_ytdl_exe("cmd.exe"), None);
    }
}
