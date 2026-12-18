//! 播放命令信封规范化、跨语言摘要与有界结果存储。
//!
//! 约束与 `contracts/playback/command.v1.json` 保持一致：
//! - 以 `(sessionId, clientId, commandId)` 标识单次逻辑命令，按档案目录 `playback/<scope>/command-results.json` 隔离；
//! - `accepted` 在途记录仅保留在进程内存中（供同进程跨窗口查询），崩溃或重启后不伪报在途；
//! - 终态（`completed` / `failed`）记录受容量上限、重试窗口 TTL 与磁盘字节上限约束，通过 `atomic_write_bytes` 原子落盘；
//! - 遇到更高版本的存档文件时进入只读降级，不覆盖且不阻断播放启动。

use crate::settings::atomic_write_bytes;
use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Number, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const PROTOCOL_VERSION: u32 = 1;
pub const STORAGE_SCHEMA_VERSION: u32 = 1;
pub const STORAGE_FILE_NAME: &str = "command-results.json";
pub const DEFAULT_MAX_RESULTS: usize = 128;
pub const DEFAULT_MAX_IN_FLIGHT: usize = 128;
pub const DEFAULT_RETRY_WINDOW_MS: u64 = 60_000;
pub const MAX_ID_LEN: usize = 128;
pub const MAX_TYPE_LEN: usize = 64;
pub const MAX_ERROR_LEN: usize = 64;
pub const MAX_PAYLOAD_DEPTH: usize = 16;
pub const MAX_PERSISTED_BYTES: usize = 128 * 1024;
pub const MAX_SAFE_INTEGER: u64 = (1u64 << 53) - 1;

const RESERVED_ENVELOPE_KEYS: &[&str] = &[
    "protocolVersion",
    "sessionId",
    "clientId",
    "commandId",
    "type",
    "payload",
    "revision",
    "expectedRevision",
    "expectedQueueRevision",
    "expectedEntryId",
    "expectedPlayId",
];

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(MAX_SAFE_INTEGER))
        .unwrap_or(0)
        .min(MAX_SAFE_INTEGER)
}

pub fn parse_safe_u64(value: &Value) -> Option<u64> {
    let Value::Number(num) = value else {
        return None;
    };
    if let Some(u) = num.as_u64() {
        return (u <= MAX_SAFE_INTEGER).then_some(u);
    }
    if let Some(i) = num.as_i64() {
        return (i >= 0 && (i as u64) <= MAX_SAFE_INTEGER).then_some(i as u64);
    }
    if let Some(f) = num.as_f64() {
        if f.is_finite() && f >= 0.0 && f.fract() == 0.0 && f <= MAX_SAFE_INTEGER as f64 {
            return Some(if f == 0.0 { 0 } else { f as u64 });
        }
    }
    None
}

pub fn parse_protocol_version(value: Option<&Value>, allow_implicit: bool) -> Result<u32, String> {
    match value {
        None if allow_implicit => Ok(PROTOCOL_VERSION),
        Some(raw) => {
            let Some(num) = parse_safe_u64(raw).and_then(|v| u32::try_from(v).ok()) else {
                return Err("INCOMPATIBLE_VERSION".into());
            };
            if num == PROTOCOL_VERSION {
                Ok(num)
            } else {
                Err("INCOMPATIBLE_VERSION".into())
            }
        }
        None => Err("INCOMPATIBLE_VERSION".into()),
    }
}

pub fn valid_id_with_limit(value: &str, max_len: usize) -> bool {
    !value.is_empty()
        && value.trim() == value
        && !value.chars().any(char::is_control)
        && value.encode_utf16().count() <= max_len
}

pub fn valid_id(value: &str) -> bool {
    valid_id_with_limit(value, MAX_ID_LEN)
}

pub fn valid_command_type(value: &str) -> bool {
    valid_id_with_limit(value, MAX_TYPE_LEN)
}

pub fn normalize_error_code(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "UNKNOWN".into();
    }
    let mut out = String::new();
    let mut utf16_len = 0usize;
    for ch in trimmed.chars() {
        if ch.is_control() {
            continue;
        }
        let next = utf16_len + ch.len_utf16();
        if next > MAX_ERROR_LEN {
            break;
        }
        out.push(ch);
        utf16_len = next;
    }
    if out.is_empty() {
        "UNKNOWN".into()
    } else {
        out
    }
}

pub fn valid_fingerprint(value: &str) -> bool {
    if let Some(hex_part) = value.strip_prefix("md5:") {
        hex_part.len() == 32
            && hex_part
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    } else if let Some(hex_part) = value.strip_prefix("sha256:") {
        hex_part.len() == 64
            && hex_part
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    } else {
        false
    }
}

fn canonicalize_into(value: &Value, depth: usize, out: &mut String) -> Result<(), String> {
    match value {
        Value::Null => {
            out.push_str("null");
            Ok(())
        }
        Value::Bool(flag) => {
            out.push_str(if *flag { "true" } else { "false" });
            Ok(())
        }
        Value::Number(num) => {
            if let Some(i) = num.as_i64() {
                out.push_str(&i.to_string());
                Ok(())
            } else if let Some(u) = num.as_u64() {
                out.push_str(&u.to_string());
                Ok(())
            } else if let Some(f) = num.as_f64() {
                if !f.is_finite() {
                    return Err("INVALID_ARGUMENT".into());
                }
                if f == 0.0 {
                    out.push('0');
                } else if f.fract() == 0.0 && f.abs() <= MAX_SAFE_INTEGER as f64 {
                    out.push_str(&(f as i64).to_string());
                } else {
                    let encoded =
                        serde_json::to_string(&f).map_err(|_| "INVALID_ARGUMENT".to_string())?;
                    out.push_str(&encoded);
                }
                Ok(())
            } else {
                Err("INVALID_ARGUMENT".into())
            }
        }
        Value::String(text) => {
            let encoded =
                serde_json::to_string(text).map_err(|_| "INVALID_ARGUMENT".to_string())?;
            out.push_str(&encoded);
            Ok(())
        }
        Value::Array(items) => {
            if depth >= MAX_PAYLOAD_DEPTH {
                return Err("INVALID_ARGUMENT".into());
            }
            out.push('[');
            for (idx, item) in items.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                canonicalize_into(item, depth + 1, out)?;
            }
            out.push(']');
            Ok(())
        }
        Value::Object(map) => {
            if depth >= MAX_PAYLOAD_DEPTH {
                return Err("INVALID_ARGUMENT".into());
            }
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort_by(|left, right| left.encode_utf16().cmp(right.encode_utf16()));
            out.push('{');
            for (idx, key) in keys.into_iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                let encoded_key =
                    serde_json::to_string(key).map_err(|_| "INVALID_ARGUMENT".to_string())?;
                out.push_str(&encoded_key);
                out.push(':');
                canonicalize_into(&map[key], depth + 1, out)?;
            }
            out.push('}');
            Ok(())
        }
    }
}

pub fn canonicalize_json(value: &Value) -> Result<String, String> {
    let mut out = String::new();
    canonicalize_into(value, 0, &mut out)?;
    Ok(out)
}

pub fn fingerprint_value(value: &Value) -> Result<String, String> {
    let canonical = canonicalize_json(value)?;
    Ok(format!(
        "md5:{}",
        hex::encode(Md5::digest(canonical.as_bytes()))
    ))
}

#[derive(Debug, Clone, PartialEq)]
pub struct NormalizedEnvelope {
    pub protocol_version: u32,
    pub session_id: String,
    pub client_id: String,
    pub command_id: String,
    pub command_type: String,
    pub value: Value,
    pub fingerprint: String,
}

impl NormalizedEnvelope {
    pub fn from_value(
        raw: &Value,
        expected_session_id: Option<&str>,
        allow_implicit_version: bool,
    ) -> Result<Self, String> {
        let Some(obj) = raw.as_object() else {
            return Err("INVALID_ARGUMENT".into());
        };
        let protocol_version =
            parse_protocol_version(obj.get("protocolVersion"), allow_implicit_version)?;
        let session_id = obj
            .get("sessionId")
            .and_then(Value::as_str)
            .filter(|v| valid_id(v))
            .ok_or_else(|| "INVALID_ARGUMENT".to_string())?
            .to_owned();
        if expected_session_id.is_some_and(|expected| expected != session_id) {
            return Err("STALE_SESSION".into());
        }
        let client_id = obj
            .get("clientId")
            .and_then(Value::as_str)
            .filter(|v| valid_id(v))
            .ok_or_else(|| "INVALID_ARGUMENT".to_string())?
            .to_owned();
        let command_id = obj
            .get("commandId")
            .and_then(Value::as_str)
            .filter(|v| valid_id(v))
            .ok_or_else(|| "INVALID_ARGUMENT".to_string())?
            .to_owned();
        let command_type = obj
            .get("type")
            .and_then(Value::as_str)
            .filter(|v| valid_command_type(v))
            .ok_or_else(|| "INVALID_ARGUMENT".to_string())?
            .to_owned();
        let Some(payload) = obj.get("payload").filter(|v| v.is_object()) else {
            return Err("INVALID_ARGUMENT".into());
        };

        let mut normalized = Map::new();
        normalized.insert(
            "protocolVersion".into(),
            Value::Number(Number::from(protocol_version)),
        );
        normalized.insert("sessionId".into(), Value::String(session_id.clone()));
        normalized.insert("clientId".into(), Value::String(client_id.clone()));
        normalized.insert("commandId".into(), Value::String(command_id.clone()));
        normalized.insert("type".into(), Value::String(command_type.clone()));
        normalized.insert("payload".into(), payload.clone());

        for field in ["revision", "expectedRevision", "expectedQueueRevision"] {
            if let Some(raw_rev) = obj.get(field) {
                let rev = parse_safe_u64(raw_rev).ok_or_else(|| "INVALID_ARGUMENT".to_string())?;
                normalized.insert(field.into(), Value::Number(Number::from(rev)));
            }
        }
        for field in ["expectedEntryId", "expectedPlayId"] {
            if let Some(raw_guard) = obj.get(field) {
                match raw_guard {
                    Value::Null => {
                        normalized.insert(field.into(), Value::Null);
                    }
                    Value::String(s) if valid_id(s) => {
                        normalized.insert(field.into(), Value::String(s.clone()));
                    }
                    _ => return Err("INVALID_ARGUMENT".into()),
                }
            }
        }
        for (key, value) in obj {
            if !RESERVED_ENVELOPE_KEYS.contains(&key.as_str()) {
                normalized.insert(key.clone(), value.clone());
            }
        }

        let value = Value::Object(normalized);
        let fingerprint = fingerprint_value(&value)?;
        Ok(Self {
            protocol_version,
            session_id,
            client_id,
            command_id,
            command_type,
            value,
            fingerprint,
        })
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum CommandStatus {
    Accepted,
    Completed,
    Failed,
}

impl CommandStatus {
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed)
    }

    fn from_str(raw: &str) -> Option<Self> {
        match raw {
            "accepted" => Some(Self::Accepted),
            "completed" => Some(Self::Completed),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CommandResult {
    pub protocol_version: u32,
    pub command_id: String,
    pub session_id: String,
    pub client_id: String,
    pub revision: u64,
    #[serde(default)]
    pub queue_revision: u64,
    pub status: CommandStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl CommandResult {
    pub fn from_value(raw: &Value, allow_implicit_version: bool) -> Result<Self, String> {
        let Some(obj) = raw.as_object() else {
            return Err("INVALID_ARGUMENT".into());
        };
        let protocol_version =
            parse_protocol_version(obj.get("protocolVersion"), allow_implicit_version)?;
        let session_id = obj
            .get("sessionId")
            .and_then(Value::as_str)
            .filter(|v| valid_id(v))
            .ok_or_else(|| "INVALID_ARGUMENT".to_string())?
            .to_owned();
        let client_id = obj
            .get("clientId")
            .and_then(Value::as_str)
            .filter(|v| valid_id(v))
            .ok_or_else(|| "INVALID_ARGUMENT".to_string())?
            .to_owned();
        let command_id = obj
            .get("commandId")
            .and_then(Value::as_str)
            .filter(|v| valid_id(v))
            .ok_or_else(|| "INVALID_ARGUMENT".to_string())?
            .to_owned();
        let revision = obj
            .get("revision")
            .and_then(parse_safe_u64)
            .ok_or_else(|| "INVALID_ARGUMENT".to_string())?;
        let queue_revision = match obj.get("queueRevision") {
            None => 0,
            Some(v) => parse_safe_u64(v).ok_or_else(|| "INVALID_ARGUMENT".to_string())?,
        };
        let status = obj
            .get("status")
            .and_then(Value::as_str)
            .and_then(CommandStatus::from_str)
            .ok_or_else(|| "INVALID_ARGUMENT".to_string())?;
        let error = match obj.get("error") {
            None | Some(Value::Null) => None,
            Some(Value::String(text)) if status == CommandStatus::Failed => {
                Some(normalize_error_code(text))
            }
            _ => return Err("INVALID_ARGUMENT".into()),
        };
        Ok(Self {
            protocol_version,
            command_id,
            session_id,
            client_id,
            revision,
            queue_revision,
            status,
            error,
        })
    }

    fn key(&self) -> CommandKey {
        (
            self.session_id.clone(),
            self.client_id.clone(),
            self.command_id.clone(),
        )
    }

    fn is_valid(&self) -> bool {
        self.protocol_version == PROTOCOL_VERSION
            && valid_id(&self.session_id)
            && valid_id(&self.client_id)
            && valid_id(&self.command_id)
            && self.revision <= MAX_SAFE_INTEGER
            && self.queue_revision <= MAX_SAFE_INTEGER
            && match &self.error {
                None => true,
                Some(err) => {
                    self.status == CommandStatus::Failed && valid_id_with_limit(err, MAX_ERROR_LEN)
                }
            }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct StoredCommandRecord {
    pub result: CommandResult,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,
    pub recorded_at_ms: u64,
    pub expires_at_ms: u64,
}

#[derive(Debug, Clone)]
pub struct RecordCommandRequest {
    pub protocol_version: u32,
    pub result: CommandResult,
    pub fingerprint: Option<String>,
    pub recorded_at_ms: Option<u64>,
    pub expires_at_ms: Option<u64>,
    pub token: Option<String>,
}

impl RecordCommandRequest {
    pub fn from_value(raw: &Value) -> Result<Self, String> {
        let Some(obj) = raw.as_object() else {
            return Err("INVALID_ARGUMENT".into());
        };
        let protocol_version = parse_protocol_version(obj.get("protocolVersion"), true)?;
        let result_raw = obj
            .get("result")
            .ok_or_else(|| "INVALID_ARGUMENT".to_string())?;
        let result = CommandResult::from_value(result_raw, true)?;
        let explicit_fp = match obj.get("fingerprint") {
            None | Some(Value::Null) => None,
            Some(Value::String(fp)) if valid_fingerprint(fp) => Some(fp.clone()),
            _ => return Err("INVALID_ARGUMENT".into()),
        };
        let envelope_fp = match obj.get("envelope") {
            None | Some(Value::Null) => None,
            Some(env_raw) => {
                let env = NormalizedEnvelope::from_value(env_raw, None, false)?;
                if env.protocol_version != result.protocol_version
                    || env.session_id != result.session_id
                    || env.client_id != result.client_id
                    || env.command_id != result.command_id
                {
                    return Err("INVALID_ARGUMENT".into());
                }
                Some(env.fingerprint)
            }
        };
        let fingerprint = match (explicit_fp, envelope_fp) {
            (Some(a), Some(b)) if a != b => return Err("INVALID_ARGUMENT".into()),
            (Some(a), _) => Some(a),
            (None, b) => b,
        };
        let recorded_at_ms = match obj.get("recordedAtMs") {
            None | Some(Value::Null) => None,
            Some(v) => Some(parse_safe_u64(v).ok_or_else(|| "INVALID_ARGUMENT".to_string())?),
        };
        let expires_at_ms = match obj.get("expiresAtMs") {
            None | Some(Value::Null) => None,
            Some(v) => Some(parse_safe_u64(v).ok_or_else(|| "INVALID_ARGUMENT".to_string())?),
        };
        let token = parse_optional_token(obj.get("token"))?;
        Ok(Self {
            protocol_version,
            result,
            fingerprint,
            recorded_at_ms,
            expires_at_ms,
            token,
        })
    }
}

#[derive(Debug, Clone)]
pub struct QueryCommandRequest {
    pub session_id: String,
    pub client_id: String,
    pub command_id: String,
    pub include_record: bool,
    pub token: Option<String>,
}

impl QueryCommandRequest {
    pub fn from_value(raw: &Value) -> Result<Self, String> {
        let Some(obj) = raw.as_object() else {
            return Err("INVALID_ARGUMENT".into());
        };
        parse_protocol_version(obj.get("protocolVersion"), true)?;
        let session_id = obj
            .get("sessionId")
            .and_then(Value::as_str)
            .filter(|v| valid_id(v))
            .ok_or_else(|| "INVALID_ARGUMENT".to_string())?
            .to_owned();
        let client_id = obj
            .get("clientId")
            .and_then(Value::as_str)
            .filter(|v| valid_id(v))
            .ok_or_else(|| "INVALID_ARGUMENT".to_string())?
            .to_owned();
        let command_id = obj
            .get("commandId")
            .and_then(Value::as_str)
            .filter(|v| valid_id(v))
            .ok_or_else(|| "INVALID_ARGUMENT".to_string())?
            .to_owned();
        let include_record = match obj.get("includeRecord") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(flag)) => *flag,
            _ => return Err("INVALID_ARGUMENT".into()),
        };
        let token = parse_optional_token(obj.get("token"))?;
        Ok(Self {
            session_id,
            client_id,
            command_id,
            include_record,
            token,
        })
    }
}

#[derive(Debug, Clone, Default)]
pub struct ListCommandsRequest {
    pub session_id: Option<String>,
    pub client_id: Option<String>,
    pub limit: Option<usize>,
    pub include_records: bool,
    pub token: Option<String>,
}

impl ListCommandsRequest {
    pub fn from_opt_value(raw: Option<&Value>) -> Result<Self, String> {
        let Some(value) = raw.filter(|v| !v.is_null()) else {
            return Ok(Self::default());
        };
        let Some(obj) = value.as_object() else {
            return Err("INVALID_ARGUMENT".into());
        };
        parse_protocol_version(obj.get("protocolVersion"), true)?;
        let session_id = match obj.get("sessionId") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) if valid_id(s) => Some(s.clone()),
            _ => return Err("INVALID_ARGUMENT".into()),
        };
        let client_id = match obj.get("clientId") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) if valid_id(s) => Some(s.clone()),
            _ => return Err("INVALID_ARGUMENT".into()),
        };
        let limit = match obj.get("limit") {
            None | Some(Value::Null) => None,
            Some(v) => Some(
                parse_safe_u64(v)
                    .and_then(|n| usize::try_from(n).ok())
                    .ok_or_else(|| "INVALID_ARGUMENT".to_string())?,
            ),
        };
        let include_records = match obj.get("includeRecords") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(flag)) => *flag,
            _ => return Err("INVALID_ARGUMENT".into()),
        };
        let token = parse_optional_token(obj.get("token"))?;
        Ok(Self {
            session_id,
            client_id,
            limit,
            include_records,
            token,
        })
    }
}

#[derive(Debug, Clone, Default)]
pub struct ClearCommandsRequest {
    pub session_id: Option<String>,
    pub token: Option<String>,
}

impl ClearCommandsRequest {
    pub fn from_opt_value(raw: Option<&Value>) -> Result<Self, String> {
        let Some(value) = raw.filter(|v| !v.is_null()) else {
            return Ok(Self::default());
        };
        let Some(obj) = value.as_object() else {
            return Err("INVALID_ARGUMENT".into());
        };
        parse_protocol_version(obj.get("protocolVersion"), true)?;
        let session_id = match obj.get("sessionId") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) if valid_id(s) => Some(s.clone()),
            _ => return Err("INVALID_ARGUMENT".into()),
        };
        let token = parse_optional_token(obj.get("token"))?;
        Ok(Self { session_id, token })
    }
}

fn parse_optional_token(raw: Option<&Value>) -> Result<Option<String>, String> {
    match raw {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if !s.is_empty() => Ok(Some(s.clone())),
        _ => Err("STALE_SESSION".into()),
    }
}

type CommandKey = (String, String, String);

struct Entry {
    order: u64,
    record: StoredCommandRecord,
}

#[derive(Deserialize)]
struct PersistedStore {
    version: u32,
    scope: String,
    records: Vec<StoredCommandRecord>,
}

pub struct CommandResultStore {
    scope: Option<String>,
    path: Option<PathBuf>,
    read_only: bool,
    max_results: usize,
    max_in_flight: usize,
    retry_window_ms: u64,
    max_persisted_bytes: usize,
    next_order: u64,
    dirty: bool,
    entries: HashMap<CommandKey, Entry>,
}

impl Default for CommandResultStore {
    fn default() -> Self {
        Self::in_memory()
    }
}

impl CommandResultStore {
    pub fn in_memory() -> Self {
        Self {
            scope: None,
            path: None,
            read_only: false,
            max_results: DEFAULT_MAX_RESULTS,
            max_in_flight: DEFAULT_MAX_IN_FLIGHT,
            retry_window_ms: DEFAULT_RETRY_WINDOW_MS,
            max_persisted_bytes: MAX_PERSISTED_BYTES,
            next_order: 0,
            dirty: false,
            entries: HashMap::new(),
        }
    }

    pub fn load_or_empty(root: &Path, scope: &str, current_ms: u64) -> Self {
        Self::open_with_limits(
            root,
            scope,
            current_ms,
            DEFAULT_MAX_RESULTS,
            DEFAULT_MAX_IN_FLIGHT,
            DEFAULT_RETRY_WINDOW_MS,
            MAX_PERSISTED_BYTES,
        )
    }

    pub fn open_with_limits(
        root: &Path,
        scope: &str,
        current_ms: u64,
        max_results: usize,
        max_in_flight: usize,
        retry_window_ms: u64,
        max_persisted_bytes: usize,
    ) -> Self {
        let path = root.join(scope).join(STORAGE_FILE_NAME);
        let mut store = Self {
            scope: Some(scope.to_owned()),
            path: Some(path.clone()),
            read_only: false,
            max_results,
            max_in_flight,
            retry_window_ms,
            max_persisted_bytes,
            next_order: 0,
            dirty: false,
            entries: HashMap::new(),
        };
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(_) => return store,
        };
        let persisted = match serde_json::from_slice::<PersistedStore>(&bytes) {
            Ok(persisted) => persisted,
            Err(_) => {
                #[derive(Deserialize)]
                struct Header {
                    version: u32,
                }
                if serde_json::from_slice::<Header>(&bytes)
                    .is_ok_and(|h| h.version > STORAGE_SCHEMA_VERSION)
                {
                    store.read_only = true;
                    store.path = None;
                }
                return store;
            }
        };
        if persisted.version > STORAGE_SCHEMA_VERSION {
            store.read_only = true;
            store.path = None;
            return store;
        }
        if persisted.version != STORAGE_SCHEMA_VERSION || persisted.scope != scope {
            return store;
        }
        let now = current_ms.min(MAX_SAFE_INTEGER);
        for record in persisted.records {
            if !record.result.is_valid() || !record.result.status.is_terminal() {
                continue;
            }
            if record
                .fingerprint
                .as_deref()
                .is_some_and(|fp| !valid_fingerprint(fp))
            {
                continue;
            }
            if record.recorded_at_ms > MAX_SAFE_INTEGER || record.expires_at_ms > MAX_SAFE_INTEGER {
                continue;
            }
            let key = record.result.key();
            let order = store.next_order();
            store.entries.insert(key, Entry { order, record });
        }
        store.prune(now);
        store
    }

    pub fn scope(&self) -> Option<&str> {
        self.scope.as_deref()
    }

    #[cfg(test)]
    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    fn next_order(&mut self) -> u64 {
        self.next_order = self.next_order.saturating_add(1);
        self.next_order
    }

    pub fn prune(&mut self, current_ms: u64) {
        let now = current_ms.min(MAX_SAFE_INTEGER);
        let ttl = self.retry_window_ms;
        let mut changed = false;
        self.entries.retain(|_, entry| {
            if !entry.record.result.status.is_terminal() {
                return true;
            }
            if entry.record.expires_at_ms.saturating_sub(now) > ttl {
                entry.record.expires_at_ms = now.saturating_add(ttl).min(MAX_SAFE_INTEGER);
                changed = true;
            }
            changed |= entry.record.expires_at_ms <= now;
            entry.record.expires_at_ms > now
        });

        changed |= self.evict_excess(true, self.max_results);
        self.evict_excess(false, self.max_in_flight);
        self.dirty |= changed;
        if changed {
            let _ = self.flush();
        }
    }

    fn evict_excess(&mut self, terminal: bool, limit: usize) -> bool {
        if self.entries.len() <= limit {
            return false;
        }
        let mut items: Vec<(u64, CommandKey)> = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.record.result.status.is_terminal() == terminal)
            .map(|(key, entry)| (entry.order, key.clone()))
            .collect();
        if items.len() <= limit {
            return false;
        }
        items.sort_by_key(|(order, _)| *order);
        let remove_count = items.len() - limit;
        for (_, key) in items.into_iter().take(remove_count) {
            self.entries.remove(&key);
        }
        true
    }

    pub fn record(
        &mut self,
        req: &RecordCommandRequest,
        current_ms: u64,
    ) -> Result<CommandResult, String> {
        if req.protocol_version != PROTOCOL_VERSION
            || req.result.protocol_version != PROTOCOL_VERSION
        {
            return Err("INCOMPATIBLE_VERSION".into());
        }
        if !req.result.is_valid() {
            return Err("INVALID_ARGUMENT".into());
        }
        if req
            .fingerprint
            .as_deref()
            .is_some_and(|fp| !valid_fingerprint(fp))
        {
            return Err("INVALID_ARGUMENT".into());
        }
        let now = current_ms.min(MAX_SAFE_INTEGER);
        self.prune(now);

        let requested_ttl = match (req.recorded_at_ms, req.expires_at_ms) {
            (Some(rec), Some(exp)) => exp.saturating_sub(rec),
            _ => self.retry_window_ms,
        };
        let ttl = requested_ttl.min(self.retry_window_ms);
        let terminal = req.result.status.is_terminal();
        if terminal && ttl == 0 {
            return Ok(req.result.clone());
        }

        let record = StoredCommandRecord {
            result: req.result.clone(),
            fingerprint: req.fingerprint.clone(),
            recorded_at_ms: now,
            expires_at_ms: now.saturating_add(ttl).min(MAX_SAFE_INTEGER),
        };
        let key = record.result.key();
        if let Some(existing) = self.entries.get(&key) {
            if let (Some(old_fp), Some(new_fp)) =
                (&existing.record.fingerprint, &record.fingerprint)
            {
                if old_fp != new_fp {
                    return Err("COMMAND_CONFLICT".into());
                }
            }
            if existing.record.result.status.is_terminal() {
                let committed = existing.record.result.clone();
                self.flush()?;
                return Ok(committed);
            }
            if !terminal && record.result.revision < existing.record.result.revision {
                return Ok(existing.record.result.clone());
            }
        }

        let order = self.next_order();
        let committed = record.result.clone();
        self.entries.insert(key, Entry { order, record });
        self.evict_excess(
            terminal,
            if terminal {
                self.max_results
            } else {
                self.max_in_flight
            },
        );
        if terminal {
            self.dirty = true;
            self.flush()?;
        }
        Ok(committed)
    }

    pub fn query(
        &mut self,
        session_id: &str,
        client_id: &str,
        command_id: &str,
        current_ms: u64,
    ) -> Option<StoredCommandRecord> {
        if !valid_id(session_id) || !valid_id(client_id) || !valid_id(command_id) {
            return None;
        }
        self.prune(current_ms);
        self.entries
            .get(&(
                session_id.to_owned(),
                client_id.to_owned(),
                command_id.to_owned(),
            ))
            .map(|entry| entry.record.clone())
    }

    pub fn list(
        &mut self,
        session_id: Option<&str>,
        client_id: Option<&str>,
        limit: Option<usize>,
        current_ms: u64,
    ) -> Vec<StoredCommandRecord> {
        self.prune(current_ms);
        let cap = self.max_results.saturating_add(self.max_in_flight);
        let max = limit.map_or(cap, |n| n.min(cap));
        if max == 0 {
            return Vec::new();
        }
        let mut matched: Vec<(u64, &StoredCommandRecord)> = self
            .entries
            .values()
            .filter(|entry| {
                session_id.is_none_or(|sid| entry.record.result.session_id == sid)
                    && client_id.is_none_or(|cid| entry.record.result.client_id == cid)
            })
            .map(|entry| (entry.order, &entry.record))
            .collect();
        matched.sort_by_key(|(order, _)| *order);
        let start = matched.len().saturating_sub(max);
        matched
            .into_iter()
            .skip(start)
            .map(|(_, record)| record.clone())
            .collect()
    }

    pub fn clear(&mut self, session_id: Option<&str>) -> Result<usize, String> {
        let before = self.entries.len();
        self.entries.retain(|_, entry| {
            let remove = session_id.is_none_or(|sid| entry.record.result.session_id == sid);
            self.dirty |= remove && entry.record.result.status.is_terminal();
            !remove
        });
        let removed = before - self.entries.len();
        self.dirty |= session_id.is_none();
        self.flush()?;
        Ok(removed)
    }

    fn remove_file_if_present(&self) -> Result<(), String> {
        if self.read_only {
            return Ok(());
        }
        let Some(path) = &self.path else {
            return Ok(());
        };
        match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(format!("清理命令结果存档失败: {err}")),
        }
    }

    fn flush(&mut self) -> Result<(), String> {
        if self.dirty && !self.read_only {
            self.persist()?;
            self.dirty = false;
        }
        Ok(())
    }

    fn persist(&self) -> Result<(), String> {
        let (Some(path), Some(scope)) = (&self.path, &self.scope) else {
            return Ok(());
        };
        #[derive(Serialize)]
        struct Snapshot<'a> {
            version: u32,
            scope: &'a str,
            records: &'a [&'a StoredCommandRecord],
        }
        let mut terminal: Vec<_> = self
            .entries
            .values()
            .filter(|entry| entry.record.result.status.is_terminal())
            .collect();
        terminal.sort_unstable_by_key(|entry| entry.order);
        let records: Vec<_> = terminal.into_iter().map(|entry| &entry.record).collect();
        for start in 0..records.len() {
            let payload = Snapshot {
                version: STORAGE_SCHEMA_VERSION,
                scope,
                records: &records[start..],
            };
            let bytes = serde_json::to_vec(&payload).map_err(|e| e.to_string())?;
            if bytes.len() <= self.max_persisted_bytes {
                return atomic_write_bytes(path, &bytes);
            }
        }
        self.remove_file_if_present()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playback::checkpoint::Repository;
    use serde_json::json;

    fn temp_root() -> PathBuf {
        std::env::temp_dir().join(format!("ypm-cmd-{:016x}", rand::random::<u64>()))
    }

    fn make_record_req(
        session_id: &str,
        client_id: &str,
        command_id: &str,
        revision: u64,
        status: &str,
        error: Option<&str>,
        fingerprint: Option<&str>,
    ) -> RecordCommandRequest {
        let mut result = json!({
            "protocolVersion": 1,
            "sessionId": session_id,
            "clientId": client_id,
            "commandId": command_id,
            "revision": revision,
            "queueRevision": revision,
            "status": status,
        });
        if let Some(err) = error {
            result["error"] = Value::String(err.into());
        }
        let mut body = json!({ "result": result });
        if let Some(fp) = fingerprint {
            body["fingerprint"] = Value::String(fp.into());
        }
        RecordCommandRequest::from_value(&body).unwrap()
    }

    #[test]
    fn duplicate_terminal_and_clear_retry_failed_disk_writes() {
        let root = temp_root();
        let dir = root.join("guest");
        let path = dir.join(STORAGE_FILE_NAME);
        let mut store = CommandResultStore::load_or_empty(&root, "guest", 1000);
        let req = make_record_req("s", "main", "cmd", 3, "completed", None, None);
        // 用同名目录模拟文件暂时不可写，解除后重试同一回执。
        fs::create_dir_all(&path).unwrap();
        assert!(store.record(&req, 1000).is_err());
        fs::remove_dir(&path).unwrap();
        assert_eq!(store.record(&req, 1001).unwrap(), req.result);
        let mut restored = CommandResultStore::load_or_empty(&root, "guest", 1002);
        assert_eq!(
            restored
                .query("s", "main", "cmd", 1002)
                .unwrap()
                .recorded_at_ms,
            1000
        );
        let saved = dir.join("saved");
        fs::rename(&path, &saved).unwrap();
        fs::create_dir(&path).unwrap();
        assert!(restored.clear(Some("s")).is_err());
        fs::remove_dir(&path).unwrap();
        fs::rename(&saved, &path).unwrap();
        restored.clear(Some("s")).unwrap();
        assert!(!path.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn shared_command_contract_constants_and_fixtures_match_rust_rules() {
        let contract: Value =
            serde_json::from_str(include_str!("../../../contracts/playback/command.v1.json"))
                .unwrap();
        assert_eq!(contract["protocolVersion"], PROTOCOL_VERSION);
        assert_eq!(contract["storageSchemaVersion"], STORAGE_SCHEMA_VERSION);
        assert_eq!(contract["storageFileName"], STORAGE_FILE_NAME);
        assert_eq!(contract["limits"]["maxResults"], DEFAULT_MAX_RESULTS);
        assert_eq!(contract["limits"]["maxInFlight"], DEFAULT_MAX_IN_FLIGHT);
        assert_eq!(contract["limits"]["retryWindowMs"], DEFAULT_RETRY_WINDOW_MS);
        assert_eq!(contract["limits"]["maxIdLength"], MAX_ID_LEN);
        assert_eq!(contract["limits"]["maxTypeLength"], MAX_TYPE_LEN);
        assert_eq!(contract["limits"]["maxErrorLength"], MAX_ERROR_LEN);
        assert_eq!(contract["limits"]["maxPayloadDepth"], MAX_PAYLOAD_DEPTH);
        assert_eq!(contract["limits"]["maxPersistedBytes"], MAX_PERSISTED_BYTES);
        assert_eq!(contract["limits"]["maxSafeInteger"], MAX_SAFE_INTEGER);

        for pair in contract["fixtures"]["equivalentEnvelopes"]
            .as_array()
            .unwrap()
        {
            let left = NormalizedEnvelope::from_value(&pair["left"], None, false).unwrap();
            let right = NormalizedEnvelope::from_value(&pair["right"], None, false).unwrap();
            assert_eq!(left.fingerprint, right.fingerprint, "{}", pair["name"]);
            assert!(valid_fingerprint(&left.fingerprint));
            if let Some(expected) = pair.get("expectedFingerprint").and_then(Value::as_str) {
                assert_eq!(left.fingerprint, expected, "{}", pair["name"]);
            }
        }
        for bad in contract["fixtures"]["invalidEnvelopes"].as_array().unwrap() {
            let err = NormalizedEnvelope::from_value(&bad["envelope"], None, false).unwrap_err();
            assert_eq!(err, bad["error"].as_str().unwrap(), "{}", bad["name"]);
        }

        // 现有 v1 播放契约样本同样应通过信封规范化。
        let v1: Value =
            serde_json::from_str(include_str!("../../../contracts/playback/v1.json")).unwrap();
        for step in v1["steps"].as_array().unwrap() {
            let mut cmd = step["command"].clone();
            cmd["protocolVersion"] = v1["protocolVersion"].clone();
            cmd["clientId"] = v1["clientId"].clone();
            cmd["sessionId"] = Value::String("s-contract".into());
            let env = NormalizedEnvelope::from_value(&cmd, Some("s-contract"), false).unwrap();
            assert_eq!(env.protocol_version, 1);
        }
    }

    #[test]
    fn persists_only_terminal_records_and_enforces_idempotency_and_bounds() {
        let dir = temp_root();
        let fp_a = "md5:0123456789abcdef0123456789abcdef";
        let fp_b = "md5:fedcba9876543210fedcba9876543210";
        let mut store =
            CommandResultStore::open_with_limits(&dir, "account-7", 1_000, 2, 2, 5_000, 16_384);

        // 在途记录可查询，但重启后不从磁盘恢复。
        let accepted = store
            .record(
                &make_record_req("s-1", "main", "in-flight", 1, "accepted", None, Some(fp_a)),
                1_000,
            )
            .unwrap();
        assert_eq!(accepted.status, CommandStatus::Accepted);
        assert!(store.query("s-1", "main", "in-flight", 1_000).is_some());
        assert!(!dir.join("account-7").join(STORAGE_FILE_NAME).exists());

        // 同键异负载必须报 COMMAND_CONFLICT。
        assert_eq!(
            store
                .record(
                    &make_record_req("s-1", "main", "in-flight", 1, "completed", None, Some(fp_b)),
                    1_100,
                )
                .unwrap_err(),
            "COMMAND_CONFLICT"
        );

        // 终态提交后，迟到的 accepted 或二次 failed 不能覆盖已确认结果。
        let completed = store
            .record(
                &make_record_req("s-1", "main", "c-1", 2, "completed", None, Some(fp_a)),
                1_200,
            )
            .unwrap();
        assert_eq!(completed.status, CommandStatus::Completed);
        let stale = store
            .record(
                &make_record_req("s-1", "main", "c-1", 1, "accepted", None, Some(fp_a)),
                1_300,
            )
            .unwrap();
        assert_eq!(stale.status, CommandStatus::Completed);
        let duplicate = store
            .record(
                &make_record_req(
                    "s-1",
                    "main",
                    "c-1",
                    3,
                    "failed",
                    Some("SUPERSEDED"),
                    Some(fp_a),
                ),
                1_400,
            )
            .unwrap();
        assert_eq!(duplicate.status, CommandStatus::Completed);

        // 超过 max_results = 2 时淘汰最旧终态。
        store
            .record(
                &make_record_req("s-1", "main", "c-2", 3, "completed", None, None),
                1_500,
            )
            .unwrap();
        store
            .record(
                &make_record_req("s-1", "main", "c-3", 4, "failed", Some("EMPTY_QUEUE"), None),
                1_600,
            )
            .unwrap();

        let mut reopened =
            CommandResultStore::open_with_limits(&dir, "account-7", 2_000, 2, 2, 5_000, 16_384);
        assert!(reopened.query("s-1", "main", "in-flight", 2_000).is_none());
        assert!(reopened.query("s-1", "main", "c-1", 2_000).is_none());
        assert_eq!(
            reopened
                .query("s-1", "main", "c-2", 2_000)
                .unwrap()
                .result
                .status,
            CommandStatus::Completed
        );
        let c3 = reopened.query("s-1", "main", "c-3", 2_000).unwrap().result;
        assert_eq!(c3.status, CommandStatus::Failed);
        assert_eq!(c3.error.as_deref(), Some("EMPTY_QUEUE"));

        // 超过 TTL 自动过期。
        assert!(reopened.query("s-1", "main", "c-2", 6_500).is_none());
        assert!(reopened.query("s-1", "main", "c-3", 6_600).is_none());

        // 不同档案严格隔离，Repository::clear 清理命令结果但保留无关文件。
        let other = CommandResultStore::load_or_empty(&dir, "account-8", 2_000);
        assert!(other.entries.is_empty());
        let user_file = dir.join("account-7").join("keep.flac");
        fs::write(&user_file, b"ok").unwrap();
        Repository::clear(&dir).unwrap();
        assert!(!dir.join("account-7").join(STORAGE_FILE_NAME).exists());
        assert_eq!(fs::read(&user_file).unwrap(), b"ok");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn protects_newer_schema_and_recovers_from_corrupt_file_and_byte_cap() {
        let dir = temp_root();
        let scope_dir = dir.join("guest");
        fs::create_dir_all(&scope_dir).unwrap();
        let file = scope_dir.join(STORAGE_FILE_NAME);
        let newer = br#"{"version":9,"scope":"guest","records":[]}"#;
        fs::write(&file, newer).unwrap();

        let mut store = CommandResultStore::load_or_empty(&dir, "guest", 1_000);
        assert!(store.is_read_only());
        store
            .record(
                &make_record_req("s-1", "main", "c-1", 1, "completed", None, None),
                1_000,
            )
            .unwrap();
        assert_eq!(
            store
                .query("s-1", "main", "c-1", 1_000)
                .unwrap()
                .result
                .revision,
            1
        );
        // 磁盘上更高版本文件未被覆盖。
        assert_eq!(fs::read(&file).unwrap(), newer);

        // 损坏 JSON 降级为空且可重新写入。
        fs::write(&file, b"{corrupt").unwrap();
        let mut recovered =
            CommandResultStore::open_with_limits(&dir, "guest", 1_000, 16, 16, 60_000, 320);
        assert!(!recovered.is_read_only());
        for i in 0..4u64 {
            recovered
                .record(
                    &make_record_req(
                        "s-1",
                        "main",
                        &format!("cmd-{i}"),
                        i,
                        "completed",
                        None,
                        None,
                    ),
                    1_000 + i,
                )
                .unwrap();
        }
        let persisted = fs::read(&file).unwrap();
        assert!(persisted.len() <= 320);

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn enforces_max_persisted_bytes_and_envelope_fingerprint_matching() {
        let env = json!({
            "protocolVersion": 1,
            "sessionId": "s-1",
            "clientId": "main",
            "commandId": "c-1",
            "type": "enqueue",
            "expectedQueueRevision": 0,
            "payload": { "trackId": "local:a" }
        });
        let req = RecordCommandRequest::from_value(&json!({
            "result": {
                "protocolVersion": 1,
                "sessionId": "s-1",
                "clientId": "main",
                "commandId": "c-1",
                "revision": 1,
                "queueRevision": 1,
                "status": "completed"
            },
            "envelope": env
        }))
        .unwrap();
        assert!(req.fingerprint.as_deref().is_some_and(valid_fingerprint));

        let mismatched = RecordCommandRequest::from_value(&json!({
            "result": {
                "protocolVersion": 1,
                "sessionId": "s-1",
                "clientId": "main",
                "commandId": "c-1",
                "revision": 1,
                "status": "completed"
            },
            "envelope": {
                "protocolVersion": 1,
                "sessionId": "s-1",
                "clientId": "main",
                "commandId": "c-other",
                "type": "stop",
                "payload": {}
            }
        }));
        assert_eq!(mismatched.unwrap_err(), "INVALID_ARGUMENT");
    }
}
