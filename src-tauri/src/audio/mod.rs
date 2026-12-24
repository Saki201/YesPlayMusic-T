//! W1 Windows Rust 原生音频后端对外入口与 Tauri IPC 命令。
//!
//! 桌面端启用纯 Rust Symphonia 解码 + Win32 WASAPI 共享输出；
//! 移动端保留轻量占位命令返回 `UNSUPPORTED`，等待 A1 接入 Android Media3。

#[cfg(all(desktop, feature = "audio-benchmark"))]
mod benchmark;
#[cfg(desktop)]
pub mod decoder;
#[cfg(desktop)]
pub mod dsp;
#[cfg(desktop)]
pub mod engine;
#[cfg(desktop)]
pub mod ring;
#[cfg(desktop)]
pub mod source;
#[cfg(desktop)]
mod spectrum;
#[cfg(desktop)]
mod timeline;
#[cfg(desktop)]
pub mod wasapi;

#[cfg(desktop)]
use engine::{
    AudioCapabilities, AudioSignalChain, ClockReading, NativeAudioEngine, PrepareRequest,
    PreparedSlot,
};
use tauri::AppHandle;
#[cfg(desktop)]
use tauri::Manager;
#[cfg(desktop)]
use timeline::RangeLoop;
#[cfg(desktop)]
use wasapi::AudioDeviceInfo;

#[cfg(desktop)]
pub fn init(app: &AppHandle) {
    app.manage(NativeAudioEngine::new());
}

#[cfg(not(desktop))]
pub fn init(_app: &AppHandle) {}

#[cfg(desktop)]
#[tauri::command]
pub fn audio_get_capabilities(app: AppHandle) -> AudioCapabilities {
    app.state::<NativeAudioEngine>().capabilities()
}

#[cfg(not(desktop))]
#[tauri::command]
pub fn audio_get_capabilities() -> serde_json::Value {
    serde_json::json!({ "backend": "unavailable", "available": false })
}

#[cfg(desktop)]
#[tauri::command]
pub async fn audio_list_devices(app: AppHandle) -> Vec<AudioDeviceInfo> {
    tokio::task::spawn_blocking(move || app.state::<NativeAudioEngine>().list_devices())
        .await
        .unwrap_or_default()
}

#[cfg(not(desktop))]
#[tauri::command]
pub async fn audio_list_devices() -> Vec<serde_json::Value> {
    Vec::new()
}

#[cfg(desktop)]
#[tauri::command]
pub fn audio_get_signal_chain(app: AppHandle) -> Option<AudioSignalChain> {
    app.state::<NativeAudioEngine>().signal_chain()
}

#[cfg(not(desktop))]
#[tauri::command]
pub fn audio_get_signal_chain() -> Option<serde_json::Value> {
    None
}

#[cfg(desktop)]
#[tauri::command]
pub async fn audio_preopen(
    app: AppHandle,
    device_id: Option<String>,
) -> Option<engine::OutputLease> {
    tokio::task::spawn_blocking(move || app.state::<NativeAudioEngine>().preopen(device_id))
        .await
        .ok()
        .flatten()
}

#[cfg(desktop)]
#[tauri::command]
pub async fn audio_cancel_preopen(app: AppHandle, lease_id: u64) {
    let _ = tokio::task::spawn_blocking(move || {
        app.state::<NativeAudioEngine>().cancel_preopen(lease_id)
    })
    .await;
}

#[cfg(not(desktop))]
#[tauri::command]
pub fn audio_preopen() -> Option<u64> {
    None
}

#[cfg(not(desktop))]
#[tauri::command]
pub fn audio_cancel_preopen() {}

#[cfg(desktop)]
#[tauri::command]
pub async fn audio_prepare(app: AppHandle, req: PrepareRequest) -> Result<PreparedSlot, String> {
    #[cfg(feature = "audio-benchmark")]
    let entered = std::time::Instant::now();
    let rt = tokio::runtime::Handle::current();
    let cancelled = app
        .state::<NativeAudioEngine>()
        .begin_prepare(req.request_id);
    let prepare = move || {
        app.state::<NativeAudioEngine>()
            .prepare(&app, req, rt, cancelled)
    };
    #[cfg(feature = "audio-benchmark")]
    return benchmark::measure(entered, prepare, |reply| &mut reply.dispatch).await;
    #[cfg(not(feature = "audio-benchmark"))]
    tokio::task::spawn_blocking(prepare)
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(not(desktop))]
#[tauri::command]
pub async fn audio_prepare() -> Result<serde_json::Value, String> {
    Err("UNSUPPORTED".into())
}

#[cfg(desktop)]
#[tauri::command]
pub async fn audio_cancel_prepare(app: AppHandle, request_id: u64) {
    app.state::<NativeAudioEngine>()
        .cancel_prepare(Some(request_id));
}

#[cfg(not(desktop))]
#[tauri::command]
pub fn audio_cancel_prepare() {}

#[cfg(desktop)]
#[tauri::command]
pub async fn audio_start(app: AppHandle, slot_id: String) -> Result<ClockReading, String> {
    #[cfg(feature = "audio-benchmark")]
    let entered = std::time::Instant::now();
    let start = move || app.state::<NativeAudioEngine>().start(&slot_id);
    #[cfg(feature = "audio-benchmark")]
    return benchmark::measure(entered, start, |reply| &mut reply.dispatch).await;
    #[cfg(not(feature = "audio-benchmark"))]
    tokio::task::spawn_blocking(start)
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(not(desktop))]
#[tauri::command]
pub fn audio_start() -> Result<serde_json::Value, String> {
    Err("UNSUPPORTED".into())
}

#[cfg(desktop)]
#[tauri::command]
pub async fn audio_schedule_transition(
    app: AppHandle,
    from_slot_id: String,
    to_slot_id: String,
    fade_ms: u32,
) -> Result<ClockReading, String> {
    tokio::task::spawn_blocking(move || {
        app.state::<NativeAudioEngine>()
            .schedule_transition(&from_slot_id, &to_slot_id, fade_ms)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[cfg(not(desktop))]
#[tauri::command]
pub fn audio_schedule_transition() -> Result<serde_json::Value, String> {
    Err("UNSUPPORTED".into())
}

#[cfg(desktop)]
#[tauri::command]
pub async fn audio_cancel_transition(
    app: AppHandle,
    slot_id: String,
) -> Result<ClockReading, String> {
    tokio::task::spawn_blocking(move || {
        app.state::<NativeAudioEngine>().cancel_transition(&slot_id)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[cfg(not(desktop))]
#[tauri::command]
pub fn audio_cancel_transition() -> Result<serde_json::Value, String> {
    Err("UNSUPPORTED".into())
}

#[cfg(desktop)]
#[tauri::command]
pub async fn audio_pause(app: AppHandle, slot_id: String) -> Result<ClockReading, String> {
    tokio::task::spawn_blocking(move || app.state::<NativeAudioEngine>().pause(&slot_id))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(not(desktop))]
#[tauri::command]
pub fn audio_pause() -> Result<serde_json::Value, String> {
    Err("UNSUPPORTED".into())
}

#[cfg(desktop)]
#[tauri::command]
pub async fn audio_seek(
    app: AppHandle,
    slot_id: String,
    position_ms: u64,
    seek_seq: u64,
) -> Result<u64, String> {
    tokio::task::spawn_blocking(move || {
        app.state::<NativeAudioEngine>()
            .seek(&slot_id, position_ms, seek_seq)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(not(desktop))]
#[tauri::command]
pub async fn audio_seek() -> Result<u64, String> {
    Err("UNSUPPORTED".into())
}

#[cfg(desktop)]
#[tauri::command]
pub async fn audio_set_range_loop(
    app: AppHandle,
    slot_id: String,
    rule: Option<RangeLoop>,
) -> Result<u64, String> {
    tokio::task::spawn_blocking(move || {
        app.state::<NativeAudioEngine>()
            .set_range_loop(&slot_id, rule)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(not(desktop))]
#[tauri::command]
pub fn audio_set_range_loop() -> Result<u64, String> {
    Err("UNSUPPORTED".into())
}

#[cfg(desktop)]
#[tauri::command]
pub fn audio_set_gain(
    app: AppHandle,
    slot_id: Option<String>,
    volume: f32,
    muted: bool,
    fade_ms: Option<u32>,
) -> Result<(), String> {
    app.state::<NativeAudioEngine>().set_gain(
        slot_id.as_deref(),
        volume,
        muted,
        fade_ms.unwrap_or(0),
    )
}

#[cfg(not(desktop))]
#[tauri::command]
pub fn audio_set_gain() {}

#[cfg(desktop)]
#[tauri::command]
pub fn audio_configure_dsp(
    app: AppHandle,
    eq_enabled: bool,
    eq_gains: Vec<f32>,
    normalization_db: f32,
) {
    app.state::<NativeAudioEngine>()
        .configure_dsp(eq_enabled, &eq_gains, normalization_db);
}

#[cfg(not(desktop))]
#[tauri::command]
pub fn audio_configure_dsp() {}

#[cfg(desktop)]
#[tauri::command]
pub fn audio_select_device(app: AppHandle, device_id: Option<String>) {
    app.state::<NativeAudioEngine>()
        .set_preferred_device(device_id);
}

#[cfg(not(desktop))]
#[tauri::command]
pub fn audio_select_device() {}

#[cfg(desktop)]
#[tauri::command]
pub fn audio_read_clock(app: AppHandle, slot_id: String) -> Result<ClockReading, String> {
    app.state::<NativeAudioEngine>().read_clock(&slot_id)
}

#[cfg(not(desktop))]
#[tauri::command]
pub fn audio_read_clock() -> Result<serde_json::Value, String> {
    Err("UNSUPPORTED".into())
}

#[cfg(desktop)]
#[tauri::command]
pub async fn audio_read_spectrum(
    app: AppHandle,
    window: tauri::WebviewWindow,
    slot_id: String,
) -> Option<Vec<u8>> {
    if window.label() != "main" {
        return None;
    }
    app.state::<NativeAudioEngine>().read_spectrum(&slot_id)
}

#[cfg(not(desktop))]
#[tauri::command]
pub fn audio_read_spectrum() -> Option<Vec<u8>> {
    None
}

#[cfg(desktop)]
#[tauri::command]
pub async fn audio_dispose(app: AppHandle, slot_id: Option<String>) -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        app.state::<NativeAudioEngine>().dispose(slot_id.as_deref())
    })
    .await
    .map_err(|e| format!("RELEASE_FAILED: {e}"))?
}

#[cfg(not(desktop))]
#[tauri::command]
pub async fn audio_dispose() {}
