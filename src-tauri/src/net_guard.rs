//! 统一网络出站安全守卫（SSRF 逐跳校验、DNS 固定连接地址、受限重定向与短期音频代理凭据）
//!
//! 供 `lx_source.rs`（`lx.request` 与脚本 URL 导入）、`download.rs`（音频与封面下载）
//! 以及 `server.rs`（`/audio-proxy`）共用，彻底隔离本地 `127.0.0.1:27232`、内网、
//! Link-Local、IPv6 ULA 与 IPv4-mapped IPv6 地址。

use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use url::Url;

pub const MAX_REDIRECTS: usize = 5;
const AUDIO_TOKEN_TTL: Duration = Duration::from_secs(20 * 60);
const AUDIO_TOKEN_MAX_ENTRIES: usize = 128;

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

/// 解析目标主机 DNS 并校验所有返回地址均为公网 IP，返回可固定连接的首个 SocketAddr。
/// - 始终受限 DNS 超时（不超过调用方剩余总超时与 10 秒）；
/// - 无论是直连还是显式代理，均强制 fail-closed（DNS 失败、返回空集或命中任意非公网 IP 均直接拦截）。
pub async fn resolve_and_pin(
    url: &Url,
    proxy_uri: Option<&str>,
    dns_timeout: Duration,
) -> Result<(String, SocketAddr), String> {
    let host = url
        .host_str()
        .ok_or_else(|| "URL 缺少主机名".to_string())?;
    if is_forbidden_host(host) {
        return Err(format!("禁止访问本地或内网地址: {host}"));
    }
    if let Some(proxy_raw) = proxy_uri.filter(|s| !s.trim().is_empty()) {
        // 禁止把代理本身指向本机内建音频/API 服务端口（127.0.0.1:27232）
        if let Ok(pu) = Url::parse(proxy_raw.trim()) {
            let ph = pu.host_str().unwrap_or_default().trim_matches(|c| c == '[' || c == ']');
            let is_loopback_proxy = ph.eq_ignore_ascii_case("localhost")
                || ph.parse::<IpAddr>().map(|ip| ip.is_loopback()).unwrap_or(false);
            if is_loopback_proxy && pu.port_or_known_default() == Some(27232) {
                return Err("安全拦截：禁止将代理指向应用内建本地服务端口".to_string());
            }
        }
    }

    let port = url.port_or_known_default().unwrap_or(80);
    let clean_host = host.trim_matches(|c| c == '[' || c == ']').to_string();

    if let Ok(ip) = clean_host.parse::<IpAddr>() {
        if is_forbidden_ip(ip) {
            return Err(format!("禁止访问非公网 IP: {ip}"));
        }
        return Ok((clean_host, SocketAddr::new(ip, port)));
    }

    if dns_timeout.is_zero() {
        return Err(format!("DNS 解析前请求已超时({clean_host})"));
    }

    let lookup_res = tokio::time::timeout(
        dns_timeout,
        tokio::net::lookup_host((clean_host.as_str(), port)),
    )
    .await
    .map_err(|_| format!("DNS 解析超时({clean_host})"))?
    .map(|iter| iter.collect::<Vec<SocketAddr>>());

    let addrs = lookup_res.map_err(|e| format!("DNS 解析失败({clean_host}): {e}"))?;
    if addrs.is_empty() {
        return Err(format!("DNS 未返回有效地址: {clean_host}"));
    }
    for addr in &addrs {
        if is_forbidden_ip(addr.ip()) {
            return Err(format!(
                "安全拦截：域名 {clean_host} 解析到非公网地址 {}",
                addr.ip()
            ));
        }
    }
    Ok((clean_host, addrs[0]))
}

/// 单跳受控 HTTP 客户端构造：
/// - 始终禁用自动重定向与隐式环境变量代理（`.no_proxy()`）
/// - 直连时强制固定已校验的公网 IP，杜绝 DNS Rebinding 与环境变量代理绕过
/// - 流式请求仅设置 `read_timeout`（空闲超时），避免 25s 总超时截断慢速无损音频流
pub fn build_hop_client(
    pinned: Option<&(String, SocketAddr)>,
    proxy_uri: Option<&str>,
    total_timeout: Option<Duration>,
    read_timeout: Duration,
) -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .user_agent(DEFAULT_UA)
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(read_timeout);

    if let Some(t) = total_timeout {
        builder = builder.timeout(t);
    }

    if let Some(proxy_raw) = proxy_uri.filter(|s| !s.trim().is_empty()) {
        let safe_proxy = crate::ipc::sanitize_proxy_url(proxy_raw)
            .ok_or_else(|| format!("非法代理配置: {proxy_raw}"))?;
        let proxy = reqwest::Proxy::all(&safe_proxy)
            .map_err(|e| format!("代理初始化失败: {e}"))?;
        builder = builder.proxy(proxy);
    } else if let Some((host, addr)) = pinned {
        builder = builder.resolve(host, *addr);
    }

    builder
        .build()
        .map_err(|e| format!("创建安全 HTTP 客户端失败: {e}"))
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
    pub read_timeout: Duration,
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
            read_timeout: timeout,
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
            read_timeout: Duration::from_secs(30),
        }
    }
}

/// 逐跳验证重定向并固定连接 IP 执行 HTTP 请求，返回最终响应与落地 URL。
pub async fn execute_safe_request(
    spec: SafeRequestSpec,
) -> Result<(reqwest::Response, Url), String> {
    let mut current_url = validate_public_url(&spec.url)?;
    let mut current_method = spec.method.clone();
    let mut current_body = spec.body.clone();
    let mut current_headers = spec.headers.clone();
    let overall_deadline = spec.timeout.map(|t| Instant::now() + t);
    let using_proxy = spec
        .proxy_uri
        .as_deref()
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);

    for hop in 0..=MAX_REDIRECTS {
        let remaining_total = match overall_deadline {
            Some(d) => {
                let rem = d.saturating_duration_since(Instant::now());
                if rem.is_zero() {
                    return Err("网络请求超时".to_string());
                }
                Some(rem)
            }
            None => None,
        };
        let dns_timeout = remaining_total
            .unwrap_or_else(|| Duration::from_secs(10))
            .min(Duration::from_secs(10));

        let pinned = resolve_and_pin(&current_url, spec.proxy_uri.as_deref(), dns_timeout).await?;

        let hop_total = match overall_deadline {
            Some(d) => {
                let rem = d.saturating_duration_since(Instant::now());
                if rem.is_zero() {
                    return Err("网络请求超时".to_string());
                }
                Some(rem)
            }
            None => None,
        };
        let hop_read_timeout = match hop_total {
            Some(rem) => spec.read_timeout.min(rem),
            None => spec.read_timeout,
        };

        let client = build_hop_client(
            if using_proxy { None } else { Some(&pinned) },
            spec.proxy_uri.as_deref(),
            hop_total,
            hop_read_timeout,
        )?;

        // 显式代理下对明文 HTTP 也固定已校验公网 IP 并注入原始 Host 头，防止代理侧二次 DNS 重绑定
        let mut req_url = current_url.clone();
        let mut forced_host_header: Option<String> = None;
        if using_proxy && current_url.scheme() == "http" {
            let orig_host = current_url.host_str().unwrap_or_default().to_string();
            if orig_host.parse::<IpAddr>().is_err() {
                let host_hdr = match current_url.port() {
                    Some(p) => format!("{orig_host}:{p}"),
                    None => orig_host,
                };
                if req_url.set_ip_host(pinned.1.ip()).is_ok() {
                    forced_host_header = Some(host_hdr);
                }
            }
        }

        let mut req_builder = client.request(current_method.clone(), req_url);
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
        if let Some(host_val) = forced_host_header {
            if let Ok(hv) = HeaderValue::from_str(&host_val) {
                hdr_map.insert(reqwest::header::HOST, hv);
            }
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

        return Ok((resp, current_url));
    }

    Err("重定向次数超过安全上限".to_string())
}

/// 短期音频代理凭据：仅签发给已验证的外部音频 URL（如 LX 自定义源或需要 Referer 的 CDN），
/// 防止 `/audio-proxy` 被滥用为任意开放 SSRF / 同源脚本回显代理。
#[derive(Clone)]
pub struct AudioProxyGrant {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub expires_at: Instant,
}

static AUDIO_GRANTS: LazyLock<Mutex<HashMap<String, AudioProxyGrant>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn register_audio_grant(url: String, headers: Vec<(String, String)>) -> String {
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
