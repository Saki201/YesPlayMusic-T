//! E2 受控插件脚本运行时（独立 `rquickjs` 沙箱线程、硬性资源配额、权限代理与故障隔离）。
//!
//! 严格遵循 ARCHITECTURE.md 第 7.4 / 7.5 节与 PL-03 / PL-04 / SEC-01 要求：
//! - 懒启动独立沙箱线程承载全部 QuickJS 实例（零 `unsafe Send`，未启用脚本插件时零线程开销）；
//! - 每插件实例独立 QuickJS 堆（16 MiB）、栈（512 KiB）、调用超时（常规 250ms / 策略 120ms）；
//! - 滑动窗口调用限频（40 次/秒）、私有存储按 `(profile, pluginId)` 隔离且限 64 KiB；
//! - 零宿主网络/文件/DOM/凭据访问；所有动作以意图列表返回，经权限代理逐条二次核验；
//! - 策略回调（`policy.next`）内禁止递归提交 `next`/`previous`；
//! - 连续超时或异常达到阈值（3 次）立即销毁实例并上报自动隔离。

use crate::extensions::manifest::valid_plugin_id;
use crate::extensions::permissions::valid_profile;
use crate::settings::atomic_write_bytes;
use rquickjs::{CatchResultExt, Context, Function, Runtime};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::oneshot;

pub const PLUGIN_HEAP_LIMIT_BYTES: usize = 16 * 1024 * 1024;
pub const PLUGIN_STACK_LIMIT_BYTES: usize = 512 * 1024;
pub const PLUGIN_DEFAULT_TIMEOUT_MS: u64 = 250;
pub const PLUGIN_POLICY_TIMEOUT_MS: u64 = 120;
pub const PLUGIN_MAX_FAULTS: u32 = 3;
pub const PLUGIN_MAX_CALLS_PER_SEC: usize = 40;
pub const PLUGIN_MAX_STORAGE_BYTES: usize = 64 * 1024;
const PLUGIN_MAX_STATE_BYTES: usize = 16 * 1024;
const PLUGIN_MAX_EFFECTS_PER_CALL: usize = 16;

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginEffect {
    pub kind: String,
    #[serde(default)]
    pub payload: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PolicyDecision {
    pub selected_entry_id: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeDispatchResult {
    pub ok: bool,
    pub effects: Vec<PluginEffect>,
    pub denied_effects: Vec<String>,
    pub view_state: Map<String, Value>,
    pub policy_decision: Option<PolicyDecision>,
    pub logs: Vec<String>,
    pub faults: u32,
    pub quarantined: bool,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeStats {
    pub available: bool,
    pub backend: &'static str,
    pub active_instances: usize,
    pub heap_limit_bytes: usize,
    pub default_timeout_ms: u64,
    pub policy_timeout_ms: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JsRawOutput {
    #[serde(default)]
    state: Map<String, Value>,
    #[serde(default)]
    effects: Vec<PluginEffect>,
    #[serde(default)]
    storage_ops: Vec<StorageOp>,
    #[serde(default)]
    policy_decision: Option<PolicyDecision>,
    #[serde(default)]
    logs: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StorageOp {
    op: String,
    key: String,
    #[serde(default)]
    value: Value,
}

struct PluginInstance {
    generation: u64,
    profile: String,
    #[allow(dead_code)]
    rt: Runtime,
    ctx: Context,
    interrupt_deadline: Arc<AtomicU64>,
    call_timestamps: VecDeque<u64>,
    consecutive_faults: u32,
    view_state: Map<String, Value>,
}

const SANDBOX_BOOTSTRAP_JS: &str = r#"
(function () {
  var handlers = {};
  globalThis.__ypmRegister = function (obj) {
    if (obj && typeof obj === 'object') {
      handlers = obj;
    }
  };
  globalThis.module = { exports: {} };
  globalThis.exports = globalThis.module.exports;

  globalThis.__ypmInvoke = function (rawInput) {
    var input = JSON.parse(rawInput);
    var state = Object.assign({}, input.state || {});
    var storage = Object.assign({}, input.storage || {});
    var effects = [];
    var storageOps = [];
    var logs = [];

    var pushEffect = function (kind, payload) {
      if (effects.length >= 16) return;
      effects.push({ kind: String(kind), payload: payload === undefined ? null : payload });
    };

    var sdk = Object.freeze({
      state: Object.freeze({
        get: function (key) {
          return key === undefined ? Object.assign({}, state) : state[key];
        },
        set: function (patch) {
          if (patch && typeof patch === 'object') {
            var keys = Object.keys(patch);
            for (var i = 0; i < keys.length; i++) {
              var k = keys[i];
              if (patch[k] === undefined) delete state[k];
              else state[k] = patch[k];
            }
          }
        },
      }),
      playback: Object.freeze({
        setRangeLoop: function (opts) {
          pushEffect('playback.setRangeLoop', opts || {});
        },
        clearRangeLoop: function () {
          pushEffect('playback.clearRangeLoop', {});
        },
        seekTo: function (positionMs) {
          pushEffect('playback.seekTo', { positionMs: Number(positionMs) || 0 });
        },
        setPlaying: function (playing) {
          pushEffect('playback.setPlaying', { playing: Boolean(playing) });
        },
        next: function () {
          pushEffect('playback.next', {});
        },
        previous: function () {
          pushEffect('playback.previous', {});
        },
        setVolume: function (volume) {
          pushEffect('playback.setVolume', { volume: Number(volume) });
        },
      }),
      queue: Object.freeze({
        getPage: function (options) {
          pushEffect('queue.getPage', options || {});
        },
      }),
      lyrics: Object.freeze({
        getDocument: function (options) {
          pushEffect('lyrics.getDocument', options || {});
        },
      }),
      storage: Object.freeze({
        get: function (key) {
          return Object.prototype.hasOwnProperty.call(storage, key) ? storage[key] : undefined;
        },
        set: function (key, value) {
          var k = String(key || '').slice(0, 64);
          if (!k) return;
          storage[k] = value;
          storageOps.push({ op: 'set', key: k, value: value });
        },
        remove: function (key) {
          var k = String(key || '').slice(0, 64);
          if (!k) return;
          delete storage[k];
          storageOps.push({ op: 'remove', key: k, value: null });
        },
      }),
      log: function (msg) {
        if (logs.length < 8) logs.push(String(msg || '').slice(0, 200));
      },
    });

    var mod = (handlers && Object.keys(handlers).length > 0) ? handlers : (globalThis.module.exports || {});
    var policyDecision = null;
    if (input.eventType === 'action' && typeof mod.onAction === 'function') {
      mod.onAction(input.payload || {}, sdk);
    } else if (input.eventType === 'snapshot' && typeof mod.onSnapshot === 'function') {
      mod.onSnapshot(input.payload || {}, sdk);
    } else if (input.eventType === 'data') {
      if (input.payload.queuePage && typeof mod.onQueuePage === 'function') {
        mod.onQueuePage(input.payload.queuePage, sdk);
      }
      if (input.payload.lyricsDocument && typeof mod.onLyricsDocument === 'function') {
        mod.onLyricsDocument(input.payload.lyricsDocument, sdk);
      }
    } else if (input.eventType === 'policy.next' && typeof mod.onProposeNext === 'function') {
      var res = mod.onProposeNext(input.payload || {}, sdk);
      if (res && typeof res === 'object') {
        var id = res.selectedEntryId;
        if (Number.isSafeInteger(id)) id = 'e-' + id;
        policyDecision = {
          selectedEntryId: typeof id === 'string' ? id : null,
          reason: typeof res.reason === 'string' ? res.reason.slice(0, 120) : null,
        };
      }
    }

    return JSON.stringify({
      state: state,
      effects: effects,
      storageOps: storageOps,
      policyDecision: policyDecision,
      logs: logs,
    });
  };
})();
"#;

// 同一次调用的两项读取合并回传，数据进入沙箱前再次按字段核验权限。
const READ_REQUESTS: [(&str, &str, &str); 2] = [
    ("queue.getPage", "queuePage", "queue.read"),
    ("lyrics.getDocument", "lyricsDocument", "lyrics.read"),
];

fn effect_required_permission(kind: &str) -> Option<&'static str> {
    match kind {
        "playback.setRangeLoop" | "playback.clearRangeLoop" => Some("playback.rangeLoop"),
        "playback.seekTo" => Some("playback.seek"),
        "playback.setPlaying" | "playback.next" | "playback.previous" | "playback.setVolume" => {
            Some("playback.control")
        }
        _ => None,
    }
}

fn sanitize_error(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("interrupted") {
        return "SCRIPT_TIMEOUT".into();
    }
    if lower.contains("out of memory") || lower.contains("memory limit") {
        return "SCRIPT_MEMORY_LIMIT".into();
    }
    let clean: String = raw
        .lines()
        .next()
        .unwrap_or("SCRIPT_ERROR")
        .chars()
        .take(160)
        .collect();
    format!("SCRIPT_ERROR: {clean}")
}

#[derive(Debug, Clone)]
pub(crate) enum WorkerScript {
    Installed(PathBuf),
    #[cfg(test)]
    Inline(&'static str),
}

#[cfg(test)]
impl From<&'static str> for WorkerScript {
    fn from(script: &'static str) -> Self {
        Self::Inline(script)
    }
}

enum RuntimeCmd {
    Dispatch {
        profile: String,
        plugin_id: String,
        generation: u64,
        lifecycle_epoch: u64,
        script_source: WorkerScript,
        granted_permissions: HashSet<String>,
        event_type: String,
        payload: Value,
        timeout_ms: Option<u64>,
        reply: oneshot::Sender<RuntimeDispatchResult>,
    },
    StopInstance {
        plugin_id: String,
        reply: oneshot::Sender<()>,
    },
    StopAll {
        reply: oneshot::Sender<()>,
    },
}

struct ActorWorker {
    storage_root: PathBuf,
    instances: HashMap<String, PluginInstance>,
    active_count: Arc<AtomicUsize>,
    deadlines: Arc<Mutex<HashMap<String, Arc<AtomicU64>>>>,
    lifecycle: Arc<Mutex<LifecycleRegistry>>,
}

#[derive(Default)]
struct PluginLifecycle {
    epoch: u64,
    updating: bool,
}

#[derive(Default)]
struct LifecycleRegistry {
    global_epoch: u64,
    global_updating: bool,
    plugins: HashMap<String, PluginLifecycle>,
}

impl LifecycleRegistry {
    fn effective_epoch(&self, plugin_epoch: u64) -> Option<u64> {
        self.global_epoch.checked_add(plugin_epoch)
    }

    fn is_current(&self, plugin_id: &str, epoch: u64) -> bool {
        if self.global_updating {
            return false;
        }
        self.plugins.get(plugin_id).is_some_and(|state| {
            !state.updating && self.effective_epoch(state.epoch) == Some(epoch)
        })
    }
}

fn dispatch_epoch_is_current(
    lifecycle: &Arc<Mutex<LifecycleRegistry>>,
    plugin_id: &str,
    epoch: u64,
) -> bool {
    lifecycle
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_current(plugin_id, epoch)
}

pub struct PluginUpdateGuard {
    plugin_id: String,
    plugin_epoch: u64,
    lifecycle: Arc<Mutex<LifecycleRegistry>>,
}

impl Drop for PluginUpdateGuard {
    fn drop(&mut self) {
        let mut lifecycle = self.lifecycle.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(state) = lifecycle.plugins.get_mut(&self.plugin_id) {
            if state.epoch == self.plugin_epoch {
                state.updating = false;
            }
        }
    }
}

pub struct RuntimeAllUpdateGuard {
    global_epoch: u64,
    lifecycle: Arc<Mutex<LifecycleRegistry>>,
}

impl Drop for RuntimeAllUpdateGuard {
    fn drop(&mut self) {
        let mut lifecycle = self.lifecycle.lock().unwrap_or_else(|e| e.into_inner());
        if lifecycle.global_epoch == self.global_epoch {
            lifecycle.global_updating = false;
        }
    }
}

impl ActorWorker {
    fn storage_file(&self, profile: &str, plugin_id: &str) -> Option<PathBuf> {
        if !valid_profile(profile) || !valid_plugin_id(plugin_id) {
            return None;
        }
        Some(
            self.storage_root
                .join(profile)
                .join(format!("{plugin_id}.json")),
        )
    }

    fn read_private_storage(&self, profile: &str, plugin_id: &str) -> Map<String, Value> {
        let Some(path) = self.storage_file(profile, plugin_id) else {
            return Map::new();
        };
        fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Map<String, Value>>(&bytes).ok())
            .unwrap_or_default()
    }

    fn apply_storage_ops(
        &self,
        profile: &str,
        plugin_id: &str,
        ops: &[StorageOp],
        has_perm: bool,
        mut current: Map<String, Value>,
    ) -> Option<String> {
        if ops.is_empty() {
            return None;
        }
        if !has_perm {
            return Some("PLUGIN_DENIED: storage.own".into());
        }
        for op in ops {
            if op.op == "set" {
                current.insert(op.key.clone(), op.value.clone());
            } else if op.op == "remove" {
                current.remove(&op.key);
            }
        }
        let Ok(bytes) = serde_json::to_vec(&current) else {
            return Some("STORAGE_SERIALIZE_FAILED".into());
        };
        if bytes.len() > PLUGIN_MAX_STORAGE_BYTES {
            return Some("STORAGE_QUOTA_EXCEEDED".into());
        }
        let Some(path) = self.storage_file(profile, plugin_id) else {
            return Some("INVALID_ARGUMENT: 非法插件或档案存储路径".into());
        };
        atomic_write_bytes(&path, &bytes).err()
    }

    fn create_instance(
        &self,
        plugin_id: &str,
        profile: String,
        generation: u64,
        script_source: WorkerScript,
    ) -> Result<PluginInstance, String> {
        // 只在启动新实例时读取一次已安装脚本。注册表锁内只解析路径和本次授权。
        let source = match script_source {
            WorkerScript::Installed(path) => {
                fs::read_to_string(path).map_err(|_| "WORKER_SCRIPT_MISSING")?
            }
            #[cfg(test)]
            WorkerScript::Inline(script) => script.to_owned(),
        };
        let rt = Runtime::new().map_err(|e| format!("初始化插件运行时失败: {e}"))?;
        rt.set_memory_limit(PLUGIN_HEAP_LIMIT_BYTES);
        rt.set_gc_threshold(2 * 1024 * 1024);
        rt.set_max_stack_size(PLUGIN_STACK_LIMIT_BYTES);

        let interrupt_deadline = Arc::new(AtomicU64::new(0));
        let dl_ref = interrupt_deadline.clone();
        rt.set_interrupt_handler(Some(Box::new(move || {
            let dl = dl_ref.load(Ordering::Acquire);
            dl != 0 && now_ms() >= dl
        })));

        let ctx = Context::full(&rt).map_err(|e| format!("创建插件沙箱上下文失败: {e}"))?;
        interrupt_deadline.store(
            now_ms().saturating_add(PLUGIN_DEFAULT_TIMEOUT_MS),
            Ordering::Release,
        );
        let boot_res: Result<(), String> = ctx.with(|ctx| {
            ctx.eval::<(), _>(SANDBOX_BOOTSTRAP_JS)
                .catch(&ctx)
                .map_err(|e| format!("{e}"))?;
            ctx.eval::<(), _>(source)
                .catch(&ctx)
                .map_err(|e| format!("{e}"))?;
            Ok(())
        });
        interrupt_deadline.store(0, Ordering::Release);
        boot_res.map_err(|e| sanitize_error(&e))?;

        self.deadlines
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(plugin_id.to_owned(), interrupt_deadline.clone());

        Ok(PluginInstance {
            generation,
            profile,
            rt,
            ctx,
            interrupt_deadline,
            call_timestamps: VecDeque::new(),
            consecutive_faults: 0,
            view_state: Map::new(),
        })
    }

    fn remove_instance(&mut self, plugin_id: &str) {
        if let Some(inst) = self.instances.remove(plugin_id) {
            inst.interrupt_deadline.store(1, Ordering::Release);
        }
        self.deadlines
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(plugin_id);
        self.active_count
            .store(self.instances.len(), Ordering::Release);
    }

    fn clear_all(&mut self) {
        for (_, inst) in self.instances.drain() {
            inst.interrupt_deadline.store(1, Ordering::Release);
        }
        self.deadlines
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.active_count.store(0, Ordering::Release);
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_dispatch(
        &mut self,
        profile: String,
        plugin_id: String,
        generation: u64,
        lifecycle_epoch: u64,
        script_source: WorkerScript,
        granted_permissions: HashSet<String>,
        event_type: String,
        payload: Value,
        timeout_ms: Option<u64>,
    ) -> RuntimeDispatchResult {
        if !valid_profile(&profile) || !valid_plugin_id(&plugin_id) {
            return dispatch_error("INVALID_ARGUMENT: 无效档案或插件标识");
        }
        if !dispatch_epoch_is_current(&self.lifecycle, &plugin_id, lifecycle_epoch) {
            return dispatch_error("STALE_INSTANCE");
        }

        if event_type == "data" {
            for (_, field, permission) in READ_REQUESTS {
                if payload.get(field).is_some() && !granted_permissions.contains(permission) {
                    return dispatch_error(&format!("PLUGIN_DENIED: {permission}"));
                }
            }
        }

        let max_timeout = if event_type == "policy.next" {
            PLUGIN_POLICY_TIMEOUT_MS
        } else {
            PLUGIN_DEFAULT_TIMEOUT_MS
        };
        let effective_timeout = timeout_ms.unwrap_or(max_timeout).clamp(20, max_timeout);

        let needs_rebuild = match self.instances.get(&plugin_id) {
            Some(inst) => inst.generation != generation || inst.profile != profile,
            None => true,
        };
        if needs_rebuild {
            self.remove_instance(&plugin_id);
            match self.create_instance(&plugin_id, profile.clone(), generation, script_source) {
                Ok(inst) => {
                    self.instances.insert(plugin_id.clone(), inst);
                    self.active_count
                        .store(self.instances.len(), Ordering::Release);
                }
                Err(err) => {
                    if !dispatch_epoch_is_current(&self.lifecycle, &plugin_id, lifecycle_epoch) {
                        return dispatch_error("STALE_INSTANCE");
                    }
                    return RuntimeDispatchResult {
                        ok: false,
                        effects: Vec::new(),
                        denied_effects: Vec::new(),
                        view_state: Map::new(),
                        policy_decision: None,
                        logs: Vec::new(),
                        faults: 1,
                        quarantined: false,
                        error: Some(err),
                    };
                }
            }
        }

        let now = now_ms();
        {
            let inst = self.instances.get_mut(&plugin_id).unwrap();
            while let Some(&front) = inst.call_timestamps.front() {
                if now.saturating_sub(front) >= 1000 {
                    inst.call_timestamps.pop_front();
                } else {
                    break;
                }
            }
            if inst.call_timestamps.len() >= PLUGIN_MAX_CALLS_PER_SEC {
                return RuntimeDispatchResult {
                    ok: false,
                    effects: Vec::new(),
                    denied_effects: Vec::new(),
                    view_state: inst.view_state.clone(),
                    policy_decision: None,
                    logs: Vec::new(),
                    faults: inst.consecutive_faults,
                    quarantined: false,
                    error: Some("RATE_LIMITED".into()),
                };
            }
            inst.call_timestamps.push_back(now);
        }

        let has_storage_perm = granted_permissions.contains("storage.own");
        let storage_snapshot = if has_storage_perm {
            self.read_private_storage(&profile, &plugin_id)
        } else {
            Map::new()
        };

        let eval_res: Result<String, String> = {
            let inst = self.instances.get(&plugin_id).unwrap();
            #[derive(Serialize)]
            #[serde(rename_all = "camelCase")]
            struct Input<'a> {
                event_type: &'a str,
                payload: &'a Value,
                state: &'a Map<String, Value>,
                storage: &'a Map<String, Value>,
            }
            let input_json = serde_json::to_string(&Input {
                event_type: &event_type,
                payload: &payload,
                state: &inst.view_state,
                storage: &storage_snapshot,
            })
            .expect("已解析的 JSON 值可以序列化");
            inst.interrupt_deadline
                .store(now_ms().saturating_add(effective_timeout), Ordering::Release);
            let res = inst.ctx.with(|ctx| {
                let func: Function = ctx
                    .globals()
                    .get("__ypmInvoke")
                    .catch(&ctx)
                    .map_err(|e| format!("{e}"))?;
                func.call::<_, String>((input_json,))
                    .catch(&ctx)
                    .map_err(|e| format!("{e}"))
            });
            inst.interrupt_deadline.store(0, Ordering::Release);
            res
        };

        if !valid_profile(&profile) || !valid_plugin_id(&plugin_id) {
            return dispatch_error("INVALID_ARGUMENT: 无效档案或插件标识");
        }
        if !dispatch_epoch_is_current(&self.lifecycle, &plugin_id, lifecycle_epoch) {
            return dispatch_error("STALE_INSTANCE");
        }

        match eval_res {
            Ok(raw_json) => {
                let parsed: JsRawOutput = match serde_json::from_str(&raw_json) {
                    Ok(v) => v,
                    Err(_) => {
                        let (faults, view_state) = {
                            let inst = self.instances.get_mut(&plugin_id).unwrap();
                            inst.consecutive_faults += 1;
                            (inst.consecutive_faults, inst.view_state.clone())
                        };
                        let quarantined = faults >= PLUGIN_MAX_FAULTS;
                        if quarantined {
                            self.remove_instance(&plugin_id);
                        }
                        return RuntimeDispatchResult {
                            ok: false,
                            effects: Vec::new(),
                            denied_effects: Vec::new(),
                            view_state,
                            policy_decision: None,
                            logs: Vec::new(),
                            faults,
                            quarantined,
                            error: Some("INVALID_SCRIPT_OUTPUT".into()),
                        };
                    }
                };

                let view_state = {
                    let inst = self.instances.get_mut(&plugin_id).unwrap();
                    inst.consecutive_faults = 0;
                    if let Ok(state_bytes) = serde_json::to_vec(&parsed.state) {
                        if state_bytes.len() <= PLUGIN_MAX_STATE_BYTES {
                            inst.view_state = parsed.state;
                        }
                    }
                    inst.view_state.clone()
                };

                let mut allowed_effects: Vec<PluginEffect> = Vec::new();
                let mut denied_effects = Vec::new();
                for eff in parsed.effects.into_iter().take(PLUGIN_MAX_EFFECTS_PER_CALL) {
                    if event_type == "data" {
                        denied_effects.push(format!("DATA_REENTRANT: {}", eff.kind));
                        continue;
                    }
                    let read = READ_REQUESTS.iter().find(|(kind, ..)| *kind == eff.kind);
                    if event_type == "snapshot" && read.is_none() {
                        denied_effects.push(format!("SNAPSHOT_REENTRANT: {}", eff.kind));
                        continue;
                    }
                    if event_type == "policy.next"
                        && (read.is_some()
                            || matches!(eff.kind.as_str(), "playback.next" | "playback.previous"))
                    {
                        denied_effects.push(format!("POLICY_REENTRANT: {}", eff.kind));
                        continue;
                    }
                    let req_perm = if let Some(&(_, _, perm)) = read {
                        if allowed_effects.iter().any(|prior| prior.kind == eff.kind) {
                            denied_effects.push(format!("DUPLICATE_READ: {}", eff.kind));
                            continue;
                        }
                        perm
                    } else if let Some(perm) = effect_required_permission(&eff.kind) {
                        perm
                    } else {
                        denied_effects.push(format!("UNKNOWN_EFFECT: {}", eff.kind));
                        continue;
                    };
                    if !granted_permissions.contains(req_perm) {
                        denied_effects.push(format!("PLUGIN_DENIED: {req_perm}"));
                        continue;
                    }
                    allowed_effects.push(eff);
                }

                if let Some(storage_err) = self.apply_storage_ops(
                    &profile,
                    &plugin_id,
                    &parsed.storage_ops,
                    has_storage_perm,
                    storage_snapshot,
                ) {
                    denied_effects.push(storage_err);
                }

                let policy_decision = if event_type == "policy.next"
                    && granted_permissions.contains("policy.next")
                {
                    parsed.policy_decision
                } else {
                    None
                };

                RuntimeDispatchResult {
                    ok: true,
                    effects: allowed_effects,
                    denied_effects,
                    view_state,
                    policy_decision,
                    logs: parsed.logs,
                    faults: 0,
                    quarantined: false,
                    error: None,
                }
            }
            Err(raw_err) => {
                let err_msg = sanitize_error(&raw_err);
                let (faults, view_state) = {
                    let inst = self.instances.get_mut(&plugin_id).unwrap();
                    inst.consecutive_faults += 1;
                    (inst.consecutive_faults, inst.view_state.clone())
                };
                let quarantined = faults >= PLUGIN_MAX_FAULTS;
                if quarantined {
                    self.remove_instance(&plugin_id);
                }
                RuntimeDispatchResult {
                    ok: false,
                    effects: Vec::new(),
                    denied_effects: Vec::new(),
                    view_state,
                    policy_decision: None,
                    logs: Vec::new(),
                    faults,
                    quarantined,
                    error: Some(err_msg),
                }
            }
        }
    }
}

pub struct PluginRuntimeManager {
    storage_root: PathBuf,
    sender: Mutex<Option<mpsc::SyncSender<RuntimeCmd>>>,
    active_count: Arc<AtomicUsize>,
    deadlines: Arc<Mutex<HashMap<String, Arc<AtomicU64>>>>,
    lifecycle: Arc<Mutex<LifecycleRegistry>>,
}

fn dispatch_error(error: &str) -> RuntimeDispatchResult {
    RuntimeDispatchResult {
        ok: false,
        effects: Vec::new(),
        denied_effects: Vec::new(),
        view_state: Map::new(),
        policy_decision: None,
        logs: Vec::new(),
        faults: 0,
        quarantined: false,
        error: Some(error.to_owned()),
    }
}

impl PluginRuntimeManager {
    pub fn new(storage_root: PathBuf) -> Self {
        Self {
            storage_root,
            sender: Mutex::new(None),
            active_count: Arc::new(AtomicUsize::new(0)),
            deadlines: Arc::new(Mutex::new(HashMap::new())),
            lifecycle: Arc::new(Mutex::new(LifecycleRegistry::default())),
        }
    }

    fn ensure_sender(&self) -> Result<mpsc::SyncSender<RuntimeCmd>, String> {
        let mut guard = self.sender.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(tx) = guard.as_ref() {
            return Ok(tx.clone());
        }
        let (tx, rx) = mpsc::sync_channel::<RuntimeCmd>(64);
        let storage_root = self.storage_root.clone();
        let active_count = self.active_count.clone();
        let deadlines = self.deadlines.clone();
        let lifecycle = self.lifecycle.clone();
        thread::Builder::new()
            .name("ypm-ext-quickjs".into())
            .spawn(move || {
                let mut worker = ActorWorker {
                    storage_root,
                    instances: HashMap::new(),
                    active_count,
                    deadlines,
                    lifecycle,
                };
                while let Ok(cmd) = rx.recv() {
                    match cmd {
                        RuntimeCmd::Dispatch {
                            profile,
                            plugin_id,
                            generation,
                            lifecycle_epoch,
                            script_source,
                            granted_permissions,
                            event_type,
                            payload,
                            timeout_ms,
                            reply,
                        } => {
                            let res = worker.handle_dispatch(
                                profile,
                                plugin_id,
                                generation,
                                lifecycle_epoch,
                                script_source,
                                granted_permissions,
                                event_type,
                                payload,
                                timeout_ms,
                            );
                            let _ = reply.send(res);
                        }
                        RuntimeCmd::StopInstance { plugin_id, reply } => {
                            worker.remove_instance(&plugin_id);
                            let _ = reply.send(());
                        }
                        RuntimeCmd::StopAll { reply } => {
                            worker.clear_all();
                            let _ = reply.send(());
                        }
                    }
                }
            })
            .map_err(|e| format!("启动插件沙箱线程失败: {e}"))?;
        *guard = Some(tx.clone());
        Ok(tx)
    }

    #[allow(clippy::too_many_arguments)]
    #[cfg(test)]
    pub async fn dispatch(
        &self,
        profile: &str,
        plugin_id: &str,
        generation: u64,
        script_source: impl Into<WorkerScript>,
        granted_permissions: &HashSet<String>,
        event_type: &str,
        payload: Value,
        timeout_ms: Option<u64>,
    ) -> RuntimeDispatchResult {
        let lifecycle_epoch = match self.capture_dispatch_epoch(plugin_id) {
            Ok(epoch) => epoch,
            Err(error) => return dispatch_error(&error),
        };
        self.dispatch_at_epoch(
            profile,
            plugin_id,
            generation,
            lifecycle_epoch,
            script_source,
            granted_permissions,
            event_type,
            payload,
            timeout_ms,
        )
        .await
    }

    pub fn capture_dispatch_epoch(&self, plugin_id: &str) -> Result<u64, String> {
        let mut lifecycle = self.lifecycle.lock().unwrap_or_else(|e| e.into_inner());
        if lifecycle.global_updating {
            return Err("PLUGIN_UPDATING".into());
        }
        let global_epoch = lifecycle.global_epoch;
        let state = lifecycle.plugins.entry(plugin_id.to_owned()).or_default();
        if state.updating {
            return Err("PLUGIN_UPDATING".into());
        }
        global_epoch
            .checked_add(state.epoch)
            .ok_or_else(|| "RUNTIME_EPOCH_EXHAUSTED".into())
    }

    pub fn block_plugin_for_update(
        &self,
        plugin_id: &str,
    ) -> Result<PluginUpdateGuard, String> {
        let plugin_epoch = {
            let mut lifecycle = self.lifecycle.lock().unwrap_or_else(|e| e.into_inner());
            if lifecycle.global_updating {
                return Err("PLUGIN_UPDATING".into());
            }
            let global_epoch = lifecycle.global_epoch;
            let state = lifecycle.plugins.entry(plugin_id.to_owned()).or_default();
            if state.updating {
                return Err("PLUGIN_UPDATING".into());
            }
            let next_plugin_epoch = state
                .epoch
                .checked_add(1)
                .ok_or("RUNTIME_EPOCH_EXHAUSTED")?;
            global_epoch
                .checked_add(next_plugin_epoch)
                .ok_or("RUNTIME_EPOCH_EXHAUSTED")?;
            state.epoch = next_plugin_epoch;
            state.updating = true;
            state.epoch
        };
        if let Some(deadline) = self
            .deadlines
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(plugin_id)
        {
            deadline.store(1, Ordering::Release);
        }
        Ok(PluginUpdateGuard {
            plugin_id: plugin_id.to_owned(),
            plugin_epoch,
            lifecycle: self.lifecycle.clone(),
        })
    }

    /// 全局生命周期屏障：阻挡所有插件（含尚未注册的新插件）的派发并推进全局世代，
    /// 使运行时与注册表存储层彻底解耦。
    pub fn block_all_for_update(&self) -> Result<RuntimeAllUpdateGuard, String> {
        let global_epoch = {
            let mut lifecycle = self.lifecycle.lock().unwrap_or_else(|e| e.into_inner());
            if lifecycle.global_updating || lifecycle.plugins.values().any(|s| s.updating) {
                return Err("PLUGIN_UPDATING".into());
            }
            let next_global = lifecycle
                .global_epoch
                .checked_add(1)
                .ok_or("RUNTIME_EPOCH_EXHAUSTED")?;
            for state in lifecycle.plugins.values() {
                next_global
                    .checked_add(state.epoch)
                    .ok_or("RUNTIME_EPOCH_EXHAUSTED")?;
            }
            lifecycle.global_epoch = next_global;
            lifecycle.global_updating = true;
            next_global
        };
        for deadline in self
            .deadlines
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
        {
            deadline.store(1, Ordering::Release);
        }
        Ok(RuntimeAllUpdateGuard {
            global_epoch,
            lifecycle: self.lifecycle.clone(),
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn dispatch_at_epoch(
        &self,
        profile: &str,
        plugin_id: &str,
        generation: u64,
        lifecycle_epoch: u64,
        script_source: impl Into<WorkerScript>,
        granted_permissions: &HashSet<String>,
        event_type: &str,
        payload: Value,
        timeout_ms: Option<u64>,
    ) -> RuntimeDispatchResult {
        if !valid_profile(profile) || !valid_plugin_id(plugin_id) {
            return dispatch_error("INVALID_ARGUMENT: 无效档案或插件标识");
        }
        let tx = match self.ensure_sender() {
            Ok(tx) => tx,
            Err(err) => return dispatch_error(&err),
        };
        let (reply_tx, reply_rx) = oneshot::channel();
        let cmd = RuntimeCmd::Dispatch {
            profile: profile.to_owned(),
            plugin_id: plugin_id.to_owned(),
            generation,
            lifecycle_epoch,
            script_source: script_source.into(),
            granted_permissions: granted_permissions.clone(),
            event_type: event_type.to_owned(),
            payload,
            timeout_ms,
            reply: reply_tx,
        };
        let send_result = {
            let lifecycle = self.lifecycle.lock().unwrap_or_else(|e| e.into_inner());
            if lifecycle.global_updating {
                return dispatch_error("PLUGIN_UPDATING");
            }
            let Some(state) = lifecycle.plugins.get(plugin_id) else {
                return dispatch_error("STALE_INSTANCE");
            };
            if state.updating {
                return dispatch_error("PLUGIN_UPDATING");
            }
            if lifecycle.effective_epoch(state.epoch) != Some(lifecycle_epoch) {
                return dispatch_error("STALE_INSTANCE");
            }
            tx.try_send(cmd)
        };
        if send_result.is_err() {
            return dispatch_error("RUNTIME_QUEUE_FULL");
        }
        let result = reply_rx.await.unwrap_or_else(|_| dispatch_error("RUNTIME_DROPPED"));
        if dispatch_epoch_is_current(&self.lifecycle, plugin_id, lifecycle_epoch) {
            result
        } else {
            dispatch_error("STALE_INSTANCE")
        }
    }

    pub async fn stop_instance(&self, plugin_id: &str) {
        if let Some(dl) = self
            .deadlines
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(plugin_id)
        {
            dl.store(1, Ordering::Release);
        }
        let tx = self
            .sender
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(tx) = tx {
            let (reply_tx, reply_rx) = oneshot::channel();
            if tx
                .send(RuntimeCmd::StopInstance {
                    plugin_id: plugin_id.to_owned(),
                    reply: reply_tx,
                })
                .is_ok()
            {
                let _ = reply_rx.await;
            }
        }
    }

    pub async fn stop_all(&self) {
        for dl in self
            .deadlines
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
        {
            dl.store(1, Ordering::Release);
        }
        let tx = self
            .sender
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(tx) = tx {
            let (reply_tx, reply_rx) = oneshot::channel();
            if tx.send(RuntimeCmd::StopAll { reply: reply_tx }).is_ok() {
                let _ = reply_rx.await;
            }
        }
    }

    pub async fn stats(&self) -> RuntimeStats {
        RuntimeStats {
            available: cfg!(any(target_os = "windows", target_os = "android")),
            backend: "quickjs",
            active_instances: self.active_count.load(Ordering::Acquire),
            heap_limit_bytes: PLUGIN_HEAP_LIMIT_BYTES,
            default_timeout_ms: PLUGIN_DEFAULT_TIMEOUT_MS,
            policy_timeout_ms: PLUGIN_POLICY_TIMEOUT_MS,
        }
    }

    pub fn remove_plugin_storage(&self, plugin_id: &str) {
        if !valid_plugin_id(plugin_id) {
            return;
        }
        let Ok(entries) = fs::read_dir(&self.storage_root) else {
            return;
        };
        for entry in entries.flatten() {
            let file = entry.path().join(format!("{plugin_id}.json"));
            let _ = fs::remove_file(file);
        }
    }
}

pub fn valid_storage_root(root: &Path) -> PathBuf {
    root.join("storage")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp_storage() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ypm-ext-rt-{:016x}", rand::random::<u64>()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn perms(list: &[&str]) -> HashSet<String> {
        list.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn pl03_interrupts_infinite_loop_and_quarantines_after_repeated_faults() {
        let dir = temp_storage();
        let mgr = PluginRuntimeManager::new(dir.clone());
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let bad_script = r#"
            __ypmRegister({
              onAction: function () { while (true) {} }
            });
        "#;
        let p = perms(&["playback.read"]);

        rt.block_on(async {
            let r1 = mgr
                .dispatch("guest", "org.example.loop", 1, bad_script, &p, "action", json!({}), Some(40))
                .await;
            assert!(!r1.ok);
            assert_eq!(r1.error.as_deref(), Some("SCRIPT_TIMEOUT"));
            assert!(!r1.quarantined);

            let r2 = mgr
                .dispatch("guest", "org.example.loop", 1, bad_script, &p, "action", json!({}), Some(40))
                .await;
            assert!(!r2.ok);
            assert!(!r2.quarantined);

            let r3 = mgr
                .dispatch("guest", "org.example.loop", 1, bad_script, &p, "action", json!({}), Some(40))
                .await;
            assert!(!r3.ok);
            assert!(r3.quarantined);
            assert_eq!(mgr.stats().await.active_instances, 0);
        });
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn pl03_enforces_heap_limit_permission_proxy_and_blocks_policy_reentrancy() {
        let dir = temp_storage();
        let mgr = PluginRuntimeManager::new(dir.clone());
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();

        let oom_script = r#"
            __ypmRegister({
              onAction: function () {
                var a = [];
                for (var i = 0; i < 8; i++) a.push(new Uint8Array(4 * 1024 * 1024));
              }
            });
        "#;
        let policy_script = r#"
            __ypmRegister({
              onSnapshot: function (snap, sdk) {
                sdk.playback.next();
              },
              onProposeNext: function (req, sdk) {
                sdk.playback.next();
                sdk.playback.setRangeLoop({ startMs: 0, endMs: 5000 });
                var matches = req.candidates.filter(function (item) { return item.trackId === 42; });
                return { selectedEntryId: matches[1].entryId, reason: 'second-copy' };
              }
            });
        "#;

        rt.block_on(async {
            let oom = mgr
                .dispatch("guest", "org.example.oom", 1, oom_script, &perms(&[]), "action", json!({}), Some(150))
                .await;
            assert!(!oom.ok);
            assert!(
                oom.error.as_deref() == Some("SCRIPT_MEMORY_LIMIT")
                    || oom.error.as_deref().is_some_and(|e| e.starts_with("SCRIPT_ERROR"))
            );

            let pol = mgr
                .dispatch(
                    "guest",
                    "org.example.policy",
                    1,
                    policy_script,
                    &perms(&["policy.next", "playback.control"]),
                    "policy.next",
                    json!({
                        "currentEntryId": "e-2",
                        "queueRevision": 2,
                        "candidates": [
                            { "entryId": "e-1", "trackId": 42 },
                            { "entryId": "e-3", "trackId": 42 },
                            { "entryId": "e-4", "trackId": "007" }
                        ]
                    }),
                    Some(100),
                )
                .await;
            assert!(pol.ok);
            assert_eq!(pol.policy_decision.unwrap().selected_entry_id.as_deref(), Some("e-3"));
            assert!(pol.effects.is_empty());
            assert!(pol.denied_effects.iter().any(|d| d.contains("POLICY_REENTRANT")));
            assert!(pol.denied_effects.iter().any(|d| d.contains("PLUGIN_DENIED: playback.rangeLoop")));

            let snapshot = mgr
                .dispatch(
                    "guest",
                    "org.example.policy",
                    1,
                    policy_script,
                    &perms(&["policy.next", "playback.control", "playback.read"]),
                    "snapshot",
                    json!({}),
                    None,
                )
                .await;
            assert!(snapshot.effects.is_empty());
            assert_eq!(snapshot.denied_effects, ["SNAPSHOT_REENTRANT: playback.next"]);

            mgr.stop_all().await;
            assert_eq!(mgr.stats().await.active_instances, 0);
        });
        let _ = fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn data_callbacks_check_grants_and_do_not_reenter_the_host() {
        let dir = temp_storage();
        let mgr = PluginRuntimeManager::new(dir.clone());
        let path = dir.join("reader.js");
        fs::write(&path, r#"
            __ypmRegister({
              onAction(_, sdk) {
                sdk.queue.getPage({limit: 5});
                sdk.queue.getPage({});
                sdk.lyrics.getDocument({limit: 1});
              },
              onQueuePage(page, sdk) {
                sdk.state.set({ entry: page.entries[0].entryId });
                sdk.queue.getPage({});
              },
              onLyricsDocument(doc, sdk) {
                sdk.state.set({ text: doc.lines[0].content });
                sdk.playback.next();
              }
            });
        "#).unwrap();
        let dispatch = |event, payload, grants| {
            mgr.dispatch("guest", "org.example.reader", 1,
                WorkerScript::Installed(path.clone()), grants, event, payload, None)
        };
        let grants = perms(&["queue.read", "lyrics.read", "playback.control"]);
        let request = dispatch("action", json!({}), &grants).await;
        assert!(request.ok);
        assert_eq!(request.effects.len(), 2);
        assert_eq!(request.denied_effects, ["DUPLICATE_READ: queue.getPage"]);
        fs::remove_file(&path).unwrap();
        let data = json!({
            "queuePage": { "entries": [{"entryId": "e-2"}] },
            "lyricsDocument": { "lines": [{"content": "测试行"}] }
        });
        let limited = perms(&["queue.read"]);
        let denied = dispatch("data", data.clone(), &limited).await;
        assert_eq!(denied.error.as_deref(), Some("PLUGIN_DENIED: lyrics.read"));
        let response = dispatch("data", data, &grants).await;
        assert!(response.ok);
        assert_eq!(response.view_state["entry"], "e-2");
        assert_eq!(response.view_state["text"], "测试行");
        assert!(response.effects.is_empty());
        assert_eq!(response.denied_effects, [
            "DATA_REENTRANT: queue.getPage",
            "DATA_REENTRANT: playback.next"
        ]);
        mgr.stop_all().await;
        let missing = dispatch("action", json!({}), &grants).await;
        assert_eq!(missing.error.as_deref(), Some("WORKER_SCRIPT_MISSING"));
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn pl04_executes_practice_mode_script_ab_loop_storage_and_track_reset() {
        let dir = temp_storage();
        let mgr = PluginRuntimeManager::new(dir.clone());
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();

        let practice_js = include_str!("../../../src/extensions/practiceWorker.js");

        let p = perms(&["playback.read", "playback.rangeLoop", "storage.own"]);
        rt.block_on(async {
            let res_a = mgr
                .dispatch(
                    "account-7",
                    "org.example.practice-mode",
                    1,
                    practice_js,
                    &p,
                    "action",
                    json!({ "command": "setA", "snapshot": { "currentEntryId": "e-10", "playId": "p1", "positionMs": 12000 } }),
                    None,
                )
                .await;
            assert!(res_a.ok);
            assert_eq!(res_a.view_state.get("pointAMs"), Some(&json!(12000)));
            assert!(res_a.denied_effects.is_empty());

            let paused = mgr
                .dispatch(
                    "account-7",
                    "org.example.practice-mode",
                    1,
                    practice_js,
                    &p,
                    "snapshot",
                    json!({ "currentEntryId": "e-10", "playId": "p1", "playing": false }),
                    None,
                )
                .await;
            assert_eq!(paused.view_state.get("pointAMs"), Some(&json!(12000)));

            let res_b = mgr
                .dispatch(
                    "account-7",
                    "org.example.practice-mode",
                    1,
                    practice_js,
                    &p,
                    "action",
                    json!({ "command": "setB", "snapshot": { "currentEntryId": "e-10", "playId": "p1", "positionMs": 28000 } }),
                    None,
                )
                .await;
            assert!(res_b.ok);
            assert_eq!(res_b.effects.len(), 1);
            assert_eq!(res_b.effects[0].kind, "playback.setRangeLoop");
            assert_eq!(res_b.effects[0].payload["expectedEntryId"], "e-10");
            assert_eq!(res_b.effects[0].payload["startMs"], 12000);
            assert_eq!(res_b.effects[0].payload["endMs"], 28000);

            assert!(dir.join("account-7").join("org.example.practice-mode.json").is_file());
            assert!(!dir.join("guest").join("org.example.practice-mode.json").is_file());

            let active = mgr
                .dispatch(
                    "account-7",
                    "org.example.practice-mode",
                    1,
                    practice_js,
                    &p,
                    "snapshot",
                    json!({
                        "currentEntryId": "e-10", "playId": "p1",
                        "rangeLoop": {
                            "ownerId": "org.example.practice-mode",
                            "startMs": 12000, "endMs": 27500
                        }
                    }),
                    None,
                )
                .await;
            assert_eq!(active.view_state.get("pointBMs"), Some(&json!(27500)));
            let cleared = mgr
                .dispatch(
                    "account-7",
                    "org.example.practice-mode",
                    1,
                    practice_js,
                    &p,
                    "snapshot",
                    json!({ "currentEntryId": "e-10", "playId": "p1", "rangeLoop": null }),
                    None,
                )
                .await;
            assert_eq!(cleared.view_state.get("pointAMs"), Some(&Value::Null));
            assert_eq!(cleared.view_state.get("pointBMs"), Some(&Value::Null));
            let switched = mgr
                .dispatch(
                    "account-7",
                    "org.example.practice-mode",
                    1,
                    practice_js,
                    &p,
                    "snapshot",
                    json!({ "currentEntryId": "e-11", "playId": "p2" }),
                    None,
                )
                .await;
            assert_eq!(switched.view_state.get("pointAMs"), Some(&Value::Null));
            assert_eq!(switched.view_state.get("trackEntryId"), Some(&json!("e-11")));

            mgr.stop_instance("org.example.practice-mode").await;
            assert_eq!(mgr.stats().await.active_instances, 0);
        });
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn update_guard_releases_old_actor_and_rejects_late_dispatches() {
        let dir = temp_storage();
        let mgr = PluginRuntimeManager::new(dir.clone());
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let script = "__ypmRegister({ onAction: function () {} });";
        let permissions = perms(&["playback.read"]);

        rt.block_on(async {
            for (plugin_id, update_fails) in [
                ("org.example.update-success", false),
                ("org.example.update-rollback", true),
            ] {
                let old_epoch = mgr.capture_dispatch_epoch(plugin_id).unwrap();
                let first = mgr
                    .dispatch_at_epoch(
                        "guest",
                        plugin_id,
                        1,
                        old_epoch,
                        script,
                        &permissions,
                        "action",
                        json!({}),
                        None,
                    )
                    .await;
                assert!(first.ok);
                assert_eq!(mgr.stats().await.active_instances, 1);

                let late_epoch = mgr.capture_dispatch_epoch(plugin_id).unwrap();
                let guard = mgr.block_plugin_for_update(plugin_id).unwrap();
                assert_eq!(
                    mgr.capture_dispatch_epoch(plugin_id).unwrap_err(),
                    "PLUGIN_UPDATING"
                );

                let during_update = mgr
                    .dispatch_at_epoch(
                        "guest",
                        plugin_id,
                        1,
                        late_epoch,
                        script,
                        &permissions,
                        "action",
                        json!({}),
                        None,
                    )
                    .await;
                assert_eq!(during_update.error.as_deref(), Some("PLUGIN_UPDATING"));

                mgr.stop_instance(plugin_id).await;
                assert_eq!(mgr.stats().await.active_instances, 0);

                let transaction_result: Result<(), String> = if update_fails {
                    Err("MIGRATION_FAILED".into())
                } else {
                    Ok(())
                };
                assert_eq!(transaction_result.is_err(), update_fails);
                drop(guard);

                let late = mgr
                    .dispatch_at_epoch(
                        "guest",
                        plugin_id,
                        1,
                        late_epoch,
                        script,
                        &permissions,
                        "action",
                        json!({}),
                        None,
                    )
                    .await;
                assert_eq!(late.error.as_deref(), Some("STALE_INSTANCE"));
                assert_eq!(mgr.stats().await.active_instances, 0);

                let current_epoch = mgr.capture_dispatch_epoch(plugin_id).unwrap();
                let current_generation = if update_fails { 1 } else { 2 };
                let restarted = mgr
                    .dispatch_at_epoch(
                        "guest",
                        plugin_id,
                        current_generation,
                        current_epoch,
                        script,
                        &permissions,
                        "action",
                        json!({}),
                        None,
                    )
                    .await;
                assert!(restarted.ok);
                assert_eq!(mgr.stats().await.active_instances, 1);

                mgr.stop_instance(plugin_id).await;
                assert_eq!(mgr.stats().await.active_instances, 0);
            }
        });
        let _ = fs::remove_dir_all(dir);
    }
}
