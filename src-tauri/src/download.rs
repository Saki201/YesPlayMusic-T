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

use lofty::config::WriteOptions;
use lofty::file::{FileType, TaggedFileExt};
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::probe::Probe;
use lofty::tag::{Accessor, ItemKey, Tag, TagExt, TagType};
use ncm_api_rs::Query;
use md5::{Digest, Md5};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{Cursor, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter, Manager};
#[cfg(desktop)]
use tauri_plugin_dialog::DialogExt;
use tokio::io::{AsyncSeekExt, AsyncWriteExt};
use tokio::sync::{watch, Notify, Semaphore};

use crate::lx_source::{self, RequestPriority};
use crate::net_guard::{self, SafeRequestSpec};
use crate::settings::{self, Settings};

const MAX_AUDIO_DOWNLOAD_BYTES: u64 = 350 * 1024 * 1024;
const MAX_COVER_DOWNLOAD_BYTES: usize = 10 * 1024 * 1024;
const MAX_COVER_DIMENSION: u32 = 1200;
const CONTAINER_PROBE_MIN_BYTES: usize = 16 * 1024;
const PROGRESS_EMIT_INTERVAL_MS: u64 = 180;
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
    /// 桌面发布 WAL（Write-Ahead Log）：先落盘待发布路径再原子创建目标文件；
    /// 若在创建目标文件与最终提交之间崩溃，启动恢复会自动清理未提交产物避免残留孤儿/重复文件
    #[serde(default)]
    pub pending_publish_audio: String,
    #[serde(default)]
    pub pending_publish_lrc: String,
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
static SCHEDULER_NOTIFY: LazyLock<Arc<Notify>> = LazyLock::new(|| Arc::new(Notify::new()));
// Android 端限制并发写标签为 1，避免多首大体积无损 FLAC 同时在 lofty 中展开造成内存峰值过高
#[cfg(target_os = "android")]
static TAGGING_SEM: LazyLock<Arc<Semaphore>> = LazyLock::new(|| Arc::new(Semaphore::new(1)));
#[cfg(not(target_os = "android"))]
static TAGGING_SEM: LazyLock<Arc<Semaphore>> = LazyLock::new(|| Arc::new(Semaphore::new(2)));
static ACTIVE_COOKIE: LazyLock<Mutex<String>> = LazyLock::new(|| Mutex::new(String::new()));
static APP_CELL: OnceLock<AppHandle> = OnceLock::new();
static LAST_EMIT_MS: LazyLock<Mutex<u64>> = LazyLock::new(|| Mutex::new(0));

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
    let dir = settings::app_data_dir(app).join("download-staging");
    let _ = fs::create_dir_all(&dir);
    dir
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
    let path = queue_file_path(app);
    let text = serde_json::to_string_pretty(tasks)
        .map_err(|e| format!("序列化下载队列失败: {e}"))?;
    settings::atomic_write_bytes(&path, text.as_bytes())
}

fn persist_queue_best_effort(app: &AppHandle, tasks: &[DownloadTask]) {
    if let Err(e) = persist_queue_snapshot(app, tasks) {
        eprintln!("[download] 持久化下载队列失败: {e}");
    }
}

fn build_state_payload(app: &AppHandle) -> Value {
    let cfg = load_config(app);
    let effective_dir = resolve_download_root(app, &cfg).to_string_lossy().to_string();
    let tasks = COORDINATOR.lock().unwrap().tasks.clone();
    let mut active_count = 0usize;
    let mut completed_count = 0usize;
    let mut failed_count = 0usize;
    let mut total_speed = 0u64;
    for t in &tasks {
        match t.status.as_str() {
            "queued" | "resolving" | "downloading" | "tagging" | "publishing" => {
                active_count += 1;
                total_speed = total_speed.saturating_add(t.speed_bytes_per_sec);
            }
            "completed" => completed_count += 1,
            "failed" => failed_count += 1,
            _ => {}
        }
    }
    json!({
        "config": cfg,
        "effectiveDir": effective_dir,
        "tasks": tasks,
        "summary": {
            "active": active_count,
            "completed": completed_count,
            "failed": failed_count,
            "total": tasks.len(),
            "totalSpeed": total_speed,
        }
    })
}

fn emit_state(app: &AppHandle, force: bool) {
    let now = now_ms();
    if !force {
        let mut last = LAST_EMIT_MS.lock().unwrap();
        if now.saturating_sub(*last) < PROGRESS_EMIT_INTERVAL_MS {
            return;
        }
        *last = now;
    } else {
        *LAST_EMIT_MS.lock().unwrap() = now;
    }
    let payload = build_state_payload(app);
    let _ = app.emit("download-state", &payload);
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

enum ExactPublishErr {
    AlreadyExists,
    Fatal(String),
}

/// 在已通过 WAL 预登记的精确目标路径上执行原子无覆盖发布：
/// - 优先使用 `fs::hard_link(pub_stage_path, audio_dest)`（内核级 O_EXCL，绝不覆盖外部文件/符号链接）；
/// - 若目标文件系统不支持硬链接（如 FAT32/exFAT），回退至 `OpenOptions::create_new(true)` 流式写入 + `sync_all()`；
/// - 可选 `.lrc` 同样通过 `create_new(true)` 独占句柄写入 + `sync_all()`。
fn publish_exact_dest_pair_atomic(
    pub_stage_path: &Path,
    audio_dest: &Path,
    lrc_dest: Option<&Path>,
    lrc_text: Option<&str>,
) -> Result<bool, ExactPublishErr> {
    let opt_lrc: Option<(PathBuf, fs::File)> = if let (Some(lp), Some(_)) = (lrc_dest, lrc_text) {
        match OpenOptions::new().write(true).create_new(true).open(lp) {
            Ok(f) => Some((lp.to_path_buf(), f)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                return Err(ExactPublishErr::AlreadyExists);
            }
            Err(e) => return Err(ExactPublishErr::Fatal(format!("创建歌词文件失败: {e}"))),
        }
    } else {
        None
    };

    match fs::hard_link(pub_stage_path, audio_dest) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            if let Some((lp, lf)) = opt_lrc {
                drop(lf);
                let _ = fs::remove_file(lp);
            }
            return Err(ExactPublishErr::AlreadyExists);
        }
        Err(_) => match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(audio_dest)
        {
            Ok(mut dst) => {
                let copy_ok: std::io::Result<()> = (|| {
                    let mut src = fs::File::open(pub_stage_path)?;
                    std::io::copy(&mut src, &mut dst)?;
                    dst.sync_all()?;
                    Ok(())
                })();
                if let Err(ce) = copy_ok {
                    drop(dst);
                    let _ = fs::remove_file(audio_dest);
                    if let Some((lp, lf)) = opt_lrc {
                        drop(lf);
                        let _ = fs::remove_file(lp);
                    }
                    return Err(ExactPublishErr::Fatal(format!("写入目标音频文件失败: {ce}")));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                if let Some((lp, lf)) = opt_lrc {
                    drop(lf);
                    let _ = fs::remove_file(lp);
                }
                return Err(ExactPublishErr::AlreadyExists);
            }
            Err(e) => {
                if let Some((lp, lf)) = opt_lrc {
                    drop(lf);
                    let _ = fs::remove_file(lp);
                }
                return Err(ExactPublishErr::Fatal(format!("创建目标音频文件失败: {e}")));
            }
        },
    }

    let mut wrote_lrc = false;
    if let (Some(text), Some((lp, mut lf))) = (lrc_text, opt_lrc) {
        if lf.write_all(text.as_bytes()).is_ok() && lf.sync_all().is_ok() {
            wrote_lrc = true;
        } else {
            drop(lf);
            let _ = fs::remove_file(lp);
        }
    }
    Ok(wrote_lrc)
}

#[cfg(test)]
fn publish_unique_dest_pair_atomic(
    pub_stage_path: &Path,
    dir: &Path,
    stem: &str,
    ext: &str,
    lrc_text: Option<&str>,
) -> Result<(PathBuf, Option<PathBuf>), String> {
    for idx in 0..=999usize {
        let base_stem = if idx == 0 {
            stem.to_string()
        } else {
            format!("{stem} ({})", idx + 1)
        };
        let audio_candidate = dir.join(format!("{base_stem}.{ext}"));
        let lrc_candidate = lrc_text.map(|_| dir.join(format!("{base_stem}.lrc")));
        match publish_exact_dest_pair_atomic(
            pub_stage_path,
            &audio_candidate,
            lrc_candidate.as_deref(),
            lrc_text,
        ) {
            Ok(wrote_lrc) => {
                return Ok((
                    audio_candidate,
                    if wrote_lrc { lrc_candidate } else { None },
                ));
            }
            Err(ExactPublishErr::AlreadyExists) => continue,
            Err(ExactPublishErr::Fatal(e)) => return Err(e),
        }
    }
    Err("同名文件数量超过上限".to_string())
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

async fn fetch_cover_image(
    cover_url: &str,
    proxy: Option<&str>,
) -> Option<(Vec<u8>, MimeType)> {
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

    let spec = SafeRequestSpec::short(final_url, Duration::from_secs(20), proxy.map(String::from));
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
    let format = image::guess_format(&raw).ok()?;
    let img = image::load_from_memory_with_format(&raw, format).ok()?;
    let (w, h) = (img.width(), img.height());
    if w == 0 || h == 0 || w > 8192 || h > 8192 {
        return None;
    }
    let needs_resize = w > MAX_COVER_DIMENSION || h > MAX_COVER_DIMENSION;
    let is_jpeg_or_png = matches!(format, image::ImageFormat::Jpeg | image::ImageFormat::Png);

    if is_jpeg_or_png && !needs_resize && raw.len() <= 2 * 1024 * 1024 {
        let mime = if format == image::ImageFormat::Png {
            MimeType::Png
        } else {
            MimeType::Jpeg
        };
        return Some((raw, mime));
    }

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
    pub cover: Option<(Vec<u8>, MimeType)>,
    pub lyric: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct AudioTagOutcome {
    pub wrote_cover: bool,
    pub wrote_lyric: bool,
}

/// 仅读取文件前 `max_bytes` 字节，避免大无损 FLAC 续传探测整文件进内存
fn read_file_prefix(path: &Path, max_bytes: usize) -> Vec<u8> {
    let Ok(f) = fs::File::open(path) else {
        return Vec::new();
    };
    let mut buf = Vec::with_capacity(max_bytes.min(CONTAINER_PROBE_MIN_BYTES));
    let _ = f.take(max_bytes as u64).read_to_end(&mut buf);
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
    if let Some((bytes, mime)) = &input.cover {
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
                        // 状态与文件发布已在 COORDINATOR 锁内原子提交，此处仅接手后置动作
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
        if need_persist {
            persist_queue_best_effort(&app, &coord.tasks);
        }
    }

    if let Some(p) = stale_part_to_clean {
        let _ = fs::remove_file(p);
    }

    emit_state(&app, true);
    SCHEDULER_NOTIFY.notify_one();

    #[cfg(target_os = "android")]
    if let Some(payload) = android_publish_payload {
        let _ = app.emit("download-android-publish", payload);
    }

    if should_scan_local {
        let app_scan = app.clone();
        tauri::async_runtime::spawn(async move {
            let _ = crate::local_music::get_local_music(app_scan).await;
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
        && Path::new(&task_snapshot.resume_part_file).is_file();

    let part_path = if can_reuse_part {
        PathBuf::from(&task_snapshot.resume_part_file)
    } else {
        if !task_snapshot.resume_part_file.is_empty()
            && task_snapshot.resume_url != resolved.url
        {
            let _ = fs::remove_file(&task_snapshot.resume_part_file);
        }
        stage_root.join(format!(".ypm-dl-{stage_key}-g{run_gen}-s{stage_idx}.part"))
    };

    let initial_offset = if can_reuse_part {
        let len = fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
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
                t.actual_quality = resolved.actual_quality.clone();
                t.source_label = resolved.source_label.clone();
                t.resume_url = resolved.url.clone();
                t.resume_part_file = part_path.to_string_lossy().to_string();
                persist_queue_best_effort(app, &coord.tasks);
            }
        }
        emit_state(app, true);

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
                            let _ = fs::remove_file(&part_path);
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
                let _ = fs::remove_file(&part_path);
                last_attempt_err = "服务端 206 续传区间或 ETag 不一致".to_string();
                continue;
            }
        } else {
            if status_code != 200 {
                let _ = fs::remove_file(&part_path);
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
            let _ = fs::remove_file(&part_path);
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
            read_file_prefix(&part_path, CONTAINER_PROBE_MIN_BYTES)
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
            let mut coord = COORDINATOR.lock().unwrap();
            let valid = !*cancel_rx.borrow()
                && coord.tasks.iter().any(|t| {
                    t.id == task_id && t.run_gen == run_gen && t.status == "downloading"
                });
            if !valid {
                drop(coord);
                drop(file);
                let stop = current_stop_reason(task_id);
                if matches!(stop, PipelineStop::Cancelled) {
                    let _ = fs::remove_file(&part_path);
                }
                return Err(CandidateDownloadErr::Stop(stop));
            }
            if let Some(t) = coord
                .tasks
                .iter_mut()
                .find(|t| t.id == task_id && t.run_gen == run_gen)
            {
                t.total_bytes = total_bytes;
                t.downloaded_bytes = downloaded;
                t.resume_final_url = final_url_str.clone();
                t.resume_etag = persist_etag;
                t.resume_total_bytes = total_bytes;
                persist_queue_best_effort(app, &coord.tasks);
            }
        }

        let mut stream_err: Option<String> = None;
        loop {
            let chunk_opt = tokio::select! {
                _ = cancel_rx.changed() => {
                    let _ = file.flush().await;
                    drop(file);
                    let stop = current_stop_reason(task_id);
                    if matches!(stop, PipelineStop::Cancelled) {
                        let _ = fs::remove_file(&part_path);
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
                let _ = fs::remove_file(&part_path);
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
                            let _ = fs::remove_file(&part_path);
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
                emit_state(app, false);
                window_start = Instant::now();
                window_bytes = 0;
            }
        }

        let flush_res = file.flush().await;
        let sync_res = if flush_res.is_ok() {
            file.sync_data().await
        } else {
            Ok(())
        };
        drop(file);

        if let Some(err) = stream_err {
            last_attempt_err = err;
            if resumed {
                let _ = fs::remove_file(&part_path);
                continue;
            }
            return Err(CandidateDownloadErr::TryNext(last_attempt_err));
        }

        if let Err(e) = flush_res.and(sync_res) {
            let _ = fs::remove_file(&part_path);
            return Err(CandidateDownloadErr::Stop(PipelineStop::Failed(format!(
                "暂存音频刷盘失败: {e}"
            ))));
        }

        // 严格核对实际落盘字节数与接收字节数完全一致，防止后台缓冲写入失败导致截断文件通过校验
        let disk_len = fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
        if disk_len != downloaded {
            let _ = fs::remove_file(&part_path);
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
                    let _ = fs::remove_file(&part_path);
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
                let _ = fs::remove_file(&part_path);
                continue;
            }
            return Err(CandidateDownloadErr::TryNext(last_attempt_err));
        }

        if downloaded < 16 * 1024 {
            let _ = fs::remove_file(&part_path);
            last_attempt_err = "下载到的音频文件过小，疑似无效试听或报错页".to_string();
            if resumed {
                continue;
            }
            return Err(CandidateDownloadErr::TryNext(last_attempt_err));
        }

        let probed = match container_verified.or_else(|| probe_audio_container(&header_probe_buf).ok())
        {
            Some(c) => c,
            None => {
                let _ = fs::remove_file(&part_path);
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

    // ---- 阶段 3：在 COORDINATOR 锁内核验状态后切入 tagging + 拉取封面与歌词 + 副本写标签 ----
    {
        let mut coord = COORDINATOR.lock().unwrap();
        let valid = !*cancel_rx.borrow()
            && coord.tasks.iter().any(|t| {
                t.id == task_id && t.run_gen == run_gen && t.status == "downloading"
            });
        if !valid {
            drop(coord);
            let stop = current_stop_reason(task_id);
            if matches!(stop, PipelineStop::Cancelled) {
                let _ = fs::remove_file(&part_path);
            }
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
    emit_state(app, true);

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
            let _ = fs::remove_file(&part_path);
        }
        return Err(stop);
    }

    // 拷贝原始 .part 到独立副本再打标签；若 lofty 失败、panic 或回读校验失败，均丢弃副本并安全回退至未改动的原始音频
    let tagged_temp_path = stage_root.join(format!(".ypm-tag-{stage_key}-g{run_gen}.{final_ext}"));
    let mut use_tagged_copy = false;
    let mut wrote_cover = false;
    let mut wrote_lyric = false;

    if fs::copy(&part_path, &tagged_temp_path).is_ok() {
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

        let tag_path_clone = tagged_temp_path.clone();
        let tag_res: Result<AudioTagOutcome, String> = {
            let _permit = TAGGING_SEM
                .acquire()
                .await
                .map_err(|_| PipelineStop::Cancelled)?;
            match tokio::task::spawn_blocking(move || {
                write_audio_tags_blocking(&tag_path_clone, &tag_input)
            })
            .await
            {
                Ok(inner) => inner,
                Err(join_err) => Err(format!("标签写入线程异常退出: {join_err}")),
            }
        };

        match tag_res {
            Ok(o) => {
                use_tagged_copy = true;
                wrote_cover = o.wrote_cover;
                wrote_lyric = o.wrote_lyric;
            }
            Err(e) => {
                eprintln!("[download] 写入标签失败，回退至原始完好音频 ({final_ext}): {e}");
                let _ = fs::remove_file(&tagged_temp_path);
            }
        }
    }

    let publish_source = if use_tagged_copy {
        &tagged_temp_path
    } else {
        &part_path
    };

    if !check_still_active(task_id, run_gen, cancel_rx) {
        let _ = fs::remove_file(&tagged_temp_path);
        let stop = current_stop_reason(task_id);
        if matches!(stop, PipelineStop::Cancelled) {
            let _ = fs::remove_file(&part_path);
        }
        return Err(stop);
    }

    // ---- 阶段 4：目标同盘副本暂存 + COORDINATOR 锁内原子无覆盖发布 + 队列持久化校验与失败回滚 ----
    let root_dir = resolve_download_root(app, &cfg);
    let (rel_parts, stem) = build_target_rel_dir_and_stem(&task_snapshot, &cfg);
    let target_dir = ensure_safe_target_dir(&root_dir, &rel_parts).map_err(|e| {
        let _ = fs::remove_file(&tagged_temp_path);
        PipelineStop::Failed(e)
    })?;

    // 始终拷贝到目标同盘临时文件，绝不移走原始 part_path，确保发布前暂停或持久化失败时续传文件完好无损
    let pub_stage_path = target_dir.join(format!(".ypm-pub-{stage_key}-g{run_gen}.tmp"));
    if let Err(e) = fs::copy(publish_source, &pub_stage_path) {
        let _ = fs::remove_file(&pub_stage_path);
        let _ = fs::remove_file(&tagged_temp_path);
        return Err(PipelineStop::Failed(format!("准备发布音频文件失败: {e}")));
    }

    let lrc_content = if cfg.save_lrc_file {
        lyric_res
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.to_string())
    } else {
        None
    };
    let relative_dir = rel_parts.join("/");

    #[cfg(target_os = "android")]
    let mut android_publish_payload: Option<Value> = None;

    // 原子发布临界区（两阶段 Write-Ahead Log）：
    // 1. 先在 COORDINATOR 锁内登记待发布目标路径并落盘（WAL 预写）；
    // 2. 用 hard_link/create_new 无覆盖发布音频与可选 .lrc；
    // 3. 写入最终完成/publishing 状态并清空 WAL 落盘；若落盘失败则回滚删除磁盘产物。
    // 即使在步骤 2 与步骤 3 之间强杀进程，启动恢复也会按 WAL 记录精确清理未提交产物，杜绝孤儿与重复文件。
    {
        let mut coord = COORDINATOR.lock().unwrap();
        let still_valid = !*cancel_rx.borrow()
            && coord
                .tasks
                .iter()
                .any(|t| t.id == task_id && t.run_gen == run_gen && t.status == "tagging");
        if !still_valid {
            drop(coord);
            let _ = fs::remove_file(&pub_stage_path);
            let _ = fs::remove_file(&tagged_temp_path);
            let stop = current_stop_reason(task_id);
            if matches!(stop, PipelineStop::Cancelled) {
                let _ = fs::remove_file(&part_path);
            }
            return Err(stop);
        }

        let prev_task_state = coord
            .tasks
            .iter()
            .find(|t| t.id == task_id && t.run_gen == run_gen)
            .cloned();

        let mut published_pair: Option<(PathBuf, Option<PathBuf>, bool)> = None;
        let mut publish_err: Option<String> = None;

        for idx in 0..=999usize {
            let base_stem = if idx == 0 {
                stem.clone()
            } else {
                format!("{stem} ({})", idx + 1)
            };
            let audio_cand = target_dir.join(format!("{base_stem}.{final_ext}"));
            let lrc_cand = lrc_content
                .as_ref()
                .map(|_| target_dir.join(format!("{base_stem}.lrc")));

            if fs::symlink_metadata(&audio_cand).is_ok() {
                continue;
            }
            if let Some(ref lp) = lrc_cand {
                if fs::symlink_metadata(lp).is_ok() {
                    continue;
                }
            }

            // WAL 预写：落盘待发布路径，再创建目标文件
            if let Some(t) = coord
                .tasks
                .iter_mut()
                .find(|t| t.id == task_id && t.run_gen == run_gen)
            {
                t.pending_publish_audio = audio_cand.to_string_lossy().to_string();
                t.pending_publish_lrc = lrc_cand
                    .as_ref()
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_default();
            }
            if let Err(e) = persist_queue_snapshot(app, &coord.tasks) {
                if let (Some(prev), Some(t)) = (
                    prev_task_state.clone(),
                    coord
                        .tasks
                        .iter_mut()
                        .find(|t| t.id == task_id && t.run_gen == run_gen),
                ) {
                    *t = prev;
                }
                publish_err = Some(format!("写入发布前日志失败: {e}"));
                break;
            }

            match publish_exact_dest_pair_atomic(
                &pub_stage_path,
                &audio_cand,
                lrc_cand.as_deref(),
                lrc_content.as_deref(),
            ) {
                Ok(wrote_lrc) => {
                    published_pair = Some((
                        audio_cand,
                        if wrote_lrc { lrc_cand } else { None },
                        wrote_lrc,
                    ));
                    break;
                }
                Err(ExactPublishErr::AlreadyExists) => continue,
                Err(ExactPublishErr::Fatal(e)) => {
                    if let (Some(prev), Some(t)) = (
                        prev_task_state.clone(),
                        coord
                            .tasks
                            .iter_mut()
                            .find(|t| t.id == task_id && t.run_gen == run_gen),
                    ) {
                        *t = prev;
                    }
                    persist_queue_best_effort(app, &coord.tasks);
                    publish_err = Some(e);
                    break;
                }
            }
        }

        let (dest_path, opt_lrc_path, wrote_lrc_file) = match published_pair {
            Some(p) => p,
            None => {
                drop(coord);
                let _ = fs::remove_file(&pub_stage_path);
                let _ = fs::remove_file(&tagged_temp_path);
                return Err(PipelineStop::Failed(
                    publish_err.unwrap_or_else(|| "同名文件数量超过上限".to_string()),
                ));
            }
        };

        let saved_path_str = dest_path.to_string_lossy().to_string();
        let display_name = dest_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("track.mp3")
            .to_string();

        if let Some(t) = coord
            .tasks
            .iter_mut()
            .find(|t| t.id == task_id && t.run_gen == run_gen)
        {
            t.speed_bytes_per_sec = 0;
            t.saved_path = saved_path_str.clone();
            t.relative_dir = relative_dir.clone();
            t.ext = final_ext.clone();
            t.wrote_cover = wrote_cover;
            t.wrote_lyric = wrote_lyric;
            t.wrote_lrc_file = wrote_lrc_file;
            t.error.clear();
            t.pending_publish_audio.clear();
            t.pending_publish_lrc.clear();
            t.resume_url.clear();
            t.resume_final_url.clear();
            t.resume_etag.clear();
            t.resume_total_bytes = 0;
            t.resume_part_file.clear();

            #[cfg(target_os = "android")]
            {
                let publish_token = generate_publish_token();
                t.status = "publishing".to_string();
                t.percent = 99.5;
                t.android_publish_state = "pending".to_string();
                t.android_publish_mime = probed.mime.to_string();
                t.android_publish_name = display_name.clone();
                t.android_publish_token = publish_token.clone();
                android_publish_payload = Some(json!({
                    "taskId": task_id,
                    "runGen": run_gen,
                    "publishToken": publish_token,
                    "sourcePath": saved_path_str,
                    "relativeSubDir": relative_dir,
                    "displayName": display_name,
                    "mimeType": probed.mime,
                }));
            }
            #[cfg(not(target_os = "android"))]
            {
                let _ = display_name;
                t.status = "completed".to_string();
                t.percent = 100.0;
                t.finished_at = now_secs();
            }
        }

        if let Err(persist_err) = persist_queue_snapshot(app, &coord.tasks) {
            // 最终队列提交失败：回滚磁盘产物与内存任务快照，避免重启后出现重复文件
            let _ = fs::remove_file(&dest_path);
            if let Some(lp) = opt_lrc_path {
                let _ = fs::remove_file(lp);
            }
            if let (Some(prev), Some(t)) = (
                prev_task_state,
                coord
                    .tasks
                    .iter_mut()
                    .find(|t| t.id == task_id && t.run_gen == run_gen),
            ) {
                *t = prev;
            }
            drop(coord);
            let _ = fs::remove_file(&pub_stage_path);
            let _ = fs::remove_file(&tagged_temp_path);
            return Err(PipelineStop::Failed(format!(
                "保存下载队列状态失败（已自动回滚目标文件）: {persist_err}"
            )));
        }
    }

    // 仅在队列落盘确认成功后，才清理目标同盘临时文件与暂存目录原 .part / 标签副本
    let _ = fs::remove_file(&pub_stage_path);
    let _ = fs::remove_file(&tagged_temp_path);
    let _ = fs::remove_file(&part_path);

    Ok(PipelinePublished {
        auto_scan_local: cfg.auto_scan_local,
        #[cfg(target_os = "android")]
        android_publish_payload,
    })
}

// =========================================================================
// 单一调度循环与崩溃恢复对账
// =========================================================================

pub fn init(app: &AppHandle) {
    let _ = APP_CELL.set(app.clone());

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
    for task in &mut loaded {
        // WAL 崩溃恢复：若上次进程在「创建目标文件 → 最终落盘队列」之间强杀，精确清理未提交产物
        for pending_path_str in [
            std::mem::take(&mut task.pending_publish_audio),
            std::mem::take(&mut task.pending_publish_lrc),
        ] {
            if !pending_path_str.is_empty() {
                let p = PathBuf::from(&pending_path_str);
                if let (Some(root_c), Ok(p_c)) = (canon_dl_root.as_ref(), fs::canonicalize(&p)) {
                    if p_c.starts_with(root_c) {
                        let _ = fs::remove_file(&p_c);
                    }
                }
            }
        }

        if task.status == "publishing" && task.android_publish_state == "pending" {
            // Android 尚未完成系统媒体库发布：若私有暂存文件仍在则保留 pending 供前端启动续发
            if !task.saved_path.is_empty() && Path::new(&task.saved_path).is_file() {
                task.speed_bytes_per_sec = 0;
                #[cfg(target_os = "android")]
                if task.android_publish_token.is_empty() {
                    task.android_publish_token = generate_publish_token();
                }
            } else {
                task.status = "paused".to_string();
                task.android_publish_state.clear();
                task.android_publish_token.clear();
                task.speed_bytes_per_sec = 0;
            }
        } else if matches!(
            task.status.as_str(),
            "resolving" | "downloading" | "tagging" | "publishing"
        ) {
            task.status = "paused".to_string();
            task.speed_bytes_per_sec = 0;
        }
        if task.status == "paused" && !task.resume_part_file.is_empty() {
            if Path::new(&task.resume_part_file).is_file() {
                active_parts.insert(task.resume_part_file.clone());
            } else {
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

    // 同步扫描下载根目录下因异常崩溃残留的 .ypm-pub-*.tmp 发布临时文件（受限深度 3，绝不触碰用户正常音频）
    if dl_root.is_dir() {
        for entry in walkdir::WalkDir::new(&dl_root)
            .max_depth(3)
            .into_iter()
            .flatten()
        {
            if entry.file_type().is_file() {
                let name = entry.file_name().to_string_lossy();
                if name.starts_with(".ypm-pub-") && name.ends_with(".tmp") {
                    let _ = fs::remove_file(entry.path());
                }
            }
        }
    }

    {
        let mut coord = COORDINATOR.lock().unwrap();
        coord.tasks = loaded;
        persist_queue_best_effort(app, &coord.tasks);
    }

    // 启动后台唯一调度循环
    let app_loop = app.clone();
    tauri::async_runtime::spawn(async move {
        let notify = SCHEDULER_NOTIFY.clone();
        loop {
            let spawned_any = dispatch_next_tasks(&app_loop);
            if !spawned_any {
                notify.notified().await;
            } else {
                tokio::task::yield_now().await;
            }
        }
    });
}

fn dispatch_next_tasks(app: &AppHandle) -> bool {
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
        if !to_spawn.is_empty() {
            persist_queue_best_effort(app, &coord.tasks);
        }
    }

    if to_spawn.is_empty() {
        return false;
    }

    emit_state(app, true);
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
    Ok(build_state_payload(&app))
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
    let clean = config.normalized();
    save_config(&app, &clean)?;
    emit_state(&app, true);
    SCHEDULER_NOTIFY.notify_one();
    Ok(build_state_payload(&app))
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

#[tauri::command]
pub async fn download_enqueue(
    app: AppHandle,
    req: EnqueueBatchRequest,
) -> Result<Value, String> {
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

    let mut added = 0usize;
    let mut skipped = 0usize;
    let ts = now_secs();

    {
        let mut coord = COORDINATOR.lock().unwrap();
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
            // 同曲目且同目标列表若已在活跃队列中则跳过重复入队
            let dup = coord.tasks.iter().any(|t| {
                t.track_id == track_id
                    && t.list_name == list_name
                    && matches!(
                        t.status.as_str(),
                        "queued" | "resolving" | "downloading" | "tagging" | "publishing" | "paused"
                    )
            });
            if dup {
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
                pending_publish_lrc: String::new(),
                resume_url: String::new(),
                resume_final_url: String::new(),
                resume_etag: String::new(),
                resume_total_bytes: 0,
                resume_part_file: String::new(),
                raw_track: item.raw_track,
            };
            coord.tasks.insert(0, task);
            added += 1;
        }
        persist_queue_best_effort(&app, &coord.tasks);
    }

    emit_state(&app, true);
    SCHEDULER_NOTIFY.notify_one();

    Ok(json!({
        "added": added,
        "skipped": skipped,
        "state": build_state_payload(&app),
    }))
}

#[tauri::command]
pub async fn download_pause_task(app: AppHandle, task_id: String) -> Result<Value, String> {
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
        persist_queue_best_effort(&app, &coord.tasks);
    }
    emit_state(&app, true);
    Ok(build_state_payload(&app))
}

#[tauri::command]
pub async fn download_resume_task(
    app: AppHandle,
    task_id: String,
    cookie: Option<String>,
) -> Result<Value, String> {
    let _ = cookie;
    #[cfg(target_os = "android")]
    let mut republish_payload: Option<Value> = None;

    {
        let mut coord = COORDINATOR.lock().unwrap();
        let worker_active = coord.active_workers.contains(&task_id);
        if let Some(t) = coord.tasks.iter_mut().find(|t| t.id == task_id) {
            #[cfg(target_os = "android")]
            if t.status == "failed"
                && t.android_publish_state == "failed"
                && !t.saved_path.is_empty()
                && Path::new(&t.saved_path).is_file()
            {
                if t.android_publish_token.is_empty() {
                    t.android_publish_token = generate_publish_token();
                }
                t.status = "publishing".to_string();
                t.android_publish_state = "pending".to_string();
                t.error.clear();
                republish_payload = Some(json!({
                    "taskId": t.id,
                    "runGen": t.run_gen,
                    "publishToken": t.android_publish_token,
                    "sourcePath": t.saved_path,
                    "relativeSubDir": t.relative_dir,
                    "displayName": if t.android_publish_name.is_empty() {
                        Path::new(&t.saved_path)
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("track.mp3")
                            .to_string()
                    } else {
                        t.android_publish_name.clone()
                    },
                    "mimeType": if t.android_publish_mime.is_empty() {
                        "audio/mpeg".to_string()
                    } else {
                        t.android_publish_mime.clone()
                    },
                }));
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
        persist_queue_best_effort(&app, &coord.tasks);
    }
    emit_state(&app, true);
    #[cfg(target_os = "android")]
    if let Some(payload) = republish_payload {
        let _ = app.emit("download-android-publish", payload);
    }
    SCHEDULER_NOTIFY.notify_one();
    Ok(build_state_payload(&app))
}

#[tauri::command]
pub async fn download_cancel_task(app: AppHandle, task_id: String) -> Result<Value, String> {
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
        persist_queue_best_effort(&app, &coord.tasks);
    }
    if let Some(p) = part_to_clean {
        let _ = fs::remove_file(p);
    }
    emit_state(&app, true);
    Ok(build_state_payload(&app))
}

#[tauri::command]
pub async fn download_remove_task(app: AppHandle, task_id: String) -> Result<Value, String> {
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
        persist_queue_best_effort(&app, &coord.tasks);
    }
    if let Some(p) = part_to_clean {
        let _ = fs::remove_file(p);
    }
    emit_state(&app, true);
    Ok(build_state_payload(&app))
}

#[tauri::command]
pub async fn download_pause_all(app: AppHandle) -> Result<Value, String> {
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
        persist_queue_best_effort(&app, &coord.tasks);
    }
    emit_state(&app, true);
    Ok(build_state_payload(&app))
}

#[tauri::command]
pub async fn download_resume_all(app: AppHandle, cookie: Option<String>) -> Result<Value, String> {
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
        persist_queue_best_effort(&app, &coord.tasks);
    }
    emit_state(&app, true);
    SCHEDULER_NOTIFY.notify_one();
    Ok(build_state_payload(&app))
}

#[tauri::command]
pub async fn download_retry_failed(
    app: AppHandle,
    cookie: Option<String>,
) -> Result<Value, String> {
    let _ = cookie;
    #[cfg(target_os = "android")]
    let mut republish_list: Vec<Value> = Vec::new();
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
                && !t.saved_path.is_empty()
                && Path::new(&t.saved_path).is_file()
            {
                if t.android_publish_token.is_empty() {
                    t.android_publish_token = generate_publish_token();
                }
                t.status = "publishing".to_string();
                t.android_publish_state = "pending".to_string();
                t.error.clear();
                republish_list.push(json!({
                    "taskId": t.id,
                    "runGen": t.run_gen,
                    "publishToken": t.android_publish_token,
                    "sourcePath": t.saved_path,
                    "relativeSubDir": t.relative_dir,
                    "displayName": if t.android_publish_name.is_empty() {
                        Path::new(&t.saved_path)
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("track.mp3")
                            .to_string()
                    } else {
                        t.android_publish_name.clone()
                    },
                    "mimeType": if t.android_publish_mime.is_empty() {
                        "audio/mpeg".to_string()
                    } else {
                        t.android_publish_mime.clone()
                    },
                }));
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
        persist_queue_best_effort(&app, &coord.tasks);
    }
    emit_state(&app, true);
    #[cfg(target_os = "android")]
    for payload in republish_list {
        let _ = app.emit("download-android-publish", payload);
    }
    SCHEDULER_NOTIFY.notify_one();
    Ok(build_state_payload(&app))
}

#[tauri::command]
pub async fn download_clear_completed(app: AppHandle) -> Result<Value, String> {
    {
        let mut coord = COORDINATOR.lock().unwrap();
        coord
            .tasks
            .retain(|t| !matches!(t.status.as_str(), "completed" | "cancelled"));
        persist_queue_best_effort(&app, &coord.tasks);
    }
    emit_state(&app, true);
    Ok(build_state_payload(&app))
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
                if pb.is_file() {
                    pb.parent().map(Path::to_path_buf).unwrap_or(pb)
                } else {
                    pb
                }
            }
            None => {
                let root = resolve_download_root(&app, &cfg);
                let _ = fs::create_dir_all(&root);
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
                    t.percent = 100.0;
                    t.android_publish_state = "published".to_string();
                    t.android_uri = uri.unwrap_or_default();
                    t.error.clear();
                    t.finished_at = now_secs();
                    if let Some(dp) = display_path.filter(|s| !s.trim().is_empty()) {
                        t.saved_path = dp.clone();
                        if old_saved != dp && !old_saved.is_empty() {
                            let old_p = PathBuf::from(&old_saved);
                            if let (Ok(canon_root), Ok(canon_old)) = (
                                fs::canonicalize(&private_downloads_root),
                                fs::canonicalize(&old_p),
                            ) {
                                if canon_old.starts_with(&canon_root) {
                                    private_staged_to_remove = Some(canon_old);
                                }
                            }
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
        if changed {
            if let Err(e) = persist_queue_snapshot(&app, &coord.tasks) {
                eprintln!("[download] Android 发布确认落盘失败: {e}");
                // 若落盘失败则不删除私有暂存文件，保证重启后仍可按同一 publish_token 幂等恢复
                private_staged_to_remove = None;
            }
        }
    }
    // 严格在释放 COORDINATOR 锁之后再移除私有副本与构造返回状态，彻底杜绝自锁死锁
    if let Some(staged) = private_staged_to_remove {
        let _ = fs::remove_file(staged);
    }
    if changed {
        emit_state(&app, true);
    }
    Ok(build_state_payload(&app))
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
            pending_publish_lrc: String::new(),
            resume_url: String::new(),
            resume_final_url: String::new(),
            resume_etag: String::new(),
            resume_total_bytes: 0,
            resume_part_file: String::new(),
            raw_track: Value::Null,
        }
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

        let (audio_p, lrc_opt) = publish_unique_dest_pair_atomic(
            &stage_file,
            &tmp_dir,
            "周杰伦 - 晴天",
            "flac",
            Some("[00:01.00]晴天"),
        )
        .unwrap();
        let lrc_p = lrc_opt.unwrap();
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
            cover: Some((cover_bytes.clone(), MimeType::Png)),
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
