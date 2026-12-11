//! LX Music 自定义音源引擎（Rust 内嵌 QuickJS 沙箱，兼容 LX User API v2.0.0）
//!
//! 架构要点：
//! - 独立 OS 线程运行单线程 Tokio + `rquickjs::AsyncRuntime` + `LocalSet`，通过优先级队列区分
//!   「播放/控制请求（高优先级）」与「预取/批量下载请求（低优先级）」，防止批量下载堵住切歌；
//! - 严密隔离与资源上限：64MB JS 堆上限、1MB 栈上限、每次同步 JS 切片 4s `set_interrupt_handler`
//!   硬超时、单次 `musicUrl` 15s 总时限、最大 8 路并发 `lx.request`、单响应 10MB 上限、zlib 解压 10MB 防炸弹；
//! - 世代取消（generation）：切换/重载/停用脚本时立即取消上一世代的全部在途 HTTP 请求与定时器，丢弃迟到回调；
//! - 完整协议兼容：`globalThis.lx` / `window.lx`、`EVENT_NAMES`（inited/request/updateAlert）、`on`/`send`、
//!   `request(url, options, cb)`（返回 `cancelHttp`，经 `net_guard` 逐跳防 SSRF 并自动跟随应用代理）、
//!   `utils.buffer`、`utils.crypto`（md5 / aes-128-cbc / aes-128-ecb / rsaEncrypt 无填充左补零 / randomBytes）、
//!   `utils.zlib`（inflate / deflate）；
//! - 持久化：脚本文件存于 `app_data_dir/lx-sources/<id>.js`，清单与配置存于 `settings.json` 顶层 `lxSources` 键。

use aes::cipher::{block_padding::Pkcs7, BlockEncryptMut, KeyInit, KeyIvInit};
use base64::Engine as _;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use flate2::Compression;
use md5::{Digest, Md5};
use rand::RngCore;
use rquickjs::prelude::Func;
use rquickjs::{AsyncContext, AsyncRuntime, Function, TypedArray};
use rsa::pkcs1::DecodeRsaPublicKey;
use rsa::pkcs8::DecodePublicKey;
use rsa::traits::PublicKeyParts;
use rsa::RsaPublicKey;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::future::Future;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_dialog::DialogExt;
use tokio::sync::{mpsc, oneshot, watch, Semaphore};

use crate::net_guard::{self, SafeRequestSpec};
use crate::settings::{self, Settings};

#[cfg(desktop)]
const JS_MEMORY_LIMIT_BYTES: usize = 32 * 1024 * 1024;
#[cfg(not(desktop))]
const JS_MEMORY_LIMIT_BYTES: usize = 24 * 1024 * 1024;
const JS_MAX_STACK_BYTES: usize = 1024 * 1024;
const JS_SYNC_SLICE_TIMEOUT_MS: u64 = 4_000;
const SCRIPT_INIT_TIMEOUT_SECS: u64 = 10;
const MUSIC_URL_TIMEOUT_SECS: u64 = 15;
const MAX_SCRIPT_BYTES: usize = 2 * 1024 * 1024;
const MAX_HTTP_RESPONSE_BYTES: usize = 10 * 1024 * 1024;
const MAX_HTTP_OPTIONS_BYTES: usize = 256 * 1024;
const MAX_INITED_PAYLOAD_BYTES: usize = 64 * 1024;
const MAX_ALERT_PAYLOAD_BYTES: usize = 16 * 1024;
const MAX_CALL_RESULT_BYTES: usize = 16 * 1024;
const MAX_ZLIB_OUTPUT_BYTES: usize = 10 * 1024 * 1024;
const MAX_CONCURRENT_LX_HTTP: usize = 8;
const MAX_PENDING_LX_HTTP: usize = 16;
const MAX_PENDING_LX_TIMERS: usize = 32;
const HOST_EVENT_CHANNEL_CAP: usize = 256;
const MAX_LOG_ENTRIES: usize = 200;
const MAX_LOG_MSG_CHARS: usize = 1024;

type Aes128CbcEnc = cbc::Encryptor<aes::Aes128>;
type Aes256CbcEnc = cbc::Encryptor<aes::Aes256>;
type Aes128EcbEnc = ecb::Encryptor<aes::Aes128>;
type Aes256EcbEnc = ecb::Encryptor<aes::Aes256>;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LxSourceMeta {
    pub id: String,
    pub name: String,
    pub description: String,
    pub version: String,
    pub author: String,
    pub homepage: String,
    #[serde(default)]
    pub source_url: String,
    pub added_at: u64,
    pub file_name: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LxSourceCapability {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub actions: Vec<String>,
    pub qualitys: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LxUpdateAlert {
    pub log: String,
    pub update_url: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LxRuntimeStatus {
    /// idle | loading | ready | error
    pub status: String,
    pub script_id: String,
    pub script_name: String,
    pub script_version: String,
    pub error: String,
    pub sources: HashMap<String, LxSourceCapability>,
    pub update_alert: Option<LxUpdateAlert>,
    pub generation: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LxLogEntry {
    pub ts: u64,
    pub level: String,
    pub message: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LxPersistedConfig {
    pub enabled: bool,
    pub active_script_id: String,
    pub scripts: Vec<LxSourceMeta>,
}

impl Default for LxPersistedConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            active_script_id: String::new(),
            scripts: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LxResolveResult {
    pub url: String,
    pub proxy_url: Option<String>,
    pub quality: String,
    pub level: String,
    pub bit_rate: u64,
    pub ext: String,
    pub source: String,
    pub script_id: String,
    pub script_name: String,
    pub script_version: String,
    pub generation: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestPriority {
    Playback,
    Background,
}

static NEXT_CALL_ID: AtomicU64 = AtomicU64::new(1);
static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);
static LX_OPS_LOCK: LazyLock<tokio::sync::Mutex<()>> =
    LazyLock::new(|| tokio::sync::Mutex::new(()));

#[derive(Clone, Debug)]
struct WorkerResolvedUrl {
    url: String,
    script_id: String,
    script_name: String,
    script_version: String,
    generation: u64,
}

#[derive(Debug)]
struct SlotGuard {
    counter: Arc<AtomicUsize>,
}

impl Drop for SlotGuard {
    fn drop(&mut self) {
        self.counter.fetch_sub(1, Ordering::AcqRel);
    }
}

#[derive(Debug)]
enum CtrlEvent {
    Inited {
        generation: u64,
        payload_json: String,
    },
    CallResult {
        generation: u64,
        call_id: u64,
        ok: bool,
        payload: String,
    },
}

enum WorkerCommand {
    Load {
        generation: u64,
        meta: LxSourceMeta,
        raw_script: String,
        proxy_uri: Option<String>,
        reply: oneshot::Sender<Result<LxRuntimeStatus, String>>,
    },
    Unload {
        expected_generation: Option<u64>,
        reply: oneshot::Sender<()>,
    },
    ResolveMusicUrl {
        call_id: u64,
        expected_generation: u64,
        source: String,
        quality: String,
        music_info: Value,
        priority: RequestPriority,
        reply: oneshot::Sender<Result<WorkerResolvedUrl, String>>,
    },
    CancelCall {
        call_id: u64,
    },
}

#[derive(Debug)]
enum HostEvent {
    HttpRequest {
        generation: u64,
        req_id: u64,
        options_json: String,
        slot: SlotGuard,
    },
    HttpCancel {
        generation: u64,
        req_id: u64,
    },
    SetTimer {
        generation: u64,
        timer_id: u64,
        delay_ms: u64,
        slot: SlotGuard,
    },
    ClearTimer {
        generation: u64,
        timer_id: u64,
    },
    UpdateAlert {
        generation: u64,
        payload_json: String,
    },
    HttpCompleted {
        generation: u64,
        req_id: u64,
        err: Option<String>,
        status_code: u16,
        status_message: String,
        headers_json: String,
        body: Vec<u8>,
        _slot: SlotGuard,
    },
    TimerFired {
        generation: u64,
        timer_id: u64,
        _slot: SlotGuard,
    },
}

struct WorkerChannels {
    high_tx: mpsc::Sender<WorkerCommand>,
    low_tx: mpsc::Sender<WorkerCommand>,
}

static WORKER: OnceLock<WorkerChannels> = OnceLock::new();
static RUNTIME_STATUS: LazyLock<Mutex<LxRuntimeStatus>> = LazyLock::new(|| {
    Mutex::new(LxRuntimeStatus {
        status: "idle".to_string(),
        ..Default::default()
    })
});
static SCRIPT_LOGS: LazyLock<Mutex<VecDeque<LxLogEntry>>> =
    LazyLock::new(|| Mutex::new(VecDeque::with_capacity(MAX_LOG_ENTRIES)));
static APP_HANDLE_CELL: OnceLock<AppHandle> = OnceLock::new();

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn push_log(level: &str, message: &str) {
    let truncated: String = message.chars().take(MAX_LOG_MSG_CHARS).collect();
    let entry = LxLogEntry {
        ts: now_ms(),
        level: level.to_string(),
        message: truncated,
    };
    let mut logs = SCRIPT_LOGS.lock().unwrap();
    if logs.len() >= MAX_LOG_ENTRIES {
        logs.pop_front();
    }
    logs.push_back(entry);
}

fn update_status_and_emit(next: LxRuntimeStatus) {
    *RUNTIME_STATUS.lock().unwrap() = next.clone();
    if let Some(app) = APP_HANDLE_CELL.get() {
        let _ = app.emit("lx-source-status", &next);
    }
}

pub fn current_runtime_status() -> LxRuntimeStatus {
    RUNTIME_STATUS.lock().unwrap().clone()
}

/// 解析 LX 自定义源脚本头部 JSDoc / 注释元数据（@name / @description / @version / @author / @homepage）
pub fn parse_script_header(raw_script: &str, fallback_name: &str) -> (String, String, String, String, String) {
    let mut name = String::new();
    let mut description = String::new();
    let mut version = String::new();
    let mut author = String::new();
    let mut homepage = String::new();

    for line in raw_script.lines().take(60) {
        let trimmed = line.trim().trim_start_matches(['/', '*', ' ']).trim();
        let Some(rest) = trimmed.strip_prefix('@') else {
            continue;
        };
        let mut parts = rest.splitn(2, char::is_whitespace);
        let key = parts.next().unwrap_or("").trim().to_ascii_lowercase();
        let val = parts.next().unwrap_or("").trim().to_string();
        if val.is_empty() {
            continue;
        }
        match key.as_str() {
            "name" if name.is_empty() => name = val.chars().take(80).collect(),
            "description" if description.is_empty() => description = val.chars().take(240).collect(),
            "version" if version.is_empty() => {
                let cleaned = val.trim_start_matches(['v', 'V']).trim();
                version = cleaned.chars().take(40).collect();
            }
            "author" if author.is_empty() => author = val.chars().take(80).collect(),
            "homepage" if homepage.is_empty() => homepage = val.chars().take(240).collect(),
            _ => {}
        }
    }

    if name.is_empty() {
        name = fallback_name.trim().chars().take(80).collect();
    }
    if name.is_empty() {
        name = "未命名 LX 音源".to_string();
    }
    if version.is_empty() {
        version = "1.0.0".to_string();
    }
    (name, description, version, author, homepage)
}

// =========================================================================
// LX 协议要求加解密 & 压缩原生实现（复用 Cargo.lock 已有纯 Rust crate）
// =========================================================================

pub fn crypto_md5(input: &str) -> String {
    let mut hasher = Md5::new();
    hasher.update(input.as_bytes());
    hex::encode(hasher.finalize())
}

pub fn crypto_random_bytes(size: usize) -> Vec<u8> {
    let clamped = size.min(4096);
    let mut buf = vec![0u8; clamped];
    rand::rngs::OsRng.fill_bytes(&mut buf);
    buf
}

pub fn crypto_aes_encrypt(
    data: &[u8],
    mode: &str,
    key: &[u8],
    iv: &[u8],
) -> Result<Vec<u8>, String> {
    let norm = mode.trim().to_ascii_lowercase();
    let pad_len = data.len() + 16;
    let mut buf = vec![0u8; pad_len];
    buf[..data.len()].copy_from_slice(data);

    let out = match norm.as_str() {
        "aes-128-cbc" => {
            if key.len() != 16 || iv.len() != 16 {
                return Err(format!(
                    "aes-128-cbc 需要 16 字节 key/iv，实际 key={} iv={}",
                    key.len(),
                    iv.len()
                ));
            }
            Aes128CbcEnc::new_from_slices(key, iv)
                .map_err(|e| format!("aes-128-cbc 初始化失败: {e}"))?
                .encrypt_padded_mut::<Pkcs7>(&mut buf, data.len())
                .map_err(|e| format!("aes-128-cbc 加密失败: {e}"))?
                .to_vec()
        }
        "aes-128-ecb" => {
            if key.len() != 16 {
                return Err(format!("aes-128-ecb 需要 16 字节 key，实际 {}", key.len()));
            }
            Aes128EcbEnc::new_from_slice(key)
                .map_err(|e| format!("aes-128-ecb 初始化失败: {e}"))?
                .encrypt_padded_mut::<Pkcs7>(&mut buf, data.len())
                .map_err(|e| format!("aes-128-ecb 加密失败: {e}"))?
                .to_vec()
        }
        "aes-256-cbc" => {
            if key.len() != 32 || iv.len() != 16 {
                return Err(format!(
                    "aes-256-cbc 需要 32 字节 key 与 16 字节 iv，实际 key={} iv={}",
                    key.len(),
                    iv.len()
                ));
            }
            Aes256CbcEnc::new_from_slices(key, iv)
                .map_err(|e| format!("aes-256-cbc 初始化失败: {e}"))?
                .encrypt_padded_mut::<Pkcs7>(&mut buf, data.len())
                .map_err(|e| format!("aes-256-cbc 加密失败: {e}"))?
                .to_vec()
        }
        "aes-256-ecb" => {
            if key.len() != 32 {
                return Err(format!("aes-256-ecb 需要 32 字节 key，实际 {}", key.len()));
            }
            Aes256EcbEnc::new_from_slice(key)
                .map_err(|e| format!("aes-256-ecb 初始化失败: {e}"))?
                .encrypt_padded_mut::<Pkcs7>(&mut buf, data.len())
                .map_err(|e| format!("aes-256-ecb 加密失败: {e}"))?
                .to_vec()
        }
        other => return Err(format!("不支持的 AES 模式: {other}")),
    };
    Ok(out)
}

/// 对齐 LX 上游 `preload.js` 的 `rsaEncrypt`：
/// 左补零至密钥模数字节长 + RSA_NO_PADDING 原始模幂（`m^e mod n`），支持 PKCS#1 与 SPKI PEM 公钥。
pub fn crypto_rsa_encrypt(data: &[u8], pem_key: &str) -> Result<Vec<u8>, String> {
    let trimmed = pem_key.trim();
    let pub_key = RsaPublicKey::from_public_key_pem(trimmed)
        .or_else(|_| RsaPublicKey::from_pkcs1_pem(trimmed))
        .map_err(|e| format!("解析 RSA 公钥失败: {e}"))?;

    let key_size = pub_key.size();
    if data.len() > key_size {
        return Err(format!(
            "RSA 明文长度 {} 超出模数字节数 {}",
            data.len(),
            key_size
        ));
    }
    let mut padded = vec![0u8; key_size];
    padded[key_size - data.len()..].copy_from_slice(data);
    let m = rsa::BigUint::from_bytes_be(&padded);
    if &m >= pub_key.n() {
        return Err("RSA 明文整数值超出模数范围".to_string());
    }
    let c = m.modpow(pub_key.e(), pub_key.n());
    let raw = c.to_bytes_be();
    let mut out = vec![0u8; key_size];
    let copy_len = raw.len().min(key_size);
    out[key_size - copy_len..].copy_from_slice(&raw[raw.len() - copy_len..]);
    Ok(out)
}

pub fn zlib_inflate_limited(data: &[u8]) -> Result<Vec<u8>, String> {
    let decoder = ZlibDecoder::new(data);
    let mut limited = decoder.take((MAX_ZLIB_OUTPUT_BYTES + 1) as u64);
    let mut out = Vec::new();
    limited
        .read_to_end(&mut out)
        .map_err(|e| format!("zlib inflate 失败: {e}"))?;
    if out.len() > MAX_ZLIB_OUTPUT_BYTES {
        return Err("zlib 解压输出超过 10MB 安全上限".to_string());
    }
    Ok(out)
}

pub fn zlib_deflate(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(data)
        .map_err(|e| format!("zlib deflate 写入失败: {e}"))?;
    encoder
        .finish()
        .map_err(|e| format!("zlib deflate 完成失败: {e}"))
}

// =========================================================================
// QuickJS 预置沙箱胶水脚本（globalThis.lx + Web/Buffer 轻量 Polyfill）
// =========================================================================

const PRELOAD_JS: &str = r#"
(function () {
  'use strict';

  const g = globalThis;
  g.window = g;
  g.self = g;

  // 立即将全部原生宿主桥接函数捕获进 IIFE 私有词法闭包并从 globalThis 删除，
  // 杜绝不可信第三方脚本直接伪造 __lx_resolve_call / __lx_on_inited 或绕过限流。
  const __lx_log = g.__lx_log;
  const __lx_http_request = g.__lx_http_request;
  const __lx_http_cancel = g.__lx_http_cancel;
  const __lx_set_timeout = g.__lx_set_timeout;
  const __lx_clear_timeout = g.__lx_clear_timeout;
  const __lx_on_inited = g.__lx_on_inited;
  const __lx_on_update_alert = g.__lx_on_update_alert;
  const __lx_resolve_call = g.__lx_resolve_call;
  const utf8Decode = g.__lx_utf8_decode;
  const bytesToBase64 = g.__lx_encode_base64;
  const __lx_md5 = g.__lx_md5;
  const __lx_random_bytes = g.__lx_random_bytes;
  const __lx_aes_encrypt = g.__lx_aes_encrypt;
  const __lx_rsa_encrypt = g.__lx_rsa_encrypt;
  const __lx_zlib_inflate = g.__lx_zlib_inflate;
  const __lx_zlib_deflate = g.__lx_zlib_deflate;
  delete g.__lx_utf8_decode;
  delete g.__lx_encode_base64;
  delete g.__lx_md5;
  delete g.__lx_random_bytes;
  delete g.__lx_aes_encrypt;
  delete g.__lx_rsa_encrypt;
  delete g.__lx_zlib_inflate;
  delete g.__lx_zlib_deflate;
  delete g.__lx_log;
  delete g.__lx_http_request;
  delete g.__lx_http_cancel;
  delete g.__lx_set_timeout;
  delete g.__lx_clear_timeout;
  delete g.__lx_on_inited;
  delete g.__lx_on_update_alert;
  delete g.__lx_resolve_call;

  // ---- UTF-8 / Base64 / Hex 编解码工具 ----
  const B64_CHARS = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
  const B64_LUT = new Uint8Array(256);
  B64_LUT.fill(255);
  for (let i = 0; i < B64_CHARS.length; i++) B64_LUT[B64_CHARS.charCodeAt(i)] = i;

  function base64ToBytes(str) {
    const clean = String(str || '').replace(/[\r\n\s]/g, '');
    if (!clean) return new Uint8Array(0);
    let pad = 0;
    if (clean.endsWith('==')) pad = 2;
    else if (clean.endsWith('=')) pad = 1;
    const outLen = Math.max(0, ((clean.length * 3) >> 2) - pad);
    const out = new Uint8Array(outLen);
    let p = 0;
    for (let i = 0; i < clean.length; i += 4) {
      const c0 = B64_LUT[clean.charCodeAt(i)] & 63;
      const c1 = B64_LUT[clean.charCodeAt(i + 1)] & 63;
      const c2 = i + 2 < clean.length && clean[i + 2] !== '=' ? B64_LUT[clean.charCodeAt(i + 2)] & 63 : 0;
      const c3 = i + 3 < clean.length && clean[i + 3] !== '=' ? B64_LUT[clean.charCodeAt(i + 3)] & 63 : 0;
      const n = (c0 << 18) | (c1 << 12) | (c2 << 6) | c3;
      if (p < outLen) out[p++] = (n >> 16) & 255;
      if (p < outLen) out[p++] = (n >> 8) & 255;
      if (p < outLen) out[p++] = n & 255;
    }
    return out;
  }

  function bytesToHex(bytes) {
    let out = '';
    for (let i = 0; i < bytes.length; i++) {
      const h = bytes[i].toString(16);
      out += h.length === 1 ? '0' + h : h;
    }
    return out;
  }

  function hexToBytes(str) {
    const clean = String(str || '').replace(/\s+/g, '');
    const len = clean.length >> 1;
    const out = new Uint8Array(len);
    for (let i = 0; i < len; i++) {
      out[i] = parseInt(clean.slice(i * 2, i * 2 + 2), 16) || 0;
    }
    return out;
  }

  function utf8Encode(str) {
    const s = String(str);
    const arr = [];
    for (let i = 0; i < s.length; i++) {
      let cp = s.charCodeAt(i);
      if (cp >= 0xd800 && cp <= 0xdbff && i + 1 < s.length) {
        const lo = s.charCodeAt(i + 1);
        if (lo >= 0xdc00 && lo <= 0xdfff) {
          cp = 0x10000 + ((cp - 0xd800) << 10) + (lo - 0xdc00);
          i++;
        }
      }
      if (cp < 0x80) {
        arr.push(cp);
      } else if (cp < 0x800) {
        arr.push(0xc0 | (cp >> 6), 0x80 | (cp & 0x3f));
      } else if (cp < 0x10000) {
        arr.push(0xe0 | (cp >> 12), 0x80 | ((cp >> 6) & 0x3f), 0x80 | (cp & 0x3f));
      } else {
        arr.push(
          0xf0 | (cp >> 18),
          0x80 | ((cp >> 12) & 0x3f),
          0x80 | ((cp >> 6) & 0x3f),
          0x80 | (cp & 0x3f)
        );
      }
    }
    return new Uint8Array(arr);
  }

  // ---- Node 风格轻量 Buffer 兼容类 ----
  class LxBuffer extends Uint8Array {
    toString(encoding = 'utf8') {
      const enc = String(encoding || 'utf8').toLowerCase();
      if (enc === 'base64') return bytesToBase64(this);
      if (enc === 'hex') return bytesToHex(this);
      if (enc === 'latin1' || enc === 'binary') {
        const chunks = [];
        for (let i = 0; i < this.length; i += 8192) {
          chunks.push(String.fromCharCode(...this.subarray(i, i + 8192)));
        }
        return chunks.join('');
      }
      return utf8Decode(this);
    }

    static isBuffer(obj) {
      return obj instanceof LxBuffer || obj instanceof Uint8Array;
    }

    static alloc(size, fill) {
      const b = new LxBuffer(Math.max(0, Number(size) || 0));
      if (fill !== undefined) {
        if (typeof fill === 'number') b.fill(fill & 255);
        else if (typeof fill === 'string' && fill.length > 0) {
          const f = LxBuffer.from(fill);
          for (let i = 0; i < b.length; i++) b[i] = f[i % f.length];
        }
      }
      return b;
    }

    static allocUnsafe(size) {
      return new LxBuffer(Math.max(0, Number(size) || 0));
    }

    static concat(list, totalLength) {
      const parts = (list || []).map(item => LxBuffer.from(item));
      const len = totalLength !== undefined
        ? Math.max(0, Number(totalLength) || 0)
        : parts.reduce((acc, p) => acc + p.length, 0);
      const out = new LxBuffer(len);
      let offset = 0;
      for (const p of parts) {
        if (offset >= len) break;
        const copyLen = Math.min(p.length, len - offset);
        out.set(p.subarray(0, copyLen), offset);
        offset += copyLen;
      }
      return out;
    }

    static from(input, encoding = 'utf8') {
      if (input instanceof LxBuffer) return new LxBuffer(input);
      if (input instanceof Uint8Array) return new LxBuffer(input);
      if (ArrayBuffer.isView(input)) {
        return new LxBuffer(new Uint8Array(input.buffer, input.byteOffset, input.byteLength));
      }
      if (input instanceof ArrayBuffer) {
        return new LxBuffer(new Uint8Array(input));
      }
      if (Array.isArray(input)) {
        return new LxBuffer(input);
      }
      if (typeof input === 'string') {
        const enc = String(encoding || 'utf8').toLowerCase();
        if (enc === 'base64') return new LxBuffer(base64ToBytes(input));
        if (enc === 'hex') return new LxBuffer(hexToBytes(input));
        if (enc === 'latin1' || enc === 'binary') {
          const out = new LxBuffer(input.length);
          for (let i = 0; i < input.length; i++) out[i] = input.charCodeAt(i) & 255;
          return out;
        }
        return new LxBuffer(utf8Encode(input));
      }
      if (input && typeof input === 'object' && input.type === 'Buffer' && Array.isArray(input.data)) {
        return new LxBuffer(input.data);
      }
      return new LxBuffer(0);
    }
  }

  g.Buffer = LxBuffer;
  g.btoa = str => bytesToBase64(LxBuffer.from(String(str), 'latin1'));
  g.atob = b64 => LxBuffer.from(String(b64), 'base64').toString('latin1');
  g.TextEncoder = class TextEncoder {
    encode(str = '') { return utf8Encode(str); }
  };
  g.TextDecoder = class TextDecoder {
    decode(buf) { return utf8Decode(LxBuffer.from(buf)); }
  };

  // ---- URLSearchParams / URL 轻量兼容实现 ----
  class LxURLSearchParams {
    constructor(init) {
      this._entries = [];
      if (typeof init === 'string') {
        const s = init.startsWith('?') ? init.slice(1) : init;
        if (s) {
          for (const part of s.split('&')) {
            const idx = part.indexOf('=');
            const k = idx >= 0 ? part.slice(0, idx) : part;
            const v = idx >= 0 ? part.slice(idx + 1) : '';
            this._entries.push([
              decodeURIComponent(k.replace(/\+/g, ' ')),
              decodeURIComponent(v.replace(/\+/g, ' ')),
            ]);
          }
        }
      } else if (init && typeof init === 'object') {
        for (const [k, v] of Object.entries(init)) {
          this._entries.push([String(k), String(v)]);
        }
      }
    }
    append(k, v) { this._entries.push([String(k), String(v)]); }
    set(k, v) {
      const ks = String(k);
      this._entries = this._entries.filter(([ek]) => ek !== ks);
      this._entries.push([ks, String(v)]);
    }
    get(k) {
      const found = this._entries.find(([ek]) => ek === String(k));
      return found ? found[1] : null;
    }
    has(k) { return this._entries.some(([ek]) => ek === String(k)); }
    delete(k) { this._entries = this._entries.filter(([ek]) => ek !== String(k)); }
    entries() { return this._entries[Symbol.iterator](); }
    [Symbol.iterator]() { return this.entries(); }
    toString() {
      return this._entries
        .map(([k, v]) => `${encodeURIComponent(k)}=${encodeURIComponent(v)}`)
        .join('&');
    }
  }
  g.URLSearchParams = LxURLSearchParams;

  g.URL = class LxURL {
    constructor(input, base) {
      let raw = String(input || '');
      if (base && !/^[a-zA-Z][a-zA-Z0-9+.-]*:/.test(raw)) {
        const b = new LxURL(base);
        if (raw.startsWith('//')) raw = b.protocol + raw;
        else if (raw.startsWith('/')) raw = b.origin + raw;
        else raw = b.origin + b.pathname.replace(/[^/]*$/, '') + raw;
      }
      const m = /^([a-zA-Z][a-zA-Z0-9+.-]*:)\/\/([^/?#]*)([^?#]*)(\?[^#]*)?(#.*)?$/.exec(raw);
      if (!m) throw new TypeError('Invalid URL: ' + raw);
      this.protocol = m[1].toLowerCase();
      this.host = m[2] || '';
      const hostParts = this.host.split(':');
      this.hostname = hostParts[0] || '';
      this.port = hostParts[1] || '';
      this.origin = `${this.protocol}//${this.host}`;
      this.pathname = m[3] || '/';
      this.search = m[4] || '';
      this.hash = m[5] || '';
      this.searchParams = new LxURLSearchParams(this.search);
    }
    get href() {
      const qs = this.searchParams.toString();
      const s = qs ? '?' + qs : '';
      return `${this.protocol}//${this.host}${this.pathname}${s}${this.hash}`;
    }
    toString() { return this.href; }
  };

  // ---- Console 捕获到宿主环形日志 ----
  function formatArgs(args) {
    return Array.from(args)
      .map(a => {
        if (typeof a === 'string') return a;
        if (a instanceof Error) return a.stack || a.message || String(a);
        try { return JSON.stringify(a); } catch (_) { return String(a); }
      })
      .join(' ');
  }
  g.console = {
    log: (...a) => __lx_log('info', formatArgs(a)),
    info: (...a) => __lx_log('info', formatArgs(a)),
    debug: (...a) => __lx_log('debug', formatArgs(a)),
    warn: (...a) => __lx_log('warn', formatArgs(a)),
    error: (...a) => __lx_log('error', formatArgs(a)),
  };

  // ---- 定时器（走 Rust Tokio LocalSet，受每世代上限约束） ----
  let nextTimerId = 1;
  const timers = new Map();
  g.setTimeout = (fn, delay = 0, ...args) => {
    if (typeof fn !== 'function') return 0;
    const id = nextTimerId++;
    const ms = Math.max(0, Math.min(30000, Number(delay) || 0));
    const err = __lx_set_timeout(id, ms);
    if (err) {
      __lx_log('warn', 'setTimeout 被限流拒绝: ' + err);
      return 0;
    }
    timers.set(id, () => fn(...args));
    return id;
  };
  g.clearTimeout = id => {
    const n = Number(id);
    if (timers.delete(n)) __lx_clear_timeout(n);
  };
  g.__lx_fire_timer = id => {
    const cb = timers.get(id);
    if (!cb) return;
    timers.delete(id);
    try { cb(); } catch (e) { __lx_log('error', 'setTimeout 回调异常: ' + (e?.stack || e)); }
  };

  // ---- HTTP 请求回调注册 ----
  let nextReqId = 1;
  const httpCallbacks = new Map();

  g.__lx_http_callback = (reqId, errMsg, statusCode, statusMessage, headersJson, bodyBytes) => {
    const cb = httpCallbacks.get(reqId);
    if (!cb) return;
    httpCallbacks.delete(reqId);
    if (errMsg) {
      try { cb(new Error(errMsg), null, null); } catch (e) { __lx_log('error', 'request err 回调异常: ' + (e?.stack || e)); }
      return;
    }
    let headers = {};
    try { headers = JSON.parse(headersJson || '{}') || {}; } catch (_) {}
    const rawBuf = new LxBuffer(bodyBytes.buffer, bodyBytes.byteOffset, bodyBytes.byteLength);
    const textBody = rawBuf.toString('utf8');
    let parsedBody = textBody;
    const trimmed = textBody.trim();
    if (
      (trimmed.startsWith('{') && trimmed.endsWith('}')) ||
      (trimmed.startsWith('[') && trimmed.endsWith(']'))
    ) {
      try { parsedBody = JSON.parse(trimmed); } catch (_) {}
    }
    const resp = {
      statusCode: Number(statusCode) || 0,
      statusMessage: statusMessage || '',
      headers,
      raw: rawBuf,
      body: parsedBody,
    };
    try { cb(null, resp, parsedBody); } catch (e) { __lx_log('error', 'request 回调异常: ' + (e?.stack || e)); }
  };

  // ---- LX 事件系统 ----
  const EVENT_NAMES = Object.freeze({
    request: 'request',
    inited: 'inited',
    updateAlert: 'updateAlert',
  });

  let requestHandler = null;
  let initedSent = false;
  let updateAlertSent = false;

  const toB64 = input => LxBuffer.from(input).toString('base64');

  const lx = {
    EVENT_NAMES,
    version: '2.0.0',
    env: __LX_ENV__,
    currentScriptInfo: Object.freeze(__LX_SCRIPT_INFO__),

    on(eventName, handler) {
      if (eventName !== EVENT_NAMES.request) {
        throw new Error('不支持监听事件: ' + eventName);
      }
      if (typeof handler !== 'function') {
        throw new Error('事件处理器必须是函数');
      }
      requestHandler = handler;
    },

    send(eventName, data) {
      if (eventName === EVENT_NAMES.inited) {
        if (initedSent) return Promise.resolve();
        initedSent = true;
        __lx_on_inited(JSON.stringify(data ?? {}));
        return Promise.resolve();
      }
      if (eventName === EVENT_NAMES.updateAlert) {
        if (updateAlertSent) return Promise.resolve();
        updateAlertSent = true;
        __lx_on_update_alert(JSON.stringify(data ?? {}));
        return Promise.resolve();
      }
      return Promise.reject(new Error('不支持发送事件: ' + eventName));
    },

    request(url, options, callback) {
      let opts = options;
      let cb = callback;
      if (typeof options === 'function') {
        cb = options;
        opts = {};
      }
      if (typeof cb !== 'function') {
        throw new Error('lx.request 缺少回调函数');
      }
      const reqId = nextReqId++;
      httpCallbacks.set(reqId, cb);

      const safeOpts = opts && typeof opts === 'object' ? opts : {};
      const payload = {
        url: String(url || ''),
        method: String(safeOpts.method || 'GET').toUpperCase(),
        headers: safeOpts.headers && typeof safeOpts.headers === 'object' ? safeOpts.headers : {},
        timeout: Number(safeOpts.timeout) || 12000,
      };

      if (safeOpts.body !== undefined && safeOpts.body !== null) {
        if (LxBuffer.isBuffer(safeOpts.body) || safeOpts.body instanceof ArrayBuffer || ArrayBuffer.isView(safeOpts.body)) {
          payload.bodyBase64 = toB64(safeOpts.body);
        } else if (typeof safeOpts.body === 'string') {
          payload.bodyText = safeOpts.body;
        } else {
          payload.bodyJson = safeOpts.body;
        }
      } else if (safeOpts.form && typeof safeOpts.form === 'object') {
        payload.form = safeOpts.form;
      } else if (safeOpts.formData && typeof safeOpts.formData === 'object') {
        payload.formData = safeOpts.formData;
      }

      const enqueueErr = __lx_http_request(reqId, JSON.stringify(payload));
      if (enqueueErr) {
        httpCallbacks.delete(reqId);
        Promise.resolve().then(() => {
          try { cb(new Error(enqueueErr), null, null); } catch (_) {}
        });
        return () => {};
      }
      return () => {
        httpCallbacks.delete(reqId);
        __lx_http_cancel(reqId);
      };
    },

    utils: Object.freeze({
      buffer: Object.freeze({
        from: (input, encoding) => LxBuffer.from(input, encoding),
        bufToString: (buf, format = 'utf8') => LxBuffer.from(buf).toString(format),
      }),
      crypto: Object.freeze({
        md5: str => __lx_md5(String(str ?? '')),
        randomBytes: size => LxBuffer.from(__lx_random_bytes(Number(size) || 0), 'base64'),
        aesEncrypt: (buffer, mode, key, iv) => {
          const resB64 = __lx_aes_encrypt(
            toB64(buffer),
            String(mode || 'aes-128-cbc'),
            toB64(key),
            iv !== undefined && iv !== null ? toB64(iv) : ''
          );
          return LxBuffer.from(resB64, 'base64');
        },
        rsaEncrypt: (buffer, key) => {
          const keyStr = LxBuffer.isBuffer(key) ? key.toString('utf8') : String(key ?? '');
          const resB64 = __lx_rsa_encrypt(toB64(buffer), keyStr);
          return LxBuffer.from(resB64, 'base64');
        },
      }),
      zlib: Object.freeze({
        inflate: buf =>
          new Promise((resolve, reject) => {
            try {
              const outB64 = __lx_zlib_inflate(toB64(buf));
              resolve(LxBuffer.from(outB64, 'base64'));
            } catch (e) {
              reject(e);
            }
          }),
        deflate: buf =>
          new Promise((resolve, reject) => {
            try {
              const outB64 = __lx_zlib_deflate(toB64(buf));
              resolve(LxBuffer.from(outB64, 'base64'));
            } catch (e) {
              reject(e);
            }
          }),
      }),
    }),
  };

  Object.defineProperty(g, 'lx', {
    value: Object.freeze(lx),
    writable: false,
    configurable: false,
    enumerable: true,
  });

  // ---- 宿主分发 musicUrl / lyric / pic 请求 ----
  g.__lx_dispatch_request = (callId, source, action, infoJson) => {
    if (typeof requestHandler !== 'function') {
      __lx_resolve_call(callId, false, '自定义源未注册 EVENT_NAMES.request 处理器');
      return;
    }
    let info = {};
    try { info = JSON.parse(infoJson || '{}'); } catch (_) {}
    Promise.resolve()
      .then(() => requestHandler({ source, action, info }))
      .then(result => {
        if (typeof result === 'string' && result.trim()) {
          __lx_resolve_call(callId, true, result.trim());
        } else if (
          result &&
          typeof result === 'object' &&
          typeof result.url === 'string' &&
          result.url.trim()
        ) {
          __lx_resolve_call(callId, true, result.url.trim());
        } else {
          __lx_resolve_call(callId, false, '自定义源未返回有效字符串播放链接');
        }
      })
      .catch(err => {
        const msg = err instanceof Error ? err.message : String(err || '未知脚本错误');
        __lx_resolve_call(callId, false, msg);
      });
  };
})();
"#;

// =========================================================================
// QuickJS 后台线程与世代隔离执行器
// =========================================================================

struct ActiveEngine {
    generation: u64,
    meta: LxSourceMeta,
    proxy_uri: Option<String>,
    rt: AsyncRuntime,
    ctx: AsyncContext,
    driver_handle: tokio::task::JoinHandle<()>,
    cancel_all: watch::Sender<bool>,
    interrupt_deadline: Arc<AtomicU64>,
    http_sem: Arc<Semaphore>,
    http_cancels: Arc<Mutex<HashMap<u64, oneshot::Sender<()>>>>,
    timer_cancels: Arc<Mutex<HashMap<u64, oneshot::Sender<()>>>>,
    active_call_ids: Arc<Mutex<HashSet<u64>>>,
    pending_calls:
        Arc<Mutex<HashMap<u64, (RequestPriority, oneshot::Sender<Result<WorkerResolvedUrl, String>>)>>>,
    inited_tx: Option<oneshot::Sender<Result<LxRuntimeStatus, String>>>,
    status: LxRuntimeStatus,
    in_flight_playback: usize,
}

impl ActiveEngine {
    fn shutdown(mut self) {
        let _ = self.cancel_all.send(true);
        self.driver_handle.abort();
        for (_, tx) in self.http_cancels.lock().unwrap().drain() {
            let _ = tx.send(());
        }
        for (_, tx) in self.timer_cancels.lock().unwrap().drain() {
            let _ = tx.send(());
        }
        for (_, (_, tx)) in self.pending_calls.lock().unwrap().drain() {
            let _ = tx.send(Err("自定义音源已切换或重载，请求已取消".to_string()));
        }
        if let Some(tx) = self.inited_tx.take() {
            let _ = tx.send(Err("自定义音源初始化被中断".to_string()));
        }
    }

    fn arm_js_deadline(&self) {
        self.interrupt_deadline
            .store(now_ms().saturating_add(JS_SYNC_SLICE_TIMEOUT_MS), Ordering::Release);
    }

    fn disarm_js_deadline(&self) {
        self.interrupt_deadline.store(0, Ordering::Release);
    }
}

fn ensure_worker() -> &'static WorkerChannels {
    WORKER.get_or_init(|| {
        let (high_tx, high_rx) = mpsc::channel::<WorkerCommand>(32);
        let (low_tx, low_rx) = mpsc::channel::<WorkerCommand>(128);
        std::thread::Builder::new()
            .name("ypm-lx-quickjs".to_string())
            .spawn(move || {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("create lx quickjs tokio runtime");
                let local = tokio::task::LocalSet::new();
                rt.block_on(local.run_until(worker_loop(high_rx, low_rx)));
            })
            .expect("spawn ypm-lx-quickjs thread");
        WorkerChannels { high_tx, low_tx }
    })
}

fn parse_inited_payload(payload_json: &str) -> Result<HashMap<String, LxSourceCapability>, String> {
    let val: Value =
        serde_json::from_str(payload_json).map_err(|e| format!("inited 数据格式非法: {e}"))?;
    if val.get("status").and_then(|v| v.as_bool()) == Some(false) {
        let msg = val
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("脚本返回 status=false");
        return Err(msg.to_string());
    }
    let mut map = HashMap::new();
    let Some(sources_obj) = val.get("sources").and_then(|v| v.as_object()) else {
        return Err("脚本 inited 未声明 sources 对象".to_string());
    };
    for (key, item) in sources_obj {
        let Some(obj) = item.as_object() else {
            continue;
        };
        let name = obj
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or(key.as_str())
            .to_string();
        let kind = obj
            .get("type")
            .and_then(|v| v.as_str())
            .unwrap_or("music")
            .to_string();
        let actions: Vec<String> = obj
            .get("actions")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        let qualitys: Vec<String> = obj
            .get("qualitys")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        if !actions.is_empty() {
            map.insert(
                key.to_ascii_lowercase(),
                LxSourceCapability {
                    name,
                    kind,
                    actions,
                    qualitys,
                },
            );
        }
    }
    if map.is_empty() {
        return Err("脚本 inited 未声明任何可用音源能力".to_string());
    }
    Ok(map)
}

async fn drain_pending_jobs(rt: &AsyncRuntime, deadline: &AtomicU64) -> bool {
    deadline.store(
        now_ms().saturating_add(JS_SYNC_SLICE_TIMEOUT_MS),
        Ordering::Release,
    );
    let mut interrupted = false;
    while rt.is_job_pending().await {
        if let Err(e) = rt.idle().await {
            let msg = format!("{e}");
            push_log("error", &format!("脚本异步微任务异常: {msg}"));
            if msg.contains("Interrupted") {
                interrupted = true;
                break;
            }
        }
        let dl = deadline.load(Ordering::Acquire);
        if dl != 0 && now_ms() >= dl {
            interrupted = true;
            break;
        }
    }
    deadline.store(0, Ordering::Release);
    interrupted
}

async fn create_engine(
    generation: u64,
    meta: LxSourceMeta,
    raw_script: String,
    proxy_uri: Option<String>,
    host_tx: mpsc::Sender<HostEvent>,
    ctrl_tx: mpsc::UnboundedSender<CtrlEvent>,
    inited_tx: oneshot::Sender<Result<LxRuntimeStatus, String>>,
) -> Result<ActiveEngine, String> {
    let rt = AsyncRuntime::new().map_err(|e| format!("初始化 QuickJS 引擎失败: {e}"))?;
    rt.set_memory_limit(JS_MEMORY_LIMIT_BYTES).await;
    rt.set_gc_threshold(2 * 1024 * 1024).await;
    rt.set_max_stack_size(JS_MAX_STACK_BYTES).await;

    let interrupt_deadline = Arc::new(AtomicU64::new(0));
    let pending_http_count = Arc::new(AtomicUsize::new(0));
    let pending_timer_count = Arc::new(AtomicUsize::new(0));
    let active_call_ids: Arc<Mutex<HashSet<u64>>> = Arc::new(Mutex::new(HashSet::new()));
    let deadline_clone = interrupt_deadline.clone();
    rt.set_interrupt_handler(Some(Box::new(move || {
        let dl = deadline_clone.load(Ordering::Acquire);
        dl != 0 && now_ms() >= dl
    })))
    .await;

    let ctx = AsyncContext::full(&rt)
        .await
        .map_err(|e| format!("创建 QuickJS 上下文失败: {e}"))?;

    let (cancel_all, _) = watch::channel(false);

    // 注入原生宿主函数 + 预加载协议层
    let env_label = if cfg!(target_os = "android") || cfg!(target_os = "ios") {
        "mobile"
    } else {
        "desktop"
    };
    let script_info_json = json!({
        "name": meta.name,
        "description": meta.description,
        "version": meta.version,
        "author": meta.author,
        "homepage": meta.homepage,
        "rawScript": raw_script,
    });

    interrupt_deadline.store(now_ms().saturating_add(JS_SYNC_SLICE_TIMEOUT_MS), Ordering::Release);
    let http_counter_js = pending_http_count.clone();
    let timer_counter_js = pending_timer_count.clone();
    let setup_res: Result<(), String> = ctx
        .with(|ctx| {
            let g = ctx.globals();
            g.set(
                "__lx_utf8_decode",
                Func::from(|bytes: TypedArray<'_, u8>| {
                    // 只在纯 Rust 转换中借用缓存区，返回前结束借用。
                    String::from_utf8_lossy(unsafe { bytes.as_bytes() }.unwrap_or_default())
                        .into_owned()
                }),
            )
            .map_err(|e| e.to_string())?;

            g.set(
                "__lx_encode_base64",
                Func::from(|bytes: TypedArray<'_, u8>| {
                    // 编码期间不调用 JS，借用的 TypedArray 数据保持有效。
                    base64::engine::general_purpose::STANDARD
                        .encode(unsafe { bytes.as_bytes() }.unwrap_or_default())
                }),
            )
            .map_err(|e| e.to_string())?;
            g.set(
                "__lx_log",
                Func::from(|level: String, msg: String| push_log(&level, &msg)),
            )
            .map_err(|e| e.to_string())?;

            let tx_req = host_tx.clone();
            g.set(
                "__lx_http_request",
                Func::from(move |req_id: u64, options_json: String| -> String {
                    if options_json.len() > MAX_HTTP_OPTIONS_BYTES {
                        return format!(
                            "lx.request 请求参数体积超过 {}KB 上限",
                            MAX_HTTP_OPTIONS_BYTES / 1024
                        );
                    }
                    let prev = http_counter_js.fetch_add(1, Ordering::AcqRel);
                    if prev >= MAX_PENDING_LX_HTTP {
                        http_counter_js.fetch_sub(1, Ordering::AcqRel);
                        return format!(
                            "lx.request 未完成请求数超过上限（最多 {MAX_PENDING_LX_HTTP} 个）"
                        );
                    }
                    let slot = SlotGuard {
                        counter: http_counter_js.clone(),
                    };
                    if tx_req
                        .try_send(HostEvent::HttpRequest {
                            generation,
                            req_id,
                            options_json,
                            slot,
                        })
                        .is_err()
                    {
                        return "宿主请求队列已满，拒绝排队".to_string();
                    }
                    String::new()
                }),
            )
            .map_err(|e| e.to_string())?;

            let tx_cancel = host_tx.clone();
            g.set(
                "__lx_http_cancel",
                Func::from(move |req_id: u64| {
                    let _ = tx_cancel.try_send(HostEvent::HttpCancel { generation, req_id });
                }),
            )
            .map_err(|e| e.to_string())?;

            let tx_st = host_tx.clone();
            g.set(
                "__lx_set_timeout",
                Func::from(move |timer_id: u64, delay_ms: u64| -> String {
                    let prev = timer_counter_js.fetch_add(1, Ordering::AcqRel);
                    if prev >= MAX_PENDING_LX_TIMERS {
                        timer_counter_js.fetch_sub(1, Ordering::AcqRel);
                        return format!("定时器数量超过上限（最多 {MAX_PENDING_LX_TIMERS} 个）");
                    }
                    let slot = SlotGuard {
                        counter: timer_counter_js.clone(),
                    };
                    if tx_st
                        .try_send(HostEvent::SetTimer {
                            generation,
                            timer_id,
                            delay_ms,
                            slot,
                        })
                        .is_err()
                    {
                        return "宿主事件队列已满".to_string();
                    }
                    String::new()
                }),
            )
            .map_err(|e| e.to_string())?;

            let tx_ct = host_tx.clone();
            g.set(
                "__lx_clear_timeout",
                Func::from(move |timer_id: u64| {
                    let _ = tx_ct.try_send(HostEvent::ClearTimer {
                        generation,
                        timer_id,
                    });
                }),
            )
            .map_err(|e| e.to_string())?;

            let tx_init = ctrl_tx.clone();
            let inited_sent = Arc::new(AtomicBool::new(false));
            g.set(
                "__lx_on_inited",
                Func::from(move |payload_json: String| {
                    if inited_sent.swap(true, Ordering::AcqRel) {
                        return;
                    }
                    let bounded = if payload_json.len() > MAX_INITED_PAYLOAD_BYTES {
                        r#"{"status":false,"message":"inited 载荷超过 64KB 安全上限"}"#.to_string()
                    } else {
                        payload_json
                    };
                    let _ = tx_init.send(CtrlEvent::Inited {
                        generation,
                        payload_json: bounded,
                    });
                }),
            )
            .map_err(|e| e.to_string())?;

            let tx_alert = host_tx.clone();
            g.set(
                "__lx_on_update_alert",
                Func::from(move |payload_json: String| {
                    if payload_json.len() > MAX_ALERT_PAYLOAD_BYTES {
                        return;
                    }
                    let _ = tx_alert.try_send(HostEvent::UpdateAlert {
                        generation,
                        payload_json,
                    });
                }),
            )
            .map_err(|e| e.to_string())?;

            let tx_res = ctrl_tx.clone();
            let active_calls_js = active_call_ids.clone();
            g.set(
                "__lx_resolve_call",
                Func::from(move |call_id: u64, ok: bool, payload: String| {
                    // 仅允许宿主真实派发的在途 call_id 触发一次回执，天然受控且绝不丢合法控制消息
                    if !active_calls_js.lock().unwrap().remove(&call_id) {
                        return;
                    }
                    let (final_ok, final_payload) = if payload.len() > MAX_CALL_RESULT_BYTES {
                        (
                            false,
                            format!(
                                "自定义源返回内容超过 {}KB 安全上限",
                                MAX_CALL_RESULT_BYTES / 1024
                            ),
                        )
                    } else {
                        (ok, payload)
                    };
                    let _ = tx_res.send(CtrlEvent::CallResult {
                        generation,
                        call_id,
                        ok: final_ok,
                        payload: final_payload,
                    });
                }),
            )
            .map_err(|e| e.to_string())?;

            // 原生加解密 & zlib 绑定
            g.set("__lx_md5", Func::from(|s: String| crypto_md5(&s)))
                .map_err(|e| e.to_string())?;
            g.set(
                "__lx_random_bytes",
                Func::from(|size: usize| {
                    base64::engine::general_purpose::STANDARD.encode(crypto_random_bytes(size))
                }),
            )
            .map_err(|e| e.to_string())?;
            g.set(
                "__lx_aes_encrypt",
                Func::from(
                    |ctx: rquickjs::Ctx<'_>,
                     data_b64: String,
                     mode: String,
                     key_b64: String,
                     iv_b64: String|
                     -> rquickjs::Result<String> {
                        let decode = |s: &str| {
                            base64::engine::general_purpose::STANDARD
                                .decode(s)
                                .map_err(|e| {
                                    rquickjs::Exception::throw_message(
                                        &ctx,
                                        &format!("base64 解码失败: {e}"),
                                    )
                                })
                        };
                        let data = decode(&data_b64)?;
                        let key = decode(&key_b64)?;
                        let iv = if iv_b64.is_empty() {
                            Vec::new()
                        } else {
                            decode(&iv_b64)?
                        };
                        let enc = crypto_aes_encrypt(&data, &mode, &key, &iv).map_err(|e| {
                            rquickjs::Exception::throw_message(&ctx, &e)
                        })?;
                        Ok(base64::engine::general_purpose::STANDARD.encode(enc))
                    },
                ),
            )
            .map_err(|e| e.to_string())?;
            g.set(
                "__lx_rsa_encrypt",
                Func::from(
                    |ctx: rquickjs::Ctx<'_>,
                     data_b64: String,
                     pem_key: String|
                     -> rquickjs::Result<String> {
                        let data = base64::engine::general_purpose::STANDARD
                            .decode(&data_b64)
                            .map_err(|e| {
                                rquickjs::Exception::throw_message(
                                    &ctx,
                                    &format!("base64 解码失败: {e}"),
                                )
                            })?;
                        let enc = crypto_rsa_encrypt(&data, &pem_key).map_err(|e| {
                            rquickjs::Exception::throw_message(&ctx, &e)
                        })?;
                        Ok(base64::engine::general_purpose::STANDARD.encode(enc))
                    },
                ),
            )
            .map_err(|e| e.to_string())?;
            g.set(
                "__lx_zlib_inflate",
                Func::from(
                    |ctx: rquickjs::Ctx<'_>, data_b64: String| -> rquickjs::Result<String> {
                        let data = base64::engine::general_purpose::STANDARD
                            .decode(&data_b64)
                            .map_err(|e| {
                                rquickjs::Exception::throw_message(
                                    &ctx,
                                    &format!("base64 解码失败: {e}"),
                                )
                            })?;
                        let out = zlib_inflate_limited(&data).map_err(|e| {
                            rquickjs::Exception::throw_message(&ctx, &e)
                        })?;
                        Ok(base64::engine::general_purpose::STANDARD.encode(out))
                    },
                ),
            )
            .map_err(|e| e.to_string())?;
            g.set(
                "__lx_zlib_deflate",
                Func::from(
                    |ctx: rquickjs::Ctx<'_>, data_b64: String| -> rquickjs::Result<String> {
                        let data = base64::engine::general_purpose::STANDARD
                            .decode(&data_b64)
                            .map_err(|e| {
                                rquickjs::Exception::throw_message(
                                    &ctx,
                                    &format!("base64 解码失败: {e}"),
                                )
                            })?;
                        let out = zlib_deflate(&data).map_err(|e| {
                            rquickjs::Exception::throw_message(&ctx, &e)
                        })?;
                        Ok(base64::engine::general_purpose::STANDARD.encode(out))
                    },
                ),
            )
            .map_err(|e| e.to_string())?;

            // 注入常量并执行预加载胶水代码
            let bootstrap = format!(
                "globalThis.__LX_ENV__ = {};\nglobalThis.__LX_SCRIPT_INFO__ = {};\n{}",
                serde_json::to_string(env_label).unwrap(),
                serde_json::to_string(&script_info_json).unwrap(),
                PRELOAD_JS
            );
            ctx.eval::<(), _>(bootstrap)
                .map_err(|e| format!("预加载 LX 协议层失败: {e}"))?;

            // 执行用户自定义音源脚本
            ctx.eval::<(), _>(raw_script.as_str()).map_err(|e| {
                let detail = ctx
                    .catch()
                    .as_exception()
                    .map(|ex| {
                        format!(
                            "{}{}",
                            ex.message().unwrap_or_default(),
                            ex.stack()
                                .map(|s| format!("\n{s}"))
                                .unwrap_or_default()
                        )
                    })
                    .unwrap_or_else(|| e.to_string());
                format!("脚本执行异常: {detail}")
            })?;

            Ok(())
        })
        .await;
    interrupt_deadline.store(0, Ordering::Release);

    if let Err(err) = setup_res {
        let _ = inited_tx.send(Err(err.clone()));
        return Err(err);
    }

    // 排空顶层 Promise/async 初始化微任务（例如脚本通过 async IIFE 发送 EVENT_NAMES.inited）
    if drain_pending_jobs(&rt, &interrupt_deadline).await {
        let err = "脚本初始化异步微任务超时（疑似死循环），已强制中止".to_string();
        let _ = inited_tx.send(Err(err.clone()));
        return Err(err);
    }

    // 保留 drive 任务兜底驱动可能存在的内置 Future
    let rt_driver = rt.clone();
    let dl_driver = interrupt_deadline.clone();
    let driver_handle = tokio::task::spawn_local(async move {
        loop {
            let mut drive_fut = Box::pin(rt_driver.drive());
            let res = std::future::poll_fn(|cx| {
                dl_driver.store(
                    now_ms().saturating_add(JS_SYNC_SLICE_TIMEOUT_MS),
                    Ordering::Release,
                );
                let poll_res = drive_fut.as_mut().poll(cx);
                dl_driver.store(0, Ordering::Release);
                poll_res
            })
            .await;
            match res {
                Ok(()) => break,
                Err(e) => {
                    push_log("error", &format!("脚本异步微任务异常: {e}"));
                }
            }
        }
    });

    let status = LxRuntimeStatus {
        status: "loading".to_string(),
        script_id: meta.id.clone(),
        script_name: meta.name.clone(),
        script_version: meta.version.clone(),
        error: String::new(),
        sources: HashMap::new(),
        update_alert: None,
        generation,
    };

    Ok(ActiveEngine {
        generation,
        meta,
        proxy_uri,
        rt,
        ctx,
        driver_handle,
        cancel_all,
        interrupt_deadline,
        http_sem: Arc::new(Semaphore::new(MAX_CONCURRENT_LX_HTTP)),
        http_cancels: Arc::new(Mutex::new(HashMap::new())),
        timer_cancels: Arc::new(Mutex::new(HashMap::new())),
        active_call_ids,
        pending_calls: Arc::new(Mutex::new(HashMap::new())),
        inited_tx: Some(inited_tx),
        status,
        in_flight_playback: 0,
    })
}

fn spawn_lx_http(
    engine: &ActiveEngine,
    req_id: u64,
    options_json: String,
    slot: SlotGuard,
    host_tx: mpsc::Sender<HostEvent>,
) {
    let generation = engine.generation;
    let proxy_uri = engine.proxy_uri.clone();
    let sem = engine.http_sem.clone();
    let mut cancel_all_rx = engine.cancel_all.subscribe();
    let (cancel_one_tx, mut cancel_one_rx) = oneshot::channel::<()>();
    engine.http_cancels.lock().unwrap().insert(req_id, cancel_one_tx);
    let cancels_map = engine.http_cancels.clone();

    tokio::task::spawn_local(async move {
        let result = tokio::select! {
            _ = cancel_all_rx.changed() => Err("cancelled".to_string()),
            _ = &mut cancel_one_rx => Err("cancelled".to_string()),
            res = run_lx_http_inner(sem, options_json, proxy_uri) => res,
        };
        cancels_map.lock().unwrap().remove(&req_id);

        // 将 slot 随 HttpCompleted 移入通道，直到 worker 消费完该事件后才释放配额，防止大响应在通道内无界积压
        match result {
            Ok((status_code, status_message, headers_json, body)) => {
                let _ = host_tx
                    .send(HostEvent::HttpCompleted {
                        generation,
                        req_id,
                        err: None,
                        status_code,
                        status_message,
                        headers_json,
                        body,
                        _slot: slot,
                    })
                    .await;
            }
            Err(e) if e == "cancelled" => {
                drop(slot);
            }
            Err(err) => {
                let _ = host_tx
                    .send(HostEvent::HttpCompleted {
                        generation,
                        req_id,
                        err: Some(err),
                        status_code: 0,
                        status_message: String::new(),
                        headers_json: "{}".to_string(),
                        body: Vec::new(),
                        _slot: slot,
                    })
                    .await;
            }
        }
    });
}

async fn run_lx_http_inner(
    sem: Arc<Semaphore>,
    options_json: String,
    proxy_uri: Option<String>,
) -> Result<(u16, String, String, Vec<u8>), String> {
    let _permit = sem
        .acquire_owned()
        .await
        .map_err(|_| "HTTP 并发槽位已关闭".to_string())?;
    let opts: Value =
        serde_json::from_str(&options_json).map_err(|e| format!("request 参数解析失败: {e}"))?;
    let url = opts
        .get("url")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "request 缺少 url".to_string())?
        .to_string();
    let method_str = opts
        .get("method")
        .and_then(|v| v.as_str())
        .unwrap_or("GET")
        .to_ascii_uppercase();
    let method = reqwest::Method::from_bytes(method_str.as_bytes())
        .unwrap_or(reqwest::Method::GET);
    let timeout_ms = opts
        .get("timeout")
        .and_then(|v| v.as_u64())
        .unwrap_or(12_000)
        .clamp(1_000, 25_000);

    let mut headers: Vec<(String, String)> = Vec::new();
    let mut has_content_type = false;
    if let Some(hdrs) = opts.get("headers").and_then(|v| v.as_object()) {
        for (k, v) in hdrs {
            let val_str = match v {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                Value::Bool(b) => b.to_string(),
                _ => continue,
            };
            if k.eq_ignore_ascii_case("content-type") {
                has_content_type = true;
            }
            headers.push((k.clone(), val_str));
        }
    }

    let body: Option<Vec<u8>> = if let Some(b64) = opts.get("bodyBase64").and_then(|v| v.as_str()) {
        Some(
            base64::engine::general_purpose::STANDARD
                .decode(b64)
                .map_err(|e| format!("request bodyBase64 解码失败: {e}"))?,
        )
    } else if let Some(text) = opts.get("bodyText").and_then(|v| v.as_str()) {
        Some(text.as_bytes().to_vec())
    } else if let Some(json_body) = opts.get("bodyJson") {
        if !has_content_type {
            headers.push(("Content-Type".to_string(), "application/json".to_string()));
        }
        Some(serde_json::to_vec(json_body).map_err(|e| e.to_string())?)
    } else if let Some(form_obj) = opts.get("form").and_then(|v| v.as_object()) {
        let mut ser = url::form_urlencoded::Serializer::new(String::new());
        for (k, v) in form_obj {
            let vs = match v {
                Value::String(s) => s.clone(),
                Value::Number(n) => n.to_string(),
                Value::Bool(b) => b.to_string(),
                other => other.to_string(),
            };
            ser.append_pair(k, &vs);
        }
        if !has_content_type {
            headers.push((
                "Content-Type".to_string(),
                "application/x-www-form-urlencoded".to_string(),
            ));
        }
        Some(ser.finish().into_bytes())
    } else if let Some(fd_obj) = opts.get("formData").and_then(|v| v.as_object()) {
        let boundary = format!("----ypmlx{:x}", now_ms());
        let mut buf = Vec::new();
        for (k, v) in fd_obj {
            let vs = match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            buf.extend_from_slice(
                format!(
                    "--{boundary}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{vs}\r\n"
                )
                .as_bytes(),
            );
        }
        buf.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
        if !has_content_type {
            headers.push((
                "Content-Type".to_string(),
                format!("multipart/form-data; boundary={boundary}"),
            ));
        }
        Some(buf)
    } else {
        None
    };

    let spec = SafeRequestSpec {
        url,
        method,
        headers,
        body,
        proxy_uri,
        timeout: Some(Duration::from_millis(timeout_ms)),
    };

    let (mut resp, _final_url) = net_guard::execute_safe_request(spec).await?;
    let status_code = resp.status().as_u16();
    let status_message = resp
        .status()
        .canonical_reason()
        .unwrap_or("")
        .to_string();

    if let Some(len) = resp.content_length() {
        if len > MAX_HTTP_RESPONSE_BYTES as u64 {
            return Err(format!("响应体大小 {len} 超过 10MB 安全上限"));
        }
    }

    let mut resp_headers = serde_json::Map::new();
    for (k, v) in resp.headers() {
        if let Ok(vs) = v.to_str() {
            resp_headers.insert(k.as_str().to_ascii_lowercase(), Value::String(vs.to_string()));
        }
    }
    let headers_json = Value::Object(resp_headers).to_string();

    let mut bytes = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("读取响应体失败: {e}"))?
    {
        if bytes.len().saturating_add(chunk.len()) > MAX_HTTP_RESPONSE_BYTES {
            return Err("响应体超过 10MB 安全上限".to_string());
        }
        bytes.extend_from_slice(&chunk);
    }

    Ok((status_code, status_message, headers_json, bytes))
}

async fn worker_loop(
    mut high_rx: mpsc::Receiver<WorkerCommand>,
    mut low_rx: mpsc::Receiver<WorkerCommand>,
) {
    let (host_tx, mut host_rx) = mpsc::channel::<HostEvent>(HOST_EVENT_CHANNEL_CAP);
    // 控制通道（one-shot Inited + 宿主派发的一对一 CallResult）：由 Rust 侧原子/集合门控上限且永不丢包
    let (ctrl_tx, mut ctrl_rx) = mpsc::unbounded_channel::<CtrlEvent>();
    let mut active: Option<ActiveEngine> = None;
    let mut needs_gc = false;
    let mut resolves_since_gc = 0usize;

    loop {
        let allow_low = active
            .as_ref()
            .map(|e| e.in_flight_playback == 0)
            .unwrap_or(true);

        tokio::select! {
            biased;

            // 独立控制事件通道（inited / CallResult），绝不被高流量 HTTP/定时器事件饿死或丢弃
            Some(ctrl) = ctrl_rx.recv() => {
                if matches!(ctrl, CtrlEvent::CallResult { .. }) {
                    resolves_since_gc += 1;
                    needs_gc = true;
                }
                handle_ctrl_event(&mut active, ctrl);
                if resolves_since_gc >= 8 {
                    if let Some(eng) = &active {
                        eng.rt.run_gc().await;
                    }
                    resolves_since_gc = 0;
                    needs_gc = false;
                }
            }

            Some(ev) = host_rx.recv() => {
                handle_host_event(&mut active, ev, &host_tx).await;
                needs_gc = true;
            }

            Some(cmd) = high_rx.recv() => {
                handle_command(&mut active, cmd, &host_tx, &ctrl_tx).await;
            }

            Some(cmd) = low_rx.recv(), if allow_low => {
                handle_command(&mut active, cmd, &host_tx, &ctrl_tx).await;
            }

            _ = tokio::time::sleep(Duration::from_secs(5)), if needs_gc && active.is_some() => {
                if let Some(eng) = &active {
                    eng.rt.run_gc().await;
                }
                needs_gc = false;
                resolves_since_gc = 0;
            }

            else => break,
        }
    }

    if let Some(eng) = active.take() {
        eng.shutdown();
    }
}

async fn handle_command(
    active: &mut Option<ActiveEngine>,
    cmd: WorkerCommand,
    host_tx: &mpsc::Sender<HostEvent>,
    ctrl_tx: &mpsc::UnboundedSender<CtrlEvent>,
) {
    match cmd {
        WorkerCommand::Load {
            generation,
            meta,
            raw_script,
            proxy_uri,
            reply,
        } => {
            if let Some(old) = active.take() {
                old.shutdown();
            }
            push_log(
                "info",
                &format!(
                    "正在加载自定义音源：{} v{}",
                    meta.name,
                    meta.version.trim_start_matches(['v', 'V']).trim()
                ),
            );
            let loading_status = LxRuntimeStatus {
                status: "loading".to_string(),
                script_id: meta.id.clone(),
                script_name: meta.name.clone(),
                script_version: meta.version.clone(),
                error: String::new(),
                sources: HashMap::new(),
                update_alert: None,
                generation,
            };
            update_status_and_emit(loading_status);

            match create_engine(
                generation,
                meta.clone(),
                raw_script,
                proxy_uri,
                host_tx.clone(),
                ctrl_tx.clone(),
                reply,
            )
            .await
            {
                Ok(engine) => {
                    *active = Some(engine);
                }
                Err(err) => {
                    push_log("error", &err);
                    update_status_and_emit(LxRuntimeStatus {
                        status: "error".to_string(),
                        script_id: meta.id,
                        script_name: meta.name,
                        script_version: meta.version,
                        error: err,
                        sources: HashMap::new(),
                        update_alert: None,
                        generation,
                    });
                }
            }
        }
        WorkerCommand::Unload {
            expected_generation,
            reply,
        } => {
            let should_unload = match (expected_generation, active.as_ref()) {
                (Some(exp), Some(cur)) => cur.generation == exp,
                (Some(_), None) => false,
                (None, _) => true,
            };
            if should_unload {
                if let Some(old) = active.take() {
                    old.shutdown();
                }
                let next_gen = NEXT_GENERATION.fetch_add(1, Ordering::AcqRel);
                update_status_and_emit(LxRuntimeStatus {
                    status: "idle".to_string(),
                    generation: next_gen,
                    ..Default::default()
                });
            }
            let _ = reply.send(());
        }
        WorkerCommand::ResolveMusicUrl {
            call_id,
            expected_generation,
            source,
            quality,
            music_info,
            priority,
            reply,
        } => {
            if reply.is_closed() {
                return;
            }
            let Some(eng) = active.as_mut() else {
                let _ = reply.send(Err("未加载可用的 LX 自定义音源".to_string()));
                return;
            };
            if expected_generation != 0 && eng.generation != expected_generation {
                let _ = reply.send(Err("自定义音源已切换，丢弃旧世代请求".to_string()));
                return;
            }
            if eng.status.status != "ready" {
                let _ = reply.send(Err(format!(
                    "自定义音源尚未就绪（当前状态：{}）",
                    eng.status.status
                )));
                return;
            }

            if priority == RequestPriority::Playback {
                eng.in_flight_playback += 1;
            }
            eng.active_call_ids.lock().unwrap().insert(call_id);
            eng.pending_calls
                .lock()
                .unwrap()
                .insert(call_id, (priority, reply));

            let info_json = json!({
                "type": quality,
                "musicInfo": music_info,
            })
            .to_string();

            eng.arm_js_deadline();
            let dispatch_res: Result<(), String> = eng
                .ctx
                .with(|ctx| {
                    let func: Function = ctx
                        .globals()
                        .get("__lx_dispatch_request")
                        .map_err(|e| format!("缺少分发器: {e}"))?;
                    func.call::<_, ()>((call_id, source.as_str(), "musicUrl", info_json.as_str()))
                        .map_err(|e| format!("调用脚本失败: {e}"))?;
                    Ok(())
                })
                .await;
            eng.disarm_js_deadline();
            let job_interrupted = if dispatch_res.is_ok() {
                drain_pending_jobs(&eng.rt, &eng.interrupt_deadline).await
            } else {
                false
            };

            if let Err(err) = dispatch_res {
                eng.active_call_ids.lock().unwrap().remove(&call_id);
                if let Some((prio, tx)) = eng.pending_calls.lock().unwrap().remove(&call_id) {
                    if prio == RequestPriority::Playback {
                        eng.in_flight_playback = eng.in_flight_playback.saturating_sub(1);
                    }
                    let _ = tx.send(Err(err.clone()));
                }
                if err.contains("Interrupted") {
                    push_log("error", "脚本执行疑似死循环，已强制中断并卸载沙箱");
                    if let Some(broken) = active.take() {
                        let meta = broken.meta.clone();
                        let gen = broken.generation;
                        broken.shutdown();
                        update_status_and_emit(LxRuntimeStatus {
                            status: "error".to_string(),
                            script_id: meta.id,
                            script_name: meta.name,
                            script_version: meta.version,
                            error: "脚本同步执行超时（疑似死循环），已强制中止".to_string(),
                            sources: HashMap::new(),
                            update_alert: None,
                            generation: gen,
                        });
                    }
                }
            } else if job_interrupted {
                push_log("error", "脚本微任务执行超时（疑似死循环），已强制中断并卸载沙箱");
                if let Some(broken) = active.take() {
                    let meta = broken.meta.clone();
                    let gen = broken.generation;
                    broken.shutdown();
                    update_status_and_emit(LxRuntimeStatus {
                        status: "error".to_string(),
                        script_id: meta.id,
                        script_name: meta.name,
                        script_version: meta.version,
                        error: "脚本异步执行超时（疑似死循环），已强制中止".to_string(),
                        sources: HashMap::new(),
                        update_alert: None,
                        generation: gen,
                    });
                }
            }
        }
        WorkerCommand::CancelCall { call_id } => {
            if let Some(eng) = active.as_mut() {
                eng.active_call_ids.lock().unwrap().remove(&call_id);
                if let Some((prio, _tx)) = eng.pending_calls.lock().unwrap().remove(&call_id) {
                    if prio == RequestPriority::Playback {
                        eng.in_flight_playback = eng.in_flight_playback.saturating_sub(1);
                    }
                }
            }
        }
    }
}

fn handle_ctrl_event(active: &mut Option<ActiveEngine>, ev: CtrlEvent) {
    let Some(eng) = active.as_mut() else {
        return;
    };
    match ev {
        CtrlEvent::Inited {
            generation,
            payload_json,
        } => {
            if generation != eng.generation {
                return;
            }
            match parse_inited_payload(&payload_json) {
                Ok(sources) => {
                    let wy_ready = sources
                        .get("wy")
                        .map(|s| s.actions.iter().any(|a| a == "musicUrl"))
                        .unwrap_or(false);
                    let source_summary: Vec<String> = sources
                        .iter()
                        .map(|(k, v)| format!("{k}({})", v.qualitys.join("/")))
                        .collect();
                    push_log(
                        "info",
                        &format!(
                            "自定义音源初始化成功：{} [{}]{}",
                            eng.meta.name,
                            source_summary.join(", "),
                            if wy_ready {
                                ""
                            } else {
                                "（注意：该脚本未声明网易云 wy 的 musicUrl 能力）"
                            }
                        ),
                    );
                    eng.status.status = "ready".to_string();
                    eng.status.error.clear();
                    eng.status.sources = sources;
                    update_status_and_emit(eng.status.clone());
                    if let Some(tx) = eng.inited_tx.take() {
                        let _ = tx.send(Ok(eng.status.clone()));
                    }
                }
                Err(err) => {
                    push_log("error", &format!("自定义音源初始化失败: {err}"));
                    eng.status.status = "error".to_string();
                    eng.status.error = err.clone();
                    update_status_and_emit(eng.status.clone());
                    if let Some(tx) = eng.inited_tx.take() {
                        let _ = tx.send(Err(err));
                    }
                }
            }
        }
        CtrlEvent::CallResult {
            generation,
            call_id,
            ok,
            payload,
        } => {
            if generation != eng.generation {
                return;
            }
            if let Some((prio, tx)) = eng.pending_calls.lock().unwrap().remove(&call_id) {
                if prio == RequestPriority::Playback {
                    eng.in_flight_playback = eng.in_flight_playback.saturating_sub(1);
                }
                if ok {
                    let _ = tx.send(Ok(WorkerResolvedUrl {
                        url: payload,
                        script_id: eng.meta.id.clone(),
                        script_name: eng.meta.name.clone(),
                        script_version: eng.meta.version.clone(),
                        generation: eng.generation,
                    }));
                } else {
                    let _ = tx.send(Err(payload));
                }
            }
        }
    }
}

async fn handle_host_event(
    active: &mut Option<ActiveEngine>,
    ev: HostEvent,
    host_tx: &mpsc::Sender<HostEvent>,
) {
    let Some(eng) = active.as_mut() else {
        return;
    };

    match ev {
        HostEvent::HttpRequest {
            generation,
            req_id,
            options_json,
            slot,
        } => {
            if generation != eng.generation {
                drop(slot);
                return;
            }
            spawn_lx_http(eng, req_id, options_json, slot, host_tx.clone());
        }
        HostEvent::HttpCancel { generation, req_id } => {
            if generation != eng.generation {
                return;
            }
            if let Some(tx) = eng.http_cancels.lock().unwrap().remove(&req_id) {
                let _ = tx.send(());
            }
        }
        HostEvent::SetTimer {
            generation,
            timer_id,
            delay_ms,
            slot,
        } => {
            if generation != eng.generation {
                drop(slot);
                return;
            }
            let mut cancel_all_rx = eng.cancel_all.subscribe();
            let (cancel_one_tx, mut cancel_one_rx) = oneshot::channel::<()>();
            eng.timer_cancels
                .lock()
                .unwrap()
                .insert(timer_id, cancel_one_tx);
            let timer_map = eng.timer_cancels.clone();
            let tx = host_tx.clone();
            tokio::task::spawn_local(async move {
                let fired = tokio::select! {
                    _ = cancel_all_rx.changed() => false,
                    _ = &mut cancel_one_rx => false,
                    _ = tokio::time::sleep(Duration::from_millis(delay_ms)) => true,
                };
                timer_map.lock().unwrap().remove(&timer_id);
                if fired {
                    let _ = tx
                        .send(HostEvent::TimerFired {
                            generation,
                            timer_id,
                            _slot: slot,
                        })
                        .await;
                } else {
                    drop(slot);
                }
            });
        }
        HostEvent::ClearTimer {
            generation,
            timer_id,
        } => {
            if generation != eng.generation {
                return;
            }
            if let Some(tx) = eng.timer_cancels.lock().unwrap().remove(&timer_id) {
                let _ = tx.send(());
            }
        }
        HostEvent::UpdateAlert {
            generation,
            payload_json,
        } => {
            if generation != eng.generation {
                return;
            }
            if let Ok(val) = serde_json::from_str::<Value>(&payload_json) {
                let log: String = val
                    .get("log")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .chars()
                    .take(1024)
                    .collect();
                let raw_url = val
                    .get("updateUrl")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .trim();
                let update_url = if !raw_url.is_empty()
                    && net_guard::validate_public_url(raw_url).is_ok()
                {
                    raw_url.chars().take(1024).collect()
                } else {
                    String::new()
                };
                if !log.is_empty() {
                    push_log("info", &format!("音源更新提示: {log}"));
                    eng.status.update_alert = Some(LxUpdateAlert { log, update_url });
                    update_status_and_emit(eng.status.clone());
                }
            }
        }
        HostEvent::HttpCompleted {
            generation,
            req_id,
            err,
            status_code,
            status_message,
            headers_json,
            body,
            _slot,
        } => {
            if generation != eng.generation {
                return;
            }
            eng.arm_js_deadline();
            let cb_res: Result<(), String> = eng
                .ctx
                .with(|ctx| {
                    let func: Function = ctx
                        .globals()
                        .get("__lx_http_callback")
                        .map_err(|e| e.to_string())?;
                    // 在 JS 自有内存中创建缓冲区，让脚本留存的响应计入 QuickJS 内存上限。
                    let body = TypedArray::<u8>::new_copy(ctx, &body).map_err(|e| e.to_string())?;
                    func.call::<_, ()>((
                        req_id,
                        err.unwrap_or_default(),
                        status_code,
                        status_message,
                        headers_json,
                        body,
                    ))
                    .map_err(|e| e.to_string())?;
                    Ok(())
                })
                .await;
            eng.disarm_js_deadline();
            let job_interrupted = if cb_res.is_ok() {
                drain_pending_jobs(&eng.rt, &eng.interrupt_deadline).await
            } else {
                false
            };
            if let Err(e) = cb_res {
                push_log("error", &format!("HTTP 回调执行失败: {e}"));
                if e.contains("Interrupted") {
                    if let Some(broken) = active.take() {
                        let meta = broken.meta.clone();
                        let gen = broken.generation;
                        broken.shutdown();
                        update_status_and_emit(LxRuntimeStatus {
                            status: "error".to_string(),
                            script_id: meta.id,
                            script_name: meta.name,
                            script_version: meta.version,
                            error: "脚本回调执行超时（疑似死循环），已强制中止".to_string(),
                            sources: HashMap::new(),
                            update_alert: None,
                            generation: gen,
                        });
                    }
                }
            } else if job_interrupted {
                if let Some(broken) = active.take() {
                    let meta = broken.meta.clone();
                    let gen = broken.generation;
                    broken.shutdown();
                    update_status_and_emit(LxRuntimeStatus {
                        status: "error".to_string(),
                        script_id: meta.id,
                        script_name: meta.name,
                        script_version: meta.version,
                        error: "脚本 HTTP 回调微任务超时，已强制中止".to_string(),
                        sources: HashMap::new(),
                        update_alert: None,
                        generation: gen,
                    });
                }
            }
        }
        HostEvent::TimerFired {
            generation,
            timer_id,
            _slot,
        } => {
            if generation != eng.generation {
                return;
            }
            eng.arm_js_deadline();
            let cb_res: Result<(), String> = eng
                .ctx
                .with(|ctx| {
                    let func: Function = ctx
                        .globals()
                        .get("__lx_fire_timer")
                        .map_err(|e| e.to_string())?;
                    func.call::<_, ()>((timer_id,))
                        .map_err(|e| e.to_string())?;
                    Ok(())
                })
                .await;
            eng.disarm_js_deadline();
            if cb_res.is_ok() {
                let _ = drain_pending_jobs(&eng.rt, &eng.interrupt_deadline).await;
            }
            if let Err(e) = cb_res {
                push_log("error", &format!("定时器回调执行失败: {e}"));
            }
        }
    }
}

// =========================================================================
// 持久化存储与配置管理（settings.json 顶层 `lxSources` + `lx-sources/*.js`）
// =========================================================================

fn scripts_dir(app: &AppHandle) -> PathBuf {
    settings::app_data_dir(app).join("lx-sources")
}

pub fn load_config(app: &AppHandle) -> LxPersistedConfig {
    app.state::<Settings>()
        .get_root("lxSources")
        .and_then(|v| serde_json::from_value::<LxPersistedConfig>(v).ok())
        .unwrap_or_default()
}

fn update_config_atomic<F>(app: &AppHandle, f: F) -> Result<LxPersistedConfig, String>
where
    F: FnOnce(&mut LxPersistedConfig) -> Result<(), String>,
{
    let val = app.state::<Settings>().update_root_with("lxSources", |prev| {
        let mut cfg: LxPersistedConfig = prev
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        f(&mut cfg)?;
        serde_json::to_value(&cfg).map_err(|e| format!("序列化 lxSources 失败: {e}"))
    })?;
    serde_json::from_value(val).map_err(|e| format!("解析 lxSources 失败: {e}"))
}

async fn restore_script_selection(app: &AppHandle, failed: String, fallback: String) {
    let app = app.clone();
    let _ = tokio::task::spawn_blocking(move || {
        update_config_atomic(&app, |cfg| {
            if cfg.active_script_id == failed
                && cfg.scripts.iter().any(|script| script.id == fallback)
            {
                cfg.active_script_id = fallback;
            }
            Ok(())
        })
    })
    .await;
}

fn current_proxy_uri(app: &AppHandle) -> Option<String> {
    app.state::<Settings>()
        .get_root("proxy")
        .and_then(|v| v.as_str().map(String::from))
        .filter(|s| !s.trim().is_empty())
}

fn make_script_id() -> String {
    let mut rnd = [0u8; 6];
    rand::rngs::OsRng.fill_bytes(&mut rnd);
    format!("lx_{}_{}", now_secs(), hex::encode(rnd))
}

/// 应用启动时自动加载已启用的自定义音源（异步后台初始化，经 LX_OPS_LOCK 串行保护）
pub fn init(app: &AppHandle) {
    let _ = APP_HANDLE_CELL.set(app.clone());
    let app_clone = app.clone();
    tauri::async_runtime::spawn(async move {
        let _op = LX_OPS_LOCK.lock().await;
        let cfg = load_config(&app_clone);
        if cfg.enabled && !cfg.active_script_id.is_empty() {
            let cur = current_runtime_status();
            if cur.status == "idle" || cur.script_id != cfg.active_script_id {
                let _ = activate_script_internal(&app_clone, &cfg.active_script_id).await;
            }
        }
    });
}

async fn activate_script_internal(
    app: &AppHandle,
    script_id: &str,
) -> Result<LxRuntimeStatus, String> {
    let cfg = load_config(app);
    let meta = cfg
        .scripts
        .iter()
        .find(|s| s.id == script_id)
        .cloned()
        .ok_or_else(|| "未找到指定的自定义音源脚本".to_string())?;
    let path = scripts_dir(app).join(&meta.file_name);
    let raw_script = tokio::fs::read_to_string(&path)
        .await
        .map_err(|e| format!("读取自定义音源脚本失败: {e}"))?;
    if raw_script.len() > MAX_SCRIPT_BYTES {
        return Err("脚本体积超出 2MB 安全限制".to_string());
    }

    let started_gen = NEXT_GENERATION.fetch_add(1, Ordering::AcqRel);
    let worker = ensure_worker();
    let (tx, rx) = oneshot::channel();
    worker
        .high_tx
        .send(WorkerCommand::Load {
            generation: started_gen,
            meta: meta.clone(),
            raw_script,
            proxy_uri: current_proxy_uri(app),
            reply: tx,
        })
        .await
        .map_err(|_| "QuickJS 工作线程不可用".to_string())?;

    match tokio::time::timeout(Duration::from_secs(SCRIPT_INIT_TIMEOUT_SECS), rx).await {
        Ok(Ok(Ok(status))) => Ok(status),
        Ok(Ok(Err(err))) => Err(err),
        Ok(Err(_)) => Err("脚本初始化通道意外关闭".to_string()),
        Err(_) => {
            let err = format!(
                "脚本初始化超时（{SCRIPT_INIT_TIMEOUT_SECS}s 内未发送 EVENT_NAMES.inited）"
            );
            push_log("error", &err);
            let (utx, urx) = oneshot::channel();
            // 仅卸载本次超时的世代，绝不误伤后来已经切换成功的新世代
            let _ = worker
                .high_tx
                .send(WorkerCommand::Unload {
                    expected_generation: Some(started_gen),
                    reply: utx,
                })
                .await;
            let _ = urx.await;
            if current_runtime_status().generation == started_gen {
                update_status_and_emit(LxRuntimeStatus {
                    status: "error".to_string(),
                    script_id: meta.id,
                    script_name: meta.name,
                    script_version: meta.version,
                    error: err.clone(),
                    sources: HashMap::new(),
                    update_alert: None,
                    generation: started_gen,
                });
            }
            Err(err)
        }
    }
}

async fn unload_runtime() {
    let Some(worker) = WORKER.get() else { return };
    let (tx, rx) = oneshot::channel();
    let _ = worker
        .high_tx
        .send(WorkerCommand::Unload {
            expected_generation: None,
            reply: tx,
        })
        .await;
    let _ = rx.await;
}

// =========================================================================
// 音质档位映射 & 供播放器 / 下载引擎共用的 wy 音源解析入口
// =========================================================================

/// 将 YesPlayMusic-T 的音质 level 映射为 LX 规范候选音质链（从高到低降级）
pub fn map_level_to_lx_qualities(target_level: &str, supported: &[String]) -> Vec<String> {
    let norm = target_level.trim().to_ascii_lowercase();
    let desired: &[&str] = match norm.as_str() {
        "auto" | "highest" | "hires" | "jymaster" | "sky" | "jyeffect" | "999000" => {
            &["flac24bit", "hires", "flac", "320k", "128k"]
        }
        "lossless" | "flac" => &["flac", "320k", "128k"],
        // LX 标准没有 192k 档位，higher 显式映射为先尝试 320k，失败降级 128k
        "exhigh" | "higher" | "320000" | "192000" => &["320k", "128k"],
        "standard" | "128000" => &["128k"],
        _ => &["flac", "320k", "128k"],
    };

    let sup_lower: Vec<String> = supported
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .collect();

    let mut out = Vec::new();
    for cand in desired {
        if sup_lower.is_empty() || sup_lower.iter().any(|s| s == cand) {
            out.push((*cand).to_string());
        }
    }
    if out.is_empty() && !supported.is_empty() {
        for fallback in ["flac24bit", "flac", "320k", "128k"] {
            if sup_lower.iter().any(|s| s == fallback) {
                out.push(fallback.to_string());
            }
        }
    }
    out
}

pub fn lx_quality_to_level_and_br(lx_quality: &str) -> (&'static str, u64, &'static str) {
    match lx_quality.trim().to_ascii_lowercase().as_str() {
        "flac24bit" | "hires" | "master" | "atmos" | "atmos_plus" => ("hires", 1_800_000, "flac"),
        "flac" => ("lossless", 999_000, "flac"),
        "320k" => ("exhigh", 320_000, "mp3"),
        _ => ("standard", 128_000, "mp3"),
    }
}

fn format_interval(duration_ms: u64) -> String {
    let total_secs = duration_ms / 1000;
    let mins = total_secs / 60;
    let secs = total_secs % 60;
    format!("{mins:02}:{secs:02}")
}

/// 将 YesPlayMusic-T 的网易云 track JSON 构造成 LX 标准 `wy` 源 `musicInfo`
pub fn build_wy_music_info(track: &Value) -> Result<Value, String> {
    let song_id = match track.get("id") {
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::String(s)) if !s.trim().is_empty() => s.trim().to_string(),
        _ => return Err("歌曲缺少有效 id".to_string()),
    };
    let name = track
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let singer = track
        .get("ar")
        .or_else(|| track.get("artists"))
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|a| a.get("name").and_then(|n| n.as_str()))
                .collect::<Vec<_>>()
                .join("、")
        })
        .unwrap_or_default();
    let album_name = track
        .get("al")
        .or_else(|| track.get("album"))
        .and_then(|al| al.get("name"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let album_id = track
        .get("al")
        .or_else(|| track.get("album"))
        .and_then(|al| al.get("id"))
        .map(|v| match v {
            Value::Number(n) => n.to_string(),
            Value::String(s) => s.clone(),
            _ => String::new(),
        })
        .unwrap_or_default();
    let pic_url = track
        .get("al")
        .or_else(|| track.get("album"))
        .and_then(|al| al.get("picUrl"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let duration_ms = track
        .get("dt")
        .or_else(|| track.get("duration"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0);

    Ok(json!({
        "id": format!("wy_{song_id}"),
        "songmid": song_id,
        "name": name,
        "singer": singer,
        "source": "wy",
        "interval": format_interval(duration_ms),
        "img": pic_url,
        "albumName": album_name,
        "albumId": album_id,
        "meta": {
            "songId": song_id,
            "albumName": album_name,
            "albumId": album_id,
            "picUrl": pic_url,
        }
    }))
}

fn infer_ext_from_url(url: &str, default_ext: &str) -> String {
    let base = url.split(['?', '#']).next().unwrap_or(url);
    if let Some(ext) = base.rsplit('.').next() {
        let lower = ext.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "flac" | "mp3" | "m4a" | "mp4" | "aac" | "ogg" | "opus" | "wav"
        ) {
            return lower;
        }
    }
    default_ext.to_string()
}

/// 核心统一解析入口（播放兜底与批量下载共用）
pub async fn resolve_wy_music_url(
    app: &AppHandle,
    track: &Value,
    target_level: &str,
    priority: RequestPriority,
) -> Result<LxResolveResult, String> {
    let cfg = load_config(app);
    if !cfg.enabled || cfg.active_script_id.is_empty() {
        return Err("LX 自定义音源未启用或未选择脚本".to_string());
    }

    let mut status = current_runtime_status();
    if status.status == "idle" || status.script_id != cfg.active_script_id {
        let _op = LX_OPS_LOCK.lock().await;
        let fresh_cfg = load_config(app);
        if !fresh_cfg.enabled || fresh_cfg.active_script_id.is_empty() {
            return Err("LX 自定义音源未启用或未选择脚本".to_string());
        }
        status = current_runtime_status();
        if status.status == "idle" || status.script_id != fresh_cfg.active_script_id {
            status = activate_script_internal(app, &fresh_cfg.active_script_id).await?;
        }
    }
    if status.status != "ready" {
        return Err(if status.error.is_empty() {
            "LX 自定义音源尚未就绪".to_string()
        } else {
            status.error
        });
    }

    let Some(wy_cap) = status.sources.get("wy") else {
        return Err("当前自定义音源脚本不支持网易云（wy）源".to_string());
    };
    if !wy_cap.actions.iter().any(|a| a == "musicUrl") {
        return Err("当前脚本的 wy 源未声明 musicUrl 动作".to_string());
    }

    let music_info = build_wy_music_info(track)?;
    let candidates = map_level_to_lx_qualities(target_level, &wy_cap.qualitys);
    if candidates.is_empty() {
        return Err("当前脚本无匹配的可请求音质档位".to_string());
    }

    let worker = WORKER
        .get()
        .ok_or_else(|| "QuickJS 工作线程不可用".to_string())?;
    let tx_chan = match priority {
        RequestPriority::Playback => &worker.high_tx,
        RequestPriority::Background => &worker.low_tx,
    };

    let expected_gen = status.generation;
    let mut last_err = "自定义音源未返回有效播放地址".to_string();
    for quality in candidates {
        let call_id = NEXT_CALL_ID.fetch_add(1, Ordering::Relaxed);
        let (reply_tx, reply_rx) = oneshot::channel();
        if tx_chan
            .send(WorkerCommand::ResolveMusicUrl {
                call_id,
                expected_generation: expected_gen,
                source: "wy".to_string(),
                quality: quality.clone(),
                music_info: music_info.clone(),
                priority,
                reply: reply_tx,
            })
            .await
            .is_err()
        {
            return Err("QuickJS 引擎通道已关闭".to_string());
        }

        let worker_res = match tokio::time::timeout(
            Duration::from_secs(MUSIC_URL_TIMEOUT_SECS),
            reply_rx,
        )
        .await
        {
            Ok(Ok(Ok(val))) => val,
            Ok(Ok(Err(e))) => {
                last_err = e;
                continue;
            }
            Ok(Err(_)) => {
                last_err = "脚本请求被中断".to_string();
                continue;
            }
            Err(_) => {
                let _ = worker.high_tx.send(WorkerCommand::CancelCall { call_id }).await;
                last_err = format!("解析音质 {quality} 超时（{MUSIC_URL_TIMEOUT_SECS}s）");
                push_log("warn", &last_err);
                continue;
            }
        };

        let candidate_url = worker_res.url.trim().to_string();
        if candidate_url.is_empty() {
            last_err = format!("音质 {quality} 返回空链接");
            continue;
        }
        // 严格校验脚本返回的播放直链为公网 http/https URL（防止指向 127.0.0.1 或 file://）
        if let Err(e) = net_guard::validate_public_url(&candidate_url) {
            last_err = format!("拒绝不安全的媒体链接: {e}");
            push_log("warn", &last_err);
            continue;
        }

        let (mapped_level, est_br, default_ext) = lx_quality_to_level_and_br(&quality);
        let ext = infer_ext_from_url(&candidate_url, default_ext);
        // 仅交互播放高优先级请求签发 /audio-proxy 令牌，避免后台批量下载 >128 首时驱逐正在播放曲目的令牌导致 403
        let proxy_url = if matches!(priority, RequestPriority::Playback) {
            let token = net_guard::register_audio_grant(candidate_url.clone(), Vec::new());
            Some(format!("/audio-proxy?token={token}"))
        } else {
            None
        };

        return Ok(LxResolveResult {
            url: candidate_url,
            proxy_url,
            quality,
            level: mapped_level.to_string(),
            bit_rate: est_br,
            ext,
            source: "wy".to_string(),
            script_id: worker_res.script_id,
            script_name: worker_res.script_name,
            script_version: worker_res.script_version,
            generation: worker_res.generation,
        });
    }

    Err(last_err)
}

fn save_imported_script(
    app: &AppHandle,
    raw_script: String,
    fallback_name: &str,
    source_url: String,
) -> Result<(LxSourceMeta, String, LxPersistedConfig), String> {
    if raw_script.trim().is_empty() {
        return Err("脚本内容为空".to_string());
    }
    if raw_script.len() > MAX_SCRIPT_BYTES {
        return Err("脚本体积超出 2MB 安全限制".to_string());
    }

    let (name, description, version, author, homepage) =
        parse_script_header(&raw_script, fallback_name);
    let id = make_script_id();
    let file_name = format!("{id}.js");
    let dest = scripts_dir(app).join(&file_name);
    settings::atomic_write_bytes(&dest, raw_script.as_bytes())?;

    let meta = LxSourceMeta {
        id: id.clone(),
        name,
        description,
        version,
        author,
        homepage,
        source_url,
        added_at: now_secs(),
        file_name,
    };

    let mut prev_active = String::new();
    let cfg = match update_config_atomic(app, |cfg| {
        prev_active = cfg.active_script_id.clone();
        cfg.scripts.push(meta.clone());
        cfg.active_script_id = id.clone();
        Ok(())
    }) {
        Ok(c) => c,
        Err(e) => {
            let _ = fs::remove_file(&dest);
            return Err(e);
        }
    };
    Ok((meta, prev_active, cfg))
}

async fn import_and_activate(
    app: &AppHandle,
    raw_script: String,
    fallback_name: &str,
    source_url: String,
) -> Result<Value, String> {
    let _op_guard = LX_OPS_LOCK.lock().await;
    let save_app = app.clone();
    let fallback_name = fallback_name.to_owned();
    let (meta, prev_active, cfg) = tokio::task::spawn_blocking(move || {
        save_imported_script(&save_app, raw_script, &fallback_name, source_url)
    })
    .await
    .map_err(|err| err.to_string())??;

    if cfg.enabled {
        if let Err(err) = activate_script_internal(app, &meta.id).await {
            if !prev_active.is_empty() && prev_active != meta.id {
                restore_script_selection(app, meta.id.clone(), prev_active.clone()).await;
                let _ = activate_script_internal(app, &prev_active).await;
            }
            return Ok(json!({
                "imported": meta,
                "error": err,
                "state": build_state_payload(app),
            }));
        }
    }

    Ok(json!({
        "imported": meta,
        "state": build_state_payload(app),
    }))
}

fn build_state_payload(app: &AppHandle) -> Value {
    let cfg = load_config(app);
    let status = current_runtime_status();
    let logs: Vec<LxLogEntry> = SCRIPT_LOGS.lock().unwrap().iter().cloned().collect();
    json!({
        "config": cfg,
        "runtime": status,
        "logs": logs,
    })
}

// =========================================================================
// Tauri Commands
// =========================================================================

#[tauri::command]
pub async fn lx_get_state(app: AppHandle) -> Result<Value, String> {
    Ok(build_state_payload(&app))
}

#[tauri::command]
pub async fn lx_import_file(app: AppHandle) -> Result<Value, String> {
    let (tx, rx) = oneshot::channel();
    app.dialog()
        .file()
        .set_title("选择 LX 自定义音源脚本（.js）")
        .add_filter("JavaScript 音源脚本", &["js"])
        .pick_file(move |file| {
            let path = file.and_then(|f| f.into_path().ok());
            let _ = tx.send(path);
        });

    let Some(path) = rx.await.ok().flatten() else {
        return Ok(Value::Null);
    };

    let raw_script = tokio::fs::read_to_string(&path)
        .await
        .map_err(|e| format!("读取脚本失败: {e}"))?;
    let fallback_name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("导入音源")
        .to_string();

    import_and_activate(&app, raw_script, &fallback_name, String::new()).await
}

#[tauri::command]
pub async fn lx_import_url(app: AppHandle, url: String) -> Result<Value, String> {
    let trimmed = url.trim().to_string();
    let parsed = net_guard::validate_public_url(&trimmed)?;
    let spec = SafeRequestSpec::short(
        parsed.to_string(),
        Duration::from_secs(20),
        current_proxy_uri(&app),
    );
    let (mut resp, final_url) = net_guard::execute_safe_request(spec).await?;
    if !resp.status().is_success() {
        return Err(format!("下载脚本失败：HTTP {}", resp.status().as_u16()));
    }
    if let Some(len) = resp.content_length() {
        if len > MAX_SCRIPT_BYTES as u64 {
            return Err("远程脚本体积超出 2MB 安全限制".to_string());
        }
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = resp
        .chunk()
        .await
        .map_err(|e| format!("读取远程脚本失败: {e}"))?
    {
        if bytes.len().saturating_add(chunk.len()) > MAX_SCRIPT_BYTES {
            return Err("远程脚本体积超出 2MB 安全限制".to_string());
        }
        bytes.extend_from_slice(&chunk);
    }
    let raw_script =
        String::from_utf8(bytes).map_err(|_| "远程脚本不是有效的 UTF-8 文本".to_string())?;
    let fallback_name = final_url
        .path_segments()
        .and_then(|mut s| s.next_back())
        .unwrap_or("在线音源")
        .trim_end_matches(".js")
        .to_string();

    import_and_activate(&app, raw_script, &fallback_name, trimmed).await
}

#[tauri::command]
pub async fn lx_import_text(
    app: AppHandle,
    content: String,
    file_name: Option<String>,
) -> Result<Value, String> {
    let fallback = file_name
        .as_deref()
        .unwrap_or("粘贴导入音源")
        .trim_end_matches(".js")
        .to_string();
    import_and_activate(&app, content, &fallback, String::new()).await
}

#[tauri::command]
pub async fn lx_select_script(app: AppHandle, script_id: String) -> Result<Value, String> {
    let _op_guard = LX_OPS_LOCK.lock().await;
    let save_app = app.clone();
    let selected = script_id.clone();
    let (prev, cfg) = tokio::task::spawn_blocking(move || {
        let mut prev = String::new();
        let cfg = update_config_atomic(&save_app, |c| {
            if !c.scripts.iter().any(|s| s.id == selected) {
                return Err("脚本不存在".to_string());
            }
            prev = std::mem::replace(&mut c.active_script_id, selected);
            Ok(())
        })?;
        Ok::<_, String>((prev, cfg))
    })
    .await
    .map_err(|err| err.to_string())??;

    if cfg.enabled {
        if let Err(err) = activate_script_internal(&app, &script_id).await {
            if !prev.is_empty() && prev != script_id {
                restore_script_selection(&app, script_id.clone(), prev.clone()).await;
                let _ = activate_script_internal(&app, &prev).await;
            }
            return Err(err);
        }
    }
    Ok(build_state_payload(&app))
}

#[tauri::command]
pub async fn lx_set_enabled(app: AppHandle, enabled: bool) -> Result<Value, String> {
    let _op_guard = LX_OPS_LOCK.lock().await;
    let save_app = app.clone();
    let cfg = tokio::task::spawn_blocking(move || {
        update_config_atomic(&save_app, |c| {
            c.enabled = enabled;
            Ok(())
        })
    })
    .await
    .map_err(|err| err.to_string())??;

    if !enabled {
        unload_runtime().await;
    } else if !cfg.active_script_id.is_empty() {
        let _ = activate_script_internal(&app, &cfg.active_script_id).await;
    }
    Ok(build_state_payload(&app))
}

#[tauri::command]
pub async fn lx_reload_active(app: AppHandle) -> Result<Value, String> {
    let _op_guard = LX_OPS_LOCK.lock().await;
    let cfg = load_config(&app);
    if !cfg.enabled || cfg.active_script_id.is_empty() {
        unload_runtime().await;
        return Ok(build_state_payload(&app));
    }
    activate_script_internal(&app, &cfg.active_script_id).await?;
    Ok(build_state_payload(&app))
}

#[tauri::command]
pub async fn lx_delete_script(app: AppHandle, script_id: String) -> Result<Value, String> {
    let _op_guard = LX_OPS_LOCK.lock().await;
    let save_app = app.clone();
    let (was_active, cfg) = tokio::task::spawn_blocking(move || {
        let mut removed_file = None;
        let mut was_active = false;
        let cfg = update_config_atomic(&save_app, |c| {
            if let Some(idx) = c.scripts.iter().position(|s| s.id == script_id) {
                let removed = c.scripts.remove(idx);
                removed_file = Some(removed.file_name);
                was_active = c.active_script_id == script_id;
                if was_active {
                    c.active_script_id =
                        c.scripts.first().map(|s| s.id.clone()).unwrap_or_default();
                }
            }
            Ok(())
        })?;
        if let Some(file_name) = removed_file {
            let _ = fs::remove_file(scripts_dir(&save_app).join(file_name));
        }
        Ok::<_, String>((was_active, cfg))
    })
    .await
    .map_err(|err| err.to_string())??;

    if was_active {
        if cfg.enabled && !cfg.active_script_id.is_empty() {
            let _ = activate_script_internal(&app, &cfg.active_script_id).await;
        } else {
            unload_runtime().await;
        }
    }
    Ok(build_state_payload(&app))
}

#[tauri::command]
pub async fn lx_clear_logs(app: AppHandle) -> Result<Value, String> {
    SCRIPT_LOGS.lock().unwrap().clear();
    Ok(build_state_payload(&app))
}

#[tauri::command]
pub async fn lx_resolve_music_url(
    app: AppHandle,
    track: Value,
    target_level: Option<String>,
    prefetch: Option<bool>,
) -> Result<Value, String> {
    let prio = if prefetch.unwrap_or(false) {
        RequestPriority::Background
    } else {
        RequestPriority::Playback
    };
    let level = target_level.unwrap_or_else(|| "auto".to_string());
    match resolve_wy_music_url(&app, &track, &level, prio).await {
        Ok(res) => Ok(serde_json::to_value(res).unwrap_or(Value::Null)),
        Err(e) => {
            push_log("warn", &format!("播放兜底解析失败: {e}"));
            Ok(Value::Null)
        }
    }
}

#[tauri::command]
pub async fn lx_test_resolve(
    app: AppHandle,
    song_id: String,
    quality: Option<String>,
) -> Result<Value, String> {
    let trimmed = song_id.trim();
    if trimmed.is_empty() {
        return Err("请输入测试歌曲 ID".to_string());
    }
    let track = json!({
        "id": trimmed,
        "name": format!("测试曲目 #{trimmed}"),
        "ar": [{ "id": 0, "name": "Test" }],
        "al": { "id": 0, "name": "Test" },
        "dt": 240000,
    });
    let res = resolve_wy_music_url(
        &app,
        &track,
        quality.as_deref().unwrap_or("exhigh"),
        RequestPriority::Playback,
    )
    .await?;
    Ok(serde_json::to_value(res).unwrap_or(Value::Null))
}

// =========================================================================
// 单元测试：协议兼容、加解密/zlib、QuickJS 执行与死循环强杀
// =========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    static WORKER_TEST_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));

    #[test]
    fn parses_script_header_metadata() {
        let script = r#"
/**
 * @name 测试聚合源
 * @description 仅用于单元测试
 * @version 2.3.1
 * @author Tester
 * @homepage https://example.com
 */
const { EVENT_NAMES } = globalThis.lx;
"#;
        let (name, desc, ver, author, home) = parse_script_header(script, "fallback");
        assert_eq!(name, "测试聚合源");
        assert_eq!(desc, "仅用于单元测试");
        assert_eq!(ver, "2.3.1");
        assert_eq!(author, "Tester");
        assert_eq!(home, "https://example.com");

        let v_prefixed = "/*\n * @name 星海\n * @version v3.2.23\n */";
        let (_, _, ver2, _, _) = parse_script_header(v_prefixed, "fallback");
        assert_eq!(ver2, "3.2.23");
    }

    #[test]
    fn crypto_md5_aes_and_zlib_roundtrip() {
        assert_eq!(
            crypto_md5("hello"),
            "5d41402abc4b2a76b9719d911017c592"
        );
        let key = b"0123456789abcdef";
        let iv = b"abcdef0123456789";
        let enc_cbc = crypto_aes_encrypt(b"yesplaymusic", "aes-128-cbc", key, iv).unwrap();
        assert_eq!(enc_cbc.len(), 16);
        let enc_ecb = crypto_aes_encrypt(b"yesplaymusic", "aes-128-ecb", key, b"").unwrap();
        assert_eq!(enc_ecb.len(), 16);
        assert_ne!(enc_cbc, enc_ecb);

        let compressed = zlib_deflate(b"lx custom source test payload 12345").unwrap();
        let restored = zlib_inflate_limited(&compressed).unwrap();
        assert_eq!(restored, b"lx custom source test payload 12345");
    }

    #[test]
    fn rsa_no_padding_left_zero_padded_encrypt() {
        use rsa::pkcs8::EncodePublicKey;
        use rsa::traits::PrivateKeyParts;
        let mut rng = rand::rngs::OsRng;
        let priv_key = rsa::RsaPrivateKey::new(&mut rng, 1024).unwrap();
        let pub_key = RsaPublicKey::from(&priv_key);
        let pem = pub_key.to_public_key_pem(rsa::pkcs8::LineEnding::LF).unwrap();

        let msg = b"1234567890abcdef";
        let cipher = crypto_rsa_encrypt(msg, &pem).unwrap();
        assert_eq!(cipher.len(), 128);

        // 用私钥原始模幂验算解密结果与左补零明文一致
        let c = rsa::BigUint::from_bytes_be(&cipher);
        let d = priv_key.d();
        let m = c.modpow(d, priv_key.n());
        assert_eq!(m.to_bytes_be(), msg);
    }

    #[test]
    fn maps_quality_levels_with_downgrade() {
        let supported = vec!["128k".into(), "320k".into(), "flac".into()];
        assert_eq!(
            map_level_to_lx_qualities("hires", &supported),
            vec!["flac", "320k", "128k"]
        );
        assert_eq!(
            map_level_to_lx_qualities("higher", &supported),
            vec!["320k", "128k"]
        );
        assert_eq!(
            map_level_to_lx_qualities("standard", &supported),
            vec!["128k"]
        );
    }

    #[test]
    fn quickjs_executes_lx_v2_script_and_resolves_music_url() {
        let _guard = WORKER_TEST_LOCK.lock().unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let worker = ensure_worker();
            let script = r#"
/**
 * @name MockLX
 * @version 1.2.0
 */
const { EVENT_NAMES, on, send, utils } = globalThis.lx;
const hash = utils.crypto.md5('abc');
const buf = utils.buffer.from('hi', 'utf8');
const hex = utils.buffer.bufToString(buf, 'hex');

on(EVENT_NAMES.request, async ({ source, action, info }) => {
  if (source === 'wy' && action === 'musicUrl') {
    const z = await utils.zlib.deflate(utils.buffer.from('ok'));
    const u = await utils.zlib.inflate(z);
    return `https://cdn.example.com/${info.musicInfo.songmid}/${info.type}/${hash}/${hex}/${u.toString('utf8')}.flac`;
  }
  throw new Error('unsupported');
});

send(EVENT_NAMES.inited, {
  status: true,
  sources: {
    wy: {
      name: '网易云',
      type: 'music',
      actions: ['musicUrl'],
      qualitys: ['128k', '320k', 'flac', 'flac24bit'],
    }
  }
});
"#;
            let meta = LxSourceMeta {
                id: "test_1".into(),
                name: "MockLX".into(),
                description: String::new(),
                version: "1.2.0".into(),
                author: String::new(),
                homepage: String::new(),
                source_url: String::new(),
                added_at: 0,
                file_name: "test_1.js".into(),
            };
            let gen = NEXT_GENERATION.fetch_add(1, Ordering::AcqRel);
            let (tx, rx) = oneshot::channel();
            worker
                .high_tx
                .send(WorkerCommand::Load {
                    generation: gen,
                    meta,
                    raw_script: script.to_string(),
                    proxy_uri: None,
                    reply: tx,
                })
                .await
                .unwrap();
            let status = rx.await.unwrap().expect("script should init");
            assert_eq!(status.status, "ready");
            assert!(status.sources.contains_key("wy"));

            let music_info = build_wy_music_info(&json!({
                "id": 186016,
                "name": "晴天",
                "ar": [{ "name": "周杰伦" }],
                "al": { "id": 18905, "name": "叶惠美" },
                "dt": 269000
            }))
            .unwrap();

            let (rtx, rrx) = oneshot::channel();
            worker
                .high_tx
                .send(WorkerCommand::ResolveMusicUrl {
                    call_id: NEXT_CALL_ID.fetch_add(1, Ordering::Relaxed),
                    expected_generation: gen,
                    source: "wy".into(),
                    quality: "flac".into(),
                    music_info,
                    priority: RequestPriority::Playback,
                    reply: rtx,
                })
                .await
                .unwrap();
            let resolved = rrx.await.unwrap().expect("resolve should succeed");
            assert_eq!(
                resolved.url,
                "https://cdn.example.com/186016/flac/900150983cd24fb0d6963f7d28e17f72/6869/ok.flac"
            );
            assert_eq!(resolved.script_id, "test_1");

            // 清理沙箱
            let (utx, urx) = oneshot::channel();
            worker
                .high_tx
                .send(WorkerCommand::Unload {
                    expected_generation: Some(gen),
                    reply: utx,
                })
                .await
                .unwrap();
            urx.await.unwrap();
        });
    }

    #[test]
    fn quickjs_interrupts_infinite_loop() {
        let _guard = WORKER_TEST_LOCK.lock().unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let worker = ensure_worker();
            let meta = LxSourceMeta {
                id: "loop_1".into(),
                name: "InfiniteLoop".into(),
                description: String::new(),
                version: "1.0.0".into(),
                author: String::new(),
                homepage: String::new(),
                source_url: String::new(),
                added_at: 0,
                file_name: "loop_1.js".into(),
            };
            let gen = NEXT_GENERATION.fetch_add(1, Ordering::AcqRel);
            let (tx, rx) = oneshot::channel();
            worker
                .high_tx
                .send(WorkerCommand::Load {
                    generation: gen,
                    meta,
                    raw_script: "while(true) {}".to_string(),
                    proxy_uri: None,
                    reply: tx,
                })
                .await
                .unwrap();
            let res = rx.await.unwrap();
            assert!(res.is_err(), "死循环脚本应被 QuickJS 中断处理器强杀");
        });
    }
}
