//! Android 无头 JNI 桥接：供 `NativePlaybackService` 在无 Activity 环境下直接初始化 Rust 内核。
//!
//! 绑定固定 Kotlin 包名 `com.qier222.ypm.bridge.NativeRustBridge`，避免不同 `applicationId`
//! 下划线转义差异导致 `UnsatisfiedLinkError`。所有导出方法均捕获 Rust panic 并返回结构化 JSON。

use crate::playback::headless::{
    HeadlessPlaybackCore, HeadlessResolveRequest, HeadlessSaveRequest,
};
use jni::objects::{JClass, JString};
use jni::sys::jstring;
use jni::JNIEnv;
use serde_json::{json, Value};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

struct BridgeState {
    runtime: tokio::runtime::Runtime,
    core: Mutex<Option<Arc<HeadlessPlaybackCore>>>,
    init_cancelled: AtomicBool,
}

static BRIDGE: OnceLock<BridgeState> = OnceLock::new();

fn bridge() -> Result<&'static BridgeState, String> {
    if let Some(state) = BRIDGE.get() {
        return Ok(state);
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("ypm-android-headless")
        .enable_all()
        .build()
        .map_err(|e| format!("初始化无头 Tokio 运行时失败: {e}"))?;
    let _ = BRIDGE.set(BridgeState {
        runtime,
        core: Mutex::new(None),
        init_cancelled: AtomicBool::new(false),
    });
    BRIDGE
        .get()
        .ok_or_else(|| "无头运行桥不可用".to_string())
}

fn read_jstring(env: &mut JNIEnv<'_>, s: JString<'_>) -> Result<String, String> {
    if s.is_null() {
        return Ok(String::new());
    }
    env.get_string(&s)
        .map(|js| js.into())
        .map_err(|e| format!("JNI 字符串读取失败: {e}"))
}

fn into_jstring(env: &mut JNIEnv<'_>, value: Value) -> jstring {
    let text = value.to_string();
    env.new_string(text)
        .map(|s| s.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

fn run_json<F>(env: &mut JNIEnv<'_>, f: F) -> jstring
where
    F: FnOnce(&mut JNIEnv<'_>) -> Result<Value, String>,
{
    let result = catch_unwind(AssertUnwindSafe(|| f(env)));
    let payload = match result {
        Ok(Ok(data)) => json!({ "ok": true, "data": data }),
        Ok(Err(error)) => json!({ "ok": false, "error": error }),
        Err(_) => json!({ "ok": false, "error": "RUST_PANIC" }),
    };
    into_jstring(env, payload)
}

#[no_mangle]
pub extern "system" fn Java_com_qier222_ypm_bridge_NativeRustBridge_nativeInit(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    data_dir: JString<'_>,
    scope: JString<'_>,
    cookie: JString<'_>,
) -> jstring {
    run_json(&mut env, |env| {
        let state = bridge()?;
        state.init_cancelled.store(false, Ordering::Release);
        let dir = PathBuf::from(read_jstring(env, data_dir)?);
        let scope_str = read_jstring(env, scope)?;
        let cookie_str = read_jstring(env, cookie)?;
        let (core, init) =
            HeadlessPlaybackCore::init(dir, scope_str, cookie_str, &state.init_cancelled)?;
        let previous = state.core.lock().unwrap_or_else(|e| e.into_inner()).replace(Arc::new(core));
        if let Some(previous) = previous { previous.shutdown(); }
        serde_json::to_value(init).map_err(|e| e.to_string())
    })
}

#[no_mangle]
pub extern "system" fn Java_com_qier222_ypm_bridge_NativeRustBridge_nativeCancelInit(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
) {
    if let Some(state) = BRIDGE.get() {
        state.init_cancelled.store(true, Ordering::Release);
    }
}

#[no_mangle]
pub extern "system" fn Java_com_qier222_ypm_bridge_NativeRustBridge_nativeUpdateSession(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    scope: JString<'_>,
    cookie: JString<'_>,
) -> jstring {
    run_json(&mut env, |env| {
        let state = bridge()?;
        let scope_str = read_jstring(env, scope)?;
        let cookie_str = read_jstring(env, cookie)?;
        let core = state
            .core
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or_else(|| "NOT_INITIALIZED".to_string())?;
        let res = core.update_session(scope_str, cookie_str)?;
        serde_json::to_value(res).map_err(|e| e.to_string())
    })
}

#[no_mangle]
pub extern "system" fn Java_com_qier222_ypm_bridge_NativeRustBridge_nativeLoadCheckpoint(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
) -> jstring {
    run_json(&mut env, |_env| {
        let state = bridge()?;
        let core = state
            .core
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or_else(|| "NOT_INITIALIZED".to_string())?;
        let checkpoint = core.load_checkpoint()?;
        serde_json::to_value(checkpoint).map_err(|e| e.to_string())
    })
}

#[no_mangle]
pub extern "system" fn Java_com_qier222_ypm_bridge_NativeRustBridge_nativeSaveCheckpoint(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    payload_json: JString<'_>,
) -> jstring {
    run_json(&mut env, |env| {
        let state = bridge()?;
        let raw = read_jstring(env, payload_json)?;
        let req: HeadlessSaveRequest =
            serde_json::from_str(&raw).map_err(|e| format!("存档参数非法: {e}"))?;
        let core = state
            .core
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or_else(|| "NOT_INITIALIZED".to_string())?;
        core.save_checkpoint(req)?;
        Ok(json!({ "saved": true }))
    })
}

#[no_mangle]
pub extern "system" fn Java_com_qier222_ypm_bridge_NativeRustBridge_nativeCheckpointWriter(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    token: JString<'_>,
    epoch: jni::sys::jlong,
) -> jstring {
    run_json(&mut env, |env| {
        let state = bridge()?;
        let token = read_jstring(env, token)?;
        let core = state.core.lock().unwrap_or_else(|e| e.into_inner()).clone()
            .ok_or("NOT_INITIALIZED")?;
        let epoch = core.checkpoint_writer(&token, (epoch > 0).then_some(epoch as u64))?;
        Ok(json!({ "writerEpoch": epoch }))
    })
}

#[no_mangle]
pub extern "system" fn Java_com_qier222_ypm_bridge_NativeRustBridge_nativeResolveTrack(
    mut env: JNIEnv<'_>,
    _class: JClass<'_>,
    req_json: JString<'_>,
) -> jstring {
    run_json(&mut env, |env| {
        let state = bridge()?;
        let raw = read_jstring(env, req_json)?;
        let req: HeadlessResolveRequest =
            serde_json::from_str(&raw).map_err(|e| format!("解析参数非法: {e}"))?;
        let core = state
            .core
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or_else(|| "NOT_INITIALIZED".to_string())?;
        let resolved = state.runtime.block_on(core.resolve_track(req))?;
        serde_json::to_value(resolved).map_err(|e| e.to_string())
    })
}

#[no_mangle]
pub extern "system" fn Java_com_qier222_ypm_bridge_NativeRustBridge_nativeShutdown(
    _env: JNIEnv<'_>,
    _class: JClass<'_>,
) {
    if let Some(state) = BRIDGE.get() {
        state.init_cancelled.store(true, Ordering::Release);
        if let Some(core) = state.core.lock().unwrap_or_else(|e| e.into_inner()).take() {
            core.shutdown();
        }
    }
}
