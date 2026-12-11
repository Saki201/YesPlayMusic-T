//! UnblockNeteaseMusic 解灰（桌面端与移动端统一纯 Rust `reqwest 0.12 + rustls` 实现）
//!
//! 彻底移除旧版 `unm_engine 0.4`（及其拉入的 `reqwest 0.11 / hyper 0.14 / openssl / native-tls / winapi`），
//! 统一复用 `net_guard` 安全代理校验与连接池，消除桌面/移动双实现重复代码与 `"rivilege"` 拼写缺陷。

use serde_json::{json, Value};
use std::time::Duration;

const UNM_SEARCH_TIMEOUT_SECS: u64 = 12;
const UNM_RETRIEVE_TIMEOUT_SECS: u64 = 10;
const DEFAULT_SOURCES: &[&str] = &["bilibili", "kugou"];

#[derive(Clone, Debug)]
pub struct UnmStreamTarget {
    pub source: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
}

fn bili_headers() -> Vec<(String, String)> {
    vec![
        ("Referer".into(), "https://www.bilibili.com/".into()),
        ("User-Agent".into(), "okhttp/3.4.1".into()),
    ]
}

fn proxy_bili_audio(url: String, proxy: Option<&str>) -> Result<String, String> {
    if !url.contains("bilivideo.com") && !url.contains("hdslb.com") {
        return Ok(url);
    }
    let validated = crate::net_guard::validate_public_url(&url)?;
    let safe_proxy = proxy.and_then(crate::net_guard::sanitize_proxy_url);
    let token = crate::net_guard::register_audio_grant_with_proxy(
        validated.into(),
        bili_headers(),
        crate::net_guard::AudioProxyRoute::Explicit(safe_proxy),
    );
    Ok(format!("/audio-proxy?token={token}"))
}

async fn http_client(proxy_uri: Option<&str>) -> Option<reqwest::Client> {
    let cleaned = proxy_uri.map(str::trim).filter(|s| !s.is_empty());
    crate::net_guard::shared_http_client(cleaned, Duration::from_secs(UNM_SEARCH_TIMEOUT_SECS))
        .await
        .ok()
}

fn parse_sources(source_list_string: Option<&str>) -> Vec<&'static str> {
    match source_list_string {
        Some(s) if !s.trim().is_empty() => {
            let mut out = Vec::new();
            for item in s.split(',') {
                let normalized = item.trim().to_ascii_lowercase();
                let mapped = match normalized.as_str() {
                    "bilibili" => Some("bilibili"),
                    "kugou" => Some("kugou"),
                    _ => None,
                };
                if let Some(src) = mapped {
                    if !out.contains(&src) {
                        out.push(src);
                    }
                }
            }
            if out.is_empty() {
                DEFAULT_SOURCES.to_vec()
            } else {
                out
            }
        }
        _ => DEFAULT_SOURCES.to_vec(),
    }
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
        .or_else(|| track.get("artists"))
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
    let duration_ms = track
        .get("dt")
        .or_else(|| track.get("duration"))
        .and_then(|v| v.as_i64());
    (keyword, name, duration_ms)
}

fn duration_close(target_ms: Option<i64>, candidate_ms: Option<i64>) -> bool {
    match (target_ms, candidate_ms) {
        (Some(t), Some(c)) if t > 0 && c > 0 => (t - c).abs() <= 15_000,
        _ => true,
    }
}

async fn resolve_bilibili_raw(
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
        Duration::from_secs(UNM_SEARCH_TIMEOUT_SECS),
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
            let dur = item
                .get("duration")
                .and_then(|v| v.as_i64())
                .map(|s| s * 1000);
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
        &[("privilege", "2"), ("quality", "2"), ("sid", sid.as_str())],
    )
    .ok()?;
    let track_res: Value = tokio::time::timeout(
        Duration::from_secs(UNM_RETRIEVE_TIMEOUT_SECS),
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
    let headers = if raw_url.contains("bilivideo.com") || raw_url.contains("hdslb.com") {
        bili_headers()
    } else {
        Vec::new()
    };
    Some(UnmStreamTarget {
        source: "bilibili".to_string(),
        url: raw_url,
        headers,
    })
}

async fn resolve_kugou_raw(
    client: &reqwest::Client,
    keyword: &str,
    duration_ms: Option<i64>,
    enable_flac: bool,
) -> Option<UnmStreamTarget> {
    let search_url = url::Url::parse_with_params(
        "http://mobilecdn.kugou.com/api/v3/search/song?page=1&pagesize=10",
        &[("keyword", keyword)],
    )
    .ok()?;
    let data: Value = tokio::time::timeout(
        Duration::from_secs(UNM_SEARCH_TIMEOUT_SECS),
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
            let dur = item
                .get("duration")
                .and_then(|v| v.as_i64())
                .map(|s| s * 1000);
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
            Duration::from_secs(UNM_RETRIEVE_TIMEOUT_SECS),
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
            return Some(UnmStreamTarget {
                source: "kugou".to_string(),
                url: url.to_string(),
                headers: Vec::new(),
            });
        }
    }
    None
}

async fn resolve_inner(
    source_list_string: Option<String>,
    ncm_track: Value,
    context: Value,
) -> Option<(UnmStreamTarget, Option<String>)> {
    let proxy_uri = context
        .get("proxyUri")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    let enable_flac = context
        .get("enableFlac")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let client = http_client(proxy_uri.as_deref()).await?;
    let (keyword, name, duration_ms) = build_keyword(&ncm_track);
    if keyword.is_empty() {
        return None;
    }

    for src in parse_sources(source_list_string.as_deref()) {
        let hit = match src {
            "bilibili" => resolve_bilibili_raw(&client, &keyword, &name, duration_ms).await,
            "kugou" => resolve_kugou_raw(&client, &keyword, duration_ms, enable_flac).await,
            _ => None,
        };
        if let Some(target) = hit {
            return Some((target, proxy_uri));
        }
    }
    None
}

/// 供批量下载引擎使用的流式 UNM 解灰入口：
/// 返回真实公网 URL 与必要请求头（如 Referer / UA），由下载引擎直接流式落盘，不污染播放代理令牌池。
pub async fn resolve_stream_target(
    source_list_string: Option<String>,
    ncm_track: Value,
    context: Value,
) -> Option<UnmStreamTarget> {
    resolve_inner(source_list_string, ncm_track, context)
        .await
        .map(|(target, _)| target)
}

#[tauri::command]
pub async fn unblock_music(
    source_list_string: Option<String>,
    ncm_track: Value,
    context: Value,
) -> Value {
    let Some((target, proxy_uri)) = resolve_inner(source_list_string, ncm_track, context).await
    else {
        return Value::Null;
    };
    let final_url = if target.source == "bilibili" {
        match proxy_bili_audio(target.url, proxy_uri.as_deref()) {
            Ok(u) => u,
            Err(_) => return Value::Null,
        }
    } else {
        target.url
    };
    json!({
        "source": target.source,
        "url": final_url,
    })
}

#[cfg(test)]
mod tests {
    use super::{build_keyword, duration_close, parse_sources};
    use serde_json::json;

    #[test]
    fn parse_sources_normalizes_and_dedups() {
        assert_eq!(parse_sources(None), vec!["bilibili", "kugou"]);
        assert_eq!(
            parse_sources(Some("ytdl, Kugou, bilibili, kugou")),
            vec!["kugou", "bilibili"]
        );
        assert_eq!(parse_sources(Some("unknown")), vec!["bilibili", "kugou"]);
    }

    #[test]
    fn build_keyword_and_duration_tolerance() {
        let track = json!({
            "name": "晴天",
            "dt": 269000,
            "ar": [{ "name": "周杰伦" }]
        });
        let (kw, name, dt) = build_keyword(&track);
        assert_eq!(kw, "晴天 - 周杰伦");
        assert_eq!(name, "晴天");
        assert_eq!(dt, Some(269000));
        assert!(duration_close(Some(269000), Some(260000)));
        assert!(!duration_close(Some(269000), Some(200000)));
    }
}
