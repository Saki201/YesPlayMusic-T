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
use md5::{Digest, Md5};
use ncm_api_rs::Query;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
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
use crate::playback::has_login_cookie;
use crate::settings::{self, current_proxy_uri, Settings};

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

pub(crate) mod coordinator;
pub(crate) mod events;
pub(crate) mod metadata;
pub(crate) mod persistence;
pub(crate) mod transfer;

#[cfg(test)]
mod tests;

pub use coordinator::*;
pub use metadata::probe_audio_container;
pub use persistence::flush_on_exit_best_effort;
pub(crate) use transfer::file_md5_stream;
pub use transfer::{is_strong_etag, parse_content_range_strict};
