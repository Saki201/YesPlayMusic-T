//! 统一网络出站安全守卫（SSRF 逐跳校验、DNS 固定连接地址、受限重定向与短期音频代理凭据）
//!
//! 供 `lx_source.rs`（`lx.request` 与脚本 URL 导入）、`download.rs`（音频与封面下载）
//! 以及 `server.rs`（`/audio-proxy`）共用，彻底隔离本地 `127.0.0.1:27232`、内网、
//! Link-Local、IPv6 ULA 与 IPv4-mapped IPv6 地址。

use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant};
use url::Url;

pub const MAX_REDIRECTS: usize = 5;
pub(crate) const AUDIO_TOKEN_TTL: Duration = Duration::from_secs(20 * 60);
const AUDIO_TOKEN_MAX_ENTRIES: usize = 128;

/// 校验并规范化代理 URL（白名单协议 + 合法 host:port，拒绝空白/控制字符，
/// 防止恶意配置注入 WebView2 `--proxy-server=` 启动参数或 SSRF）。
pub(crate) fn sanitize_proxy_url(raw: &str) -> Option<String> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if s.chars().any(|c| {
        c.is_whitespace()
            || c.is_control()
            || matches!(c, '"' | '\'' | '`' | ';' | '&' | '|' | '\\' | '<' | '>')
    }) {
        return None;
    }
    let parsed = Url::parse(s).ok()?;
    if !matches!(
        parsed.scheme(),
        "http" | "https" | "socks" | "socks4" | "socks5"
    ) {
        return None;
    }
    if !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
        || (!parsed.path().is_empty() && parsed.path() != "/")
    {
        return None;
    }
    let host = parsed.host_str()?;
    let port = parsed.port()?;
    if host.is_empty() || port == 0 {
        return None;
    }
    Some(format!("{}://{}:{}", parsed.scheme(), host, port))
}

pub const DEFAULT_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Safari/537.36";

/// 完整 IPv4 非公网/保留段检测
pub fn is_forbidden_ipv4(v4: Ipv4Addr) -> bool {
    let o = v4.octets();
    v4.is_loopback()
        || v4.is_private()
        || v4.is_link_local()
        || v4.is_unspecified()
        || v4.is_broadcast()
        || v4.is_multicast()
        || v4.is_documentation()
        // 0.0.0.0/8 ("this network")
        || o[0] == 0
        // 100.64.0.0/10 (CGNAT / Shared Address Space, RFC 6598)
        || (o[0] == 100 && (o[1] & 0b1100_0000) == 64)
        // 192.0.0.0/24 (IETF Protocol Assignments)
        || (o[0] == 192 && o[1] == 0 && o[2] == 0)
        // 198.18.0.0/15 (Benchmarking)
        || (o[0] == 198 && (o[1] & 0b1111_1110) == 18)
        // 240.0.0.0/4 (Reserved for future use)
        || o[0] >= 240
}

/// 完整 IPv6 非公网/保留段检测（含 IPv4-mapped / IPv4-compatible / ULA / Link-Local / NAT64）
pub fn is_forbidden_ipv6(v6: Ipv6Addr) -> bool {
    if v6.is_loopback() || v6.is_unspecified() || v6.is_multicast() {
        return true;
    }
    if let Some(mapped) = v6.to_ipv4_mapped() {
        return is_forbidden_ipv4(mapped);
    }
    let segs = v6.segments();
    // IPv4-compatible (::a.b.c.d)
    if segs[0] == 0
        && segs[1] == 0
        && segs[2] == 0
        && segs[3] == 0
        && segs[4] == 0
        && segs[5] == 0
    {
        let v4 = Ipv4Addr::new(
            (segs[6] >> 8) as u8,
            (segs[6] & 0xff) as u8,
            (segs[7] >> 8) as u8,
            (segs[7] & 0xff) as u8,
        );
        return is_forbidden_ipv4(v4);
    }
    // Unique local address fc00::/7
    if (segs[0] & 0xfe00) == 0xfc00 {
        return true;
    }
    // Unicast link-local fe80::/10 & deprecated site-local fec0::/10
    if (segs[0] & 0xffc0) == 0xfe80 || (segs[0] & 0xffc0) == 0xfec0 {
        return true;
    }
    // Documentation 2001:db8::/32
    if segs[0] == 0x2001 && segs[1] == 0x0db8 {
        return true;
    }
    // NAT64 well-known prefix 64:ff9b::/96 -> check embedded IPv4
    if segs[0] == 0x0064
        && segs[1] == 0xff9b
        && segs[2] == 0
        && segs[3] == 0
        && segs[4] == 0
        && segs[5] == 0
    {
        let v4 = Ipv4Addr::new(
            (segs[6] >> 8) as u8,
            (segs[6] & 0xff) as u8,
            (segs[7] >> 8) as u8,
            (segs[7] & 0xff) as u8,
        );
        return is_forbidden_ipv4(v4);
    }
    false
}

pub fn is_forbidden_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_forbidden_ipv4(v4),
        IpAddr::V6(v6) => is_forbidden_ipv6(v6),
    }
}

pub fn is_forbidden_host(host: &str) -> bool {
    let h = host
        .trim()
        .trim_matches(|c| c == '[' || c == ']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if h.is_empty()
        || h == "localhost"
        || h.ends_with(".localhost")
        || h.ends_with(".local")
        || h.ends_with(".internal")
        || h.ends_with(".localdomain")
    {
        return true;
    }
    if let Ok(ip) = h.parse::<IpAddr>() {
        return is_forbidden_ip(ip);
    }
    // 拦截纯十进制/十六进制/八进制数字主机伪装 IP（如 2130706433 = 127.0.0.1）
    if h.parse::<u32>().is_ok() || h.starts_with("0x") {
        return true;
    }
    false
}

/// 校验 URL 协议、无内嵌凭据、非禁止主机
pub fn validate_public_url(raw: &str) -> Result<Url, String> {
    let parsed = Url::parse(raw.trim()).map_err(|_| "无效的 URL".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(format!("仅允许 http/https 协议，拒绝: {}", parsed.scheme()));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("URL 不允许包含内嵌账号密码".to_string());
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| "URL 缺少主机名".to_string())?;
    if is_forbidden_host(host) {
        return Err(format!("禁止访问本地或内网地址: {host}"));
    }
    Ok(parsed)
}

/// 直接在连接器内校验 DNS 应答，连接器只会收到已校验的公网地址。
struct SafeDnsResolver;

impl Resolve for SafeDnsResolver {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let addrs = resolve_public_addrs(name.as_str(), 0, Duration::from_secs(10)).await?;
            Ok(Box::new(addrs.into_iter()) as Addrs)
        })
    }
}

async fn resolve_public_addrs(
    host: &str,
    port: u16,
    timeout: Duration,
) -> Result<Vec<SocketAddr>, String> {
    let host = host.trim_matches(['[', ']']);
    if is_forbidden_host(host) {
        return Err(format!("禁止访问本地或内网地址: {host}"));
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Ok(vec![SocketAddr::new(ip, port)]);
    }
    let addrs = tokio::time::timeout(timeout, tokio::net::lookup_host((host, port)))
        .await
        .map_err(|_| format!("DNS 解析超时({host})"))?
        .map_err(|e| format!("DNS 解析失败({host}): {e}"))?
        .collect::<Vec<_>>();
    validate_dns_answers(host, &addrs)?;
    Ok(addrs)
}

fn validate_dns_answers(host: &str, addrs: &[SocketAddr]) -> Result<(), String> {
    if addrs.is_empty() {
        return Err(format!("DNS 未返回有效地址: {host}"));
    }
    if let Some(addr) = addrs.iter().find(|addr| is_forbidden_ip(addr.ip())) {
        return Err(format!(
            "安全拦截：域名 {host} 解析到非公网地址 {}",
            addr.ip()
        ));
    }
    Ok(())
}

/// 一次只保留当前配置的客户端。已有请求持有自己的池引用，可继续完成。
#[derive(Default)]
pub(crate) struct ProxyClientCache(Mutex<Option<(String, reqwest::Client)>>);

impl ProxyClientCache {
    pub(crate) fn get(
        &self,
        key: &str,
        build: impl FnOnce() -> Result<reqwest::Client, String>,
    ) -> Result<reqwest::Client, String> {
        let mut cached = self.0.lock().unwrap();
        if let Some((cached_key, client)) = cached.as_ref() {
            if cached_key == key {
                return Ok(client.clone());
            }
        }
        let client = build()?;
        *cached = Some((key.to_owned(), client.clone()));
        Ok(client)
    }
}

static DIRECT_CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();
static PROXY_CLIENT: LazyLock<ProxyClientCache> = LazyLock::new(ProxyClientCache::default);
static STREAM_DIRECT_CLIENT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();
static STREAM_PROXY_CLIENT: LazyLock<ProxyClientCache> = LazyLock::new(ProxyClientCache::default);

const INTERNAL_SERVICE_PORT: u16 = 27232;
const INTERNAL_PROXY_ERROR: &str = "安全拦截：禁止将代理指向应用内建本地服务端口";

fn is_internal_proxy_ip(ip: IpAddr) -> bool {
    let ip = ip.to_canonical();
    ip.is_loopback() || ip.is_unspecified()
}

fn validate_proxy_answers(addrs: &[SocketAddr]) -> Result<(), String> {
    if addrs.is_empty() {
        return Err("代理域名未解析到有效地址".to_string());
    }
    if addrs.iter().any(|addr| is_internal_proxy_ip(addr.ip())) {
        return Err(INTERNAL_PROXY_ERROR.to_string());
    }
    Ok(())
}

async fn safe_http_client(
    proxy_uri: Option<&str>,
    dns_timeout: Duration,
    raw_body: bool,
) -> Result<reqwest::Client, String> {
    let builder = || {
        reqwest::Client::builder()
            .gzip(!raw_body)
            .deflate(!raw_body)
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .user_agent(DEFAULT_UA)
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(30))
            .pool_max_idle_per_host(2)
            .pool_idle_timeout(Duration::from_secs(30))
    };
    if let Some(raw) = proxy_uri {
        let safe_proxy =
            sanitize_proxy_url(raw).ok_or_else(|| "非法代理配置".to_string())?;
        let url = Url::parse(&safe_proxy).map_err(|_| "非法代理配置".to_string())?;
        let mut pinned_proxy = None;
        if url.port_or_known_default() == Some(INTERNAL_SERVICE_PORT) {
            let host = url.host_str().unwrap_or_default().trim_matches(['[', ']']);
            if host.trim_end_matches('.').eq_ignore_ascii_case("localhost") {
                return Err(INTERNAL_PROXY_ERROR.to_string());
            }
            match host.parse::<IpAddr>() {
                Ok(ip) if is_internal_proxy_ip(ip) => return Err(INTERNAL_PROXY_ERROR.to_string()),
                Ok(_) => {}
                Err(_) => {
                    let mut addrs = tokio::time::timeout(
                        dns_timeout,
                        tokio::net::lookup_host((host, INTERNAL_SERVICE_PORT)),
                    )
                    .await
                    .map_err(|_| format!("代理域名解析超时({host})"))?
                    .map_err(|err| format!("代理域名解析失败({host}): {err}"))?
                    .collect::<Vec<_>>();
                    validate_proxy_answers(&addrs)?;
                    addrs.sort_unstable();
                    addrs.dedup();
                    pinned_proxy = Some((host, addrs));
                }
            }
        }
        // 连接使用已校验的 DNS 答案，代理的原域名仍用于 TLS 校验。
        let cache_key = match &pinned_proxy {
            Some((_, addrs)) => format!("{safe_proxy}\n{addrs:?}"),
            None => safe_proxy.clone(),
        };
        let cache = if raw_body { &STREAM_PROXY_CLIENT } else { &PROXY_CLIENT };
        cache.get(&cache_key, || {
            let proxy =
                reqwest::Proxy::all(&safe_proxy).map_err(|e| format!("代理初始化失败: {e}"))?;
            let mut client = builder().proxy(proxy);
            if let Some((host, addrs)) = pinned_proxy {
                client = client.resolve_to_addrs(host, &addrs);
            }
            client.build()
                .map_err(|e| format!("创建安全 HTTP 客户端失败: {e}"))
        })
    } else {
        let cache = if raw_body { &STREAM_DIRECT_CLIENT } else { &DIRECT_CLIENT };
        cache
            .get_or_init(|| {
                builder()
                    .dns_resolver(Arc::new(SafeDnsResolver))
                    .build()
                    .map_err(|e| format!("创建安全 HTTP 客户端失败: {e}"))
            })
            .clone()
    }
}

/// 供 `unm` / `ncbl` / `update` 等共享的安全池化 HTTP 客户端（含代理校验与 27232 端口隔离）
pub(crate) async fn shared_http_client(
    proxy_uri: Option<&str>,
    dns_timeout: Duration,
) -> Result<reqwest::Client, String> {
    static SHARED_DIRECT: OnceLock<Result<reqwest::Client, String>> = OnceLock::new();
    static SHARED_PROXY: LazyLock<ProxyClientCache> = LazyLock::new(ProxyClientCache::default);

    let builder = || {
        reqwest::Client::builder()
            .no_proxy()
            .user_agent(DEFAULT_UA)
            .connect_timeout(Duration::from_secs(8))
            .read_timeout(Duration::from_secs(30))
            .pool_max_idle_per_host(4)
            .pool_idle_timeout(Duration::from_secs(45))
    };

    if let Some(raw) = proxy_uri.map(str::trim).filter(|s| !s.is_empty()) {
        let safe_proxy = sanitize_proxy_url(raw).ok_or_else(|| "非法代理配置".to_string())?;
        let url = Url::parse(&safe_proxy).map_err(|_| "非法代理配置".to_string())?;
        let mut pinned_proxy = None;
        if url.port_or_known_default() == Some(INTERNAL_SERVICE_PORT) {
            let host = url.host_str().unwrap_or_default().trim_matches(['[', ']']);
            if host.trim_end_matches('.').eq_ignore_ascii_case("localhost") {
                return Err(INTERNAL_PROXY_ERROR.to_string());
            }
            match host.parse::<IpAddr>() {
                Ok(ip) if is_internal_proxy_ip(ip) => return Err(INTERNAL_PROXY_ERROR.to_string()),
                Ok(_) => {}
                Err(_) => {
                    let mut addrs = tokio::time::timeout(
                        dns_timeout,
                        tokio::net::lookup_host((host, INTERNAL_SERVICE_PORT)),
                    )
                    .await
                    .map_err(|_| format!("代理域名解析超时({host})"))?
                    .map_err(|err| format!("代理域名解析失败({host}): {err}"))?
                    .collect::<Vec<_>>();
                    validate_proxy_answers(&addrs)?;
                    addrs.sort_unstable();
                    addrs.dedup();
                    pinned_proxy = Some((host, addrs));
                }
            }
        }
        let cache_key = match &pinned_proxy {
            Some((_, addrs)) => format!("{safe_proxy}\n{addrs:?}"),
            None => safe_proxy.clone(),
        };
        SHARED_PROXY.get(&cache_key, || {
            let proxy =
                reqwest::Proxy::all(&safe_proxy).map_err(|e| format!("代理初始化失败: {e}"))?;
            let mut client = builder().proxy(proxy);
            if let Some((host, addrs)) = pinned_proxy {
                client = client.resolve_to_addrs(host, &addrs);
            }
            client
                .build()
                .map_err(|e| format!("创建共享代理客户端失败: {e}"))
        })
    } else {
        SHARED_DIRECT
            .get_or_init(|| {
                builder()
                    .dns_resolver(Arc::new(SafeDnsResolver))
                    .build()
                    .map_err(|e| format!("创建共享直连客户端失败: {e}"))
            })
            .clone()
    }
}

#[derive(Clone, Debug)]
pub struct SafeRequestSpec {
    pub url: String,
    pub method: reqwest::Method,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
    pub proxy_uri: Option<String>,
    /// 单次整体超时（用于短 API / 封面请求）；流式大音频请设为 None 并依赖 read_timeout
    pub timeout: Option<Duration>,
}

impl SafeRequestSpec {
    pub fn short(url: String, timeout: Duration, proxy_uri: Option<String>) -> Self {
        Self {
            url,
            method: reqwest::Method::GET,
            headers: Vec::new(),
            body: None,
            proxy_uri,
            timeout: Some(timeout),
        }
    }

    pub fn streaming(url: String, headers: Vec<(String, String)>, proxy_uri: Option<String>) -> Self {
        Self {
            url,
            method: reqwest::Method::GET,
            headers,
            body: None,
            proxy_uri,
            timeout: None,
        }
    }
}

/// 逐跳验证重定向并固定连接 IP 执行 HTTP 请求，返回最终响应与落地 URL。
pub async fn execute_safe_request(
    spec: SafeRequestSpec,
) -> Result<(reqwest::Response, Url), String> {
    let mut current_url = validate_public_url(&spec.url)?;
    let mut current_method = spec.method;
    let mut current_body = spec.body.map(axum::body::Bytes::from);
    let mut current_headers = spec.headers;
    // 流式媒体的 Range、长度和摘要均以原始字节计数。
    let raw_body = spec.timeout.is_none();
    let overall_deadline = spec.timeout.map(|t| Instant::now() + t);
    let proxy = spec
        .proxy_uri
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let remaining = || {
        overall_deadline
            .map(|deadline| {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    Err("网络请求超时".to_string())
                } else {
                    Ok(left)
                }
            })
            .transpose()
    };
    let cap = Duration::from_secs(10);
    let client = safe_http_client(proxy, remaining()?.unwrap_or(cap).min(cap), raw_body).await?;

    for hop in 0..=MAX_REDIRECTS {
        // 代理模式下跳过本地 DNS 解析（防 DNS 泄露至代理外与本地污染域名误杀），
        // 非法私网/回环字面量已由 validate_public_url 拦截，代理端本身已通过 27232 守卫。
        let req_url = current_url.clone();
        let mut req_builder = client.request(current_method.clone(), req_url);
        if let Some(timeout) = remaining()? {
            req_builder = req_builder.timeout(timeout);
        }
        let mut hdr_map = HeaderMap::new();
        for (k, v) in &current_headers {
            if let (Ok(name), Ok(val)) = (
                HeaderName::from_bytes(k.trim().as_bytes()),
                HeaderValue::from_str(v.trim()),
            ) {
                if name.as_str().eq_ignore_ascii_case("host") {
                    continue;
                }
                hdr_map.insert(name, val);
            }
        }
        if raw_body {
            hdr_map.insert(reqwest::header::ACCEPT_ENCODING, HeaderValue::from_static("identity"));
        }
        req_builder = req_builder.headers(hdr_map);
        if let Some(body) = &current_body {
            if !matches!(
                current_method,
                reqwest::Method::GET | reqwest::Method::HEAD
            ) {
                req_builder = req_builder.body(body.clone());
            }
        }

        let resp = req_builder
            .send()
            .await
            .map_err(|e| format!("网络请求失败: {e}"))?;

        let status = resp.status();
        if status.is_redirection() {
            if hop == MAX_REDIRECTS {
                return Err("重定向次数超过安全上限".to_string());
            }
            let Some(loc) = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
            else {
                return Ok((resp, current_url));
            };
            let next_url = current_url
                .join(loc)
                .map_err(|_| "重定向目标 URL 无效".to_string())?;
            let next_url = validate_public_url(next_url.as_str())?;

            // 跨域重定向清除敏感认证头
            let same_origin = next_url.scheme() == current_url.scheme()
                && next_url.host_str() == current_url.host_str()
                && next_url.port_or_known_default() == current_url.port_or_known_default();
            if !same_origin {
                current_headers.retain(|(k, _)| {
                    !k.eq_ignore_ascii_case("authorization") && !k.eq_ignore_ascii_case("cookie")
                });
            }

            // RFC 9110: 301/302/303 跳转降级为 GET 并丢弃 body
            if matches!(status.as_u16(), 301 | 302 | 303)
                && !matches!(current_method, reqwest::Method::GET | reqwest::Method::HEAD)
            {
                current_method = reqwest::Method::GET;
                current_body = None;
            }
            current_url = next_url;
            continue;
        }

        if raw_body && resp.headers().get_all(reqwest::header::CONTENT_ENCODING).iter().any(|value| {
            !value.to_str().is_ok_and(|encoding| encoding.eq_ignore_ascii_case("identity"))
        }) {
            return Err("音频流响应必须使用原始字节，服务端返回了压缩传输".to_string());
        }
        return Ok((resp, current_url));
    }

    Err("重定向次数超过安全上限".to_string())
}

/// 短期音频代理凭据：仅签发给已验证的外部音频 URL（如 LX 自定义源或需要 Referer 的 CDN），
/// 防止 `/audio-proxy` 被滥用为任意开放 SSRF / 同源脚本回显代理。
#[derive(Clone)]
pub struct AudioProxyGrant {
    pub url: String,
    pub proxy: AudioProxyRoute,
    pub headers: Vec<(String, String)>,
    pub expires_at: Instant,
}

#[derive(Clone)]
pub enum AudioProxyRoute {
    Configured,
    Explicit(Option<String>),
    Playback(crate::playback::cache::Media),
}

static AUDIO_GRANTS: LazyLock<Mutex<HashMap<String, AudioProxyGrant>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn register_audio_grant(url: String, headers: Vec<(String, String)>) -> String {
    register_audio_grant_with_proxy(url, headers, AudioProxyRoute::Configured)
}

pub fn register_audio_grant_with_proxy(
    url: String,
    headers: Vec<(String, String)>,
    proxy: AudioProxyRoute,
) -> String {
    use rand::RngCore;
    let mut rnd = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut rnd);
    let token = hex::encode(rnd);
    let now = Instant::now();
    let mut map = AUDIO_GRANTS.lock().unwrap();
    map.retain(|_, v| v.expires_at > now);
    if map.len() >= AUDIO_TOKEN_MAX_ENTRIES {
        if let Some(oldest_key) = map
            .iter()
            .min_by_key(|(_, v)| v.expires_at)
            .map(|(k, _)| k.clone())
        {
            map.remove(&oldest_key);
        }
    }
    map.insert(
        token.clone(),
        AudioProxyGrant {
            url,
            proxy,
            headers,
            expires_at: now + AUDIO_TOKEN_TTL,
        },
    );
    token
}

pub fn lookup_audio_grant(token: &str) -> Option<AudioProxyGrant> {
    let now = Instant::now();
    let mut map = AUDIO_GRANTS.lock().unwrap();
    let grant = map.get(token)?.clone();
    if grant.expires_at <= now {
        map.remove(token);
        return None;
    }
    Some(grant)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_private_loopback_cgnat_and_ipv6_mapped() {
        assert!(is_forbidden_ip("127.0.0.1".parse().unwrap()));
        assert!(is_forbidden_ip("10.0.0.1".parse().unwrap()));
        assert!(is_forbidden_ip("172.16.5.1".parse().unwrap()));
        assert!(is_forbidden_ip("192.168.1.1".parse().unwrap()));
        assert!(is_forbidden_ip("169.254.169.254".parse().unwrap()));
        assert!(is_forbidden_ip("100.64.0.1".parse().unwrap()));
        assert!(is_forbidden_ip("::1".parse().unwrap()));
        assert!(is_forbidden_ip("fc00::1".parse().unwrap()));
        assert!(is_forbidden_ip("fe80::1".parse().unwrap()));
        assert!(is_forbidden_ip("::ffff:127.0.0.1".parse().unwrap()));
        assert!(is_forbidden_ip("::ffff:192.168.1.10".parse().unwrap()));
        assert!(is_forbidden_ip("64:ff9b::10.0.0.1".parse().unwrap()));
        assert!(!is_forbidden_ip("1.1.1.1".parse().unwrap()));
        assert!(!is_forbidden_ip("8.8.8.8".parse().unwrap()));
        assert!(!is_forbidden_ip("2606:4700:4700::1111".parse().unwrap()));
    }

    #[test]
    fn validates_public_urls_and_rejects_internal_hosts() {
        assert!(validate_public_url("https://music.163.com/song").is_ok());
        assert!(validate_public_url("http://127.0.0.1:27232/api").is_err());
        assert!(validate_public_url("http://localhost:27232/player").is_err());
        assert!(validate_public_url("http://[::ffff:127.0.0.1]/").is_err());
        assert!(validate_public_url("http://2130706433/").is_err());
        assert!(validate_public_url("file:///C:/Windows/win.ini").is_err());
        assert!(validate_public_url("https://user:pass@example.com/a").is_err());
    }

    #[tokio::test]
    async fn resolver_rejects_local_names_and_mixed_answers() {
        use std::str::FromStr;
        let name = Name::from_str("localhost").unwrap();
        assert!(SafeDnsResolver.resolve(name).await.is_err());
        let public = "1.1.1.1:0".parse().unwrap();
        let private = "[::ffff:127.0.0.1]:0".parse().unwrap();
        assert!(validate_dns_answers("example.com", &[public]).is_ok());
        assert!(validate_dns_answers("example.com", &[public, private]).is_err());
        assert!(validate_dns_answers("example.com", &[]).is_err());
    }

    #[test]
    fn proxy_dns_rejects_mixed_internal_service_addresses() {
        let allowed = "192.168.1.2:27232".parse().unwrap();
        assert!(validate_proxy_answers(&[allowed]).is_ok());
        assert!(validate_proxy_answers(&[]).is_err());
        for blocked in ["127.0.0.2:27232", "0.0.0.0:27232", "[::]:27232", "[::ffff:127.0.0.1]:27232"] {
            assert!(validate_proxy_answers(&[allowed, blocked.parse().unwrap()]).is_err());
        }
    }

    #[tokio::test]
    async fn blocks_internal_service_as_an_explicit_proxy() {
        let timeout = Duration::from_secs(1);
        for host in ["localhost.", "127.0.0.1", "0.0.0.0", "[::]", "[::1]"] {
            let proxy = format!("http://{host}:27232");
            assert_eq!(safe_http_client(Some(&proxy), timeout, false).await.unwrap_err(), INTERNAL_PROXY_ERROR);
        }
        assert!(safe_http_client(Some("http://127.0.0.1:8080"), timeout, false).await.is_ok());
    }

    #[tokio::test]
    async fn streaming_client_keeps_raw_bytes_and_short_requests_decode_gzip() {
        use std::{io::{BufRead, BufReader, Write}, net::TcpListener};
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let proxy = format!("http://{}", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            for raw in [false, true] {
                let (mut socket, _) = listener.accept().unwrap();
                socket.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
                let headers: Vec<_> = BufReader::new(&socket).lines().map(Result::unwrap)
                    .take_while(|line| !line.is_empty()).collect();
                if raw {
                    assert!(headers.iter().any(|line| line.eq_ignore_ascii_case("accept-encoding: identity")));
                }
                let mut gzip = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
                gzip.write_all(b"payload").unwrap();
                let body = gzip.finish().unwrap();
                let mut response = format!("HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).into_bytes();
                response.extend_from_slice(&body);
                socket.write_all(&response).unwrap();
            }
        });
        let url = "http://cdn.example.com/audio".to_owned();
        let short = SafeRequestSpec::short(url.clone(), Duration::from_secs(5), Some(proxy.clone()));
        let (response, _) = execute_safe_request(short).await.unwrap();
        assert_eq!(response.bytes().await.unwrap().as_ref(), b"payload");
        let stream = SafeRequestSpec::streaming(url, Vec::new(), Some(proxy));
        assert!(execute_safe_request(stream).await.unwrap_err().contains("原始字节"));
        server.join().unwrap();
    }

    #[test]
    fn audio_grant_roundtrip() {
        let tok = register_audio_grant(
            "https://cdn.example.com/a.flac".into(),
            vec![("Referer".into(), "https://example.com/".into())],
        );
        let found = lookup_audio_grant(&tok).expect("grant should exist");
        assert_eq!(found.url, "https://cdn.example.com/a.flac");
        assert_eq!(found.headers.len(), 1);
    }
}
