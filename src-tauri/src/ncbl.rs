//! 网易云音乐桌面端 NCBL 加密播放日志上报（_plv 起播 / _pld 播放时长结算）
//!
//! 协议路径：POST https://clientlog3.music.163.com/api/clientlog/encrypt/upload?multiupload=true
//! 加密管线：
//! - 256-bit RSA KeyWrap（固定模数 e=65537）封装随机会话密钥 keyA -> keyB
//! - RFC 8439 ChaCha20 加密元数据块（keyB）与载荷分帧（keyA）
//! - RFC 8878 Zstd Raw-Block 帧封装日志记录（免外部原生依赖）
//! - 服务端回执校验：必须同时满足 code == 200 且 data.successfiles 包含本次上传文件名

use crate::net_guard::ProxyClientCache;
use rand::RngCore;
use serde::Serialize;
use serde_json::{Map, Value};
use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicUsize, Ordering},
        LazyLock, OnceLock,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const UPLOAD_URLS: &[&str] = &[
    "https://clientlog3.music.163.com/api/clientlog/encrypt/upload?multiupload=true",
    // 部分代理/TUN/AdGuard 去广告规则会屏蔽 clientlog3 域名，自动回退至同后端的网易云核心域名
    "https://interface3.music.163.com/api/clientlog/encrypt/upload?multiupload=true",
    "https://music.163.com/api/clientlog/encrypt/upload?multiupload=true",
];
const APP_VERSION: &str = "3.1.35";
const APP_VERSION_CODE: &str = "205293";
const OS_VER: &str = "Microsoft-Windows-10-Professional-build-19045-64bit";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; WOW64) AppleWebKit/537.36 (KHTML, like Gecko) Safari/537.36 Chrome/91.0.4472.164 NeteaseMusicDesktop/3.1.35";
const REFERER: &str = "https://music.163.com/di";

const NCBL_MAGIC: &[u8; 4] = b"NCBL";
const NCBL_VERSION: u32 = 3;
const HEADER_FIXED_LEN: usize = 70;
const META_BLOCK_TYPE: u16 = 0x4343;
const DEFAULT_MAX_FRAME: usize = 0x8000;
const ZSTD_MAX_RAW_BLOCK: usize = 128 * 1024;

/// 网易 NCBL 固定 256-bit RSA 模数（小端 8×u32 表示）
/// 0xfd90bd466ff9bc8a3fec2fbcf263b90d5c564879fa5d7aab89b31c1d5cb4139d
const RSA_N_LE: [u32; 8] = [
    0x5cb4_139d,
    0x89b3_1c1d,
    0xfa5d_7aab,
    0x5c56_4879,
    0xf263_b90d,
    0x3fec_2fbc,
    0x6ff9_bc8a,
    0xfd90_bd46,
];

const CHACHA_SIGMA: [u32; 4] = [0x6170_7865, 0x3320_646e, 0x7962_2d32, 0x6b20_6574];

static STABLE_DEVICE_ID: OnceLock<String> = OnceLock::new();
static STABLE_WNMCID: OnceLock<String> = OnceLock::new();
static PROXY_HTTP_CLIENT: LazyLock<ProxyClientCache> = LazyLock::new(ProxyClientCache::default);
static HTTP_CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
static PREFERRED_UPLOAD_IDX: AtomicUsize = AtomicUsize::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackEvent {
    /// 开始播放（写入「最近播放」）
    Plv,
    /// 播放结算（计入「听歌时长 / 累计听歌数 / 听歌排行」）
    Pld,
}

impl PlaybackEvent {
    pub fn as_str(self) -> &'static str {
        match self {
            PlaybackEvent::Plv => "_plv",
            PlaybackEvent::Pld => "_pld",
        }
    }
}

#[derive(Debug, Clone)]
pub struct PlaybackReport {
    pub id: i64,
    pub source_id: String,
    pub source: String,
    pub event: PlaybackEvent,
    pub played_sec: i64,
    pub total_sec: i64,
    pub completed: bool,
    pub bitrate_kbps: i64,
    pub level: String,
    pub fee: i64,
    pub vip_type: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct UploadResult {
    pub code: i64,
    pub accepted: bool,
    pub event: String,
    pub file_name: String,
    pub endpoint: String,
    pub remote: Value,
}

fn stable_device_id() -> &'static str {
    STABLE_DEVICE_ID.get_or_init(|| {
        let mut bytes = [0u8; 16];
        rand::thread_rng().fill_bytes(&mut bytes);
        bytes.iter().map(|b| format!("{b:02X}")).collect()
    })
}

fn stable_wnmcid() -> &'static str {
    STABLE_WNMCID.get_or_init(|| {
        let mut bytes = [0u8; 3];
        rand::thread_rng().fill_bytes(&mut bytes);
        let prefix: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        let ms = now_millis();
        format!("{prefix}.{ms}.01.0")
    })
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn default_http_client() -> &'static reqwest::Client {
    HTTP_CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .pool_max_idle_per_host(1)
            .pool_idle_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(15))
            .build()
            .expect("failed to build NCBL HTTP client")
    })
}

pub fn normalize_source(raw: Option<&str>) -> &'static str {
    match raw.unwrap_or("list").trim().to_ascii_lowercase().as_str() {
        "album" => "album",
        "artist" => "artist",
        "fm" => "fm",
        _ => "list",
    }
}

/// 解析 Cookie 字符串（不做 URL 解码，防止 MUSIC_U 中的 '+' 被破坏）
pub fn parse_cookie_map(raw: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for part in raw.split(';') {
        if let Some((k, v)) = part.split_once('=') {
            let key = k.trim();
            let val = v.trim();
            if !key.is_empty() {
                map.insert(key.to_string(), val.to_string());
            }
        }
    }
    map
}

// ---- RFC 8439 ChaCha20 ----

#[inline]
fn quarter_round(s: &mut [u32; 16], a: usize, b: usize, c: usize, d: usize) {
    s[a] = s[a].wrapping_add(s[b]);
    s[d] = (s[d] ^ s[a]).rotate_left(16);
    s[c] = s[c].wrapping_add(s[d]);
    s[b] = (s[b] ^ s[c]).rotate_left(12);
    s[a] = s[a].wrapping_add(s[b]);
    s[d] = (s[d] ^ s[a]).rotate_left(8);
    s[c] = s[c].wrapping_add(s[d]);
    s[b] = (s[b] ^ s[c]).rotate_left(7);
}

fn chacha_block(key: &[u8; 32], counter: u32, nonce: &[u8; 12]) -> [u8; 64] {
    let mut state = [0u32; 16];
    state[0..4].copy_from_slice(&CHACHA_SIGMA);
    for i in 0..8 {
        state[4 + i] = u32::from_le_bytes([
            key[i * 4],
            key[i * 4 + 1],
            key[i * 4 + 2],
            key[i * 4 + 3],
        ]);
    }
    state[12] = counter;
    state[13] = u32::from_le_bytes([nonce[0], nonce[1], nonce[2], nonce[3]]);
    state[14] = u32::from_le_bytes([nonce[4], nonce[5], nonce[6], nonce[7]]);
    state[15] = u32::from_le_bytes([nonce[8], nonce[9], nonce[10], nonce[11]]);

    let mut work = state;
    for _ in 0..10 {
        quarter_round(&mut work, 0, 4, 8, 12);
        quarter_round(&mut work, 1, 5, 9, 13);
        quarter_round(&mut work, 2, 6, 10, 14);
        quarter_round(&mut work, 3, 7, 11, 15);
        quarter_round(&mut work, 0, 5, 10, 15);
        quarter_round(&mut work, 1, 6, 11, 12);
        quarter_round(&mut work, 2, 7, 8, 13);
        quarter_round(&mut work, 3, 4, 9, 14);
    }

    let mut out = [0u8; 64];
    for i in 0..16 {
        let word = work[i].wrapping_add(state[i]).to_le_bytes();
        out[i * 4..i * 4 + 4].copy_from_slice(&word);
    }
    out
}

pub fn chacha20(key: &[u8; 32], counter: u32, nonce: &[u8; 12], data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    for (block_idx, chunk) in data.chunks(64).enumerate() {
        let ks = chacha_block(key, counter.wrapping_add(block_idx as u32), nonce);
        for (b, k) in chunk.iter().zip(ks.iter()) {
            out.push(b ^ k);
        }
    }
    out
}

// ---- 256-bit RSA KeyWrap (e = 65537, mod RSA_N) ----

fn add_mod(a: [u32; 8], b: [u32; 8]) -> [u32; 8] {
    let mut sum = [0u32; 8];
    let mut carry = 0u64;
    for i in 0..8 {
        let v = (a[i] as u64) + (b[i] as u64) + carry;
        sum[i] = v as u32;
        carry = v >> 32;
    }

    let mut ge_mod = true;
    for i in (0..8).rev() {
        if sum[i] != RSA_N_LE[i] {
            ge_mod = sum[i] > RSA_N_LE[i];
            break;
        }
    }

    if carry != 0 || ge_mod {
        let mut borrow = 0u64;
        for i in 0..8 {
            let lhs = sum[i] as u64;
            let rhs = (RSA_N_LE[i] as u64) + borrow;
            sum[i] = lhs.wrapping_sub(rhs) as u32;
            borrow = if lhs < rhs { 1 } else { 0 };
        }
    }
    sum
}

fn mul_mod(a: [u32; 8], b: [u32; 8]) -> [u32; 8] {
    let mut result = [0u32; 8];
    let mut value = a;
    for bit in 0..256 {
        if (b[bit / 32] & (1u32 << (bit % 32))) != 0 {
            result = add_mod(result, value);
        }
        value = add_mod(value, value);
    }
    result
}

pub fn rsa_wrap(key_a: &[u8; 32]) -> [u8; 32] {
    // key_a 为大端 32 字节（调用前保证 key_a[0] < 0xa3 < 0xfd，严格小于模数 N）
    let mut base = [0u32; 8];
    for i in 0..8 {
        let be_off = (7 - i) * 4;
        base[i] = u32::from_be_bytes([
            key_a[be_off],
            key_a[be_off + 1],
            key_a[be_off + 2],
            key_a[be_off + 3],
        ]);
    }
    // 65537 = 2^16 + 1：16 次平方再乘以底数
    let mut val = base;
    for _ in 0..16 {
        val = mul_mod(val, val);
    }
    val = mul_mod(val, base);

    let mut out = [0u8; 32];
    for i in 0..8 {
        let be_off = (7 - i) * 4;
        out[be_off..be_off + 4].copy_from_slice(&val[i].to_be_bytes());
    }
    out
}

// ---- RFC 8878 Zstd Raw-Block 帧 ----

pub fn zstd_raw_frame(data: &[u8]) -> Result<Vec<u8>, String> {
    if data.len() > 1_048_576 {
        return Err("NCBL payload exceeds 1MB limit".into());
    }
    let mut out = Vec::with_capacity(data.len() + 32);
    // Magic (0xFD2FB528 LE) + FHD (0xA0: Single_Segment=1, 4-byte FCS, no dict/checksum)
    out.extend_from_slice(&[0x28, 0xb5, 0x2f, 0xfd, 0xa0]);
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());

    if data.is_empty() {
        out.extend_from_slice(&[0x01, 0x00, 0x00]);
        return Ok(out);
    }

    let mut offset = 0usize;
    while offset < data.len() {
        let count = (data.len() - offset).min(ZSTD_MAX_RAW_BLOCK);
        let last = offset + count == data.len();
        let header = ((count as u32) << 3) | if last { 1 } else { 0 };
        out.push((header & 0xff) as u8);
        out.push(((header >> 8) & 0xff) as u8);
        out.push(((header >> 16) & 0xff) as u8);
        out.extend_from_slice(&data[offset..offset + count]);
        offset += count;
    }
    Ok(out)
}

// ---- NCBL v3 封包 ----

pub fn encrypt_ncbl_with_params(
    meta_json: &[u8],
    body: &[u8],
    mut key_a: [u8; 32],
    uuid: [u8; 16],
    base_seq: u16,
) -> Result<Vec<u8>, String> {
    if meta_json.len() > (u16::MAX as usize) - HEADER_FIXED_LEN - 4 {
        return Err("NCBL metadata too large".into());
    }
    if key_a[0] >= 0xa3 {
        key_a[0] = 0xa2;
    }

    let key_b = rsa_wrap(&key_a);
    let mut nonce = [0u8; 12];
    nonce.copy_from_slice(&uuid[0..12]);
    let counter = u32::from_le_bytes([uuid[12], uuid[13], uuid[14], uuid[15]]) >> 2;

    let meta_cipher = chacha20(&key_b, counter, &nonce, meta_json);
    let mut meta_block = Vec::with_capacity(4 + meta_cipher.len());
    meta_block.extend_from_slice(&META_BLOCK_TYPE.to_le_bytes());
    meta_block.extend_from_slice(&(meta_cipher.len() as u16).to_le_bytes());
    meta_block.extend_from_slice(&meta_cipher);

    let header_len = (HEADER_FIXED_LEN + meta_block.len()) as u16;
    let compressed = zstd_raw_frame(body)?;

    let mut frames = Vec::with_capacity(compressed.len() + 32);
    let mut seq = base_seq as u32;
    let mut frame_count = 0u32;
    let mut off = 0usize;
    loop {
        let end = (off + DEFAULT_MAX_FRAME).min(compressed.len());
        let slice = &compressed[off..end];
        let cipher = chacha20(&key_a, counter, &nonce, slice);
        frames.extend_from_slice(&(cipher.len() as u16).to_le_bytes());
        frames.extend_from_slice(&seq.to_le_bytes());
        frames.extend_from_slice(&cipher);
        seq = seq.wrapping_add(1);
        frame_count += 1;
        off = end;
        if off >= compressed.len() {
            break;
        }
    }

    let mut packet = Vec::with_capacity(HEADER_FIXED_LEN + meta_block.len() + frames.len());
    packet.extend_from_slice(NCBL_MAGIC);
    packet.extend_from_slice(&NCBL_VERSION.to_le_bytes());
    packet.extend_from_slice(&header_len.to_le_bytes());
    packet.extend_from_slice(&uuid);
    packet.extend_from_slice(&key_b);
    packet.extend_from_slice(&(base_seq as u32).to_le_bytes());
    packet.extend_from_slice(&((base_seq as u32).wrapping_add(frame_count - 1)).to_le_bytes());
    packet.extend_from_slice(&(frames.len() as u32).to_le_bytes());
    packet.extend_from_slice(&meta_block);
    packet.extend_from_slice(&frames);
    Ok(packet)
}

pub fn encrypt_ncbl(meta_json: &[u8], body: &[u8]) -> Result<Vec<u8>, String> {
    let mut rng = rand::thread_rng();
    let mut key_a = [0u8; 32];
    rng.fill_bytes(&mut key_a);
    let mut uuid = [0u8; 16];
    rng.fill_bytes(&mut uuid);
    uuid[6] = (uuid[6] & 0x0f) | 0x40;
    uuid[8] = (uuid[8] & 0x3f) | 0x80;
    let mut seq_bytes = [0u8; 2];
    rng.fill_bytes(&mut seq_bytes);
    let base_seq = u16::from_le_bytes(seq_bytes);
    encrypt_ncbl_with_params(meta_json, body, key_a, uuid, base_seq)
}

// ---- 元数据、Cookie 与 PLV / PLD 记录构建 ----

pub fn build_metadata_and_cookie(
    cookies: &BTreeMap<String, String>,
) -> Result<(String, String), String> {
    let token = cookies
        .get("MUSIC_U")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "缺少 MUSIC_U 鉴权令牌".to_string())?;

    let device_id = cookies
        .get("deviceId")
        .or_else(|| cookies.get("sDeviceId"))
        .map(|s| s.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| stable_device_id());

    let wnmcid = cookies
        .get("WNMCID")
        .map(|s| s.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| stable_wnmcid());

    let mut meta: BTreeMap<&'static str, String> = BTreeMap::new();
    meta.insert(
        "JSESSIONID-WYYY",
        cookies.get("JSESSIONID-WYYY").cloned().unwrap_or_default(),
    );
    meta.insert("MUSIC_U", token.to_string());
    meta.insert("NMTID", cookies.get("NMTID").cloned().unwrap_or_default());
    meta.insert(
        "WEVNSM",
        cookies
            .get("WEVNSM")
            .cloned()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "1.0.0".to_string()),
    );
    meta.insert("WNMCID", wnmcid.to_string());
    meta.insert("__csrf", cookies.get("__csrf").cloned().unwrap_or_default());
    meta.insert("_iuqxldmzr_", "33".to_string());
    meta.insert(
        "_ntes_nnid",
        cookies
            .get("_ntes_nnid")
            .cloned()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| ",".to_string()),
    );
    meta.insert(
        "_ntes_nuid",
        cookies.get("_ntes_nuid").cloned().unwrap_or_default(),
    );
    // 统一使用与 PC 桌面端日志协议一致的固定客户端画像，不混入移动端 UA/appver
    meta.insert("appver", format!("{APP_VERSION}.{APP_VERSION_CODE}"));
    meta.insert("channel", "netease".to_string());
    meta.insert(
        "clientSign",
        cookies.get("clientSign").cloned().unwrap_or_default(),
    );
    meta.insert("deviceId", device_id.to_string());
    meta.insert("mode", String::new());
    meta.insert("ntes_kaola_ad", "1".to_string());
    meta.insert("os", "pc".to_string());
    meta.insert("osver", OS_VER.to_string());

    let meta_json =
        serde_json::to_string(&meta).map_err(|e| format!("序列化元数据失败: {e}"))?;

    let mut header_cookies = meta;
    header_cookies.insert("__remember_me", "true".to_string());
    let cookie_header = header_cookies
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("; ");

    Ok((meta_json, cookie_header))
}

pub fn build_log_record(req: &PlaybackReport, now_sec: i64) -> Vec<u8> {
    let source_id = if req.source_id.trim().is_empty() {
        req.id.to_string()
    } else {
        req.source_id.trim().to_string()
    };
    let source_name = normalize_source(Some(&req.source));
    let total_sec = req.total_sec.max(0);

    let mut fields = Map::new();
    fields.insert("alg".into(), Value::String(String::new()));
    fields.insert(
        "app_mode".into(),
        Value::from(if req.event == PlaybackEvent::Plv {
            2
        } else {
            1
        }),
    );
    if req.bitrate_kbps > 0 {
        fields.insert("bitrate".into(), Value::from(req.bitrate_kbps));
    }
    let level = req.level.trim().to_ascii_lowercase();
    if !level.is_empty() {
        fields.insert("bitrate_level".into(), Value::String(level));
    }
    fields.insert("channel".into(), Value::String("netease".into()));
    fields.insert("curStartChannel".into(), Value::String(String::new()));
    fields.insert("download".into(), Value::from(0));
    fields.insert("fee".into(), Value::from(req.fee.max(0)));
    fields.insert("file".into(), Value::from(4));
    fields.insert("id".into(), Value::String(req.id.to_string()));
    fields.insert("is_heart".into(), Value::from(0));
    fields.insert("is_listentogether".into(), Value::from(0));
    fields.insert("libra_abt".into(), Value::String(String::new()));
    fields.insert("mode".into(), Value::String("circulation".into()));
    fields.insert("musiceffect_id".into(), Value::String(String::new()));
    fields.insert("resource_ratio".into(), Value::String(String::new()));
    fields.insert("resource_time".into(), Value::from(total_sec));
    fields.insert("rightSource".into(), Value::from(0));
    fields.insert("source".into(), Value::String(source_name.into()));
    fields.insert("sourceId".into(), Value::String(source_id));
    fields.insert("sourcetype".into(), Value::String("track".into()));
    fields.insert("status".into(), Value::String("front".into()));
    fields.insert("type".into(), Value::String("song".into()));
    fields.insert("vipType".into(), Value::String(req.vip_type.clone()));

    if req.event == PlaybackEvent::Pld {
        let elapsed = if total_sec > 0 {
            req.played_sec.clamp(0, total_sec)
        } else {
            req.played_sec.max(0)
        };
        fields.insert(
            "end".into(),
            Value::String(
                if req.completed {
                    "playend"
                } else {
                    "interrupt"
                }
                .into(),
            ),
        );
        fields.insert("realtime".into(), Value::from(elapsed));
        fields.insert("time".into(), Value::from(elapsed));
    }

    let json = serde_json::to_string(&Value::Object(fields)).unwrap_or_default();
    format!("{now_sec}\x01{}\x01{json}", req.event.as_str()).into_bytes()
}

fn build_multipart(payload: &[u8]) -> (String, String, Vec<u8>) {
    let mut rng = rand::thread_rng();
    let mut b = [0u8; 16];
    rng.fill_bytes(&mut b);
    let boundary: String = b.iter().map(|x| format!("{x:02x}")).collect();

    let mut r1 = [0u8; 4];
    let mut r2 = [0u8; 4];
    rng.fill_bytes(&mut r1);
    rng.fill_bytes(&mut r2);
    let pid_part = 10_000 + (u32::from_le_bytes(r1) % 90_000);
    let rand_part = u32::from_le_bytes(r2).max(1);
    let file_name = format!("op_{pid_part}_0_{rand_part}");

    let header = format!(
        "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{file_name}\"\r\nContent-Type: multipart/form-data\r\n\r\n"
    );
    let footer = format!("\r\n--{boundary}--\r\n");

    let mut body = Vec::with_capacity(header.len() + payload.len() + footer.len());
    body.extend_from_slice(header.as_bytes());
    body.extend_from_slice(payload);
    body.extend_from_slice(footer.as_bytes());
    (boundary, file_name, body)
}

fn ordered_upload_indices(preferred: usize) -> Vec<usize> {
    let len = UPLOAD_URLS.len();
    let start = if preferred < len { preferred } else { 0 };
    (0..len).map(|offset| (start + offset) % len).collect()
}

pub async fn upload_playback_report(
    req: &PlaybackReport,
    raw_cookie: &str,
    proxy: Option<&str>,
) -> Result<UploadResult, String> {
    let cookies = parse_cookie_map(raw_cookie);
    let (meta_json, cookie_header) = build_metadata_and_cookie(&cookies)?;
    let record = build_log_record(req, now_secs());
    let packet = encrypt_ncbl(meta_json.as_bytes(), &record)?;
    let (boundary, file_name, multipart_body) = build_multipart(&packet);

    let custom_client = match proxy.map(str::trim).filter(|s| !s.is_empty()) {
        Some(p) => Some(PROXY_HTTP_CLIENT.get(p, || {
            let proxy = reqwest::Proxy::all(p).map_err(|e| format!("代理配置无效: {e}"))?;
            reqwest::Client::builder()
                .proxy(proxy)
                .pool_max_idle_per_host(2)
                .pool_idle_timeout(Duration::from_secs(30))
                .timeout(Duration::from_secs(15))
                .build()
                .map_err(|e| format!("创建代理 HTTP 客户端失败: {e}"))
        })?),
        None => None,
    };
    let client = custom_client.as_ref().unwrap_or_else(|| default_http_client());

    let preferred = PREFERRED_UPLOAD_IDX.load(Ordering::Relaxed);
    let mut last_err: Option<String> = None;
    let mut last_unaccepted: Option<UploadResult> = None;

    for idx in ordered_upload_indices(preferred) {
        let endpoint = UPLOAD_URLS[idx];
        let resp = match client
            .post(endpoint)
            .header(
                reqwest::header::CONTENT_TYPE,
                format!("multipart/form-data; boundary={boundary}"),
            )
            .header(reqwest::header::REFERER, REFERER)
            .header(reqwest::header::USER_AGENT, USER_AGENT)
            .header(reqwest::header::ACCEPT_LANGUAGE, "zh-CN,zh;q=0.8")
            .header(reqwest::header::COOKIE, &cookie_header)
            .body(multipart_body.clone())
            .send()
            .await
        {
            Ok(r) => r,
            Err(e) => {
                eprintln!("[ncbl] 端点 {endpoint} 不可达，尝试回退: {e}");
                last_err = Some(format!("上传 NCBL 播放日志失败 ({endpoint}): {e}"));
                continue;
            }
        };

        let bytes = match resp.bytes().await {
            Ok(b) => b,
            Err(e) => {
                last_err = Some(format!("读取 NCBL 响应失败 ({endpoint}): {e}"));
                continue;
            }
        };

        let remote: Value = serde_json::from_slice(&bytes).unwrap_or_else(|_| {
            serde_json::json!({
                "code": -1,
                "raw": String::from_utf8_lossy(&bytes).into_owned()
            })
        });

        let code = remote.get("code").and_then(|v| v.as_i64()).unwrap_or(-1);
        let accepted = code == 200
            && remote
                .pointer("/data/successfiles")
                .and_then(|v| v.as_array())
                .map(|arr| arr.iter().any(|item| item.as_str() == Some(file_name.as_str())))
                .unwrap_or(false);

        let result = UploadResult {
            code,
            accepted,
            event: req.event.as_str().to_string(),
            file_name: file_name.clone(),
            endpoint: endpoint.to_string(),
            remote,
        };

        if accepted {
            if idx != preferred {
                PREFERRED_UPLOAD_IDX.store(idx, Ordering::Relaxed);
            }
            return Ok(result);
        }
        last_unaccepted = Some(result);
    }

    if let Some(res) = last_unaccepted {
        return Ok(res);
    }
    Err(last_err.unwrap_or_else(|| "上传 NCBL 播放日志失败：所有端点均不可用".to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex_decode(s: &str) -> Vec<u8> {
        let clean: String = s.chars().filter(|c| !c.is_whitespace()).collect();
        (0..clean.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&clean[i..i + 2], 16).unwrap())
            .collect()
    }

    fn hex_encode(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    #[test]
    fn chacha20_matches_rfc8439_section_2_4_2_vector() {
        let key: [u8; 32] = hex_decode(
            "000102030405060708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f",
        )
        .try_into()
        .unwrap();
        let nonce: [u8; 12] = hex_decode("000000000000004a00000000").try_into().unwrap();
        let plaintext = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";
        let expected = hex_decode(
            "6e2e359a2568f98041ba0728dd0d6981e97e7aec1d4360c20a27afccfd9fae0b\
             f91b65c5524733ab8f593dabcd62b3571639d624e65152ab8f530c359f0861d8\
             07ca0dbf500d6a6156a38e088a22b65e52bc514d16ccf806818ce91ab7793736\
             5af90bbf74a35be6b40b8eedf2785e42874d",
        );
        let actual = chacha20(&key, 1, &nonce, plaintext);
        assert_eq!(actual, expected);
    }

    #[test]
    fn rsa_wrap_matches_known_256bit_modpow_vector() {
        // 与 Node.js BigInt 独立计算的 keyA^65537 mod RSA_N 逐字节一致
        let mut key_a = [0u8; 32];
        for (i, b) in key_a.iter_mut().enumerate() {
            *b = (i as u8) + 1;
        }
        assert_eq!(
            hex_encode(&rsa_wrap(&key_a)),
            "6bbe1d33edab42781e9413abedb5d845a16ac5cbd798efc8f4bf5c57d8a11719"
        );

        let mut two = [0u8; 32];
        two[31] = 2;
        assert_eq!(
            hex_encode(&rsa_wrap(&two)),
            "93bb0659db4c41a39870a67a3ddf90454e595382c067cdd99cac559fffc1e4a7"
        );
    }

    #[test]
    fn zstd_raw_frame_handles_empty_small_and_multiblock() {
        let f0 = zstd_raw_frame(&[]).unwrap();
        assert_eq!(&f0[0..5], &[0x28, 0xb5, 0x2f, 0xfd, 0xa0]);
        assert_eq!(&f0[5..9], &0u32.to_le_bytes());
        assert_eq!(&f0[9..12], &[0x01, 0x00, 0x00]);

        let sample = b"1700000000\x01_plv\x01{\"id\":\"186016\"}";
        let f1 = zstd_raw_frame(sample).unwrap();
        assert_eq!(&f1[0..5], &[0x28, 0xb5, 0x2f, 0xfd, 0xa0]);
        assert_eq!(&f1[5..9], &(sample.len() as u32).to_le_bytes());
        assert_eq!(&f1[12..], sample);

        let big = vec![0x42u8; ZSTD_MAX_RAW_BLOCK + 5];
        let f2 = zstd_raw_frame(&big).unwrap();
        // 9-byte frame header + 2 blocks (3+131072) + (3+5)
        assert_eq!(f2.len(), 9 + 3 + ZSTD_MAX_RAW_BLOCK + 3 + 5);
    }

    #[test]
    fn ncbl_packet_header_and_plv_pld_records_are_well_formed() {
        let report_plv = PlaybackReport {
            id: 186016,
            source_id: "98765".into(),
            source: "album".into(),
            event: PlaybackEvent::Plv,
            played_sec: 0,
            total_sec: 245,
            completed: false,
            bitrate_kbps: 968,
            level: "lossless".into(),
            fee: 8,
            vip_type: "11".into(),
        };
        let plv_bytes = build_log_record(&report_plv, 1_760_000_000);
        let plv_str = String::from_utf8(plv_bytes.clone()).unwrap();
        let mut parts = plv_str.splitn(3, '\x01');
        assert_eq!(parts.next(), Some("1760000000"));
        assert_eq!(parts.next(), Some("_plv"));
        let plv_json: Value = serde_json::from_str(parts.next().unwrap()).unwrap();
        assert_eq!(plv_json["id"], "186016");
        assert_eq!(plv_json["source"], "album");
        assert_eq!(plv_json["sourceId"], "98765");
        assert_eq!(plv_json["resource_time"], 245);
        assert_eq!(plv_json["bitrate"], 968);
        assert_eq!(plv_json["bitrate_level"], "lossless");
        assert_eq!(plv_json["app_mode"], 2);
        assert!(plv_json.get("time").is_none());

        let report_pld = PlaybackReport {
            event: PlaybackEvent::Pld,
            played_sec: 245,
            completed: true,
            ..report_plv
        };
        let pld_bytes = build_log_record(&report_pld, 1_760_000_245);
        let pld_str = String::from_utf8(pld_bytes).unwrap();
        let pld_json: Value = serde_json::from_str(pld_str.splitn(3, '\x01').nth(2).unwrap()).unwrap();
        assert_eq!(pld_json["time"], 245);
        assert_eq!(pld_json["realtime"], 245);
        assert_eq!(pld_json["end"], "playend");
        assert_eq!(pld_json["app_mode"], 1);

        let cookies = parse_cookie_map("MUSIC_U=test_token_123+abc; __csrf=deadbeef");
        let (meta_json, cookie_header) = build_metadata_and_cookie(&cookies).unwrap();
        assert!(cookie_header.contains("MUSIC_U=test_token_123+abc"));
        assert!(cookie_header.contains("__remember_me=true"));
        assert!(cookie_header.contains("os=pc"));

        let packet = encrypt_ncbl(meta_json.as_bytes(), &plv_bytes).unwrap();
        assert_eq!(&packet[0..4], b"NCBL");
        assert_eq!(u32::from_le_bytes(packet[4..8].try_into().unwrap()), 3);
        let header_len = u16::from_le_bytes(packet[8..10].try_into().unwrap()) as usize;
        assert_eq!(header_len, HEADER_FIXED_LEN + 4 + meta_json.len());
    }

    #[test]
    fn ordered_upload_indices_rotates_all_endpoints() {
        assert_eq!(ordered_upload_indices(0), vec![0, 1, 2]);
        assert_eq!(ordered_upload_indices(1), vec![1, 2, 0]);
        assert_eq!(ordered_upload_indices(2), vec![2, 0, 1]);
        assert_eq!(ordered_upload_indices(99), vec![0, 1, 2]);
    }

    #[tokio::test]
    #[ignore = "hits live clientlog3.music.163.com to verify wire format acceptance"]
    async fn live_clientlog3_accepts_ncbl_wire_format() {
        let report = PlaybackReport {
            id: 186016,
            source_id: "186016".into(),
            source: "list".into(),
            event: PlaybackEvent::Plv,
            played_sec: 0,
            total_sec: 240,
            completed: false,
            bitrate_kbps: 320,
            level: "exhigh".into(),
            fee: 0,
            vip_type: String::new(),
        };
        let res = upload_playback_report(&report, "MUSIC_U=wire_format_probe_only", None)
            .await
            .expect("upload to clientlog3 failed");
        println!("LIVE_NCBL_RES={res:?}");
        assert_eq!(res.code, 200);
        assert!(
            res.accepted,
            "clientlog3 must accept our NCBL wire format and echo filename in successfiles: {:?}",
            res.remote
        );
    }
}
