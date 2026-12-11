//! 专业多线程批量下载队列 + 按音质下载 + 自动写入 ID3/FLAC/M4A 标签与内嵌封面/歌词 + 按列表分目录
//!
//! 设计要点：
//! - 单一调度器串行提交队列状态，并发上限（1~8，默认 3）动态生效，独立世代号 `run_gen`
//!   与任务取消令牌确保暂停/取消/重启绝不竞态覆盖已发布文件；
//! - 音源解析遵循统一兜底链路：网易云官方（`/song/url/v1` + 试听拦截 + 自动降级）
//!   → LX 自定义源（QuickJS 沙箱 `wy` 源，后台低优先级不堵播歌）→ UNM 流式解灰（零 Base64 内存膨胀）；
//! - 全部出站请求（音频流、封面图）均经 `net_guard` 逐跳防 SSRF；
//! - 累积首部字节做严格容器魔数探测（FLAC / MP3 / M4A / Ogg Vorbis / Opus / WAV / AAC），
//!   拦截 HTML/JSON 报错页；支持同源 ETag/长度校验下的 HTTP 206 断点续传；
//! - 受限阻塞并发（Semaphore=2）执行 `image` 封面标准化与 `lofty 0.22` 标签写入（ID3v2 / VorbisComments / MP4），
//!   避免挤占 Tokio 工作线程；全部写入并校验通过后再原子重命名发布（Windows 严防保留设备名与目录穿越；
//!   Android 先在应用私有目录打标签，再发事件由 Kotlin MediaStore `IS_PENDING` 发布至系统公共音乐目录）。

use lofty::config::{ParseOptions, WriteOptions};
use lofty::file::{FileType, TaggedFileExt};
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::probe::Probe;
use lofty::tag::{Accessor, ItemKey, Tag, TagExt, TagType};
use ncm_api_rs::Query;
use md5::{Digest, Md5};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fs::{self, OpenOptions};
use std::io::{self, Cursor, ErrorKind, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};
#[cfg(desktop)]
use tauri_plugin_dialog::DialogExt;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::sync::{watch, Notify, Semaphore};

use crate::lx_source::{self, RequestPriority};
use crate::net_guard::{self, SafeRequestSpec};
use crate::settings::{self, Settings};

const MAX_AUDIO_DOWNLOAD_BYTES: u64 = 350 * 1024 * 1024;
const MAX_COVER_DOWNLOAD_BYTES: usize = 10 * 1024 * 1024;
const MAX_COVER_DIMENSION: u32 = 1200;
const CONTAINER_PROBE_MIN_BYTES: usize = 16 * 1024;
const PROGRESS_EMIT_INTERVAL_MS: u64 = 350;
const QUEUE_FILE_NAME: &str = "download-queue.json";

const WINDOWS_RESERVED_NAMES: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadConfig {
    /// 下载根目录；留空使用平台默认目录
    #[serde(default)]
    pub dir: String,
    /// 目标音质：auto | hires | lossless | exhigh | higher | standard
    #[serde(default = "default_quality")]
    pub quality: String,
    /// 最大并发下载数（1..=8）
    #[serde(default = "default_concurrency")]
    pub concurrency: usize,
    /// 目录组织模式：list（按列表分目录）| artist_album（按歌手/专辑）| flat（根目录平铺）
    #[serde(default = "default_folder_mode")]
    pub folder_mode: String,
    /// 文件命名格式：artist-title | title-artist | index-artist-title
    #[serde(default = "default_filename_format")]
    pub file_name_format: String,
    #[serde(default = "default_true")]
    pub embed_cover: bool,
    #[serde(default = "default_true")]
    pub embed_lyric: bool,
    #[serde(default)]
    pub save_lrc_file: bool,
    #[serde(default = "default_true")]
    pub merge_trans_lyric: bool,
    #[serde(default)]
    pub auto_scan_local: bool,
}

fn default_quality() -> String {
    "lossless".to_string()
}
fn default_concurrency() -> usize {
    3
}
fn default_folder_mode() -> String {
    "list".to_string()
}
fn default_filename_format() -> String {
    "artist-title".to_string()
}
fn default_true() -> bool {
    true
}

impl Default for DownloadConfig {
    fn default() -> Self {
        Self {
            dir: String::new(),
            quality: default_quality(),
            concurrency: default_concurrency(),
            folder_mode: default_folder_mode(),
            file_name_format: default_filename_format(),
            embed_cover: true,
            embed_lyric: true,
            save_lrc_file: false,
            merge_trans_lyric: true,
            auto_scan_local: false,
        }
    }
}

impl DownloadConfig {
    fn normalized(mut self) -> Self {
        self.concurrency = self.concurrency.clamp(1, 8);
        if !matches!(
            self.quality.as_str(),
            "auto" | "hires" | "lossless" | "exhigh" | "higher" | "standard"
        ) {
            self.quality = default_quality();
        }
        if !matches!(self.folder_mode.as_str(), "list" | "artist_album" | "flat") {
            self.folder_mode = default_folder_mode();
        }
        if !matches!(
            self.file_name_format.as_str(),
            "artist-title" | "title-artist" | "index-artist-title"
        ) {
            self.file_name_format = default_filename_format();
        }
        self
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadTask {
    pub id: String,
    pub track_id: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    #[serde(default)]
    pub track_number: Option<u32>,
    #[serde(default)]
    pub year: Option<u32>,
    #[serde(default)]
    pub duration_ms: u64,
    #[serde(default)]
    pub cover_url: String,
    #[serde(default)]
    pub list_name: String,
    #[serde(default)]
    pub list_index: Option<u32>,
    /// 入队时锁定的单任务目录组织模式（不污染全局配置）
    #[serde(default)]
    pub folder_mode: String,
    pub requested_quality: String,
    #[serde(default)]
    pub actual_quality: String,
    #[serde(default)]
    pub source_label: String,
    /// queued | resolving | downloading | tagging | publishing | paused | completed | failed | cancelled
    pub status: String,
    #[serde(default)]
    pub downloaded_bytes: u64,
    #[serde(default)]
    pub total_bytes: u64,
    #[serde(default)]
    pub speed_bytes_per_sec: u64,
    #[serde(default)]
    pub percent: f32,
    #[serde(default)]
    pub saved_path: String,
    #[serde(default)]
    pub relative_dir: String,
    #[serde(default)]
    pub ext: String,
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub wrote_cover: bool,
    #[serde(default)]
    pub wrote_lyric: bool,
    #[serde(default)]
    pub wrote_lrc_file: bool,
    #[serde(default)]
    pub android_uri: String,
    /// Android MediaStore 发布持久化状态："" | "pending" | "published" | "failed"
    #[serde(default)]
    pub android_publish_state: String,
    #[serde(default)]
    pub android_publish_mime: String,
    #[serde(default)]
    pub android_publish_name: String,
    /// Android MediaStore 单次发布幂等令牌（重启续发与去重依据）
    #[serde(default)]
    pub android_publish_token: String,
    #[serde(default)]
    pub created_at: u64,
    #[serde(default)]
    pub finished_at: u64,
    #[serde(default)]
    pub run_gen: u64,
    /// 发布日志记录路径及文件身份，恢复时仅清理仍属于本次发布的文件。
    #[serde(default)]
    pub pending_publish_audio: String,
    #[serde(default)]
    pub pending_publish_audio_len: u64,
    #[serde(default)]
    pub pending_publish_audio_id: String,
    #[serde(default)]
    pub pending_publish_audio_md5: String,
    #[serde(default)]
    pending_publish_audio_source: PathBuf,
    #[serde(default)]
    pub pending_publish_lrc: String,
    #[serde(default)]
    pub pending_publish_lrc_len: u64,
    #[serde(default)]
    pub pending_publish_lrc_id: String,
    #[serde(default)]
    pub pending_publish_lrc_md5: String,
    #[serde(default)]
    pending_publish_audio_temp: Option<PublishTemp>,
    #[serde(default)]
    pending_publish_lrc_temp: Option<PublishTemp>,
    #[serde(default)]
    pending_publish_root: PathBuf,
    /// 断点续传校验元信息（仅同 URL + 同重定向落地 URL + 强 ETag + 总长一致且严格 206 时续传）
    #[serde(default)]
    pub resume_url: String,
    #[serde(default)]
    pub resume_final_url: String,
    #[serde(default)]
    pub resume_etag: String,
    #[serde(default)]
    pub resume_total_bytes: u64,
    #[serde(default)]
    pub resume_part_file: String,
    #[serde(default)]
    pub raw_track: Value,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct PublishTemp {
    path: PathBuf,
    id: String,
    #[serde(default)]
    pre_create: bool,
    #[serde(default)]
    len: Option<u64>,
    #[serde(default)]
    md5: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DownloadTaskView<'a> {
    id: &'a str,
    track_id: &'a str,
    title: &'a str,
    artist: &'a str,
    album: &'a str,
    track_number: Option<u32>,
    year: Option<u32>,
    duration_ms: u64,
    cover_url: &'a str,
    list_name: &'a str,
    list_index: Option<u32>,
    folder_mode: &'a str,
    requested_quality: &'a str,
    actual_quality: &'a str,
    source_label: &'a str,
    status: &'a str,
    downloaded_bytes: u64,
    total_bytes: u64,
    speed_bytes_per_sec: u64,
    percent: f32,
    saved_path: &'a str,
    relative_dir: &'a str,
    ext: &'a str,
    error: &'a str,
    wrote_cover: bool,
    wrote_lyric: bool,
    wrote_lrc_file: bool,
    android_uri: &'a str,
    android_publish_state: &'a str,
    android_publish_mime: &'a str,
    android_publish_name: &'a str,
    android_publish_token: &'a str,
    created_at: u64,
    finished_at: u64,
    run_gen: u64,
}

impl<'a> From<&'a DownloadTask> for DownloadTaskView<'a> {
    fn from(task: &'a DownloadTask) -> Self {
        Self {
            id: &task.id,
            track_id: &task.track_id,
            title: &task.title,
            artist: &task.artist,
            album: &task.album,
            track_number: task.track_number,
            year: task.year,
            duration_ms: task.duration_ms,
            cover_url: &task.cover_url,
            list_name: &task.list_name,
            list_index: task.list_index,
            folder_mode: &task.folder_mode,
            requested_quality: &task.requested_quality,
            actual_quality: &task.actual_quality,
            source_label: &task.source_label,
            status: &task.status,
            downloaded_bytes: task.downloaded_bytes,
            total_bytes: task.total_bytes,
            speed_bytes_per_sec: task.speed_bytes_per_sec,
            percent: task.percent,
            saved_path: &task.saved_path,
            relative_dir: &task.relative_dir,
            ext: &task.ext,
            error: &task.error,
            wrote_cover: task.wrote_cover,
            wrote_lyric: task.wrote_lyric,
            wrote_lrc_file: task.wrote_lrc_file,
            android_uri: &task.android_uri,
            android_publish_state: &task.android_publish_state,
            android_publish_mime: &task.android_publish_mime,
            android_publish_name: &task.android_publish_name,
            android_publish_token: &task.android_publish_token,
            created_at: task.created_at,
            finished_at: task.finished_at,
            run_gen: task.run_gen,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DownloadStatePayload<'a> {
    #[serde(rename = "rev")]
    rev: u64,
    #[serde(rename = "progressRev")]
    progress_rev: u64,
    config: DownloadConfig,
    effective_dir: String,
    summary: DownloadSummary,
    tasks: Vec<DownloadTaskView<'a>>,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct DownloadSummary {
    active: usize,
    completed: usize,
    failed: usize,
    total: usize,
    total_speed: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DownloadProgressDelta<'a> {
    #[serde(rename = "rev")]
    rev: u64,
    #[serde(rename = "baseStateRev")]
    base_state_rev: u64,
    summary: DownloadSummary,
    updates: Vec<DownloadProgressUpdate<'a>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DownloadProgressUpdate<'a> {
    id: &'a str,
    status: &'a str,
    downloaded_bytes: u64,
    total_bytes: u64,
    speed_bytes_per_sec: u64,
    percent: f32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnqueueTrackInput {
    pub id: Value,
    pub name: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default)]
    pub album: String,
    #[serde(default)]
    pub track_number: Option<u32>,
    #[serde(default)]
    pub year: Option<u32>,
    #[serde(default)]
    pub duration_ms: u64,
    #[serde(default)]
    pub cover_url: String,
    #[serde(default)]
    pub list_index: Option<u32>,
    #[serde(default)]
    pub raw_track: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnqueueBatchRequest {
    pub tracks: Vec<EnqueueTrackInput>,
    #[serde(default)]
    pub list_name: String,
    #[serde(default)]
    pub quality: Option<String>,
    #[serde(default)]
    pub folder_mode: Option<String>,
    #[serde(default)]
    pub cookie: Option<String>,
}

struct CoordinatorState {
    state_rev: u64,
    progress_rev: u64,
    tasks: Vec<DownloadTask>,
    running_count: usize,
    active_workers: HashSet<String>,
    pending_resume: HashSet<String>,
    deferred_part_cleanup: HashMap<String, String>,
    active_cancels: HashMap<String, (u64, watch::Sender<bool>)>,
}

impl CoordinatorState {
    fn new() -> Self {
        Self {
            state_rev: 0,
            progress_rev: 0,
            tasks: Vec::new(),
            running_count: 0,
            active_workers: HashSet::new(),
            pending_resume: HashSet::new(),
            deferred_part_cleanup: HashMap::new(),
            active_cancels: HashMap::new(),
        }
    }
}

static NEXT_TASK_SEQ: AtomicU64 = AtomicU64::new(1);

fn generate_unique_task_id(track_id: &str, ts: u64) -> String {
    let seq = NEXT_TASK_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut rnd = [0u8; 4];
    rand::thread_rng().fill_bytes(&mut rnd);
    format!("dl_{track_id}_{ts}_{seq}_{}", hex::encode(rnd))
}

/// 生成独立、定长（16 hex）且绝不被截断的暂存文件名标识
fn stage_key_for_task(task_id: &str) -> String {
    let digest = Md5::digest(task_id.as_bytes());
    hex::encode(&digest[..8])
}

#[cfg(target_os = "android")]
fn generate_publish_token() -> String {
    let seq = NEXT_TASK_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut rnd = [0u8; 8];
    rand::thread_rng().fill_bytes(&mut rnd);
    format!("pub_{seq}_{}", hex::encode(rnd))
}

static COORDINATOR: LazyLock<Mutex<CoordinatorState>> =
    LazyLock::new(|| Mutex::new(CoordinatorState::new()));
static PROGRESS_ACTIVE: LazyLock<watch::Sender<bool>> = LazyLock::new(|| watch::channel(false).0);
static SCHEDULER_NOTIFY: LazyLock<Arc<Notify>> = LazyLock::new(|| Arc::new(Notify::new()));
// Android 端限制并发写标签为 1，避免多首大体积无损 FLAC 同时在 lofty 中展开造成内存峰值过高
#[cfg(target_os = "android")]
static TAGGING_SEM: LazyLock<Arc<Semaphore>> = LazyLock::new(|| Arc::new(Semaphore::new(1)));
#[cfg(not(target_os = "android"))]
static TAGGING_SEM: LazyLock<Arc<Semaphore>> = LazyLock::new(|| Arc::new(Semaphore::new(2)));
static ACTIVE_COOKIE: LazyLock<Mutex<String>> = LazyLock::new(|| Mutex::new(String::new()));
static APP_CELL: OnceLock<AppHandle> = OnceLock::new();
// 序列化结构变更与 WAL 事务，COORDINATOR 仅保护短时内存访问。
static QUEUE_TRANSACTION: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
static RECOVERY: LazyLock<watch::Sender<Option<Result<(), String>>>> =
    LazyLock::new(|| watch::channel(None).0);

async fn ensure_recovered() -> Result<(), String> {
    let mut ready = RECOVERY.subscribe();
    let ready = ready
        .wait_for(Option::is_some)
        .await
        .map_err(|err| format!("下载队列恢复状态不可用: {err}"))?;
    ready.as_ref().expect("已等待恢复结果").clone()
}

async fn queue_transaction() -> Result<tokio::sync::MutexGuard<'static, ()>, String> {
    ensure_recovered().await?;
    Ok(QUEUE_TRANSACTION.lock().await)
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn load_config(app: &AppHandle) -> DownloadConfig {
    app.state::<Settings>()
        .get_root("downloadConfig")
        .and_then(|v| serde_json::from_value::<DownloadConfig>(v).ok())
        .unwrap_or_default()
        .normalized()
}

fn save_config(app: &AppHandle, cfg: &DownloadConfig) -> Result<(), String> {
    let val = serde_json::to_value(cfg).map_err(|e| format!("序列化下载配置失败: {e}"))?;
    app.state::<Settings>().try_set_root("downloadConfig", val)
}

fn queue_file_path(app: &AppHandle) -> PathBuf {
    settings::app_data_dir(app).join(QUEUE_FILE_NAME)
}

fn staging_dir(app: &AppHandle) -> PathBuf {
    settings::app_data_dir(app).join("download-staging")
}

pub fn resolve_download_root(app: &AppHandle, cfg: &DownloadConfig) -> PathBuf {
    #[cfg(desktop)]
    {
        let custom = cfg.dir.trim();
        if !custom.is_empty() {
            return PathBuf::from(custom);
        }
        if let Some(portable) = settings::portable_data_dir() {
            return portable.join("downloads");
        }
        app.path()
            .audio_dir()
            .or_else(|_| app.path().download_dir())
            .unwrap_or_else(|_| settings::app_data_dir(app))
            .join("YesPlayMusic-T")
    }
    #[cfg(not(desktop))]
    {
        let _ = cfg;
        // Android 始终先写应用私有目录并完成打标签，再经 MediaStore IS_PENDING 发布至公共 Music/YesPlayMusic-T
        settings::app_data_dir(app).join("downloads")
    }
}

fn persist_queue_snapshot(app: &AppHandle, tasks: &[DownloadTask]) -> Result<(), String> {
    let bytes = serde_json::to_vec(tasks).map_err(|e| format!("序列化下载队列失败: {e}"))?;
    settings::atomic_write_bytes(&queue_file_path(app), &bytes)
}

async fn persist_queue(app: &AppHandle) -> Result<(), String> {
    let app = app.clone();
    tokio::task::spawn_blocking(move || {
        let tasks = COORDINATOR.lock().unwrap().tasks.clone();
        persist_queue_snapshot(&app, &tasks)
    })
    .await
    .map_err(|err| format!("下载队列写入线程异常退出: {err}"))?
}

async fn persist_queue_best_effort(app: &AppHandle) {
    if let Err(e) = persist_queue(app).await {
        eprintln!("[download] 持久化下载队列失败: {e}");
    }
}

fn is_active(status: &str) -> bool {
    matches!(
        status,
        "queued" | "resolving" | "downloading" | "tagging" | "publishing"
    )
}

#[cfg(target_os = "windows")]
pub(crate) fn has_active_tasks() -> bool {
    COORDINATOR
        .lock()
        .unwrap()
        .tasks
        .iter()
        .any(|task| is_active(&task.status))
}

fn summarize(tasks: &[DownloadTask]) -> DownloadSummary {
    let mut summary = DownloadSummary {
        total: tasks.len(),
        ..Default::default()
    };
    for task in tasks {
        match task.status.as_str() {
            "completed" => summary.completed += 1,
            "failed" => summary.failed += 1,
            status if is_active(status) => {
                summary.active += 1;
                summary.total_speed = summary.total_speed.saturating_add(task.speed_bytes_per_sec);
            }
            _ => {}
        }
    }
    summary
}

fn build_state_payload(app: &AppHandle, advance: bool) -> Value {
    let config = load_config(app);
    let effective_dir = resolve_download_root(app, &config)
        .to_string_lossy()
        .into_owned();
    let mut coord = COORDINATOR.lock().unwrap();
    if advance {
        coord.state_rev += 1;
    }
    serde_json::to_value(state_payload(&coord, config, effective_dir))
        .expect("下载队列 IPC 数据可序列化")
}

fn state_payload(
    coord: &CoordinatorState,
    config: DownloadConfig,
    effective_dir: String,
) -> DownloadStatePayload<'_> {
    DownloadStatePayload {
        rev: coord.state_rev,
        progress_rev: coord.progress_rev,
        config,
        effective_dir,
        summary: summarize(&coord.tasks),
        tasks: coord.tasks.iter().map(DownloadTaskView::from).collect(),
    }
}

fn emit_state(app: &AppHandle) -> Value {
    let payload = build_state_payload(app, true);
    let _ = app.emit("download-state", &payload);
    let active = payload["summary"]["active"].as_u64().unwrap_or(0) > 0;
    PROGRESS_ACTIVE.send_if_modified(|current| {
        if *current == active {
            return false;
        }
        *current = active;
        true
    });
    #[cfg(target_os = "windows")]
    if !active {
        crate::schedule_tray_suspend(app);
    }
    payload
}

fn progress_delta(rev: u64, base_state_rev: u64, tasks: &[DownloadTask]) -> DownloadProgressDelta<'_> {
    DownloadProgressDelta {
        rev,
        base_state_rev,
        summary: summarize(tasks),
        updates: tasks
            .iter()
            .filter(|task| {
                matches!(
                    task.status.as_str(),
                    "resolving" | "downloading" | "tagging" | "publishing"
                )
            })
            .map(|task| DownloadProgressUpdate {
                id: &task.id,
                status: &task.status,
                downloaded_bytes: task.downloaded_bytes,
                total_bytes: task.total_bytes,
                speed_bytes_per_sec: task.speed_bytes_per_sec,
                percent: task.percent,
            })
            .collect(),
    }
}

fn emit_progress(app: &AppHandle) {
    // 确保增量引用的结构版本与任务列表属于同一个队列事务。
    let Ok(_transaction) = QUEUE_TRANSACTION.try_lock() else {
        return;
    };
    let payload = next_progress_payload(&mut COORDINATOR.lock().unwrap());
    if let Some(payload) = payload {
        let _ = app.emit("download-progress", payload);
    }
}

fn next_progress_payload(coord: &mut CoordinatorState) -> Option<Value> {
    let rev = coord.progress_rev + 1;
    let delta = progress_delta(rev, coord.state_rev, &coord.tasks);
    if delta.updates.is_empty() {
        return None;
    }
    let payload = serde_json::to_value(delta).ok()?;
    coord.progress_rev = rev;
    Some(payload)
}

fn current_cookie() -> String {
    ACTIVE_COOKIE.lock().unwrap().clone()
}

/// 仅当存在非空 `MUSIC_U` 凭据时视为已登录账号，避免仅含 `NMTID`/`__csrf` 的游客跳过匿名外链
pub fn has_login_cookie(cookie: &str) -> bool {
    cookie.split(';').any(|part| {
        let trimmed = part.trim();
        if let Some((k, v)) = trimmed.split_once('=') {
            k.trim() == "MUSIC_U" && !v.trim().is_empty()
        } else {
            false
        }
    })
}

fn current_proxy_uri(app: &AppHandle) -> Option<String> {
    app.state::<Settings>()
        .get_root("proxy")
        .and_then(|v| v.as_str().map(String::from))
        .filter(|s| !s.trim().is_empty())
}

// =========================================================================
// 路径与文件名安全清洗（Windows 保留设备名 / 非法字符 / 目录穿越防护）
// =========================================================================

pub fn sanitize_path_segment(raw: &str, fallback: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let mut trimmed = cleaned.trim().trim_matches(['.', ' ']).to_string();
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return fallback.to_string();
    }
    // 截断至安全单段字符长度，避免 Windows MAX_PATH 问题
    trimmed = trimmed.chars().take(100).collect::<String>().trim_end_matches(['.', ' ']).to_string();
    if trimmed.is_empty() {
        return fallback.to_string();
    }
    // Windows 保留设备名防护（CON / NUL / COM1 / LPT1 等，包括带扩展名形式）
    let stem_upper = trimmed
        .split('.')
        .next()
        .unwrap_or(&trimmed)
        .trim()
        .to_ascii_uppercase();
    if WINDOWS_RESERVED_NAMES.contains(&stem_upper.as_str()) {
        trimmed = format!("_{trimmed}");
    }
    trimmed
}

/// 根据目录组织规则计算目标子目录（相对路径片段列表）与基础文件名
pub fn build_target_rel_dir_and_stem(
    task: &DownloadTask,
    cfg: &DownloadConfig,
) -> (Vec<String>, String) {
    let safe_artist = sanitize_path_segment(&task.artist, "未知歌手");
    let safe_title = sanitize_path_segment(&task.title, "未知歌曲");
    let safe_album = sanitize_path_segment(&task.album, "未知专辑");

    let effective_folder_mode = if matches!(
        task.folder_mode.as_str(),
        "list" | "artist_album" | "flat"
    ) {
        task.folder_mode.as_str()
    } else {
        cfg.folder_mode.as_str()
    };

    let rel_parts: Vec<String> = match effective_folder_mode {
        "flat" => Vec::new(),
        "artist_album" => vec![safe_artist.clone(), safe_album],
        _ => {
            // 默认 list 模式：按歌单/专辑/列表分目录
            let list_seg = if task.list_name.trim().is_empty() {
                "单曲下载".to_string()
            } else {
                sanitize_path_segment(&task.list_name, "单曲下载")
            };
            vec![list_seg]
        }
    };

    let stem = match cfg.file_name_format.as_str() {
        "title-artist" => sanitize_path_segment(&format!("{safe_title} - {safe_artist}"), "track"),
        "index-artist-title" => {
            if let Some(idx) = task.list_index.filter(|&n| n > 0) {
                sanitize_path_segment(&format!("{idx:02} - {safe_artist} - {safe_title}"), "track")
            } else {
                sanitize_path_segment(&format!("{safe_artist} - {safe_title}"), "track")
            }
        }
        _ => sanitize_path_segment(&format!("{safe_artist} - {safe_title}"), "track"),
    };

    (rel_parts, stem)
}

/// 校验并创建目标目录，确保无任何父级跳跃（..）或符号链接逃逸出下载根目录
fn ensure_safe_target_dir(root: &Path, rel_parts: &[String]) -> Result<PathBuf, String> {
    fs::create_dir_all(root).map_err(|e| format!("创建下载根目录失败: {e}"))?;
    let canon_root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let mut cur = canon_root.clone();
    for part in rel_parts {
        let safe = sanitize_path_segment(part, "列表");
        let p = Path::new(&safe);
        if p.components()
            .any(|c| !matches!(c, Component::Normal(_)))
        {
            return Err(format!("非法子目录名: {part}"));
        }
        cur.push(&safe);
        if cur.exists() {
            if let Ok(meta) = fs::symlink_metadata(&cur) {
                if meta.file_type().is_symlink() {
                    return Err(format!("拒绝写入符号链接目录: {}", cur.display()));
                }
            }
        } else {
            fs::create_dir_all(&cur).map_err(|e| format!("创建列表子目录失败: {e}"))?;
        }
        if let Ok(canon_cur) = fs::canonicalize(&cur) {
            if !canon_cur.starts_with(&canon_root) {
                return Err("目标目录超出下载根目录安全范围".to_string());
            }
        }
    }
    Ok(cur)
}

#[derive(Debug)]
enum ExactPublishErr {
    AlreadyExists,
    Fatal(String),
}

#[cfg(windows)]
fn rename_without_overwrite(source: &Path, dest: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVE_FILE_FLAGS};

    let wide = |path: &Path| path.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    let source = wide(source);
    let dest = wide(dest);
    // 两个路径均为有效的零结尾字符串。标志为零，禁止覆盖目标和跨盘隐式复制。
    unsafe {
        MoveFileExW(
            PCWSTR(source.as_ptr()),
            PCWSTR(dest.as_ptr()),
            MOVE_FILE_FLAGS(0),
        )
    }
    .map_err(|err| io::Error::from_raw_os_error(err.code().0 & 0xffff))
}

#[cfg(any(target_os = "linux", target_os = "android", target_vendor = "apple"))]
fn rename_without_overwrite(source: &Path, dest: &Path) -> io::Result<()> {
    use rustix::fs::{renameat_with, RenameFlags, CWD};
    renameat_with(CWD, source, CWD, dest, RenameFlags::NOREPLACE).map_err(Into::into)
}

#[cfg(not(any(windows, target_os = "linux", target_os = "android", target_vendor = "apple")))]
fn rename_without_overwrite(_source: &Path, _dest: &Path) -> io::Result<()> {
    Err(io::Error::new(
        ErrorKind::Unsupported,
        "文件系统不支持无覆盖发布",
    ))
}

#[cfg(windows)]
fn windows_file_info(
    file: &fs::File,
) -> io::Result<windows::Win32::Storage::FileSystem::BY_HANDLE_FILE_INFORMATION> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::{Foundation::HANDLE, Storage::FileSystem::GetFileInformationByHandle};

    let mut info = Default::default();
    // 文件仍持有有效句柄，输出缓冲区与 Win32 结构一致。
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info) }
        .map_err(|err| io::Error::from_raw_os_error(err.code().0 & 0xffff))?;
    Ok(info)
}

#[cfg(windows)]
fn windows_identity(info: &windows::Win32::Storage::FileSystem::BY_HANDLE_FILE_INFORMATION) -> String {
    let vol = info.dwVolumeSerialNumber;
    let idx = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
    format!("win:{vol:08x}:{idx:016x}")
}

#[cfg(windows)]
fn path_file_info(
    path: &Path,
) -> io::Result<windows::Win32::Storage::FileSystem::BY_HANDLE_FILE_INFORMATION> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT};

    let file = OpenOptions::new()
        .access_mode(0)
        .custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).0)
        .open(path)?;
    windows_file_info(&file)
}

#[cfg(unix)]
fn unix_identity(meta: &fs::Metadata) -> String {
    use std::os::unix::fs::MetadataExt;

    format!("unix:{:016x}:{:016x}", meta.dev(), meta.ino())
}

fn file_identity(path: &Path) -> Option<String> {
    #[cfg(windows)]
    {
        path_file_info(path).ok().map(|info| windows_identity(&info))
    }
    #[cfg(unix)]
    {
        fs::symlink_metadata(path).ok().map(|meta| unix_identity(&meta))
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = path;
        None
    }
}

fn volume_identity(path: &Path) -> io::Result<u64> {
    #[cfg(windows)]
    {
        Ok(u64::from(path_file_info(path)?.dwVolumeSerialNumber))
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        Ok(fs::metadata(path)?.dev())
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = path;
        Err(io::Error::from(ErrorKind::Unsupported))
    }
}

#[derive(Clone, Copy)]
enum TempKind {
    Audio,
    Lrc,
}

impl TempKind {
    fn prefix(self) -> &'static str {
        match self {
            Self::Audio => ".ypm-pub-",
            Self::Lrc => ".ypm-lrc-",
        }
    }
}

fn file_md5_stream(file: &mut fs::File) -> io::Result<String> {
    std::io::Seek::seek(file, std::io::SeekFrom::Start(0))?;
    let mut hasher = Md5::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn file_md5_path(path: &Path) -> io::Result<String> {
    let mut file = fs::File::open(path)?;
    file_md5_stream(&mut file)
}

fn is_owned_publish_temp_name(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let rest = name
        .strip_prefix(".ypm-pub-")
        .or_else(|| name.strip_prefix(".ypm-lrc-"));
    let Some(stem) = rest.and_then(|s| s.strip_suffix(".tmp")) else {
        return false;
    };
    stem.len() == 32 && stem.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// 在创建文件之前先预登记随机暂存路径，并在拿到句柄后登记稳定身份，杜绝崩溃残留。
fn stage_publish_file(
    dir: &Path,
    kind: TempKind,
    write: impl FnOnce(&mut fs::File) -> io::Result<()>,
    mut register: impl FnMut(&PublishTemp) -> Result<(), String>,
) -> Result<PublishTemp, String> {
    #[cfg(windows)]
    use std::os::windows::{ffi::OsStrExt, fs::OpenOptionsExt};
    #[cfg(windows)]
    use windows::Win32::Storage::FileSystem::{
        SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_NORMAL,
    };

    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(windows)]
    options.attributes(FILE_ATTRIBUTE_HIDDEN.0);
    let (target_tmp, mut file) = loop {
        let mut random = [0u8; 16];
        rand::thread_rng().fill_bytes(&mut random);
        let path = dir.join(format!("{}{}.tmp", kind.prefix(), hex::encode(random)));
        register(&PublishTemp {
            path: path.clone(),
            id: String::new(),
            pre_create: true,
            len: None,
            md5: String::new(),
        })?;
        match options.open(&path) {
            Ok(file) => break (path, file),
            Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(format!("创建发布暂存文件失败: {err}")),
        }
    };
    #[cfg(windows)]
    let id = windows_file_info(&file).ok().map(|info| windows_identity(&info));
    #[cfg(unix)]
    let id = file.metadata().ok().map(|meta| unix_identity(&meta));
    #[cfg(not(any(windows, unix)))]
    let id: Option<String> = None;
    let id = id.ok_or_else(|| "无法验证发布暂存文件的身份".to_string())?;
    let mut temp = PublishTemp {
        path: target_tmp,
        id,
        pre_create: false,
        len: None,
        md5: String::new(),
    };
    if let Err(err) = register(&temp) {
        drop(file);
        recover_publish_temp(&temp, Some(dir));
        return Err(err);
    }
    write(&mut file).map_err(|err| format!("写入发布暂存文件失败: {err}"))?;
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        // 硬链接共享文件属性，发布前去掉临时文件的隐藏标记。
        let wide = temp.path.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
        if file_identity(&temp.path).as_deref() != Some(&temp.id) {
            return Err("发布暂存文件已被替换".to_string());
        }
        unsafe { SetFileAttributesW(PCWSTR(wide.as_ptr()), FILE_ATTRIBUTE_NORMAL) }
            .map_err(|err| format!("更新发布暂存文件属性失败: {err}"))?;
    }
    file.sync_all().map_err(|err| format!("刷盘发布暂存文件失败: {err}"))?;
    drop(file);
    if let (Ok(meta), Ok(md5)) = (fs::symlink_metadata(&temp.path), file_md5_path(&temp.path)) {
        temp.len = Some(meta.len());
        temp.md5 = md5;
    }
    Ok(temp)
}

/// 返回是否通过重命名消耗了暂存路径。
fn publish_file(source: &Path, dest: &Path, expected_id: &str) -> io::Result<bool> {
    if file_identity(source).as_deref() != Some(expected_id) {
        return Err(io::Error::new(ErrorKind::InvalidData, "待发布文件已被替换"));
    }
    match fs::hard_link(source, dest) {
        Ok(()) => Ok(false),
        Err(err) if err.kind() == ErrorKind::AlreadyExists => Err(err),
        Err(_) => rename_without_overwrite(source, dest).map(|()| true),
    }
}

/// 在 WAL 预登记的路径上发布。音频冲突时恢复已发布的歌词，以便重用原暂存文件。
fn publish_exact_dest_pair_atomic(
    audio_source: &Path,
    mut lrc_temp: Option<&mut PublishTemp>,
    task: &DownloadTask,
    root: &Path,
) -> Result<(), ExactPublishErr> {
    let classify = |err: io::Error, label| {
        if err.kind() == ErrorKind::AlreadyExists {
            ExactPublishErr::AlreadyExists
        } else {
            ExactPublishErr::Fatal(format!("原子发布{label}失败: {err}"))
        }
    };
    let lrc_dest = Path::new(&task.pending_publish_lrc);
    let lrc_moved = if let Some(temp) = lrc_temp.as_deref() {
        publish_file(&temp.path, lrc_dest, &temp.id).map_err(|err| classify(err, "歌词"))?
    } else {
        false
    };
    if let Err(err) = publish_file(
        audio_source,
        Path::new(&task.pending_publish_audio),
        &task.pending_publish_audio_id,
    ) {
        if let Some(temp) = lrc_temp.as_deref_mut().filter(|_| err.kind() == ErrorKind::AlreadyExists) {
            let restored = if lrc_moved {
                let owns_lrc = file_identity(lrc_dest).as_deref() == Some(&temp.id)
                    || (!task.pending_publish_lrc_md5.is_empty()
                        && fs::symlink_metadata(lrc_dest)
                            .is_ok_and(|m| m.is_file() && m.len() == task.pending_publish_lrc_len)
                        && file_md5_path(lrc_dest).ok().as_deref()
                            == Some(task.pending_publish_lrc_md5.as_str()));
                if owns_lrc && rename_without_overwrite(lrc_dest, &temp.path).is_ok() {
                    if let Some(new_id) = file_identity(&temp.path) {
                        temp.id = new_id;
                    }
                    true
                } else {
                    false
                }
            } else {
                recover_pending_file(
                    lrc_dest,
                    Some(root),
                    task.pending_publish_lrc_len,
                    &temp.id,
                    &task.pending_publish_lrc_md5,
                )
            };
            if !restored {
                return Err(ExactPublishErr::Fatal("音频同名冲突后无法恢复歌词暂存".to_string()));
            }
        }
        return Err(classify(err, "音频"));
    }
    Ok(())
}

fn publish_destinations<'a>(
    dir: &'a Path,
    stem: &'a str,
    ext: &'a str,
    with_lrc: bool,
) -> impl Iterator<Item = (PathBuf, Option<PathBuf>)> + 'a {
    (0..=999).map(move |idx| {
        let stem = if idx == 0 {
            stem.to_string()
        } else {
            format!("{stem} ({})", idx + 1)
        };
        let audio = dir.join(format!("{stem}.{ext}"));
        let lrc = with_lrc.then(|| dir.join(format!("{stem}.lrc")));
        (audio, lrc)
    })
}

// =========================================================================
// 音频容器魔数探测（累积首部字节后严格识别真实容器，拦截 HTML/JSON 报错页）
// =========================================================================

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProbedContainer {
    pub ext: &'static str,
    pub mime: &'static str,
}

pub fn probe_audio_container(bytes: &[u8]) -> Result<ProbedContainer, String> {
    if bytes.len() < 12 {
        return Err("音频数据过短，不是有效音频文件".to_string());
    }
    let mut off = 0usize;
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        off = 3;
    }
    while off < bytes.len().min(32) && matches!(bytes[off], b' ' | b'\t' | b'\r' | b'\n') {
        off += 1;
    }
    if off + 1 < bytes.len() {
        let c0 = bytes[off];
        let c1 = bytes[off + 1];
        if c0 == b'<' && (c1 == b'!' || c1 == b'?' || c1.is_ascii_alphabetic()) {
            return Err("上游返回了 HTML/XML 错误页而非音频流".to_string());
        }
        if (c0 == b'{' || c0 == b'[')
            && matches!(c1, b'"' | b'{' | b'[' | b'}' | b']')
        {
            return Err("上游返回了 JSON 错误响应而非音频流".to_string());
        }
    }

    // fLaC
    if bytes.starts_with(b"fLaC") {
        return Ok(ProbedContainer {
            ext: "flac",
            mime: "audio/flac",
        });
    }

    // ID3v2（通常是 MP3，少数 FLAC 外层包 ID3v2）
    if bytes.starts_with(b"ID3") && bytes.len() >= 10 {
        let tag_size = (((bytes[6] & 0x7f) as usize) << 21)
            | (((bytes[7] & 0x7f) as usize) << 14)
            | (((bytes[8] & 0x7f) as usize) << 7)
            | ((bytes[9] & 0x7f) as usize);
        let payload_off = 10 + tag_size;
        if payload_off + 4 <= bytes.len() && &bytes[payload_off..payload_off + 4] == b"fLaC" {
            return Ok(ProbedContainer {
                ext: "flac",
                mime: "audio/flac",
            });
        }
        return Ok(ProbedContainer {
            ext: "mp3",
            mime: "audio/mpeg",
        });
    }

    // ISO BMFF / M4A / MP4
    if bytes.len() >= 8 && &bytes[4..8] == b"ftyp" {
        return Ok(ProbedContainer {
            ext: "m4a",
            mime: "audio/mp4",
        });
    }

    // Ogg 容器：细判 Opus / Vorbis / Ogg-FLAC
    if bytes.starts_with(b"OggS") {
        let window = &bytes[..bytes.len().min(128)];
        if window.windows(8).any(|w| w == b"OpusHead") {
            return Ok(ProbedContainer {
                ext: "opus",
                mime: "audio/opus",
            });
        }
        if window.windows(7).any(|w| w == b"\x01vorbis") {
            return Ok(ProbedContainer {
                ext: "ogg",
                mime: "audio/ogg",
            });
        }
        if window.windows(5).any(|w| w == b"\x7fFLAC") {
            return Ok(ProbedContainer {
                ext: "flac",
                mime: "audio/flac",
            });
        }
        return Ok(ProbedContainer {
            ext: "ogg",
            mime: "audio/ogg",
        });
    }

    // RIFF....WAVE
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE" {
        return Ok(ProbedContainer {
            ext: "wav",
            mime: "audio/wav",
        });
    }

    // MPEG Audio / ADTS AAC 帧同步
    if bytes[0] == 0xFF && (bytes[1] & 0xE0) == 0xE0 {
        // Layer bits == 00 => ADTS AAC；Layer != 00 => MPEG Audio (MP3/MP2)
        if (bytes[1] & 0x06) == 0x00 && (bytes[1] & 0xF6) == 0xF0 {
            return Ok(ProbedContainer {
                ext: "aac",
                mime: "audio/aac",
            });
        }
        return Ok(ProbedContainer {
            ext: "mp3",
            mime: "audio/mpeg",
        });
    }

    Err("无法识别的音频容器格式".to_string())
}

// =========================================================================
// 歌词拉取与翻译合并（标准 LRC 格式，兼容本地音乐读回）
// =========================================================================

fn parse_lrc_line_ts(line: &str) -> Option<(String, String)> {
    let trimmed = line.trim();
    if !trimmed.starts_with('[') {
        return None;
    }
    let close = trimmed.find(']')?;
    let tag = &trimmed[1..close];
    let (m_str, rest) = tag.split_once(':')?;
    if !m_str.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let secs_part = rest.split('.').next().unwrap_or(rest);
    if !secs_part.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let text = trimmed[close + 1..].trim().to_string();
    Some((format!("[{tag}]"), text))
}

fn normalize_ts_key(tag: &str) -> Option<u64> {
    let inner = tag.trim_matches(|c| c == '[' || c == ']');
    let (m_s, s_part) = inner.split_once(':')?;
    let mins: u64 = m_s.parse().ok()?;
    let (s_s, ms_s) = match s_part.split_once('.') {
        Some((s, ms)) => (s, ms),
        None => (s_part, "0"),
    };
    let secs: u64 = s_s.parse().ok()?;
    let ms: u64 = match ms_s.len() {
        0 => 0,
        1 => ms_s.parse::<u64>().ok()? * 100,
        2 => ms_s.parse::<u64>().ok()? * 10,
        _ => ms_s[..3].parse::<u64>().ok()?,
    };
    Some(mins * 60_000 + secs * 1000 + ms)
}

/// 将网易云逐字 YRC 转为标准 LRC（仅在缺少常规 lrc.lyric 时回退使用）
fn convert_yrc_to_lrc(yrc: &str) -> String {
    let mut lines = Vec::new();
    for raw in yrc.lines() {
        let trimmed = raw.trim();
        if !trimmed.starts_with('[') {
            continue;
        }
        let Some(close) = trimmed.find(']') else {
            continue;
        };
        let header = &trimmed[1..close];
        let Some((start_str, _dur)) = header.split_once(',') else {
            continue;
        };
        let Ok(start_ms) = start_str.trim().parse::<u64>() else {
            continue;
        };
        let body = &trimmed[close + 1..];
        let mut text = String::new();
        let mut chars = body.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '(' {
                while let Some(inner) = chars.next() {
                    if inner == ')' {
                        break;
                    }
                }
            } else {
                text.push(c);
            }
        }
        let mins = start_ms / 60_000;
        let secs = (start_ms % 60_000) / 1000;
        let cs = (start_ms % 1000) / 10;
        lines.push(format!("[{mins:02}:{secs:02}.{cs:02}]{}", text.trim()));
    }
    lines.join("\n")
}

pub fn merge_lrc_with_translation(orig_lrc: &str, trans_lrc: &str) -> String {
    if trans_lrc.trim().is_empty() {
        return orig_lrc.trim().to_string();
    }
    let mut trans_map: BTreeMap<u64, String> = BTreeMap::new();
    for line in trans_lrc.lines() {
        if let Some((tag, text)) = parse_lrc_line_ts(line) {
            if !text.is_empty() {
                if let Some(ms) = normalize_ts_key(&tag) {
                    trans_map.insert(ms, text);
                }
            }
        }
    }
    if trans_map.is_empty() {
        return orig_lrc.trim().to_string();
    }
    let mut out = Vec::new();
    for line in orig_lrc.lines() {
        out.push(line.to_string());
        if let Some((tag, text)) = parse_lrc_line_ts(line) {
            if text.is_empty() {
                continue;
            }
            if let Some(ms) = normalize_ts_key(&tag) {
                // 允许 ±80ms 时间轴对齐误差
                if let Some((_, t_text)) = trans_map
                    .range(ms.saturating_sub(80)..=ms.saturating_add(80))
                    .next()
                {
                    out.push(format!("{tag}{t_text}"));
                }
            }
        }
    }
    out.join("\n")
}

async fn fetch_track_lyric(
    track_id: &str,
    cookie: &str,
    proxy: Option<&str>,
    merge_trans: bool,
) -> Option<String> {
    let client = crate::server::ncm_client();
    let mut q = Query::new().param("id", track_id);
    if !cookie.is_empty() {
        q = q.cookie(cookie);
    }
    if let Some(p) = proxy.filter(|s| !s.trim().is_empty()) {
        q.proxy = Some(p.to_string());
    }
    let resp = match client.lyric_new(&q).await {
        Ok(r) => r.body,
        Err(_) => client.lyric(&q).await.ok()?.body,
    };
    let mut base = resp
        .pointer("/lrc/lyric")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    if base.is_empty() {
        let yrc = resp
            .pointer("/yrc/lyric")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if !yrc.trim().is_empty() {
            base = convert_yrc_to_lrc(yrc);
        }
    }
    if base.is_empty() {
        return None;
    }
    if merge_trans {
        let trans = resp
            .pointer("/tlyric/lyric")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        Some(merge_lrc_with_translation(&base, trans))
    } else {
        Some(base)
    }
}

// =========================================================================
// 封面拉取标准化 + lofty 0.22 标签写入（ID3v2 / FLAC / M4A / Ogg）
// =========================================================================

type CoverArt = Arc<(Vec<u8>, MimeType)>;
type CoverCacheEntry = Arc<tokio::sync::Mutex<Option<CoverArt>>>;
type CoverCache = VecDeque<(String, CoverCacheEntry)>;
static COVER_CACHE: Mutex<CoverCache> = Mutex::new(VecDeque::new());

async fn fetch_cover_image(cover_url: &str, proxy: Option<&str>) -> Option<CoverArt> {
    let trimmed = cover_url.trim();
    if trimmed.is_empty() || trimmed.starts_with('/') {
        return None;
    }
    let https_url = if let Some(rest) = trimmed.strip_prefix("http://") {
        format!("https://{rest}")
    } else {
        trimmed.to_string()
    };
    let final_url = if https_url.contains("music.126.net") && !https_url.contains("param=") {
        format!("{https_url}?param=800y800")
    } else {
        https_url
    };

    // 合并同一专辑封面的并发请求，只缓存成功的标准化结果。
    let entry = {
        let mut cache = COVER_CACHE.lock().unwrap();
        let entry = cache
            .iter()
            .position(|(url, _)| url == &final_url)
            .and_then(|index| cache.remove(index))
            .unwrap_or_else(|| (final_url.clone(), Arc::default()));
        let result = entry.1.clone();
        cache.push_back(entry);
        if cache.len() > 8 {
            cache.pop_front();
        }
        result
    };
    let mut cached = entry.lock().await;
    if cached.is_none() {
        *cached = download_cover(&final_url, proxy).await.map(Arc::new);
    }
    cached.clone()
}

async fn download_cover(url: &str, proxy: Option<&str>) -> Option<(Vec<u8>, MimeType)> {
    let spec = SafeRequestSpec::short(
        url.to_owned(),
        Duration::from_secs(20),
        proxy.map(String::from),
    );
    let (mut resp, _) = net_guard::execute_safe_request(spec).await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    if let Some(len) = resp.content_length() {
        if len > MAX_COVER_DOWNLOAD_BYTES as u64 {
            return None;
        }
    }
    let mut raw = Vec::new();
    while let Some(chunk) = resp.chunk().await.ok()? {
        if raw.len().saturating_add(chunk.len()) > MAX_COVER_DOWNLOAD_BYTES {
            return None;
        }
        raw.extend_from_slice(&chunk);
    }
    if raw.len() < 16 {
        return None;
    }

    // 放入受限阻塞任务标准化图片格式与分辨率（WebP/超大分辨率自动转 <=1200px JPEG，确保全播放器兼容）
    let _permit = TAGGING_SEM.acquire().await.ok()?;
    tokio::task::spawn_blocking(move || normalize_cover_bytes(raw))
        .await
        .ok()
        .flatten()
}

fn normalize_cover_bytes(raw: Vec<u8>) -> Option<(Vec<u8>, MimeType)> {
    let reader = || image::ImageReader::new(Cursor::new(&raw)).with_guessed_format();
    let probe = reader().ok()?;
    let format = probe.format()?;
    let (w, h) = probe.into_dimensions().ok()?;
    if w == 0 || h == 0 || w > 8192 || h > 8192 {
        return None;
    }
    let needs_resize = w > MAX_COVER_DIMENSION || h > MAX_COVER_DIMENSION;
    let is_jpeg_or_png = matches!(format, image::ImageFormat::Jpeg | image::ImageFormat::Png);

    // 尺寸与格式已达标时直接零解码返回，避免为大图分配高达 256MB 的 RGBA 峰值缓冲区
    if is_jpeg_or_png && !needs_resize && raw.len() <= 2 * 1024 * 1024 {
        let mime = if format == image::ImageFormat::Png {
            MimeType::Png
        } else {
            MimeType::Jpeg
        };
        return Some((raw, mime));
    }

    let mut decoder = reader().ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(128 * 1024 * 1024);
    decoder.limits(limits);
    let img = decoder.decode().ok()?;
    let processed = if needs_resize {
        img.resize(
            MAX_COVER_DIMENSION,
            MAX_COVER_DIMENSION,
            image::imageops::FilterType::Triangle,
        )
    } else {
        img
    };
    let mut out = Cursor::new(Vec::new());
    let rgb = processed.to_rgb8();
    let mut encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 88);
    encoder.encode_image(&rgb).ok()?;
    Some((out.into_inner(), MimeType::Jpeg))
}

#[derive(Clone, Debug)]
pub struct AudioTagInput {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub track_number: Option<u32>,
    pub year: Option<u32>,
    pub cover: Option<CoverArt>,
    pub lyric: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct AudioTagOutcome {
    pub wrote_cover: bool,
    pub wrote_lyric: bool,
}

/// 仅读取文件前 `max_bytes` 字节，避免大无损 FLAC 续传探测整文件进内存
async fn read_file_prefix(path: &Path, max_bytes: usize) -> Vec<u8> {
    let Ok(f) = tokio::fs::File::open(path).await else {
        return Vec::new();
    };
    let mut buf = Vec::with_capacity(max_bytes.min(CONTAINER_PROBE_MIN_BYTES));
    let _ = f.take(max_bytes as u64).read_to_end(&mut buf).await;
    buf
}

/// 规避 lofty 0.22.4 在极少数「仅含 STREAMINFO 且无后续块」的裸 FLAC 上写标签触发索引越界：
/// 仅先读取文件前 42 字节做快速检查；绝大多数正常 FLAC 直接零开销返回，
/// 仅命中裸 STREAMINFO 时以流式复制方式插入 8 字节末尾 PADDING 块（不把整首大 FLAC 读进内存）。
fn ensure_flac_writable_metadata_layout(path: &Path) -> Result<(), String> {
    let mut hdr = [0u8; 42];
    {
        let mut f = fs::File::open(path).map_err(|e| format!("打开音频文件失败: {e}"))?;
        if f.read_exact(&mut hdr).is_err() {
            return Ok(());
        }
    }
    if &hdr[0..4] != b"fLaC" || (hdr[4] & 0x80) == 0 || (hdr[4] & 0x7F) != 0 {
        return Ok(());
    }

    hdr[4] &= 0x7F; // STREAMINFO 不再是最后一个 metadata block
    let padding_block: [u8; 8] = [0x81, 0x00, 0x00, 0x04, 0, 0, 0, 0];
    let tmp_path = path.with_extension(format!(
        "flac-norm.{}.tmp",
        NEXT_TASK_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let copy_res = (|| -> std::io::Result<()> {
        let mut src = fs::File::open(path)?;
        std::io::Seek::seek(&mut src, std::io::SeekFrom::Start(42))?;
        let mut dst = fs::File::create(&tmp_path)?;
        dst.write_all(&hdr)?;
        dst.write_all(&padding_block)?;
        std::io::copy(&mut src, &mut dst)?;
        dst.flush()?;
        Ok(())
    })();
    if let Err(e) = copy_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("规范化 FLAC 块结构失败: {e}"));
    }
    if let Err(e) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!("替换规范化 FLAC 失败: {e}"));
    }
    Ok(())
}

/// 使用 lofty 0.22 向音频文件写入标准 ID3v2.3 / FLAC VorbisComments / MP4 标签与内嵌封面/歌词
pub fn write_audio_tags_blocking(
    path: &Path,
    input: &AudioTagInput,
) -> Result<AudioTagOutcome, String> {
    let _ = ensure_flac_writable_metadata_layout(path);

    let probed = Probe::open(path)
        .map_err(|e| format!("打开音频文件失败: {e}"))?
        .guess_file_type()
        .map_err(|e| format!("探测音频类型失败: {e}"))?;
    let file_type = probed.file_type();
    let mut tagged_file = probed
        .read()
        .map_err(|e| format!("读取音频容器失败: {e}"))?;

    let target_tag_type = match file_type {
        Some(FileType::Flac | FileType::Opus | FileType::Vorbis | FileType::Speex) => {
            TagType::VorbisComments
        }
        Some(FileType::Mp4) => TagType::Mp4Ilst,
        Some(FileType::Mpeg | FileType::Wav | FileType::Aiff) => TagType::Id3v2,
        _ => tagged_file.primary_tag_type(),
    };

    let tag = match tagged_file.tag_mut(target_tag_type) {
        Some(t) => t,
        None => {
            tagged_file.insert_tag(Tag::new(target_tag_type));
            tagged_file
                .tag_mut(target_tag_type)
                .ok_or_else(|| "创建音频标签失败".to_string())?
        }
    };

    if !input.title.trim().is_empty() {
        tag.set_title(input.title.trim().to_string());
    }
    if !input.artist.trim().is_empty() {
        tag.set_artist(input.artist.trim().to_string());
    }
    if !input.album.trim().is_empty() {
        tag.set_album(input.album.trim().to_string());
    }
    if let Some(num) = input.track_number.filter(|&n| n > 0) {
        tag.set_track(num);
    }
    if let Some(yr) = input.year.filter(|&y| (1900..=2100).contains(&y)) {
        tag.set_year(yr);
    }

    let mut outcome = AudioTagOutcome::default();
    if let Some(lrc) = input.lyric.as_deref().filter(|s| !s.trim().is_empty()) {
        tag.remove_key(&ItemKey::Lyrics);
        if tag.insert_text(ItemKey::Lyrics, lrc.to_string()) {
            outcome.wrote_lyric = true;
        }
    }
    if let Some((bytes, mime)) = input.cover.as_deref() {
        if !bytes.is_empty() {
            tag.remove_picture_type(PictureType::CoverFront);
            let pic = Picture::new_unchecked(
                PictureType::CoverFront,
                Some(mime.clone()),
                None,
                bytes.clone(),
            );
            tag.push_picture(pic);
            outcome.wrote_cover = true;
        }
    }

    // preferred_padding(0) 规避 lofty 0.22.4 FLAC 缺失尾部 PADDING 时的越界 bug；
    // 保持 ID3v2.4 原生 UTF-8，避免 ID3v2.3 降级 UTF-16 导致中文 USLT 歌词 BOM 解码异常
    let write_opts = WriteOptions::new().preferred_padding(0);
    tag.save_to_path(path, write_opts)
        .map_err(|e| format!("写入音频标签失败: {e}"))?;
    // 写完立刻回读校验容器仍完整可解析，避免损坏输出文件
    Probe::open(path)
        .map_err(|e| format!("标签回读校验打开失败: {e}"))?
        .guess_file_type()
        .map_err(|e| format!("标签回读校验识别失败: {e}"))?
        .options(
            ParseOptions::new()
                .read_properties(false)
                .read_cover_art(false),
        )
        .read()
        .map_err(|e| format!("标签回读校验解析失败: {e}"))?;
    Ok(outcome)
}

// =========================================================================
// 多级兜底音源解析（网易云官方 → LX QuickJS 兜底 → UNM 流式解灰）
// =========================================================================

struct ResolvedDownloadSource {
    url: String,
    headers: Vec<(String, String)>,
    actual_quality: String,
    source_label: String,
    hint_ext: String,
}

fn is_trial_song_item(info: &Value) -> bool {
    if let Some(ft) = info.get("freeTrialInfo") {
        let start = ft.get("start").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let end = ft.get("end").and_then(|v| v.as_f64()).unwrap_or(0.0);
        if end > start {
            return true;
        }
    }
    if let Some(ftp) = info.get("freeTrialPrivilege") {
        let can_listen = ftp
            .get("resConsumable")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let listen_type = ftp.get("listenType").and_then(|v| v.as_i64()).unwrap_or(0);
        let br = info.get("br").and_then(|v| v.as_i64()).unwrap_or(0);
        if can_listen && listen_type > 0 && br <= 128_000 {
            return true;
        }
    }
    false
}

fn quality_downgrade_levels(requested: &str) -> &'static [&'static str] {
    match requested.trim().to_ascii_lowercase().as_str() {
        "auto" | "hires" => &["hires", "lossless", "exhigh", "higher", "standard"],
        "lossless" => &["lossless", "exhigh", "higher", "standard"],
        "exhigh" => &["exhigh", "higher", "standard"],
        "higher" => &["higher", "standard"],
        "standard" => &["standard"],
        _ => &["lossless", "exhigh", "higher", "standard"],
    }
}

fn level_display_label(level: &str, br: u64, ext: &str) -> String {
    let l = level.trim().to_ascii_lowercase();
    match l.as_str() {
        "hires" | "jymaster" | "sky" | "jyeffect" => "Hi-Res".to_string(),
        "lossless" => "FLAC".to_string(),
        "exhigh" => "320K".to_string(),
        "higher" => "192K".to_string(),
        "standard" => "128K".to_string(),
        _ => {
            if ext.eq_ignore_ascii_case("flac") || br >= 500_000 {
                if br >= 1_412_000 {
                    "Hi-Res".to_string()
                } else {
                    "FLAC".to_string()
                }
            } else if br >= 300_000 {
                "320K".to_string()
            } else if br >= 180_000 {
                "192K".to_string()
            } else {
                "128K".to_string()
            }
        }
    }
}

async fn resolve_official_netease_level(
    track_id: &str,
    level: &str,
    cookie: &str,
    proxy: Option<&str>,
) -> Option<ResolvedDownloadSource> {
    let client = crate::server::ncm_client();
    let mut q = Query::new().param("id", track_id).param("level", level);
    q = q.cookie(cookie);
    if let Some(p) = proxy.filter(|s| !s.trim().is_empty()) {
        q.proxy = Some(p.to_string());
    }
    let resp = client.song_url_v1(&q).await.ok()?;
    let info = resp.body.pointer("/data/0")?;
    let raw_url = info
        .get("url")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())?;
    if is_trial_song_item(info) {
        return None;
    }
    let url = raw_url
        .strip_prefix("http://")
        .map(|r| format!("https://{r}"))
        .unwrap_or_else(|| raw_url.to_string());
    if net_guard::validate_public_url(&url).is_err() {
        return None;
    }
    let br = info.get("br").and_then(|v| v.as_u64()).unwrap_or(0);
    let actual_level = info.get("level").and_then(|v| v.as_str()).unwrap_or(level);
    let ext = info
        .get("type")
        .and_then(|v| v.as_str())
        .unwrap_or("mp3")
        .to_ascii_lowercase();
    let quality_label = level_display_label(actual_level, br, &ext);
    Some(ResolvedDownloadSource {
        url,
        headers: Vec::new(),
        actual_quality: quality_label,
        source_label: "网易云".to_string(),
        hint_ext: ext,
    })
}

fn resolve_official_anonymous(track_id: &str) -> Option<ResolvedDownloadSource> {
    if track_id.chars().all(|c| c.is_ascii_digit()) {
        let outer_url = format!("https://music.163.com/song/media/outer/url?id={track_id}");
        if net_guard::validate_public_url(&outer_url).is_ok() {
            return Some(ResolvedDownloadSource {
                url: outer_url,
                headers: Vec::new(),
                actual_quality: "128K".to_string(),
                source_label: "网易云外链".to_string(),
                hint_ext: "mp3".to_string(),
            });
        }
    }
    None
}

#[derive(Clone, Copy)]
enum FallbackStage {
    OfficialLevel(&'static str),
    OfficialAnonymous,
    Lx,
    Unm,
}

async fn resolve_fallback_candidate(
    stage: FallbackStage,
    app: &AppHandle,
    task: &DownloadTask,
    proxy: Option<&str>,
) -> Option<ResolvedDownloadSource> {
    let build_track_payload = || {
        if task.raw_track.is_object() {
            task.raw_track.clone()
        } else {
            json!({
                "id": task.track_id,
                "name": task.title,
                "ar": [{ "id": 0, "name": task.artist }],
                "al": { "id": 0, "name": task.album, "picUrl": task.cover_url },
                "dt": task.duration_ms,
            })
        }
    };

    match stage {
        FallbackStage::OfficialLevel(level) => {
            let cookie = current_cookie();
            if !has_login_cookie(&cookie) {
                return None;
            }
            resolve_official_netease_level(&task.track_id, level, &cookie, proxy).await
        }
        FallbackStage::OfficialAnonymous => resolve_official_anonymous(&task.track_id),
        FallbackStage::Lx => {
            let track_payload = build_track_payload();
            let lx_res = lx_source::resolve_wy_music_url(
                app,
                &track_payload,
                &task.requested_quality,
                RequestPriority::Background,
            )
            .await
            .ok()?;
            let label = level_display_label(&lx_res.level, lx_res.bit_rate, &lx_res.ext);
            Some(ResolvedDownloadSource {
                url: lx_res.url,
                headers: Vec::new(),
                actual_quality: label,
                source_label: format!("LX·{}", lx_res.script_name),
                hint_ext: lx_res.ext,
            })
        }
        FallbackStage::Unm => {
            let settings_state = app.state::<Settings>();
            let enable_unm = settings_state
                .get_setting("enableUnblockNeteaseMusic")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            if !enable_unm {
                return None;
            }
            let unm_sources = settings_state.get_setting_str("unmSource");
            let enable_flac = settings_state
                .get_setting("unmEnableFlac")
                .and_then(|v| v.as_bool())
                .unwrap_or(matches!(
                    task.requested_quality.as_str(),
                    "auto" | "hires" | "lossless"
                ));
            let unm_proxy = settings_state
                .get_setting_str("unmProxyUri")
                .filter(|s| !s.trim().is_empty())
                .or_else(|| proxy.map(String::from));
            let unm_ctx = json!({
                "enableFlac": enable_flac,
                "proxyUri": unm_proxy,
                "searchMode": 0,
            });
            let track_payload = build_track_payload();
            let target =
                crate::unm::resolve_stream_target(unm_sources, track_payload, unm_ctx).await?;
            if net_guard::validate_public_url(&target.url).is_ok() {
                Some(ResolvedDownloadSource {
                    url: target.url,
                    headers: target.headers,
                    actual_quality: "解灰".to_string(),
                    source_label: format!("UNM·{}", target.source),
                    hint_ext: "mp3".to_string(),
                })
            } else {
                None
            }
        }
    }
}

// =========================================================================
// 单任务执行流水线（流式下载 + 断点续传 + 容器探测 + 打标签 + 原子发布）
// =========================================================================

/// 严格解析 HTTP `Content-Range: bytes <start>-<end>/<total>`（拒绝未知长度 `*` 或非法区间）
pub fn parse_content_range_strict(header_val: &str) -> Option<(u64, u64, u64)> {
    let spec = header_val.trim().strip_prefix("bytes ")?;
    let (range_part, total_part) = spec.split_once('/')?;
    let (start_s, end_s) = range_part.split_once('-')?;
    let start: u64 = start_s.trim().parse().ok()?;
    let end: u64 = end_s.trim().parse().ok()?;
    let total: u64 = total_part.trim().parse().ok()?;
    if start > end || end >= total {
        return None;
    }
    Some((start, end, total))
}

/// 严格遵循 RFC 9110 强 ETag 语法：必须为带双引号的 `"..."`（拒绝弱 ETag `W/...` 及无引号值）
pub fn is_strong_etag(etag: &str) -> bool {
    let t = etag.trim();
    t.len() >= 2 && t.starts_with('"') && t.ends_with('"')
}

fn check_still_active(task_id: &str, run_gen: u64, cancel_rx: &watch::Receiver<bool>) -> bool {
    if *cancel_rx.borrow() {
        return false;
    }
    let guard = COORDINATOR.lock().unwrap();
    guard
        .tasks
        .iter()
        .find(|t| t.id == task_id)
        .map(|t| {
            t.run_gen == run_gen
                && matches!(t.status.as_str(), "resolving" | "downloading" | "tagging")
        })
        .unwrap_or(false)
}

struct PipelinePublished {
    auto_scan_local: bool,
    #[cfg(target_os = "android")]
    android_publish_payload: Option<Value>,
}

enum PipelineStop {
    Paused,
    Cancelled,
    Failed(String),
}

fn current_stop_reason(task_id: &str) -> PipelineStop {
    let guard = COORDINATOR.lock().unwrap();
    match guard
        .tasks
        .iter()
        .find(|t| t.id == task_id)
        .map(|t| t.status.as_str())
    {
        None | Some("cancelled") => PipelineStop::Cancelled,
        _ => PipelineStop::Paused,
    }
}

async fn run_download_task(
    app: AppHandle,
    task_id: String,
    run_gen: u64,
    mut cancel_rx: watch::Receiver<bool>,
) {
    let outcome = execute_download_pipeline(&app, &task_id, run_gen, &mut cancel_rx).await;
    let _transaction = QUEUE_TRANSACTION.lock().await;

    let mut need_persist = false;
    let mut should_scan_local = false;
    let mut stale_part_to_clean: Option<String> = None;
    #[cfg(target_os = "android")]
    let mut android_publish_payload: Option<Value> = None;

    {
        let mut coord = COORDINATOR.lock().unwrap();
        coord.running_count = coord.running_count.saturating_sub(1);
        coord.active_workers.remove(&task_id);
        if let Some((g, _)) = coord.active_cancels.get(&task_id) {
            if *g == run_gen {
                coord.active_cancels.remove(&task_id);
            }
        }
        let want_resume = coord.pending_resume.remove(&task_id);
        if let Some(deferred_p) = coord.deferred_part_cleanup.remove(&task_id) {
            stale_part_to_clean = Some(deferred_p);
        }

        if let Some(task) = coord.tasks.iter_mut().find(|t| t.id == task_id) {
            if task.run_gen == run_gen {
                match outcome {
                    Ok(done) => {
                        // 文件发布与队列已提交，此处仅处理发布后的动作
                        should_scan_local = done.auto_scan_local;
                        #[cfg(target_os = "android")]
                        {
                            android_publish_payload = done.android_publish_payload;
                        }
                    }
                    Err(PipelineStop::Paused) => {
                        if want_resume && task.status != "cancelled" {
                            task.status = "queued".to_string();
                            task.speed_bytes_per_sec = 0;
                            task.error.clear();
                            need_persist = true;
                        } else if task.status != "cancelled" {
                            task.status = "paused".to_string();
                            task.speed_bytes_per_sec = 0;
                            need_persist = true;
                        }
                    }
                    Err(PipelineStop::Cancelled) => {
                        if !task.resume_part_file.is_empty() {
                            stale_part_to_clean = Some(std::mem::take(&mut task.resume_part_file));
                        }
                        task.resume_url.clear();
                        task.resume_final_url.clear();
                        task.resume_etag.clear();
                        task.resume_total_bytes = 0;
                        if want_resume {
                            task.status = "queued".to_string();
                            task.error.clear();
                        } else {
                            task.status = "cancelled".to_string();
                        }
                        task.speed_bytes_per_sec = 0;
                        need_persist = true;
                    }
                    Err(PipelineStop::Failed(msg)) => {
                        if want_resume && task.status != "cancelled" {
                            task.status = "queued".to_string();
                            task.speed_bytes_per_sec = 0;
                            task.error.clear();
                            need_persist = true;
                        } else if !matches!(task.status.as_str(), "paused" | "cancelled") {
                            task.status = "failed".to_string();
                            task.speed_bytes_per_sec = 0;
                            task.error = msg;
                            need_persist = true;
                        }
                    }
                }
            }
        }
    }
    if need_persist {
        persist_queue_best_effort(&app).await;
    }

    if let Some(p) = stale_part_to_clean {
        let _ = tokio::fs::remove_file(p).await;
    }

    if need_persist {
        emit_state(&app);
    }
    SCHEDULER_NOTIFY.notify_one();

    #[cfg(target_os = "android")]
    if let Some(payload) = android_publish_payload {
        let _ = app.emit("download-android-publish", payload);
    }

    if should_scan_local {
        let app_scan = app.clone();
        let published_audio = {
            let coord = COORDINATOR.lock().unwrap_or_else(|e| e.into_inner());
            coord
                .tasks
                .iter()
                .find(|t| t.id == task_id)
                .map(|t| t.saved_path.clone())
                .filter(|p| !p.is_empty())
        };
        tauri::async_runtime::spawn(async move {
            if let Some(file_path) = published_audio {
                crate::local_music::upsert_single_file(&app_scan, PathBuf::from(file_path)).await;
            }
        });
    }
}

enum CandidateDownloadErr {
    TryNext(String),
    Stop(PipelineStop),
}

struct StreamedCandidate {
    part_path: PathBuf,
    probed: ProbedContainer,
    final_ext: String,
    downloaded: u64,
    total_bytes: u64,
}

async fn stream_candidate_to_part(
    app: &AppHandle,
    task_id: &str,
    run_gen: u64,
    task_snapshot: &DownloadTask,
    resolved: &ResolvedDownloadSource,
    stage_root: &Path,
    stage_key: &str,
    stage_idx: usize,
    proxy: Option<String>,
    cancel_rx: &mut watch::Receiver<bool>,
) -> Result<StreamedCandidate, CandidateDownloadErr> {
    // 若符合续传条件（必须同时具备非空 resume_final_url + 强 ETag + 已知总长）：
    // attempt 0 尝试严格 206 续传；一旦续传校验失败或断流，attempt 1 在同源重新发起无 Range 全量 GET
    let can_reuse_part = !task_snapshot.resume_part_file.is_empty()
        && task_snapshot.resume_url == resolved.url
        && !task_snapshot.resume_final_url.is_empty()
        && is_strong_etag(&task_snapshot.resume_etag)
        && task_snapshot.resume_total_bytes > 0
        && tokio::fs::try_exists(&task_snapshot.resume_part_file)
            .await
            .unwrap_or(false);

    let part_path = if can_reuse_part {
        PathBuf::from(&task_snapshot.resume_part_file)
    } else {
        if !task_snapshot.resume_part_file.is_empty() && task_snapshot.resume_url != resolved.url {
            let _ = tokio::fs::remove_file(&task_snapshot.resume_part_file).await;
        }
        stage_root.join(format!(".ypm-dl-{stage_key}-g{run_gen}-s{stage_idx}.part"))
    };

    let initial_offset = if can_reuse_part {
        let len = tokio::fs::metadata(&part_path)
            .await
            .map(|m| m.len())
            .unwrap_or(0);
        if len > 0 && len < task_snapshot.resume_total_bytes && len <= MAX_AUDIO_DOWNLOAD_BYTES {
            len
        } else {
            0
        }
    } else {
        0
    };

    let max_attempts = if can_reuse_part && initial_offset > 0 { 2 } else { 1 };
    let mut last_attempt_err = String::new();

    for attempt in 0..max_attempts {
        let attempt_range = attempt == 0 && can_reuse_part && initial_offset > 0;
        let mut existing_offset = if attempt_range { initial_offset } else { 0 };

        // 在 COORDINATOR 锁内同时核验取消令牌与当前合法状态，杜绝覆盖并发 cancel/pause
        {
            let _transaction = QUEUE_TRANSACTION.lock().await;
            {
                let mut coord = COORDINATOR.lock().unwrap();
                let valid = !*cancel_rx.borrow()
                    && coord.tasks.iter().any(|t| {
                        t.id == task_id
                            && t.run_gen == run_gen
                            && matches!(t.status.as_str(), "resolving" | "downloading")
                    });
                if !valid {
                    drop(coord);
                    return Err(CandidateDownloadErr::Stop(current_stop_reason(task_id)));
                }
                if let Some(t) = coord
                    .tasks
                    .iter_mut()
                    .find(|t| t.id == task_id && t.run_gen == run_gen)
                {
                    t.status = "downloading".to_string();
                    t.speed_bytes_per_sec = 0;
                    t.actual_quality = resolved.actual_quality.clone();
                    t.source_label = resolved.source_label.clone();
                    t.resume_url = resolved.url.clone();
                    t.resume_part_file = part_path.to_string_lossy().to_string();
                }
            }
            emit_state(app);
        }

        let mut headers = resolved.headers.clone();
        if attempt_range {
            headers.push(("Range".to_string(), format!("bytes={existing_offset}-")));
            headers.push(("If-Range".to_string(), task_snapshot.resume_etag.clone()));
        }

        let spec = SafeRequestSpec::streaming(resolved.url.clone(), headers, proxy.clone());
        let (mut resp, final_url) = tokio::select! {
            _ = cancel_rx.changed() => return Err(CandidateDownloadErr::Stop(current_stop_reason(task_id))),
            res = net_guard::execute_safe_request(spec) => {
                match res {
                    Ok(pair) => pair,
                    Err(e) => {
                        last_attempt_err = format!("请求音频流失败: {e}");
                        if attempt_range {
                            let _ = tokio::fs::remove_file(&part_path).await;
                            continue;
                        }
                        return Err(CandidateDownloadErr::TryNext(last_attempt_err));
                    }
                }
            }
        };

        let final_url_str = final_url.to_string();
        let status_code = resp.status().as_u16();
        let resp_etag = resp
            .headers()
            .get(reqwest::header::ETAG)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .trim()
            .to_string();

        let mut resumed = false;
        let total_bytes: u64;
        let expected_resp_bytes: Option<u64>;

        if attempt_range && status_code == 206 {
            let final_url_ok = !task_snapshot.resume_final_url.is_empty()
                && task_snapshot.resume_final_url == final_url_str;
            let cr_ok = resp
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(parse_content_range_strict)
                .filter(|&(start, end, total)| {
                    let range_len = end.saturating_sub(start).saturating_add(1);
                    let cl_ok = resp
                        .content_length()
                        .map(|cl| cl == range_len)
                        .unwrap_or(true);
                    let etag_ok = is_strong_etag(&resp_etag) && resp_etag == task_snapshot.resume_etag;
                    // 请求的是 bytes=<offset>- 到末尾，要求 end+1 == total 杜绝提前截断的 206
                    start == existing_offset
                        && end.saturating_add(1) == total
                        && total == task_snapshot.resume_total_bytes
                        && cl_ok
                        && etag_ok
                        && final_url_ok
                });
            if let Some((start, end, total)) = cr_ok {
                resumed = true;
                total_bytes = total;
                expected_resp_bytes = Some(end.saturating_sub(start).saturating_add(1));
            } else {
                // 206 响应头/落地 URL/区间/ETag 不一致：丢弃响应并进入 attempt 1 做同源全量 GET
                drop(resp);
                let _ = tokio::fs::remove_file(&part_path).await;
                last_attempt_err = "服务端 206 续传区间或 ETag 不一致".to_string();
                continue;
            }
        } else {
            if status_code != 200 {
                let _ = tokio::fs::remove_file(&part_path).await;
                last_attempt_err = format!("音频源返回异常状态码 HTTP {status_code}");
                if attempt_range {
                    continue;
                }
                return Err(CandidateDownloadErr::TryNext(last_attempt_err));
            }
            existing_offset = 0;
            expected_resp_bytes = resp.content_length();
            total_bytes = expected_resp_bytes.unwrap_or(0);
        }

        if total_bytes > MAX_AUDIO_DOWNLOAD_BYTES {
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err(CandidateDownloadErr::TryNext(
                "音频文件体积超出 350MB 安全限制".to_string(),
            ));
        }

        let mut file = if resumed {
            let mut f = tokio::fs::OpenOptions::new()
                .write(true)
                .open(&part_path)
                .await
                .map_err(|e| {
                    CandidateDownloadErr::Stop(PipelineStop::Failed(format!(
                        "打开续传暂存文件失败: {e}"
                    )))
                })?;
            f.seek(std::io::SeekFrom::Start(existing_offset))
                .await
                .map_err(|e| {
                    CandidateDownloadErr::Stop(PipelineStop::Failed(format!(
                        "定位续传偏移失败: {e}"
                    )))
                })?;
            f
        } else {
            tokio::fs::File::create(&part_path).await.map_err(|e| {
                CandidateDownloadErr::Stop(PipelineStop::Failed(format!("创建暂存文件失败: {e}")))
            })?
        };

        // 若为续传，仅读取文件前 16KB 参与容器校验，不将大文件整份读入内存
        let mut header_probe_buf: Vec<u8> = if resumed {
            read_file_prefix(&part_path, CONTAINER_PROBE_MIN_BYTES).await
        } else {
            Vec::with_capacity(CONTAINER_PROBE_MIN_BYTES)
        };
        let mut container_verified: Option<ProbedContainer> = if header_probe_buf.len() >= 12 {
            probe_audio_container(&header_probe_buf).ok()
        } else {
            None
        };

        let mut downloaded = existing_offset;
        let mut received_this_resp: u64 = 0;
        let mut window_start = Instant::now();
        let mut window_bytes: u64 = 0;
        let persist_etag = if is_strong_etag(&resp_etag) && total_bytes > 0 {
            resp_etag.clone()
        } else {
            String::new()
        };

        {
            let _transaction = QUEUE_TRANSACTION.lock().await;
            {
                let mut coord = COORDINATOR.lock().unwrap();
                let valid = !*cancel_rx.borrow()
                    && coord.tasks.iter().any(|t| {
                        t.id == task_id && t.run_gen == run_gen && t.status == "downloading"
                    });
                if !valid {
                    drop(coord);
                    drop(file);
                    let stop = current_stop_reason(task_id);
                    return Err(CandidateDownloadErr::Stop(stop));
                }
                if let Some(task) = coord.tasks.iter_mut().find(|task| {
                    task.id == task_id && task.run_gen == run_gen
                }) {
                    task.total_bytes = total_bytes;
                    task.downloaded_bytes = downloaded;
                    task.resume_final_url = final_url_str.clone();
                    task.resume_etag = persist_etag;
                    task.resume_total_bytes = total_bytes;
                }
            }
            // 记录强 ETag 与可续传路径。字节级进度只更新内存。
            persist_queue_best_effort(app).await;
        }

        let mut stream_err: Option<String> = None;
        loop {
            let chunk_opt = tokio::select! {
                _ = cancel_rx.changed() => {
                    let _ = file.flush().await;
                    drop(file);
                    let stop = current_stop_reason(task_id);
                    if matches!(stop, PipelineStop::Cancelled) {
                        let _ = tokio::fs::remove_file(&part_path).await;
                    }
                    return Err(CandidateDownloadErr::Stop(stop));
                }
                c = resp.chunk() => {
                    match c {
                        Ok(v) => v,
                        Err(e) => {
                            let _ = file.flush().await;
                            stream_err = Some(format!("读取音频流中断: {e}"));
                            break;
                        }
                    }
                }
            };

            let Some(chunk) = chunk_opt else {
                break;
            };

            let clen = chunk.len() as u64;
            if downloaded.saturating_add(clen) > MAX_AUDIO_DOWNLOAD_BYTES {
                drop(file);
                let _ = tokio::fs::remove_file(&part_path).await;
                return Err(CandidateDownloadErr::TryNext(
                    "音频流体积超出 350MB 上限".to_string(),
                ));
            }
            if let Some(exp) = expected_resp_bytes {
                if received_this_resp.saturating_add(clen) > exp {
                    stream_err = Some("服务端响应字节数超出声明长度".to_string());
                    break;
                }
            }

            // 首部 16KB 累积校验真实容器，拦截 HTML/JSON 脏响应
            if header_probe_buf.len() < CONTAINER_PROBE_MIN_BYTES {
                let need = CONTAINER_PROBE_MIN_BYTES - header_probe_buf.len();
                header_probe_buf.extend_from_slice(&chunk[..chunk.len().min(need)]);
                if container_verified.is_none() && header_probe_buf.len() >= 64 {
                    match probe_audio_container(&header_probe_buf) {
                        Ok(c) => container_verified = Some(c),
                        Err(e) if e.contains("HTML") || e.contains("JSON") => {
                            drop(file);
                            let _ = tokio::fs::remove_file(&part_path).await;
                            return Err(CandidateDownloadErr::TryNext(e));
                        }
                        Err(_) => {}
                    }
                }
            }

            file.write_all(&chunk).await.map_err(|e| {
                CandidateDownloadErr::Stop(PipelineStop::Failed(format!("写入磁盘失败: {e}")))
            })?;

            downloaded = downloaded.saturating_add(clen);
            received_this_resp = received_this_resp.saturating_add(clen);
            window_bytes = window_bytes.saturating_add(clen);

            let elapsed = window_start.elapsed();
            if elapsed >= Duration::from_millis(PROGRESS_EMIT_INTERVAL_MS) {
                let speed = ((window_bytes as f64) / elapsed.as_secs_f64().max(0.05)) as u64;
                let pct = if total_bytes > 0 {
                    ((downloaded as f64 / total_bytes as f64) * 100.0).min(99.0) as f32
                } else {
                    0.0
                };
                {
                    let mut coord = COORDINATOR.lock().unwrap();
                    if !*cancel_rx.borrow() {
                        if let Some(t) = coord.tasks.iter_mut().find(|t| {
                            t.id == task_id && t.run_gen == run_gen && t.status == "downloading"
                        }) {
                            t.downloaded_bytes = downloaded;
                            t.total_bytes = total_bytes;
                            t.speed_bytes_per_sec = speed;
                            t.percent = pct;
                        }
                    }
                }
                window_start = Instant::now();
                window_bytes = 0;
            }
        }

        let flush_res = file.flush().await;
        let sync_res = if flush_res.is_ok() && stream_err.is_none() {
            file.sync_data().await
        } else {
            Ok(())
        };
        drop(file);

        if let Some(err) = stream_err {
            last_attempt_err = err;
            if resumed {
                let _ = tokio::fs::remove_file(&part_path).await;
                continue;
            }
            return Err(CandidateDownloadErr::TryNext(last_attempt_err));
        }

        if let Err(e) = flush_res.and(sync_res) {
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err(CandidateDownloadErr::Stop(PipelineStop::Failed(format!(
                "暂存音频刷盘失败: {e}"
            ))));
        }

        // 严格核对实际落盘字节数与接收字节数完全一致，防止后台缓冲写入失败导致截断文件通过校验
        let disk_len = tokio::fs::metadata(&part_path)
            .await
            .map(|m| m.len())
            .unwrap_or(0);
        if disk_len != downloaded {
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err(CandidateDownloadErr::Stop(PipelineStop::Failed(format!(
                "暂存音频落盘校验不一致（磁盘 {disk_len} / 接收 {downloaded} 字节）"
            ))));
        }

        if let Some(exp) = expected_resp_bytes {
            if received_this_resp != exp {
                last_attempt_err = format!(
                    "音频流未完整接收（本段已收 {received_this_resp} / 声明 {exp} 字节）"
                );
                if resumed {
                    let _ = tokio::fs::remove_file(&part_path).await;
                    continue;
                }
                return Err(CandidateDownloadErr::TryNext(last_attempt_err));
            }
        }

        if total_bytes > 0 && downloaded != total_bytes {
            last_attempt_err = format!(
                "音频流未完整接收（已接收 {downloaded} / 共 {total_bytes} 字节）"
            );
            if resumed {
                let _ = tokio::fs::remove_file(&part_path).await;
                continue;
            }
            return Err(CandidateDownloadErr::TryNext(last_attempt_err));
        }

        if downloaded < 16 * 1024 {
            let _ = tokio::fs::remove_file(&part_path).await;
            last_attempt_err = "下载到的音频文件过小，疑似无效试听或报错页".to_string();
            if resumed {
                continue;
            }
            return Err(CandidateDownloadErr::TryNext(last_attempt_err));
        }

        let probed =
            match container_verified.or_else(|| probe_audio_container(&header_probe_buf).ok()) {
                Some(c) => c,
                None => {
                    let _ = tokio::fs::remove_file(&part_path).await;
                    last_attempt_err = probe_audio_container(&header_probe_buf)
                        .err()
                        .unwrap_or_else(|| "音频文件头校验未通过".to_string());
                    if resumed {
                        continue;
                    }
                    return Err(CandidateDownloadErr::TryNext(last_attempt_err));
                }
            };

        let final_ext = if !probed.ext.is_empty() {
            probed.ext.to_string()
        } else if !resolved.hint_ext.is_empty() {
            resolved.hint_ext.clone()
        } else {
            "mp3".to_string()
        };

        return Ok(StreamedCandidate {
            part_path,
            probed,
            final_ext,
            downloaded,
            total_bytes,
        });
    }

    Err(CandidateDownloadErr::TryNext(if last_attempt_err.is_empty() {
        "音频流下载失败".to_string()
    } else {
        last_attempt_err
    }))
}

async fn execute_download_pipeline(
    app: &AppHandle,
    task_id: &str,
    run_gen: u64,
    cancel_rx: &mut watch::Receiver<bool>,
) -> Result<PipelinePublished, PipelineStop> {
    let cfg = load_config(app);
    let task_snapshot = {
        let coord = COORDINATOR.lock().unwrap();
        coord
            .tasks
            .iter()
            .find(|t| t.id == task_id && t.run_gen == run_gen)
            .cloned()
            .ok_or(PipelineStop::Cancelled)?
    };

    let proxy = current_proxy_uri(app);
    let stage_root = staging_dir(app);
    tokio::fs::create_dir_all(&stage_root)
        .await
        .map_err(|err| PipelineStop::Failed(format!("创建下载暂存目录失败: {err}")))?;
    let stage_key = stage_key_for_task(task_id);

    // ---- 阶段 1 & 2：按 官方各档位（或未登录匿名外链）→ LX → UNM 顺序懒解析并流式校验 ----
    let mut plan: Vec<FallbackStage> = Vec::new();
    if has_login_cookie(&current_cookie()) {
        for &lvl in quality_downgrade_levels(&task_snapshot.requested_quality) {
            plan.push(FallbackStage::OfficialLevel(lvl));
        }
    } else {
        plan.push(FallbackStage::OfficialAnonymous);
    }
    plan.push(FallbackStage::Lx);
    plan.push(FallbackStage::Unm);

    let mut streamed: Option<StreamedCandidate> = None;
    let mut last_err = "未找到可用音源（官方、LX 自定义源与 UNM 均未返回有效音频）".to_string();

    for (stage_idx, stage) in plan.into_iter().enumerate() {
        if !check_still_active(task_id, run_gen, cancel_rx) {
            return Err(current_stop_reason(task_id));
        }

        let resolved_opt = tokio::select! {
            _ = cancel_rx.changed() => return Err(current_stop_reason(task_id)),
            res = resolve_fallback_candidate(stage, app, &task_snapshot, proxy.as_deref()) => res,
        };

        let Some(resolved) = resolved_opt else {
            continue;
        };

        if !check_still_active(task_id, run_gen, cancel_rx) {
            return Err(current_stop_reason(task_id));
        }

        match stream_candidate_to_part(
            app,
            task_id,
            run_gen,
            &task_snapshot,
            &resolved,
            &stage_root,
            &stage_key,
            stage_idx,
            proxy.clone(),
            cancel_rx,
        )
        .await
        {
            Ok(ok_stream) => {
                streamed = Some(ok_stream);
                break;
            }
            Err(CandidateDownloadErr::Stop(stop)) => return Err(stop),
            Err(CandidateDownloadErr::TryNext(err)) => {
                last_err = err;
                continue;
            }
        }
    }

    let streamed = streamed.ok_or(PipelineStop::Failed(last_err))?;
    let part_path = streamed.part_path;
    let probed = streamed.probed;
    #[cfg(not(target_os = "android"))]
    let _ = &probed;
    let final_ext = streamed.final_ext;
    let downloaded = streamed.downloaded;
    let total_bytes = streamed.total_bytes;

    // ---- 阶段 3：核验状态后切入 tagging，拉取封面与歌词并写入标签副本 ----
    {
        let _transaction = QUEUE_TRANSACTION.lock().await;
        {
            let mut coord = COORDINATOR.lock().unwrap();
            let valid = !*cancel_rx.borrow()
                && coord
                    .tasks
                    .iter()
                    .any(|t| t.id == task_id && t.run_gen == run_gen && t.status == "downloading");
            if !valid {
                drop(coord);
                let stop = current_stop_reason(task_id);
                return Err(stop);
            }
            if let Some(t) = coord
                .tasks
                .iter_mut()
                .find(|t| t.id == task_id && t.run_gen == run_gen)
            {
                t.status = "tagging".to_string();
                t.downloaded_bytes = downloaded;
                t.total_bytes = total_bytes.max(downloaded);
                t.percent = 99.0;
                t.speed_bytes_per_sec = 0;
                t.ext = final_ext.clone();
            }
        }
        emit_state(app);
    }

    // 发起歌词鉴权请求前实时读取当前会话 Cookie，确保登出后不再使用旧凭据
    let lyric_cookie = current_cookie();
    let (cover_res, lyric_res) = tokio::join!(
        async {
            if cfg.embed_cover {
                fetch_cover_image(&task_snapshot.cover_url, proxy.as_deref()).await
            } else {
                None
            }
        },
        async {
            if cfg.embed_lyric || cfg.save_lrc_file {
                fetch_track_lyric(
                    &task_snapshot.track_id,
                    &lyric_cookie,
                    proxy.as_deref(),
                    cfg.merge_trans_lyric,
                )
                .await
            } else {
                None
            }
        }
    );

    if !check_still_active(task_id, run_gen, cancel_rx) {
        let stop = current_stop_reason(task_id);
        if matches!(stop, PipelineStop::Cancelled) {
            let _ = tokio::fs::remove_file(&part_path).await;
        }
        return Err(stop);
    }

    // 保留原始 .part 供恢复。成功写标签的副本在发布前完成刷盘。
    let tagged_temp_path = stage_root.join(format!(".ypm-tag-{stage_key}-g{run_gen}.{final_ext}"));
    let tag_input = AudioTagInput {
        title: task_snapshot.title.clone(),
        artist: task_snapshot.artist.clone(),
        album: task_snapshot.album.clone(),
        track_number: task_snapshot.track_number,
        year: task_snapshot.year,
        cover: cover_res,
        lyric: if cfg.embed_lyric {
            lyric_res.clone()
        } else {
            None
        },
    };
    let tag_result = {
        let permit = TAGGING_SEM
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| PipelineStop::Cancelled)?;
        let part_path = part_path.clone();
        let tagged_path = tagged_temp_path.clone();
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            fs::copy(&part_path, &tagged_path).map_err(|e| format!("复制标签副本失败: {e}"))?;
            let tags = write_audio_tags_blocking(&tagged_path, &tag_input)?;
            OpenOptions::new()
                .write(true)
                .open(&tagged_path)
                .and_then(|file| file.sync_all())
                .map_err(|e| format!("刷盘标签副本失败: {e}"))?;
            Ok::<_, String>(tags)
        })
        .await
        .unwrap_or_else(|err| Err(format!("标签写入线程异常退出: {err}")))
    };
    let (publish_source, tags) = match tag_result {
        Ok(tags) => (tagged_temp_path.clone(), tags),
        Err(err) => {
            eprintln!("[download] 写入标签失败，回退至原始完好音频 ({final_ext}): {err}");
            let _ = tokio::fs::remove_file(&tagged_temp_path).await;
            (part_path.clone(), AudioTagOutcome::default())
        }
    };

    if !check_still_active(task_id, run_gen, cancel_rx) {
        let _ = tokio::fs::remove_file(&tagged_temp_path).await;
        let stop = current_stop_reason(task_id);
        if matches!(stop, PipelineStop::Cancelled) {
            let _ = tokio::fs::remove_file(&part_path).await;
        }
        return Err(stop);
    }

    // ---- 阶段 4：WAL 预写、发布、提交。事务锁保护状态顺序，文件操作在阻塞线程上执行。 ----
    let root = resolve_download_root(app, &cfg);
    let (rel_parts, stem) = build_target_rel_dir_and_stem(&task_snapshot, &cfg);
    let publication = PendingPublication {
        source: publish_source,
        root,
        rel_parts,
        stem,
        ext: final_ext,
        lrc: lyric_res.filter(|text| cfg.save_lrc_file && !text.trim().is_empty()),
        tags,
        #[cfg(target_os = "android")]
        mime: probed.mime.to_string(),
    };
    let _transaction = QUEUE_TRANSACTION.lock().await;
    if !check_still_active(task_id, run_gen, cancel_rx) {
        let _ = tokio::fs::remove_file(&tagged_temp_path).await;
        let stop = current_stop_reason(task_id);
        if matches!(stop, PipelineStop::Cancelled) {
            let _ = tokio::fs::remove_file(&part_path).await;
        }
        return Err(stop);
    }

    let publish_app = app.clone();
    let publish_id = task_id.to_owned();
    let publish_result = tokio::task::spawn_blocking(move || {
        publish_task_blocking(&publish_app, &publish_id, run_gen, publication)
    })
    .await
    .unwrap_or_else(|err| Err(format!("音频发布线程异常退出: {err}")));
    let _ = tokio::fs::remove_file(&tagged_temp_path).await;
    let _completed = publish_result.map_err(PipelineStop::Failed)?;
    let _ = tokio::fs::remove_file(&part_path).await;
    emit_state(app);

    Ok(PipelinePublished {
        auto_scan_local: cfg.auto_scan_local,
        #[cfg(target_os = "android")]
        android_publish_payload: Some(android_publish_payload(&_completed)),
    })
}

struct PendingPublication {
    source: PathBuf,
    root: PathBuf,
    rel_parts: Vec<String>,
    stem: String,
    ext: String,
    lrc: Option<String>,
    tags: AudioTagOutcome,
    #[cfg(target_os = "android")]
    mime: String,
}

fn publish_task_blocking(
    app: &AppHandle,
    task_id: &str,
    run_gen: u64,
    publication: PendingPublication,
) -> Result<DownloadTask, String> {
    let target = ensure_safe_target_dir(&publication.root, &publication.rel_parts)?;
    let root = fs::canonicalize(&publication.root)
        .map_err(|err| format!("检查发布根目录失败: {err}"))?;
    let mut snapshot = COORDINATOR.lock().unwrap().tasks.clone();
    let index = snapshot
        .iter()
        .position(|task| task.id == task_id && task.run_gen == run_gen)
        .ok_or_else(|| "待发布任务已失效".to_string())?;
    recover_publish_task(&mut snapshot[index], Some(&root));
    if has_publish_wal(&snapshot[index]) {
        return Err("上次发布的文件暂时无法清理".to_string());
    }
    snapshot[index].pending_publish_root = root.clone();
    let persist_wal = |tasks: &[DownloadTask]| {
        persist_queue_snapshot(app, tasks).map_err(|err| format!("写入发布前日志失败: {err}"))?;
        // 后续失败处理也会持久化队列，内存中必须保留最后一次落盘的 WAL。
        COORDINATOR.lock().unwrap().tasks[index] = tasks[index].clone();
        Ok(())
    };

    let result = (|| {
        let source_volume = volume_identity(&publication.source);
        let target_volume = volume_identity(&target);
        let audio_temp = if matches!((source_volume, target_volume), (Ok(a), Ok(b)) if a == b) {
            None
        } else {
            Some(stage_publish_file(&target, TempKind::Audio, |file| {
                io::copy(&mut fs::File::open(&publication.source)?, file).map(|_| ())
            }, |temp| {
                snapshot[index].pending_publish_audio_temp = Some(temp.clone());
                persist_wal(&snapshot)
            })?)
        };
        let mut lrc_temp = publication.lrc.as_deref().map(|text| {
            stage_publish_file(&target, TempKind::Lrc, |file| file.write_all(text.as_bytes()), |temp| {
                snapshot[index].pending_publish_lrc_temp = Some(temp.clone());
                persist_wal(&snapshot)
            })
        }).transpose()?;

        let audio_source = audio_temp
            .as_ref()
            .map_or(publication.source.as_path(), |temp| &temp.path);
        let measure = |path: &Path, temp: Option<&PublishTemp>| {
            let meta = fs::symlink_metadata(path)
                .map_err(|err| format!("读取待发布文件失败: {err}"))?;
            let id = file_identity(path)
                .filter(|id| meta.is_file() && temp.is_none_or(|temp| &temp.id == id))
                .ok_or_else(|| "无法验证待发布文件的身份".to_string())?;
            // 复用 stage_publish_file 已算出的 MD5，消除跨卷大文件第二次全量读盘哈希
            let md5 = match temp {
                Some(t) if !t.md5.is_empty() && t.len == Some(meta.len()) => t.md5.clone(),
                _ => file_md5_path(path)
                    .map_err(|err| format!("计算待发布文件摘要失败: {err}"))?,
            };
            Ok::<_, String>((meta.len(), id, md5))
        };
        let (audio_len, audio_id, audio_md5) = measure(audio_source, audio_temp.as_ref())?;
        let (lrc_len, mut lrc_id, lrc_md5) = lrc_temp
            .as_ref()
            .map(|temp| measure(&temp.path, Some(temp)))
            .transpose()?
            .unwrap_or_default();

        let (audio, wrote_lrc) = {
            let mut published = None;
            for (audio, lrc) in publish_destinations(&target, &publication.stem, &publication.ext, lrc_temp.is_some()) {
                if fs::symlink_metadata(&audio).is_ok()
                    || lrc.as_ref().is_some_and(|path| fs::symlink_metadata(path).is_ok())
                {
                    continue;
                }
                if let Some(temp) = lrc_temp.as_ref() {
                    lrc_id.clone_from(&temp.id);
                    snapshot[index].pending_publish_lrc_temp = Some(temp.clone());
                }
                let task = &mut snapshot[index];
                task.pending_publish_audio = audio.to_string_lossy().into_owned();
                task.pending_publish_audio_len = audio_len;
                task.pending_publish_audio_id.clone_from(&audio_id);
                task.pending_publish_audio_md5.clone_from(&audio_md5);
                task.pending_publish_audio_source = audio_source.to_path_buf();
                task.pending_publish_lrc = lrc.as_ref().map(|path| path.to_string_lossy().into_owned()).unwrap_or_default();
                task.pending_publish_lrc_len = lrc_len;
                task.pending_publish_lrc_id.clone_from(&lrc_id);
                task.pending_publish_lrc_md5.clone_from(&lrc_md5);
                persist_wal(&snapshot)?;

                match publish_exact_dest_pair_atomic(audio_source, lrc_temp.as_mut(), &snapshot[index], &root) {
                    Ok(()) => {
                        published = Some((audio, lrc.is_some()));
                        break;
                    }
                    Err(ExactPublishErr::AlreadyExists) => {
                        // FAT 回滚重命名可能改变歌词暂存文件身份，立刻持久化以免后续崩溃或候选耗尽时失配。
                        if let Some(temp) = lrc_temp.as_ref() {
                            if snapshot[index]
                                .pending_publish_lrc_temp
                                .as_ref()
                                .is_none_or(|saved| saved.id != temp.id)
                            {
                                snapshot[index].pending_publish_lrc_temp = Some(temp.clone());
                                persist_wal(&snapshot)?;
                            }
                        }
                        continue;
                    }
                    Err(ExactPublishErr::Fatal(err)) => return Err(err),
                }
            }
            published.ok_or_else(|| "同名文件数量超过上限".to_string())?
        };

        let task = &mut snapshot[index];
        if !cleanup_publish_temp(&mut task.pending_publish_audio_temp, Some(&root))
            || !cleanup_publish_temp(&mut task.pending_publish_lrc_temp, Some(&root))
        {
            return Err("发布暂存文件暂时无法清理".to_string());
        }
        // 清空最终快照内的 WAL。提交失败时仍用内存中的原 WAL 做精确回滚。
        task.pending_publish_audio.clear();
        task.pending_publish_audio_len = 0;
        task.pending_publish_audio_id.clear();
        task.pending_publish_audio_md5.clear();
        task.pending_publish_audio_source.clear();
        task.pending_publish_lrc.clear();
        task.pending_publish_lrc_len = 0;
        task.pending_publish_lrc_id.clear();
        task.pending_publish_lrc_md5.clear();
        task.pending_publish_root.clear();
        task.speed_bytes_per_sec = 0;
        task.saved_path = audio.to_string_lossy().into_owned();
        task.relative_dir = publication.rel_parts.join("/");
        task.ext = publication.ext;
        task.wrote_cover = publication.tags.wrote_cover;
        task.wrote_lyric = publication.tags.wrote_lyric;
        task.wrote_lrc_file = wrote_lrc;
        task.error.clear();
        task.resume_url.clear();
        task.resume_final_url.clear();
        task.resume_etag.clear();
        task.resume_total_bytes = 0;
        task.resume_part_file.clear();
        #[cfg(target_os = "android")]
        {
            task.status = "publishing".to_string();
            task.percent = 99.5;
            task.android_publish_state = "pending".to_string();
            task.android_publish_mime = publication.mime;
            task.android_publish_name = audio.file_name().unwrap_or_default().to_string_lossy().into_owned();
            task.android_publish_token = generate_publish_token();
        }
        #[cfg(not(target_os = "android"))]
        {
            task.status = "completed".to_string();
            task.percent = 100.0;
            task.finished_at = now_secs();
            task.raw_track = Value::Null;
        }
        persist_queue_snapshot(app, &snapshot).map_err(|err| format!("保存下载队列状态失败: {err}"))?;
        let completed = snapshot[index].clone();
        COORDINATOR.lock().unwrap().tasks[index] = completed.clone();
        Ok(completed)
    })();
    if result.is_err() {
        let mut wal = COORDINATOR.lock().unwrap().tasks[index].clone();
        recover_publish_task(&mut wal, Some(&root));
        COORDINATOR.lock().unwrap().tasks[index] = wal;
    }
    result
}

#[cfg(target_os = "android")]
fn android_publish_payload(task: &DownloadTask) -> Value {
    json!({
        "taskId": task.id,
        "runGen": task.run_gen,
        "publishToken": task.android_publish_token,
        "sourcePath": task.saved_path,
        "relativeSubDir": task.relative_dir,
        "displayName": if task.android_publish_name.is_empty() {
            Path::new(&task.saved_path).file_name().and_then(|name| name.to_str()).unwrap_or("track.mp3")
        } else {
            &task.android_publish_name
        },
        "mimeType": if task.android_publish_mime.is_empty() { "audio/mpeg" } else { &task.android_publish_mime },
    })
}

// =========================================================================
// 单一调度循环与崩溃恢复对账
// =========================================================================

/// 返回是否可以清除 WAL 路径。旧日志无法证明归属，只清标记，保留文件。
fn recover_pending_file(
    path: &Path,
    root: Option<&Path>,
    expected_len: u64,
    expected_id: &str,
    expected_md5: &str,
) -> bool {
    recover_publish_file(path, root, Some(expected_len), expected_id, expected_md5, false)
}

fn recover_publish_temp(temp: &PublishTemp, root: Option<&Path>) -> bool {
    if temp.pre_create && temp.id.is_empty() {
        // 创建前预登记窗口崩溃：仅当是自有随机命名的 0 字节暂存文件时才清理。
        if !is_owned_publish_temp_name(&temp.path) {
            return true;
        }
        return recover_publish_file(&temp.path, root, Some(0), "", "", true);
    }
    // 崩溃时暂存文件可能尚未写完，优先按稳定身份清理；若是自有随机命名的已完成暂存（如 FAT 回滚改了 FileIndex）
    // 且长度与摘要完全吻合，也允许安全清理，杜绝遗留孤儿暂存文件。
    let md5 = if is_owned_publish_temp_name(&temp.path) && temp.len.is_some() {
        temp.md5.as_str()
    } else {
        ""
    };
    recover_publish_file(&temp.path, root, temp.len, &temp.id, md5, false)
}

fn recover_publish_file(
    path: &Path,
    root: Option<&Path>,
    len: Option<u64>,
    id: &str,
    md5: &str,
    allow_pre_create_empty: bool,
) -> bool {
    if path.as_os_str().is_empty() || (!allow_pre_create_empty && id.is_empty() && md5.is_empty()) {
        return true;
    }
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) => return err.kind() == ErrorKind::NotFound,
    };
    if !meta.is_file() || len.is_some_and(|len| meta.len() != len) {
        return true;
    }
    let Some(root) = root else {
        return false;
    };
    let canonical = match fs::canonicalize(path) {
        Ok(canonical) => canonical,
        Err(err) => return err.kind() == ErrorKind::NotFound,
    };
    if !canonical.starts_with(root) {
        return true;
    }
    match remove_publish_file(&canonical, root, len, id, md5, allow_pre_create_empty) {
        Ok(()) => true,
        Err(err) => err.kind() == ErrorKind::NotFound,
    }
}

#[cfg(windows)]
fn remove_publish_file(
    path: &Path,
    root: &Path,
    len: Option<u64>,
    id: &str,
    md5: &str,
    allow_pre_create_empty: bool,
) -> io::Result<()> {
    use std::ffi::OsString;
    use std::os::windows::{ffi::OsStringExt, fs::OpenOptionsExt, io::AsRawHandle};
    use windows::Win32::{Foundation::{BOOLEAN, HANDLE}, Storage::FileSystem::{
        FileDispositionInfo, GetFinalPathNameByHandleW, SetFileInformationByHandle, DELETE,
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_DISPOSITION_INFO,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_READ, FILE_NAME_NORMALIZED,
        FILE_READ_ATTRIBUTES, FILE_SHARE_READ,
    }};

    let can_match_md5 = !md5.is_empty() && len.is_some();
    let pre_info = path_file_info(path)?;
    let pre_size = (u64::from(pre_info.nFileSizeHigh) << 32) | u64::from(pre_info.nFileSizeLow);
    let pre_id_matches = !id.is_empty() && windows_identity(&pre_info) == id;
    let pre_empty_temp = allow_pre_create_empty && pre_size == 0 && is_owned_publish_temp_name(path);
    // 先用只读句柄检查第三方文件，避免对它们请求删除权限。
    if !pre_id_matches && !pre_empty_temp {
        if !can_match_md5 || len.is_some_and(|expected| expected != pre_size) {
            return Ok(());
        }
        if file_md5_path(path)? != md5 {
            return Ok(());
        }
    }
    let access = if can_match_md5 {
        (DELETE | FILE_READ_ATTRIBUTES | FILE_GENERIC_READ).0
    } else {
        (DELETE | FILE_READ_ATTRIBUTES).0
    };
    let mut file = OpenOptions::new()
        .access_mode(access)
        .share_mode(FILE_SHARE_READ.0)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(path)?;
    let info = windows_file_info(&file)?;
    let size = (u64::from(info.nFileSizeHigh) << 32) | u64::from(info.nFileSizeLow);
    if info.dwFileAttributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT).0 != 0
        || len.is_some_and(|len| len != size)
    {
        return Ok(());
    }
    let handle_owned = (!id.is_empty() && windows_identity(&info) == id)
        || (allow_pre_create_empty && size == 0 && is_owned_publish_temp_name(path))
        || (can_match_md5 && file_md5_stream(&mut file)? == md5);
    if !handle_owned {
        return Ok(());
    }

    // 路径、身份/摘要和删除使用同一个句柄，避免校验后路径被替换时误删新文件。
    let handle = HANDLE(file.as_raw_handle());
    let mut wide = vec![0; 260];
    let final_path = loop {
        let count = unsafe { GetFinalPathNameByHandleW(handle, &mut wide, FILE_NAME_NORMALIZED) } as usize;
        if count == 0 {
            return Err(io::Error::last_os_error());
        }
        if count < wide.len() {
            break PathBuf::from(OsString::from_wide(&wide[..count]));
        }
        wide.resize(count + 1, 0);
    };
    if !final_path.starts_with(root) {
        return Ok(());
    }
    let disposition = FILE_DISPOSITION_INFO { DeleteFile: BOOLEAN(1) };
    unsafe {
        SetFileInformationByHandle(
            handle,
            FileDispositionInfo,
            (&disposition as *const FILE_DISPOSITION_INFO).cast(),
            std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32,
        )
    }
    .map_err(|err| io::Error::from_raw_os_error(err.code().0 & 0xffff))
}

#[cfg(not(windows))]
fn remove_publish_file(
    path: &Path,
    _root: &Path,
    len: Option<u64>,
    id: &str,
    md5: &str,
    allow_pre_create_empty: bool,
) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || len.is_some_and(|len| len != meta.len()) {
        return Ok(());
    }
    let owned = {
        #[cfg(unix)]
        {
            (!id.is_empty() && unix_identity(&meta) == id)
                || (allow_pre_create_empty && meta.len() == 0 && is_owned_publish_temp_name(path))
                || (!md5.is_empty() && len.is_some() && file_md5_path(path)? == md5)
        }
        #[cfg(not(unix))]
        {
            let _ = (id, md5, allow_pre_create_empty);
            false
        }
    };
    if owned {
        return fs::remove_file(path);
    }
    Ok(())
}

fn cleanup_publish_temp(temp: &mut Option<PublishTemp>, root: Option<&Path>) -> bool {
    if temp.as_ref().is_none_or(|temp| recover_publish_temp(temp, root)) {
        *temp = None;
        true
    } else {
        false
    }
}

fn has_publish_wal(task: &DownloadTask) -> bool {
    !task.pending_publish_audio.is_empty()
        || !task.pending_publish_lrc.is_empty()
        || task.pending_publish_audio_temp.is_some()
        || task.pending_publish_lrc_temp.is_some()
}

fn recover_publish_task(task: &mut DownloadTask, current_root: Option<&Path>) -> bool {
    if !has_publish_wal(task) {
        return false;
    }
    // 即使用户改了下载目录，仍按写日志时的根目录检查，但不跟随被替换的根路径。
    let saved_root = task.pending_publish_root.clone();
    let root = if saved_root.as_os_str().is_empty() {
        current_root
    } else {
        Some(saved_root.as_path())
    };
    // 仅当发布源文件已因无硬链接重命名（如 FAT）被消耗时，才启用「长度 + MD5」身份兜底；
    // 若源文件仍在，说明重命名未发生，任何第三方在目标路径抢先写入的同内容文件绝不会被误删。
    let path_consumed = |path: &Path| {
        !path.as_os_str().is_empty()
            && matches!(fs::symlink_metadata(path), Err(err) if err.kind() == ErrorKind::NotFound)
    };
    let audio_source_consumed = path_consumed(&task.pending_publish_audio_source);
    let lrc_source_consumed = task
        .pending_publish_lrc_temp
        .as_ref()
        .is_some_and(|temp| path_consumed(&temp.path));
    let mut changed = false;
    if !task.pending_publish_audio.is_empty()
        && recover_pending_file(
            Path::new(&task.pending_publish_audio),
            root,
            task.pending_publish_audio_len,
            &task.pending_publish_audio_id,
            if audio_source_consumed {
                &task.pending_publish_audio_md5
            } else {
                ""
            },
        )
    {
        task.pending_publish_audio.clear();
        task.pending_publish_audio_len = 0;
        task.pending_publish_audio_id.clear();
        task.pending_publish_audio_md5.clear();
        task.pending_publish_audio_source.clear();
        changed = true;
    }
    if !task.pending_publish_lrc.is_empty()
        && recover_pending_file(
            Path::new(&task.pending_publish_lrc),
            root,
            task.pending_publish_lrc_len,
            &task.pending_publish_lrc_id,
            if lrc_source_consumed {
                &task.pending_publish_lrc_md5
            } else {
                ""
            },
        )
    {
        task.pending_publish_lrc.clear();
        task.pending_publish_lrc_len = 0;
        task.pending_publish_lrc_id.clear();
        task.pending_publish_lrc_md5.clear();
        changed = true;
    }
    if task.pending_publish_audio_temp.is_some() {
        changed |= cleanup_publish_temp(&mut task.pending_publish_audio_temp, root);
    }
    if task.pending_publish_lrc_temp.is_some() {
        changed |= cleanup_publish_temp(&mut task.pending_publish_lrc_temp, root);
    }
    if !has_publish_wal(task) {
        task.pending_publish_root.clear();
    }
    changed
}

fn recover_queue(app: &AppHandle) {
    // 启动恢复：加载持久化队列，将上次中断时的活跃任务重置为 paused，并清理孤儿临时文件
    let persisted_path = queue_file_path(app);
    let mut loaded: Vec<DownloadTask> = fs::read_to_string(&persisted_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();

    let cfg = load_config(app);
    let dl_root = resolve_download_root(app, &cfg);
    let canon_dl_root = fs::canonicalize(&dl_root).ok();

    let mut active_parts = HashSet::new();
    let mut changed = false;
    for task in &mut loaded {
        if task.status == "completed" && !task.raw_track.is_null() {
            task.raw_track = Value::Null;
            changed = true;
        }
        changed |= recover_publish_task(task, canon_dl_root.as_deref());

        if task.status == "publishing" && task.android_publish_state == "pending" {
            // Android 尚未完成系统媒体库发布：若私有暂存文件仍在则保留 pending 供前端启动续发
            if !task.saved_path.is_empty() && Path::new(&task.saved_path).is_file() {
                changed |= task.speed_bytes_per_sec != 0;
                task.speed_bytes_per_sec = 0;
                #[cfg(target_os = "android")]
                if task.android_publish_token.is_empty() {
                    task.android_publish_token = generate_publish_token();
                    changed = true;
                }
            } else {
                changed = true;
                task.status = "paused".to_string();
                task.android_publish_state.clear();
                task.android_publish_token.clear();
                task.speed_bytes_per_sec = 0;
            }
        } else if matches!(
            task.status.as_str(),
            "resolving" | "downloading" | "tagging" | "publishing"
        ) {
            changed = true;
            task.status = "paused".to_string();
            task.speed_bytes_per_sec = 0;
        }
        if task.status == "paused" && !task.resume_part_file.is_empty() {
            if Path::new(&task.resume_part_file).is_file() {
                active_parts.insert(task.resume_part_file.clone());
            } else {
                changed = true;
                task.resume_part_file.clear();
                task.resume_final_url.clear();
                task.resume_etag.clear();
                task.resume_total_bytes = 0;
            }
        }
    }

    // 清理无对应暂停任务的孤儿 .part / .ypm-tag-* 临时文件（staging 目录）
    let stage = staging_dir(app);
    if let Ok(entries) = fs::read_dir(&stage) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_file() {
                let p_str = p.to_string_lossy().to_string();
                if !active_parts.contains(&p_str) {
                    let _ = fs::remove_file(&p);
                }
            }
        }
    }

    if changed {
        if let Err(err) = persist_queue_snapshot(app, &loaded) {
            eprintln!("[download] 下载队列恢复结果落盘失败: {err}");
        }
    }
    COORDINATOR.lock().unwrap().tasks = loaded;
}

pub fn init(app: &AppHandle) {
    if APP_CELL.set(app.clone()).is_err() {
        return;
    }
    let app_loop = app.clone();
    tauri::async_runtime::spawn(async move {
        let recover_app = app_loop.clone();
        let result = tokio::task::spawn_blocking(move || recover_queue(&recover_app))
            .await
            .map_err(|err| format!("下载队列恢复线程异常退出: {err}"));
        if let Err(err) = &result {
            eprintln!("[download] {err}");
            RECOVERY.send_replace(Some(result));
            return;
        }
        {
            let _transaction = QUEUE_TRANSACTION.lock().await;
            emit_state(&app_loop);
            RECOVERY.send_replace(Some(Ok(())));
        }
        let progress_app = app_loop.clone();
        tauri::async_runtime::spawn(async move {
            let mut active = PROGRESS_ACTIVE.subscribe();
            loop {
                if active.wait_for(|active| *active).await.is_err() {
                    break;
                }
                loop {
                    tokio::select! {
                        _ = tokio::time::sleep(Duration::from_millis(PROGRESS_EMIT_INTERVAL_MS)) => {
                            emit_progress(&progress_app);
                        }
                        _ = active.changed() => {
                            if !*active.borrow() {
                                break;
                            }
                        }
                    }
                }
            }
        });
        let notify = SCHEDULER_NOTIFY.clone();
        loop {
            let spawned_any = dispatch_next_tasks(&app_loop).await;
            if !spawned_any {
                notify.notified().await;
            } else {
                tokio::task::yield_now().await;
            }
        }
    });
}

async fn dispatch_next_tasks(app: &AppHandle) -> bool {
    let _transaction = QUEUE_TRANSACTION.lock().await;
    let cfg = load_config(app);
    let max_conc = cfg.concurrency.clamp(1, 8);
    let mut to_spawn: Vec<(String, u64, watch::Receiver<bool>)> = Vec::new();

    {
        let mut coord = COORDINATOR.lock().unwrap();
        while coord.running_count < max_conc {
            let Some(next_idx) = coord
                .tasks
                .iter()
                .position(|t| t.status == "queued" && !coord.active_workers.contains(&t.id))
            else {
                break;
            };
            let (id, gen) = {
                let t = &mut coord.tasks[next_idx];
                t.run_gen = t.run_gen.saturating_add(1);
                t.status = "resolving".to_string();
                t.error.clear();
                (t.id.clone(), t.run_gen)
            };
            let (tx, rx) = watch::channel(false);
            coord.active_workers.insert(id.clone());
            coord.active_cancels.insert(id.clone(), (gen, tx));
            coord.running_count += 1;
            to_spawn.push((id, gen, rx));
        }
    }

    if to_spawn.is_empty() {
        return false;
    }

    emit_state(app);
    for (id, gen, rx) in to_spawn {
        let app_clone = app.clone();
        tauri::async_runtime::spawn(async move {
            run_download_task(app_clone, id, gen, rx).await;
        });
    }
    true
}

// =========================================================================
// Tauri Commands
// =========================================================================

#[tauri::command]
pub async fn download_get_state(app: AppHandle) -> Result<Value, String> {
    let _transaction = queue_transaction().await?;
    Ok(build_state_payload(&app, false))
}

#[tauri::command]
pub async fn download_replay_android_publishes(app: AppHandle) -> usize {
    #[cfg(target_os = "android")]
    {
        let Ok(_transaction) = queue_transaction().await else {
            return 0;
        };
        let payloads: Vec<_> = COORDINATOR
            .lock()
            .unwrap()
            .tasks
            .iter()
            .filter(|task| task.status == "publishing" && task.android_publish_state == "pending")
            .map(android_publish_payload)
            .collect();
        payloads
            .into_iter()
            .map(|payload| app.emit("download-android-publish", payload))
            .filter(Result::is_ok)
            .count()
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        0
    }
}

#[tauri::command]
pub async fn download_set_session_cookie(cookie: String) -> Result<(), String> {
    *ACTIVE_COOKIE.lock().unwrap() = cookie.trim().to_string();
    Ok(())
}

#[tauri::command]
pub async fn download_update_config(
    app: AppHandle,
    config: DownloadConfig,
) -> Result<Value, String> {
    let _transaction = queue_transaction().await?;
    let clean = config.normalized();
    let save_app = app.clone();
    tokio::task::spawn_blocking(move || save_config(&save_app, &clean))
        .await
        .map_err(|err| err.to_string())??;
    let state = emit_state(&app);
    SCHEDULER_NOTIFY.notify_one();
    Ok(state)
}

#[tauri::command]
pub async fn download_pick_dir(app: AppHandle) -> Result<Option<String>, String> {
    #[cfg(desktop)]
    {
        let (tx, rx) = tokio::sync::oneshot::channel();
        app.dialog()
            .file()
            .set_title("选择下载根目录")
            .pick_folder(move |folder| {
                let path = folder
                    .and_then(|f| f.into_path().ok())
                    .map(|p| p.to_string_lossy().to_string());
                let _ = tx.send(path);
            });
        Ok(rx.await.ok().flatten())
    }
    #[cfg(not(desktop))]
    {
        let cfg = load_config(&app);
        Ok(Some(
            resolve_download_root(&app, &cfg)
                .to_string_lossy()
                .to_string(),
        ))
    }
}

fn queued_track_ids(tasks: &[DownloadTask], list_name: &str) -> HashSet<String> {
    tasks
        .iter()
        .filter(|task| {
            task.list_name == list_name && (task.status == "paused" || is_active(&task.status))
        })
        .map(|task| task.track_id.clone())
        .collect()
}

#[tauri::command]
pub async fn download_enqueue(app: AppHandle, req: EnqueueBatchRequest) -> Result<Value, String> {
    let _transaction = queue_transaction().await?;
    // 会话 Cookie 仅由 download_set_session_cookie 统一维护，入队批次不得覆写较新会话
    let _ = &req.cookie;
    let cfg = load_config(&app);
    // 单批次目录模式仅绑定到本批任务，绝不篡改全局默认 downloadConfig.folder_mode
    let task_folder_mode = req
        .folder_mode
        .as_deref()
        .filter(|fm| matches!(*fm, "list" | "artist_album" | "flat"))
        .unwrap_or(&cfg.folder_mode)
        .to_string();
    let quality = req
        .quality
        .as_deref()
        .filter(|q| {
            matches!(
                *q,
                "auto" | "hires" | "lossless" | "exhigh" | "higher" | "standard"
            )
        })
        .unwrap_or(&cfg.quality)
        .to_string();
    let list_name = req.list_name.trim().to_string();

    let added;
    let mut skipped = 0usize;
    let ts = now_secs();

    {
        let mut coord = COORDINATOR.lock().unwrap();
        let mut track_ids = queued_track_ids(&coord.tasks, &list_name);
        let mut batch = Vec::new();
        for (idx, item) in req.tracks.into_iter().enumerate() {
            let track_id = match &item.id {
                Value::Number(n) => n.to_string(),
                Value::String(s) => s.trim().to_string(),
                _ => continue,
            };
            if track_id.is_empty() || track_id.starts_with("local:") {
                skipped += 1;
                continue;
            }
            if !track_ids.insert(track_id.clone()) {
                skipped += 1;
                continue;
            }

            let task_id = generate_unique_task_id(&track_id, ts);
            let list_index = item.list_index.or(Some((idx + 1) as u32));
            let task = DownloadTask {
                id: task_id,
                track_id,
                title: item.name.trim().to_string(),
                artist: if item.artist.trim().is_empty() {
                    "未知歌手".to_string()
                } else {
                    item.artist.trim().to_string()
                },
                album: item.album.trim().to_string(),
                track_number: item.track_number,
                year: item.year,
                duration_ms: item.duration_ms,
                cover_url: item.cover_url,
                list_name: list_name.clone(),
                list_index,
                folder_mode: task_folder_mode.clone(),
                requested_quality: quality.clone(),
                actual_quality: String::new(),
                source_label: String::new(),
                status: "queued".to_string(),
                downloaded_bytes: 0,
                total_bytes: 0,
                speed_bytes_per_sec: 0,
                percent: 0.0,
                saved_path: String::new(),
                relative_dir: String::new(),
                ext: String::new(),
                error: String::new(),
                wrote_cover: false,
                wrote_lyric: false,
                wrote_lrc_file: false,
                android_uri: String::new(),
                android_publish_state: String::new(),
                android_publish_mime: String::new(),
                android_publish_name: String::new(),
                android_publish_token: String::new(),
                created_at: ts,
                finished_at: 0,
                run_gen: 0,
                pending_publish_audio: String::new(),
                pending_publish_audio_len: 0,
                pending_publish_audio_id: String::new(),
                pending_publish_audio_md5: String::new(),
                pending_publish_audio_source: PathBuf::new(),
                pending_publish_lrc: String::new(),
                pending_publish_lrc_len: 0,
                pending_publish_lrc_id: String::new(),
                pending_publish_lrc_md5: String::new(),
                pending_publish_audio_temp: None,
                pending_publish_lrc_temp: None,
                pending_publish_root: PathBuf::new(),
                resume_url: String::new(),
                resume_final_url: String::new(),
                resume_etag: String::new(),
                resume_total_bytes: 0,
                resume_part_file: String::new(),
                raw_track: item.raw_track,
            };
            batch.push(task);
        }
        added = batch.len();
        // 保持历史单次入队的列表顺序。
        coord.tasks.splice(0..0, batch.into_iter().rev());
    }
    if added > 0 {
        persist_queue_best_effort(&app).await;
    }

    let state = emit_state(&app);
    SCHEDULER_NOTIFY.notify_one();

    Ok(json!({
        "added": added,
        "skipped": skipped,
        "state": state,
    }))
}

#[tauri::command]
pub async fn download_pause_task(app: AppHandle, task_id: String) -> Result<Value, String> {
    let _transaction = queue_transaction().await?;
    {
        let mut coord = COORDINATOR.lock().unwrap();
        coord.pending_resume.remove(&task_id);
        if let Some(t) = coord.tasks.iter_mut().find(|t| t.id == task_id) {
            if matches!(
                t.status.as_str(),
                "queued" | "resolving" | "downloading" | "tagging"
            ) {
                t.status = "paused".to_string();
                t.speed_bytes_per_sec = 0;
            }
        }
        if let Some((_, tx)) = coord.active_cancels.get(&task_id) {
            let _ = tx.send(true);
        }
    }
    persist_queue_best_effort(&app).await;
    Ok(emit_state(&app))
}

#[cfg(target_os = "android")]
async fn existing_android_stage_files(task_id: Option<&str>) -> HashSet<String> {
    let paths: Vec<_> = COORDINATOR
        .lock()
        .unwrap()
        .tasks
        .iter()
        .filter(|task| {
            task_id.is_none_or(|id| task.id == id)
                && task.status == "failed"
                && task.android_publish_state == "failed"
                && !task.saved_path.is_empty()
        })
        .map(|task| task.saved_path.clone())
        .collect();
    tokio::task::spawn_blocking(move || {
        paths
            .into_iter()
            .filter(|path| Path::new(path).is_file())
            .collect()
    })
    .await
    .unwrap_or_default()
}

#[tauri::command]
pub async fn download_resume_task(
    app: AppHandle,
    task_id: String,
    cookie: Option<String>,
) -> Result<Value, String> {
    let _transaction = queue_transaction().await?;
    let _ = cookie;
    #[cfg(target_os = "android")]
    let mut republish_payload: Option<Value> = None;
    #[cfg(target_os = "android")]
    let existing = existing_android_stage_files(Some(&task_id)).await;

    {
        let mut coord = COORDINATOR.lock().unwrap();
        let worker_active = coord.active_workers.contains(&task_id);
        if let Some(t) = coord.tasks.iter_mut().find(|t| t.id == task_id) {
            #[cfg(target_os = "android")]
            if t.status == "failed"
                && t.android_publish_state == "failed"
                && existing.contains(&t.saved_path)
            {
                if t.android_publish_token.is_empty() {
                    t.android_publish_token = generate_publish_token();
                }
                t.status = "publishing".to_string();
                t.android_publish_state = "pending".to_string();
                t.error.clear();
                republish_payload = Some(android_publish_payload(t));
            } else if matches!(t.status.as_str(), "paused" | "failed" | "cancelled") {
                t.status = "queued".to_string();
                t.error.clear();
                t.android_publish_state.clear();
                t.android_publish_token.clear();
                if worker_active {
                    coord.pending_resume.insert(task_id.clone());
                }
            }
            #[cfg(not(target_os = "android"))]
            if matches!(t.status.as_str(), "paused" | "failed" | "cancelled") {
                t.status = "queued".to_string();
                t.error.clear();
                if worker_active {
                    coord.pending_resume.insert(task_id.clone());
                }
            }
        }
    }
    persist_queue_best_effort(&app).await;
    let state = emit_state(&app);
    #[cfg(target_os = "android")]
    if let Some(payload) = republish_payload {
        let _ = app.emit("download-android-publish", payload);
    }
    SCHEDULER_NOTIFY.notify_one();
    Ok(state)
}

#[tauri::command]
pub async fn download_cancel_task(app: AppHandle, task_id: String) -> Result<Value, String> {
    let _transaction = queue_transaction().await?;
    let mut part_to_clean = None;
    {
        let mut coord = COORDINATOR.lock().unwrap();
        coord.pending_resume.remove(&task_id);
        let worker_active = coord.active_workers.contains(&task_id);
        if let Some(t) = coord.tasks.iter_mut().find(|t| t.id == task_id) {
            // 若旧 worker 仍在收尾释放句柄，交由 worker 退出时删除 .part，避免 Windows 共享锁冲突
            if !worker_active && !t.resume_part_file.is_empty() {
                part_to_clean = Some(std::mem::take(&mut t.resume_part_file));
            }
            t.status = "cancelled".to_string();
            t.android_publish_state.clear();
            t.android_publish_token.clear();
            t.speed_bytes_per_sec = 0;
        }
        if let Some((_, tx)) = coord.active_cancels.get(&task_id) {
            let _ = tx.send(true);
        }
    }
    persist_queue_best_effort(&app).await;
    if let Some(p) = part_to_clean {
        let _ = tokio::fs::remove_file(p).await;
    }
    Ok(emit_state(&app))
}

#[tauri::command]
pub async fn download_remove_task(app: AppHandle, task_id: String) -> Result<Value, String> {
    let _transaction = queue_transaction().await?;
    let wal = COORDINATOR
        .lock()
        .unwrap()
        .tasks
        .iter()
        .find(|task| task.id == task_id && has_publish_wal(task))
        .cloned();
    if let Some(mut task) = wal {
        let root = resolve_download_root(&app, &load_config(&app));
        let task = tokio::task::spawn_blocking(move || {
            let root = fs::canonicalize(root).ok();
            recover_publish_task(&mut task, root.as_deref());
            task
        })
        .await
        .map_err(|err| format!("清理发布日志的线程异常退出: {err}"))?;
        if has_publish_wal(&task) {
            return Err("发布文件暂时无法清理，已保留任务以便重试".to_string());
        }
    }
    let mut part_to_clean = None;
    {
        let mut coord = COORDINATOR.lock().unwrap();
        coord.pending_resume.remove(&task_id);
        let worker_active = coord.active_workers.contains(&task_id);
        if let Some((_, tx)) = coord.active_cancels.get(&task_id) {
            let _ = tx.send(true);
        }
        if let Some(pos) = coord.tasks.iter().position(|t| t.id == task_id) {
            let removed = coord.tasks.remove(pos);
            if !removed.resume_part_file.is_empty() {
                if worker_active {
                    coord
                        .deferred_part_cleanup
                        .insert(task_id.clone(), removed.resume_part_file);
                } else {
                    part_to_clean = Some(removed.resume_part_file);
                }
            }
        }
    }
    persist_queue_best_effort(&app).await;
    if let Some(p) = part_to_clean {
        let _ = tokio::fs::remove_file(p).await;
    }
    Ok(emit_state(&app))
}

#[tauri::command]
pub async fn download_pause_all(app: AppHandle) -> Result<Value, String> {
    let _transaction = queue_transaction().await?;
    {
        let mut coord = COORDINATOR.lock().unwrap();
        coord.pending_resume.clear();
        for t in &mut coord.tasks {
            if matches!(
                t.status.as_str(),
                "queued" | "resolving" | "downloading" | "tagging"
            ) {
                t.status = "paused".to_string();
                t.speed_bytes_per_sec = 0;
            }
        }
        for (_, (_, tx)) in &coord.active_cancels {
            let _ = tx.send(true);
        }
    }
    persist_queue_best_effort(&app).await;
    Ok(emit_state(&app))
}

#[tauri::command]
pub async fn download_resume_all(app: AppHandle, cookie: Option<String>) -> Result<Value, String> {
    let _transaction = queue_transaction().await?;
    let _ = cookie;
    {
        let mut coord = COORDINATOR.lock().unwrap();
        let CoordinatorState {
            tasks,
            active_workers,
            pending_resume,
            ..
        } = &mut *coord;
        for t in tasks.iter_mut() {
            if t.status == "paused" {
                t.status = "queued".to_string();
                t.error.clear();
                if active_workers.contains(&t.id) {
                    pending_resume.insert(t.id.clone());
                }
            }
        }
    }
    persist_queue_best_effort(&app).await;
    let state = emit_state(&app);
    SCHEDULER_NOTIFY.notify_one();
    Ok(state)
}

#[tauri::command]
pub async fn download_retry_failed(
    app: AppHandle,
    cookie: Option<String>,
) -> Result<Value, String> {
    let _transaction = queue_transaction().await?;
    let _ = cookie;
    #[cfg(target_os = "android")]
    let mut republish_list: Vec<Value> = Vec::new();
    #[cfg(target_os = "android")]
    let existing = existing_android_stage_files(None).await;
    {
        let mut coord = COORDINATOR.lock().unwrap();
        let CoordinatorState {
            tasks,
            active_workers,
            pending_resume,
            ..
        } = &mut *coord;
        for t in tasks.iter_mut() {
            #[cfg(target_os = "android")]
            if t.status == "failed"
                && t.android_publish_state == "failed"
                && existing.contains(&t.saved_path)
            {
                if t.android_publish_token.is_empty() {
                    t.android_publish_token = generate_publish_token();
                }
                t.status = "publishing".to_string();
                t.android_publish_state = "pending".to_string();
                t.error.clear();
                republish_list.push(android_publish_payload(t));
                continue;
            }
            if matches!(t.status.as_str(), "failed" | "cancelled") {
                t.status = "queued".to_string();
                t.error.clear();
                t.android_publish_state.clear();
                t.android_publish_token.clear();
                if t.resume_etag.is_empty() || t.resume_total_bytes == 0 {
                    t.downloaded_bytes = 0;
                    t.percent = 0.0;
                }
                if active_workers.contains(&t.id) {
                    pending_resume.insert(t.id.clone());
                }
            }
        }
    }
    persist_queue_best_effort(&app).await;
    let state = emit_state(&app);
    #[cfg(target_os = "android")]
    for payload in republish_list {
        let _ = app.emit("download-android-publish", payload);
    }
    SCHEDULER_NOTIFY.notify_one();
    Ok(state)
}

#[tauri::command]
pub async fn download_clear_completed(app: AppHandle) -> Result<Value, String> {
    let _transaction = queue_transaction().await?;
    {
        let mut coord = COORDINATOR.lock().unwrap();
        coord
            .tasks
            .retain(|t| has_publish_wal(t) || !matches!(t.status.as_str(), "completed" | "cancelled"));
    }
    persist_queue_best_effort(&app).await;
    Ok(emit_state(&app))
}

#[tauri::command]
pub async fn download_open_folder(app: AppHandle, path: Option<String>) -> Result<bool, String> {
    #[cfg(desktop)]
    {
        use tauri_plugin_opener::OpenerExt;
        let cfg = load_config(&app);
        let target = match path.as_deref().filter(|s| !s.trim().is_empty()) {
            Some(p) => {
                let pb = PathBuf::from(p);
                if tokio::fs::metadata(&pb)
                    .await
                    .is_ok_and(|meta| meta.is_file())
                {
                    pb.parent().map(Path::to_path_buf).unwrap_or(pb)
                } else {
                    pb
                }
            }
            None => {
                let root = resolve_download_root(&app, &cfg);
                let _ = tokio::fs::create_dir_all(&root).await;
                root
            }
        };
        app.opener()
            .open_path(target.to_string_lossy().to_string(), None::<&str>)
            .map_err(|e| format!("打开目录失败: {e}"))?;
        Ok(true)
    }
    #[cfg(not(desktop))]
    {
        let _ = (app, path);
        Ok(false)
    }
}

#[tauri::command]
pub async fn download_confirm_android_publish(
    app: AppHandle,
    task_id: String,
    run_gen: u64,
    publish_token: String,
    ok: bool,
    uri: Option<String>,
    display_path: Option<String>,
    error: Option<String>,
) -> Result<Value, String> {
    let _transaction = queue_transaction().await?;
    let mut private_staged_to_remove: Option<PathBuf> = None;
    let mut changed = false;
    let private_downloads_root = settings::app_data_dir(&app).join("downloads");
    {
        let mut coord = COORDINATOR.lock().unwrap();
        if let Some(t) = coord.tasks.iter_mut().find(|t| t.id == task_id) {
            // 仅当任务严格处于 publishing/pending 且世代与幂等令牌全部吻合时才允许提交，绝不覆盖取消/已完成状态
            let matches_pending = t.status == "publishing"
                && t.android_publish_state == "pending"
                && t.run_gen == run_gen
                && !t.android_publish_token.is_empty()
                && t.android_publish_token == publish_token;
            if matches_pending {
                changed = true;
                let published_ok = ok
                    && uri
                        .as_deref()
                        .map(|s| !s.trim().is_empty())
                        .unwrap_or(false);
                if published_ok {
                    let old_saved = t.saved_path.clone();
                    t.status = "completed".to_string();
                    t.raw_track = Value::Null;
                    t.percent = 100.0;
                    t.android_publish_state = "published".to_string();
                    t.android_uri = uri.unwrap_or_default();
                    t.error.clear();
                    t.finished_at = now_secs();
                    if let Some(dp) = display_path.filter(|s| !s.trim().is_empty()) {
                        t.saved_path = dp.clone();
                        if old_saved != dp && !old_saved.is_empty() {
                            private_staged_to_remove = Some(PathBuf::from(old_saved));
                        }
                    }
                } else {
                    t.status = "failed".to_string();
                    t.android_publish_state = "failed".to_string();
                    t.error = error
                        .filter(|s| !s.trim().is_empty())
                        .unwrap_or_else(|| "发布音频至系统音乐库失败".to_string());
                }
            }
        }
    }
    if changed {
        if let Err(err) = persist_queue(&app).await {
            // 保留私有副本，重启后可按同一 publish_token 幂等恢复。
            eprintln!("[download] Android 发布确认落盘失败: {err}");
        } else if let Some(staged) = private_staged_to_remove {
            let _ = tokio::task::spawn_blocking(move || {
                if let (Ok(root), Ok(staged)) = (
                    fs::canonicalize(&private_downloads_root),
                    fs::canonicalize(staged),
                ) {
                    if staged.starts_with(root) {
                        let _ = fs::remove_file(staged);
                    }
                }
            })
            .await;
        }
        return Ok(emit_state(&app));
    }
    Ok(build_state_payload(&app, false))
}

// =========================================================================
// 单元测试：路径安全清洗、列表分目录、容器魔数探测、翻译歌词合并、lofty 真实写标签与回读
// =========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_task() -> DownloadTask {
        DownloadTask {
            id: "t1".into(),
            track_id: "186016".into(),
            title: "晴天".into(),
            artist: "周杰伦".into(),
            album: "叶惠美".into(),
            track_number: Some(3),
            year: Some(2003),
            duration_ms: 269000,
            cover_url: String::new(),
            list_name: "我喜欢的音乐".into(),
            list_index: Some(3),
            folder_mode: String::new(),
            requested_quality: "lossless".into(),
            actual_quality: String::new(),
            source_label: String::new(),
            status: "queued".into(),
            downloaded_bytes: 0,
            total_bytes: 0,
            speed_bytes_per_sec: 0,
            percent: 0.0,
            saved_path: String::new(),
            relative_dir: String::new(),
            ext: String::new(),
            error: String::new(),
            wrote_cover: false,
            wrote_lyric: false,
            wrote_lrc_file: false,
            android_uri: String::new(),
            android_publish_state: String::new(),
            android_publish_mime: String::new(),
            android_publish_name: String::new(),
            android_publish_token: String::new(),
            created_at: 0,
            finished_at: 0,
            run_gen: 0,
            pending_publish_audio: String::new(),
            pending_publish_audio_len: 0,
            pending_publish_audio_id: String::new(),
            pending_publish_audio_md5: String::new(),
            pending_publish_audio_source: PathBuf::new(),
            pending_publish_lrc: String::new(),
            pending_publish_lrc_len: 0,
            pending_publish_lrc_id: String::new(),
            pending_publish_lrc_md5: String::new(),
            pending_publish_audio_temp: None,
            pending_publish_lrc_temp: None,
            pending_publish_root: PathBuf::new(),
            resume_url: String::new(),
            resume_final_url: String::new(),
            resume_etag: String::new(),
            resume_total_bytes: 0,
            resume_part_file: String::new(),
            raw_track: Value::Null,
        }
    }

    #[test]
    fn progress_delta_omits_internal_and_inactive_data() {
        let mut active = sample_task();
        active.status = "downloading".into();
        active.raw_track = json!({ "extra": [1, 2] });
        active.resume_url = "https://example.org/audio".into();
        let mut completed = active.clone();
        completed.status = "completed".into();
        let view = serde_json::to_value(DownloadTaskView::from(&active)).unwrap();
        assert!(view.get("rawTrack").is_none());
        assert!(view.get("resumeUrl").is_none());
        assert!(view.get("pendingPublishAudio").is_none());
        assert!(serde_json::to_value(&active)
            .unwrap()
            .get("rawTrack")
            .is_some());
        let delta = serde_json::to_value(progress_delta(42, 7, &[active, completed])).unwrap();
        assert_eq!(delta["rev"], 42);
        assert_eq!(delta["baseStateRev"], 7);
        assert_eq!(delta["summary"]["completed"], 1);
        let updates = delta["updates"].as_array().unwrap();
        assert_eq!(updates.len(), 1);
        assert_eq!(updates[0].as_object().unwrap().len(), 6);
        assert_eq!(updates[0]["status"], "downloading");
    }

    #[test]
    fn state_payload_captures_monotonic_progress_revision() {
        let mut coord = CoordinatorState::new();
        let snapshot = |coord: &CoordinatorState| {
            serde_json::to_value(state_payload(coord, DownloadConfig::default(), String::new()))
                .unwrap()
        };
        assert!(next_progress_payload(&mut coord).is_none());
        assert_eq!(snapshot(&coord)["progressRev"], 0);
        let mut task = sample_task();
        task.status = "downloading".into();
        coord.tasks.push(task);
        for (rev, state_rev) in [(1, 4), (2, 5)] {
            coord.state_rev = state_rev;
            coord.tasks[0].downloaded_bytes = rev * 100;
            let frame = next_progress_payload(&mut coord).unwrap();
            let state = snapshot(&coord);
            assert_eq!(frame["rev"], rev);
            assert_eq!(frame["baseStateRev"], state["rev"]);
            assert_eq!(state["progressRev"], rev);
            assert_eq!(state["tasks"][0]["downloadedBytes"], rev * 100);
        }
    }

    #[test]
    fn dedup_keys_are_scoped_to_active_tasks_and_list() {
        let mut queued = sample_task();
        queued.status = "queued".into();
        queued.list_name = "专辑".into();
        let mut completed = queued.clone();
        completed.track_id = "completed".into();
        completed.status = "completed".into();
        let mut other_list = queued.clone();
        other_list.track_id = "other".into();
        other_list.list_name = "另一张专辑".into();
        let key = queued.track_id.clone();
        let mut known = queued_track_ids(&[queued, completed, other_list], "专辑");
        assert!(!known.insert(key));
        assert!(known.insert("completed".into()));
        assert!(known.insert("other".into()));
    }

    #[test]
    fn sanitizes_windows_reserved_names_and_illegal_chars() {
        assert_eq!(sanitize_path_segment("CON", "fb"), "_CON");
        assert_eq!(sanitize_path_segment("nul.txt", "fb"), "_nul.txt");
        assert_eq!(sanitize_path_segment("A/B:C*?<>|", "fb"), "A_B_C_____");
        assert_eq!(sanitize_path_segment("...", "fb"), "fb");
        assert_eq!(sanitize_path_segment("..", "fb"), "fb");
    }

    #[test]
    fn builds_list_and_artist_album_directories_with_per_task_folder_mode() {
        let mut task = sample_task();
        let mut cfg = DownloadConfig::default();
        let (rel, stem) = build_target_rel_dir_and_stem(&task, &cfg);
        assert_eq!(rel, vec!["我喜欢的音乐"]);
        assert_eq!(stem, "周杰伦 - 晴天");

        // 单任务锁定 flat 时不受全局 artist_album 污染
        cfg.folder_mode = "artist_album".into();
        cfg.file_name_format = "index-artist-title".into();
        let (rel2, stem2) = build_target_rel_dir_and_stem(&task, &cfg);
        assert_eq!(rel2, vec!["周杰伦", "叶惠美"]);
        assert_eq!(stem2, "03 - 周杰伦 - 晴天");

        task.folder_mode = "flat".into();
        let (rel3, _) = build_target_rel_dir_and_stem(&task, &cfg);
        assert!(rel3.is_empty());
    }

    #[test]
    fn generates_globally_unique_task_ids_and_fixed_stage_keys() {
        let long_id = "x".repeat(140);
        let a = generate_unique_task_id(&long_id, 1700000000);
        let b = generate_unique_task_id(&long_id, 1700000000);
        assert_ne!(a, b);
        assert_eq!(stage_key_for_task(&a).len(), 16);
        assert_ne!(stage_key_for_task(&a), stage_key_for_task(&b));
    }

    #[test]
    fn validates_strict_content_range_strong_etag_and_login_cookie() {
        assert_eq!(
            parse_content_range_strict("bytes 1024-2047/4096"),
            Some((1024, 2047, 4096))
        );
        assert_eq!(parse_content_range_strict("bytes 1024-2047/*"), None);
        assert_eq!(parse_content_range_strict("bytes */4096"), None);
        assert_eq!(parse_content_range_strict("bytes 2048-1024/4096"), None);
        assert_eq!(parse_content_range_strict("bytes 0-4096/4096"), None);

        assert!(is_strong_etag("\"abc123\""));
        assert!(!is_strong_etag("abc123"));
        assert!(!is_strong_etag("W/\"abc123\""));
        assert!(!is_strong_etag("w/\"abc123\""));
        assert!(!is_strong_etag("   "));

        assert!(has_login_cookie("NMTID=1; MUSIC_U=deadbeef; __csrf=xyz"));
        assert!(!has_login_cookie("NMTID=1; __csrf=xyz"));
        assert!(!has_login_cookie("MUSIC_U=; __csrf=xyz"));
    }

    #[test]
    fn cross_volume_publish_fallback_copies_and_cleans_up_without_overwriting() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "ypm_dl_target_volume_{}_{}",
            std::process::id(),
            NEXT_TASK_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let target = tmp_dir.join("target");
        fs::create_dir_all(&target).unwrap();
        let stage = tmp_dir.join("stage");
        let dest = target.join("track.flac");
        fs::write(&stage, b"complete-audio").unwrap();

        // 直接走目标卷暂存路径，使测试无需第二块磁盘。
        let root = fs::canonicalize(&target).unwrap();
        let temp = stage_publish_file(&root, TempKind::Audio, |file| {
            io::copy(&mut fs::File::open(&stage)?, file).map(|_| ())
        }, |_| Ok(())).unwrap();
        publish_file(&temp.path, &dest, &temp.id).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"complete-audio");
        assert_eq!(file_identity(&dest).as_deref(), Some(temp.id.as_str()));
        fs::write(&stage, b"another-track").unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"complete-audio");
        assert_eq!(
            publish_file(&temp.path, &dest, &temp.id).unwrap_err().kind(),
            ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(&dest).unwrap(), b"complete-audio");
        assert!(recover_publish_temp(&temp, Some(&root)));
        assert_eq!(fs::read_dir(&target).unwrap().count(), 1);
        fs::remove_dir_all(&tmp_dir).unwrap();
    }

    #[cfg(any(windows, target_os = "linux", target_os = "android", target_vendor = "apple"))]
    #[test]
    fn rename_fallback_never_replaces_an_existing_destination() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "ypm_dl_rename_{}_{}",
            std::process::id(),
            NEXT_TASK_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&tmp_dir).unwrap();
        let temp = tmp_dir.join("temp");
        let dest = tmp_dir.join("track.flac");
        fs::write(&temp, b"new").unwrap();
        fs::write(&dest, b"old").unwrap();
        assert_eq!(
            rename_without_overwrite(&temp, &dest).unwrap_err().kind(),
            ErrorKind::AlreadyExists
        );
        assert_eq!(fs::read(&dest).unwrap(), b"old");
        assert_eq!(fs::read(&temp).unwrap(), b"new");
        fs::remove_file(&dest).unwrap();
        rename_without_overwrite(&temp, &dest).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), b"new");
        assert!(!temp.exists());
        fs::remove_dir_all(&tmp_dir).unwrap();
    }

    #[test]
    fn recover_pending_audio_checks_root_and_length_before_removing() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "ypm_dl_wal_{}_{}",
            std::process::id(),
            NEXT_TASK_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let target = tmp_dir.join("target");
        fs::create_dir_all(&target).unwrap();
        let root = fs::canonicalize(&target).unwrap();
        let outside = tmp_dir.join("outside.flac");
        let pending = target.join("pending.flac");
        fs::write(&outside, b"other").unwrap();
        fs::write(&pending, b"audio").unwrap();

        let outside_id = file_identity(&outside).unwrap();
        let id = file_identity(&pending).unwrap();
        assert!(recover_pending_file(&outside, Some(&root), 5, &outside_id, ""));
        assert!(recover_pending_file(&pending, Some(&root), 10, &id, ""));
        assert!(recover_pending_file(&pending, Some(&root), 0, &id, ""));
        assert!(outside.exists());
        assert!(pending.exists());
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            use windows::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};

            let opened = OpenOptions::new()
                .read(true)
                .share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE).0)
                .open(&pending)
                .unwrap();
            assert!(!recover_pending_file(&pending, Some(&root), 5, &id, ""));
            assert!(pending.exists());
            drop(opened);
        }
        assert!(recover_pending_file(&pending, Some(&root), 5, &id, ""));
        assert!(!pending.exists());
        assert!(recover_pending_file(&pending, Some(&root), 5, &id, ""));
        fs::remove_dir_all(&tmp_dir).unwrap();
    }

    #[test]
    fn wal_recovery_handles_fat_rename_via_digest_and_pre_create_temps() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "ypm_dl_fat_{}_{}",
            std::process::id(),
            NEXT_TASK_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&tmp_dir).unwrap();
        let root = fs::canonicalize(&tmp_dir).unwrap();

        // 1. 第三方在预检查后抢先写入相同内容的文件（此时发布源文件仍在）：即使长度+MD5一致也绝不误删
        let third_party_same = root.join("same-content-foreign.flac");
        let existing_source = root.join(".ypm-pub-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa.tmp");
        fs::write(&third_party_same, b"owned-flac-payload").unwrap();
        fs::write(&existing_source, b"owned-flac-payload").unwrap();
        let owned_md5 = hex::encode(Md5::digest(b"owned-flac-payload"));
        let mut same_task = sample_task();
        same_task.pending_publish_root = root.clone();
        same_task.pending_publish_audio = third_party_same.to_string_lossy().into_owned();
        same_task.pending_publish_audio_len = b"owned-flac-payload".len() as u64;
        same_task.pending_publish_audio_id = file_identity(&existing_source).unwrap();
        same_task.pending_publish_audio_md5 = owned_md5.clone();
        same_task.pending_publish_audio_source = existing_source.clone();
        assert!(recover_publish_task(&mut same_task, Some(&root)));
        assert_eq!(fs::read(&third_party_same).unwrap(), b"owned-flac-payload");

        // 2. 模拟 FAT 重命名消耗源文件且改变 FileIndex：源文件已不存在 + 长度+MD5完全匹配的自有文件应被清理
        let owned = root.join("long-fat-track-name.flac");
        let consumed_source = root.join(".ypm-pub-bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb.tmp");
        fs::write(&owned, b"owned-flac-payload").unwrap();
        let mut fat_task = sample_task();
        fat_task.pending_publish_root = root.clone();
        fat_task.pending_publish_audio = owned.to_string_lossy().into_owned();
        fat_task.pending_publish_audio_len = b"owned-flac-payload".len() as u64;
        fat_task.pending_publish_audio_id = "win:00000000:0000000000000001".into();
        fat_task.pending_publish_audio_md5 = owned_md5.clone();
        fat_task.pending_publish_audio_source = consumed_source;
        assert!(recover_publish_task(&mut fat_task, Some(&root)));
        assert!(!owned.exists());

        // 3. 同长度但内容不同的第三方文件，即使源文件已消耗也绝不误删
        let foreign = root.join("foreign-track.flac");
        fs::write(&foreign, b"other-flac-payload").unwrap();
        assert!(recover_pending_file(
            &foreign,
            Some(&root),
            b"other-flac-payload".len() as u64,
            "win:00000000:0000000000000001",
            &owned_md5,
        ));
        assert_eq!(fs::read(&foreign).unwrap(), b"other-flac-payload");

        // 4. 创建前预登记窗口崩溃：自有 0 字节随机暂存清理，非空或非自有命名保留
        let empty_tmp = root.join(".ypm-pub-0123456789abcdef0123456789abcdef.tmp");
        let nonempty_tmp = root.join(".ypm-pub-fedcba9876543210fedcba9876543210.tmp");
        let user_empty = root.join("user-empty.tmp");
        fs::write(&empty_tmp, b"").unwrap();
        fs::write(&nonempty_tmp, b"x").unwrap();
        fs::write(&user_empty, b"").unwrap();
        assert!(recover_publish_temp(
            &PublishTemp {
                path: empty_tmp.clone(),
                id: String::new(),
                pre_create: true,
                len: None,
                md5: String::new(),
            },
            Some(&root)
        ));
        assert!(!empty_tmp.exists());
        assert!(recover_publish_temp(
            &PublishTemp {
                path: nonempty_tmp.clone(),
                id: String::new(),
                pre_create: true,
                len: None,
                md5: String::new(),
            },
            Some(&root)
        ));
        assert!(nonempty_tmp.exists());
        assert!(recover_publish_temp(
            &PublishTemp {
                path: user_empty.clone(),
                id: String::new(),
                pre_create: true,
                len: None,
                md5: String::new(),
            },
            Some(&root)
        ));
        assert!(user_empty.exists());
        fs::remove_dir_all(&tmp_dir).unwrap();
    }

    #[test]
    fn wal_recovery_preserves_third_party_destinations_and_cleans_owned_temps() {
        let tmp_dir = std::env::temp_dir().join(format!("ypm_dl_owned_{}_{}",
            std::process::id(), NEXT_TASK_SEQ.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&tmp_dir).unwrap();
        let root = fs::canonicalize(&tmp_dir).unwrap();
        let audio = root.join("track.flac");
        let lrc = root.join("track.lrc");
        let mut task = sample_task();
        task.pending_publish_root = root.clone();
        task.pending_publish_audio = audio.to_string_lossy().into_owned();
        task.pending_publish_audio_len = 5;
        task.pending_publish_lrc = lrc.to_string_lossy().into_owned();
        task.pending_publish_lrc_len = 5;
        for kind in [TempKind::Audio, TempKind::Lrc] {
            stage_publish_file(&root, kind, |file| {
                file.write_all(b"partial")?;
                Err(io::Error::other("模拟写入中断"))
            }, |temp| {
                match kind {
                    TempKind::Audio => {
                        task.pending_publish_audio_id = temp.id.clone();
                        task.pending_publish_audio_temp = Some(temp.clone());
                    }
                    TempKind::Lrc => {
                        task.pending_publish_lrc_id = temp.id.clone();
                        task.pending_publish_lrc_temp = Some(temp.clone());
                    }
                }
                Ok(())
            }).unwrap_err();
        }
        fs::write(&audio, b"other").unwrap();
        fs::write(&lrc, b"lyric").unwrap();
        let audio_temp = task.pending_publish_audio_temp.as_ref().unwrap().path.clone();
        let lrc_temp = task.pending_publish_lrc_temp.as_ref().unwrap().path.clone();
        // 保持原 inode 存在，同时以第三方文件替换歌词暂存路径。
        fs::rename(&lrc_temp, root.join("original-lrc.tmp")).unwrap();
        fs::write(&lrc_temp, b"third party").unwrap();
        assert!(recover_publish_task(&mut task, None));
        assert!(!has_publish_wal(&task));
        assert!(!audio_temp.exists());
        assert_eq!(fs::read(&lrc_temp).unwrap(), b"third party");
        assert_eq!(fs::read(&audio).unwrap(), b"other");
        assert_eq!(fs::read(&lrc).unwrap(), b"lyric");
        fs::remove_dir_all(&tmp_dir).unwrap();
    }

    #[test]
    fn legacy_wal_without_identity_keeps_existing_files() {
        let tmp_dir = std::env::temp_dir().join(format!("ypm_dl_legacy_{}_{}",
            std::process::id(), NEXT_TASK_SEQ.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&tmp_dir).unwrap();
        let root = fs::canonicalize(&tmp_dir).unwrap();
        let audio = root.join("track.flac");
        let lrc = root.join("track.lrc");
        fs::write(&audio, b"audio").unwrap();
        fs::write(&lrc, b"lyric").unwrap();
        let mut legacy = serde_json::to_value(sample_task()).unwrap();
        legacy["pendingPublishAudio"] = json!(audio);
        legacy["pendingPublishAudioLen"] = json!(5);
        legacy["pendingPublishLrc"] = json!(lrc);
        for key in ["pendingPublishAudioId", "pendingPublishAudioMd5", "pendingPublishLrcLen",
            "pendingPublishLrcId", "pendingPublishLrcMd5", "pendingPublishAudioTemp",
            "pendingPublishLrcTemp", "pendingPublishRoot"] {
            legacy.as_object_mut().unwrap().remove(key);
        }
        let mut task = serde_json::from_value(legacy).unwrap();
        assert!(recover_publish_task(&mut task, Some(&root)));
        assert!(!has_publish_wal(&task));
        assert_eq!(fs::read(&audio).unwrap(), b"audio");
        assert_eq!(fs::read(&lrc).unwrap(), b"lyric");
        fs::remove_dir_all(&tmp_dir).unwrap();
    }

    #[test]
    fn publish_unique_dest_pair_atomic_avoids_audio_and_lrc_overwrite() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "ypm_dl_pair_{}_{}",
            std::process::id(),
            NEXT_TASK_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::create_dir_all(&tmp_dir);
        let stage_file = tmp_dir.join(".ypm-pub-test.tmp");
        fs::write(&stage_file, b"new-audio-bytes").unwrap();
        // 预先存在同名 .lrc 与同名 (2).flac，应跳过冲突落盘到 (3)，绝不覆盖既有文件
        fs::write(tmp_dir.join("周杰伦 - 晴天.lrc"), b"existing-lrc").unwrap();
        fs::write(tmp_dir.join("周杰伦 - 晴天 (2).flac"), b"existing-audio").unwrap();

        let root = fs::canonicalize(&tmp_dir).unwrap();
        let text = "[00:01.00]晴天";
        let mut temp = stage_publish_file(&root, TempKind::Lrc, |file| file.write_all(text.as_bytes()), |_| Ok(())).unwrap();
        let mut task = sample_task();
        task.pending_publish_audio_id = file_identity(&stage_file).unwrap();
        task.pending_publish_audio_len = b"new-audio-bytes".len() as u64;
        task.pending_publish_audio_md5 = hex::encode(Md5::digest(b"new-audio-bytes"));
        task.pending_publish_lrc_id = temp.id.clone();
        task.pending_publish_lrc_len = text.len() as u64;
        task.pending_publish_lrc_md5 = hex::encode(Md5::digest(text.as_bytes()));
        let mut destinations = publish_destinations(&root, "周杰伦 - 晴天", "flac", true);
        let mut publish = |audio: &Path, lrc: &Path| {
            task.pending_publish_audio = audio.to_string_lossy().into_owned();
            task.pending_publish_lrc = lrc.to_string_lossy().into_owned();
            publish_exact_dest_pair_atomic(&stage_file, Some(&mut temp), &task, &root)
        };
        for _ in 0..2 {
            let (audio, lrc) = destinations.next().unwrap();
            assert!(matches!(publish(&audio, &lrc.unwrap()), Err(ExactPublishErr::AlreadyExists)));
        }
        let (audio_p, lrc_p) = destinations.next().unwrap();
        let lrc_p = lrc_p.unwrap();
        publish(&audio_p, &lrc_p).unwrap();
        assert_eq!(file_identity(&lrc_p).as_deref(), Some(temp.id.as_str()));
        assert_eq!(
            audio_p.file_name().and_then(|s| s.to_str()),
            Some("周杰伦 - 晴天 (3).flac")
        );
        assert_eq!(
            lrc_p.file_name().and_then(|s| s.to_str()),
            Some("周杰伦 - 晴天 (3).lrc")
        );
        assert_eq!(fs::read(&audio_p).unwrap(), b"new-audio-bytes");
        assert_eq!(fs::read(&lrc_p).unwrap(), b"[00:01.00]\xe6\x99\xb4\xe5\xa4\xa9");
        assert_eq!(
            fs::read(tmp_dir.join("周杰伦 - 晴天.lrc")).unwrap(),
            b"existing-lrc"
        );
        assert_eq!(
            fs::read(tmp_dir.join("周杰伦 - 晴天 (2).flac")).unwrap(),
            b"existing-audio"
        );
        assert!(recover_publish_task(&mut task, Some(&root)));
        assert!(!audio_p.exists());
        assert!(!lrc_p.exists());
        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn probes_audio_containers_and_rejects_html_json() {
        assert_eq!(
            probe_audio_container(b"fLaC\x00\x00\x00\x22\x10\x00\x10\x00").unwrap().ext,
            "flac"
        );
        assert_eq!(
            probe_audio_container(b"ID3\x03\x00\x00\x00\x00\x00\x00\xff\xfb\x90\x00")
                .unwrap()
                .ext,
            "mp3"
        );
        assert_eq!(
            probe_audio_container(b"\x00\x00\x00\x18ftypM4A \x00\x00\x00\x00")
                .unwrap()
                .ext,
            "m4a"
        );
        assert!(probe_audio_container(b"<!doctype html><html>403</html>").is_err());
        assert!(probe_audio_container(b"{\"code\":404,\"msg\":\"no\"}").is_err());
    }

    #[test]
    fn merges_lrc_and_translation_by_timestamp() {
        let orig = "[00:10.00]Hello world\n[00:15.50]Second line";
        let trans = "[00:10.02]你好世界\n[00:15.50]第二行";
        let merged = merge_lrc_with_translation(orig, trans);
        assert!(merged.contains("[00:10.00]Hello world\n[00:10.00]你好世界"));
        assert!(merged.contains("[00:15.50]Second line\n[00:15.50]第二行"));
    }

    #[test]
    fn lofty_writes_and_reads_back_flac_tags_cover_and_lyrics() {
        // 构造一个合法的最小 FLAC 容器（fLaC + STREAMINFO 34 bytes，last-metadata-block=1）
        let mut flac = Vec::new();
        flac.extend_from_slice(b"fLaC");
        flac.push(0x80); // last block=1, type=0 (STREAMINFO)
        flac.extend_from_slice(&[0x00, 0x00, 0x22]); // length = 34
        let mut streaminfo = [0u8; 34];
        streaminfo[0..2].copy_from_slice(&4096u16.to_be_bytes());
        streaminfo[2..4].copy_from_slice(&4096u16.to_be_bytes());
        // 44100 Hz (20 bits), 2 channels (3 bits: 1), 16 bps (5 bits: 15)
        streaminfo[10] = 0x0A;
        streaminfo[11] = 0xC4;
        streaminfo[12] = 0x42;
        streaminfo[13] = 0xF0;
        flac.extend_from_slice(&streaminfo);

        // 生成一张最小合法 2x2 PNG 作为封面
        let mut png_bytes = Cursor::new(Vec::new());
        let img = image::RgbImage::from_pixel(2, 2, image::Rgb([51, 94, 234]));
        img.write_to(&mut png_bytes, image::ImageFormat::Png).unwrap();
        let cover_bytes = png_bytes.into_inner();

        let tmp_dir = std::env::temp_dir().join(format!("ypm_dl_test_{}", std::process::id()));
        let _ = fs::create_dir_all(&tmp_dir);
        let flac_path = tmp_dir.join("test_tag.flac");
        fs::write(&flac_path, &flac).unwrap();

        let input = AudioTagInput {
            title: "晴天".into(),
            artist: "周杰伦".into(),
            album: "叶惠美".into(),
            track_number: Some(3),
            year: Some(2003),
            cover: Some(Arc::new((cover_bytes.clone(), MimeType::Png))),
            lyric: Some("[00:01.00]故事的小黄花".into()),
        };

        let outcome = write_audio_tags_blocking(&flac_path, &input).expect("write FLAC tags");
        assert!(outcome.wrote_cover);
        assert!(outcome.wrote_lyric);

        // 用 lofty 重新读回验证（与 local_music.rs 同路径）
        let read_back = Probe::open(&flac_path).unwrap().read().unwrap();
        let tag = read_back.primary_tag().unwrap();
        assert_eq!(tag.title().as_deref(), Some("晴天"));
        assert_eq!(tag.artist().as_deref(), Some("周杰伦"));
        assert_eq!(tag.album().as_deref(), Some("叶惠美"));
        assert_eq!(tag.track(), Some(3));
        assert_eq!(tag.year(), Some(2003));
        assert_eq!(
            tag.get_string(&ItemKey::Lyrics),
            Some("[00:01.00]故事的小黄花")
        );
        assert_eq!(tag.pictures().len(), 1);
        assert_eq!(tag.pictures()[0].data(), cover_bytes.as_slice());

        // 同时验证 MP3 ID3v2.3 标签、封面与内嵌歌词写入回读
        let mp3_path = tmp_dir.join("test_tag.mp3");
        // 连续 2 个合法 MPEG1 Layer III 128kbps 44.1kHz 静音帧（每帧 417 字节）
        let mut frame = vec![0u8; 417];
        frame[0] = 0xFF;
        frame[1] = 0xFB;
        frame[2] = 0x90;
        frame[3] = 0x00;
        let mut mp3 = Vec::with_capacity(834);
        mp3.extend_from_slice(&frame);
        mp3.extend_from_slice(&frame);
        fs::write(&mp3_path, &mp3).unwrap();

        let mp3_out = write_audio_tags_blocking(&mp3_path, &input).expect("write MP3 ID3v2 tags");
        assert!(mp3_out.wrote_cover);
        assert!(mp3_out.wrote_lyric);
        let read_mp3 = Probe::open(&mp3_path).unwrap().read().unwrap();
        let mp3_tag = read_mp3.primary_tag().unwrap();
        assert_eq!(mp3_tag.title().as_deref(), Some("晴天"));
        assert_eq!(mp3_tag.artist().as_deref(), Some("周杰伦"));
        assert_eq!(mp3_tag.album().as_deref(), Some("叶惠美"));
        assert_eq!(
            mp3_tag.get_string(&ItemKey::Lyrics),
            Some("[00:01.00]故事的小黄花")
        );
        assert_eq!(mp3_tag.pictures().len(), 1);

        let _ = fs::remove_dir_all(&tmp_dir);
    }
}
