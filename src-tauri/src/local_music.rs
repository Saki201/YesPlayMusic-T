//! 本地音乐扫描（lofty 解析元数据与内嵌封面）与单曲导出（音频 + 封面 + .lrc）
//!
//! 扫描到的本地曲目缓存在白名单哈希表内，由 server.rs 通过 `/local/audio?id=...`
//! 与 `/local/cover?id=...` 同源提供（支持 HTTP Range 拖动），杜绝任意路径穿越。

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::UNIX_EPOCH;

use base64::Engine as _;
use lofty::prelude::*;
use lofty::probe::Probe;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};
#[cfg(desktop)]
use tauri_plugin_dialog::DialogExt;
use walkdir::WalkDir;

use crate::settings::{self, Settings};

const AUDIO_EXTS: &[&str] = &["mp3", "flac", "wav", "m4a", "aac", "ogg", "opus"];
const MAX_EXPORT_DOWNLOAD_BYTES: usize = 200 * 1024 * 1024;
const MAX_LOCAL_LRC_BYTES: u64 = 2 * 1024 * 1024;
const INDEX_VERSION: u32 = 1;

#[derive(Clone, Serialize, Deserialize)]
pub struct LocalTrackEntry {
    pub id: String,
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_ms: u64,
    pub bitrate: u32,
    pub ext: String,
    pub has_cover: bool,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub mtime_secs: u64,
    #[serde(default)]
    pub replay_gain_track_db: Option<f32>,
    #[serde(default)]
    pub replay_gain_album_db: Option<f32>,
}

#[derive(Serialize, Deserialize)]
struct PersistedLocalIndex {
    version: u32,
    dirs: Vec<String>,
    tracks: Vec<LocalTrackEntry>,
}

static LOCAL_TRACKS: LazyLock<Mutex<HashMap<String, LocalTrackEntry>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn get_entry(id: &str) -> Option<LocalTrackEntry> {
    LOCAL_TRACKS.lock().unwrap().get(id).cloned()
}

/// 按需从本地音频文件读取内嵌封面，避免扫描大量本地歌曲时把原始图片字节常驻内存
pub fn read_cover(id: &str) -> Option<(Vec<u8>, String)> {
    let path = {
        let guard = LOCAL_TRACKS.lock().unwrap();
        let entry = guard.get(id)?;
        if !entry.has_cover {
            return None;
        }
        entry.path.clone()
    };
    let tagged = Probe::open(&path).ok()?.read().ok()?;
    let tag = tagged.primary_tag().or_else(|| tagged.first_tag())?;
    let pic = tag.pictures().first()?;
    if pic.data().is_empty() || pic.data().len() > 10 * 1024 * 1024 {
        return None;
    }
    let mime = pic
        .mime_type()
        .map(|m| m.as_str().to_string())
        .unwrap_or_else(|| "image/jpeg".to_string());
    Some((pic.data().to_vec(), mime))
}

/// 解码本地 .lrc 字节：支持 UTF-8（含 BOM）、UTF-16 LE/BE（含 BOM），
/// 在 Windows 下对非 UTF-8 文本自动回退至 GBK(936)/系统 ANSI 编码。
pub(crate) fn decode_lrc_bytes(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        return None;
    }
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return Some(String::from_utf8_lossy(rest).into_owned());
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let u16s: Vec<u16> = rest
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return Some(String::from_utf16_lossy(&u16s));
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        let u16s: Vec<u16> = rest
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();
        return Some(String::from_utf16_lossy(&u16s));
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return Some(s.to_string());
    }
    #[cfg(target_os = "windows")]
    {
        use windows::Win32::Globalization::{MultiByteToWideChar, MULTI_BYTE_TO_WIDE_CHAR_FLAGS};
        // 优先 GBK(936)，失败再按 UTF-8 lossy 兜底
        let needed = unsafe {
            MultiByteToWideChar(936, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, None)
        };
        if needed > 0 {
            let mut wide = vec![0u16; needed as usize];
            let written = unsafe {
                MultiByteToWideChar(
                    936,
                    MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0),
                    bytes,
                    Some(&mut wide),
                )
            };
            if written > 0 {
                wide.truncate(written as usize);
                return Some(String::from_utf16_lossy(&wide));
            }
        }
    }
    Some(String::from_utf8_lossy(bytes).into_owned())
}

fn find_sidecar_lrc(audio_path: &Path) -> Option<PathBuf> {
    let parent = audio_path.parent()?;
    let stem = audio_path.file_stem()?.to_string_lossy().to_lowercase();
    let direct = audio_path.with_extension("lrc");
    if direct.is_file() {
        return Some(direct);
    }
    let entries = fs::read_dir(parent).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if !p.is_file() {
            continue;
        }
        let ext_ok = p
            .extension()
            .and_then(|s| s.to_str())
            .map(|s| s.eq_ignore_ascii_case("lrc"))
            .unwrap_or(false);
        if !ext_ok {
            continue;
        }
        let p_stem = p
            .file_stem()
            .map(|s| s.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if p_stem == stem {
            return Some(p);
        }
    }
    None
}

/// 按需读取本地歌曲歌词：优先同目录同名 .lrc（兼容 .LRC / UTF-8 / UTF-16 / GBK），
/// 无外挂歌词时回退读取音频文件内嵌歌词标签（USLT / LYRICS / ©lyr）。
pub fn read_lyric(id: &str) -> Option<String> {
    let path = {
        let guard = LOCAL_TRACKS.lock().unwrap();
        guard.get(id)?.path.clone()
    };

    if let Some(lrc_path) = find_sidecar_lrc(&path) {
        if let Ok(meta) = fs::metadata(&lrc_path) {
            if meta.len() > 0 && meta.len() <= MAX_LOCAL_LRC_BYTES {
                if let Ok(bytes) = fs::read(&lrc_path) {
                    if let Some(text) = decode_lrc_bytes(&bytes) {
                        if !text.trim().is_empty() {
                            return Some(text);
                        }
                    }
                }
            }
        }
    }

    if let Ok(tagged) = Probe::open(&path).and_then(|p| p.read()) {
        for tag in tagged.tags() {
            if let Some(lrc) = tag.get_string(&ItemKey::Lyrics) {
                let trimmed = lrc.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
        }
    }
    None
}

pub(crate) fn parse_replay_gain_db(raw: &str) -> Option<f32> {
    let token = raw
        .trim()
        .split_whitespace()
        .next()?
        .trim_end_matches(|c: char| c.eq_ignore_ascii_case(&'d') || c.eq_ignore_ascii_case(&'b'));
    let val = token.parse::<f32>().ok()?;
    if val.is_finite() {
        Some(val.clamp(-24.0, 12.0))
    } else {
        None
    }
}

fn extract_replay_gain(tag: &lofty::tag::Tag) -> (Option<f32>, Option<f32>) {
    let mut track_db = None;
    let mut album_db = None;
    for item in tag.items() {
        let Some(val) = item.value().text() else {
            continue;
        };
        match item.key() {
            ItemKey::ReplayGainTrackGain => {
                if track_db.is_none() {
                    track_db = parse_replay_gain_db(val);
                }
            }
            ItemKey::ReplayGainAlbumGain => {
                if album_db.is_none() {
                    album_db = parse_replay_gain_db(val);
                }
            }
            ItemKey::Unknown(k) => {
                let upper = k.trim().to_ascii_uppercase();
                if track_db.is_none()
                    && (upper == "REPLAYGAIN_TRACK_GAIN" || upper == "TXXX:REPLAYGAIN_TRACK_GAIN")
                {
                    track_db = parse_replay_gain_db(val);
                } else if album_db.is_none()
                    && (upper == "REPLAYGAIN_ALBUM_GAIN" || upper == "TXXX:REPLAYGAIN_ALBUM_GAIN")
                {
                    album_db = parse_replay_gain_db(val);
                }
            }
            _ => {}
        }
    }
    (track_db, album_db)
}

/// 稳定短 ID（FNV-1a 64 位，同一路径跨重启 ID 保持一致）
fn path_id(path: &Path) -> String {
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in path.to_string_lossy().to_lowercase().as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("local:{hash:016x}")
}

fn entry_to_json(e: &LocalTrackEntry) -> Value {
    let pic_url = if e.has_cover {
        format!("/local/cover?id={}", e.id)
    } else {
        String::new()
    };
    json!({
        "id": e.id,
        "name": e.title,
        "dt": e.duration_ms,
        "ar": [{ "id": 0, "name": e.artist }],
        "al": { "id": 0, "name": e.album, "picUrl": pic_url },
        "playable": true,
        "privilege": { "pl": 320000, "fee": 0 },
        "_local": true,
        "_path": e.path.to_string_lossy(),
        "_bitrate": e.bitrate,
        "_ext": e.ext,
        "_replayGainTrackDb": e.replay_gain_track_db,
        "_replayGainAlbumDb": e.replay_gain_album_db,
    })
}

fn file_fingerprint(path: &Path) -> (u64, u64) {
    let Ok(meta) = fs::metadata(path) else {
        return (0, 0);
    };
    let size = meta.len();
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    (size, mtime)
}

fn parse_audio_file(path: &Path, size: u64, mtime_secs: u64) -> Option<LocalTrackEntry> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())?;
    if !AUDIO_EXTS.contains(&ext.as_str()) {
        return None;
    }

    let fallback_title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("未知歌曲")
        .to_string();

    let mut title = fallback_title;
    let mut artist = "未知歌手".to_string();
    let mut album = "本地音乐".to_string();
    let mut duration_ms: u64 = 0;
    let mut bitrate: u32 = 0;
    let mut has_cover = false;
    let mut replay_gain_track_db = None;
    let mut replay_gain_album_db = None;

    if let Ok(tagged) = Probe::open(path).and_then(|p| p.read()) {
        let props = tagged.properties();
        duration_ms = props.duration().as_millis() as u64;
        bitrate = props.audio_bitrate().unwrap_or(0);

        if let Some(tag) = tagged.primary_tag().or_else(|| tagged.first_tag()) {
            if let Some(t) = tag.title() {
                let s = t.trim();
                if !s.is_empty() {
                    title = s.to_string();
                }
            }
            if let Some(a) = tag.artist() {
                let s = a.trim();
                if !s.is_empty() {
                    artist = s.to_string();
                }
            }
            if let Some(al) = tag.album() {
                let s = al.trim();
                if !s.is_empty() {
                    album = s.to_string();
                }
            }
            if let Some(pic) = tag.pictures().first() {
                if !pic.data().is_empty() && pic.data().len() <= 10 * 1024 * 1024 {
                    has_cover = true;
                }
            }
            let (tg, ag) = extract_replay_gain(tag);
            replay_gain_track_db = tg;
            replay_gain_album_db = ag;
        }
    }

    Some(LocalTrackEntry {
        id: path_id(path),
        path: path.to_path_buf(),
        title,
        artist,
        album,
        duration_ms,
        bitrate,
        ext,
        has_cover,
        size,
        mtime_secs,
        replay_gain_track_db,
        replay_gain_album_db,
    })
}

fn index_file_path(app: &AppHandle) -> PathBuf {
    settings::app_data_dir(app).join("local-music-index.json")
}

fn load_persisted_index(index_path: &Path) -> Option<PersistedLocalIndex> {
    let raw = fs::read_to_string(index_path).ok()?;
    let idx: PersistedLocalIndex = serde_json::from_str(&raw).ok()?;
    if idx.version != INDEX_VERSION {
        return None;
    }
    Some(idx)
}

fn save_persisted_index(index_path: &Path, dirs: &[String], tracks: &[LocalTrackEntry]) {
    let payload = PersistedLocalIndex {
        version: INDEX_VERSION,
        dirs: dirs.to_vec(),
        tracks: tracks.to_vec(),
    };
    if let Ok(text) = serde_json::to_string(&payload) {
        let _ = fs::write(index_path, text);
    }
}

fn scan_dirs_incremental(
    dirs: &[String],
    cached_by_path: &HashMap<PathBuf, LocalTrackEntry>,
) -> Vec<LocalTrackEntry> {
    let mut map = HashMap::new();
    let mut list = Vec::new();
    for dir in dirs {
        let root = Path::new(dir);
        if !root.is_dir() {
            continue;
        }
        for entry in WalkDir::new(root)
            .follow_links(false)
            .max_depth(8)
            .into_iter()
            .filter_map(Result::ok)
        {
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            let is_audio = path
                .extension()
                .and_then(|s| s.to_str())
                .map(|s| AUDIO_EXTS.contains(&s.to_ascii_lowercase().as_str()))
                .unwrap_or(false);
            if !is_audio {
                continue;
            }
            let (size, mtime_secs) = file_fingerprint(path);
            let track = match cached_by_path.get(path) {
                Some(prev) if prev.size == size && prev.mtime_secs == mtime_secs && size > 0 => {
                    prev.clone()
                }
                _ => match parse_audio_file(path, size, mtime_secs) {
                    Some(t) => t,
                    None => continue,
                },
            };
            if !map.contains_key(&track.id) {
                map.insert(track.id.clone(), track.clone());
                list.push(track);
            }
        }
    }
    list.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
    *LOCAL_TRACKS.lock().unwrap() = map;
    list
}

fn saved_dirs(app: &AppHandle) -> Vec<String> {
    app.state::<Settings>()
        .get_root("localMusicDirs")
        .and_then(|v| v.as_array().cloned())
        .map(|arr| {
            arr.into_iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

#[tauri::command]
pub async fn pick_local_music_dir(app: AppHandle) -> Option<String> {
    #[cfg(desktop)]
    {
        let (tx, rx) = tokio::sync::oneshot::channel();
        app.dialog()
            .file()
            .set_title("选择本地音乐文件夹")
            .pick_folder(move |folder| {
                let path = folder
                    .and_then(|f| f.into_path().ok())
                    .map(|p| p.to_string_lossy().to_string());
                let _ = tx.send(path);
            });
        rx.await.ok().flatten()
    }
    #[cfg(not(desktop))]
    {
        let existing = load_saved_dirs(&app);
        let candidates = [
            "/storage/emulated/0/Music",
            "/storage/emulated/0/netease/cloudmusic/Music",
            "/storage/emulated/0/Download",
        ];
        for c in candidates {
            let p = Path::new(c);
            if p.is_dir() && !existing.iter().any(|e| e == c) {
                return Some(c.to_string());
            }
        }
        Some("/storage/emulated/0/Music".to_string())
    }
}

#[tauri::command]
pub async fn scan_local_music(app: AppHandle, dirs: Vec<String>) -> Result<Value, String> {
    let clean_dirs: Vec<String> = dirs
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    app.state::<Settings>()
        .set_root("localMusicDirs", json!(clean_dirs));

    let dirs_clone = clean_dirs.clone();
    let idx_path = index_file_path(&app);
    let entries = tauri::async_runtime::spawn_blocking(move || {
        let mut cached_by_path: HashMap<PathBuf, LocalTrackEntry> = LOCAL_TRACKS
            .lock()
            .unwrap()
            .values()
            .map(|e| (e.path.clone(), e.clone()))
            .collect();
        if cached_by_path.is_empty() {
            if let Some(persisted) = load_persisted_index(&idx_path) {
                for t in persisted.tracks {
                    cached_by_path.insert(t.path.clone(), t);
                }
            }
        }
        let scanned = scan_dirs_incremental(&dirs_clone, &cached_by_path);
        save_persisted_index(&idx_path, &dirs_clone, &scanned);
        scanned
    })
    .await
    .map_err(|e| e.to_string())?;

    let tracks: Vec<Value> = entries.iter().map(entry_to_json).collect();
    Ok(json!({ "dirs": clean_dirs, "tracks": tracks }))
}

#[tauri::command]
pub async fn get_local_music(app: AppHandle) -> Result<Value, String> {
    let dirs = saved_dirs(&app);
    let cached_empty = LOCAL_TRACKS.lock().unwrap().is_empty();
    let entries = if cached_empty && !dirs.is_empty() {
        let dirs_clone = dirs.clone();
        let idx_path = index_file_path(&app);
        tauri::async_runtime::spawn_blocking(move || {
            // 启动优先加载持久化索引（毫秒级瞬开），随后后台异步执行 mtime 增量校对
            if let Some(persisted) = load_persisted_index(&idx_path) {
                if persisted.dirs == dirs_clone && !persisted.tracks.is_empty() {
                    let mut map = HashMap::with_capacity(persisted.tracks.len());
                    let mut by_path = HashMap::with_capacity(persisted.tracks.len());
                    for t in &persisted.tracks {
                        map.insert(t.id.clone(), t.clone());
                        by_path.insert(t.path.clone(), t.clone());
                    }
                    *LOCAL_TRACKS.lock().unwrap() = map;
                    let bg_dirs = dirs_clone.clone();
                    let bg_idx_path = idx_path.clone();
                    tauri::async_runtime::spawn_blocking(move || {
                        let refreshed = scan_dirs_incremental(&bg_dirs, &by_path);
                        save_persisted_index(&bg_idx_path, &bg_dirs, &refreshed);
                    });
                    return persisted.tracks;
                }
            }
            let empty_cache = HashMap::new();
            let scanned = scan_dirs_incremental(&dirs_clone, &empty_cache);
            save_persisted_index(&idx_path, &dirs_clone, &scanned);
            scanned
        })
        .await
        .map_err(|e| e.to_string())?
    } else {
        let mut list: Vec<LocalTrackEntry> = LOCAL_TRACKS.lock().unwrap().values().cloned().collect();
        list.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
        list
    };
    let tracks: Vec<Value> = entries.iter().map(entry_to_json).collect();
    Ok(json!({ "dirs": dirs, "tracks": tracks }))
}

/// 清理文件名中的 Windows 非法字符
pub(crate) fn sanitize_filename(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "track".to_string()
    } else {
        trimmed.chars().take(120).collect()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportTrackRequest {
    pub title: String,
    pub artist: String,
    pub audio_base64: Option<String>,
    pub audio_url: Option<String>,
    pub ext: Option<String>,
    pub cover_url: Option<String>,
    pub lyric: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportTrackResult {
    pub saved_path: String,
    pub wrote_cover: bool,
    pub wrote_lyric: bool,
}

async fn download_limited(url: &str, max_bytes: usize) -> Result<Vec<u8>, String> {
    let parsed = url::Url::parse(url).map_err(|_| "无效下载地址".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("仅支持 http/https 下载地址".to_string());
    }
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .build()
        .map_err(|e| e.to_string())?;
    let mut req = client.get(url);
    if url.contains("bilivideo.com") {
        req = req
            .header("Referer", "https://www.bilibili.com/")
            .header("User-Agent", "okhttp/3.4.1");
    }
    let mut resp = req
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            return Err("下载文件超过体积限制".to_string());
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf)
}

#[tauri::command]
pub async fn export_track(
    app: AppHandle,
    req: ExportTrackRequest,
) -> Result<Option<ExportTrackResult>, String> {
    #[cfg(desktop)]
    let Some(dir) = ({
        let (tx, rx) = tokio::sync::oneshot::channel();
        app.dialog()
            .file()
            .set_title("选择单曲导出目录（将同时保存封面与 .lrc 歌词）")
            .pick_folder(move |folder| {
                let path = folder.and_then(|f| f.into_path().ok());
                let _ = tx.send(path);
            });
        rx.await.ok().flatten()
    }) else {
        return Ok(None);
    };

    #[cfg(not(desktop))]
    let dir = {
        let base = app
            .path()
            .audio_dir()
            .or_else(|_| app.path().download_dir())
            .unwrap_or_else(|_| settings::app_data_dir(&app));
        let out = base.join("YesPlayMusic-T");
        let _ = fs::create_dir_all(&out);
        out
    };

    let audio_bytes = if let Some(b64) = req.audio_base64.as_deref().filter(|s| !s.is_empty()) {
        let raw = b64.split(',').last().unwrap_or(b64);
        base64::engine::general_purpose::STANDARD
            .decode(raw)
            .map_err(|e| format!("音频解码失败: {e}"))?
    } else if let Some(url) = req.audio_url.as_deref().filter(|s| !s.is_empty()) {
        download_limited(url, MAX_EXPORT_DOWNLOAD_BYTES).await?
    } else {
        return Err("没有可导出的音源数据".to_string());
    };

    let ext = req
        .ext
        .as_deref()
        .map(|s| s.trim_start_matches('.').to_ascii_lowercase())
        .filter(|s| AUDIO_EXTS.contains(&s.as_str()))
        .unwrap_or_else(|| {
            // 简单探测 FLAC 魔数 fLaC
            if audio_bytes.starts_with(b"fLaC") {
                "flac".to_string()
            } else {
                "mp3".to_string()
            }
        });

    let base_name = if req.artist.trim().is_empty() {
        sanitize_filename(&req.title)
    } else {
        sanitize_filename(&format!("{} - {}", req.artist, req.title))
    };

    let audio_path = dir.join(format!("{base_name}.{ext}"));
    fs::write(&audio_path, &audio_bytes).map_err(|e| format!("写入音频失败: {e}"))?;

    let mut wrote_lyric = false;
    if let Some(lrc) = req.lyric.as_deref().filter(|s| !s.trim().is_empty()) {
        let lrc_path = dir.join(format!("{base_name}.lrc"));
        if fs::write(&lrc_path, lrc.as_bytes()).is_ok() {
            wrote_lyric = true;
        }
    }

    let mut wrote_cover = false;
    if let Some(cover_url) = req.cover_url.as_deref().filter(|s| !s.trim().is_empty()) {
        let https_url = cover_url
            .strip_prefix("http://")
            .map(|r| format!("https://{r}"))
            .unwrap_or_else(|| cover_url.to_string());
        if let Ok(img_bytes) = download_limited(&https_url, 15 * 1024 * 1024).await {
            if !img_bytes.is_empty() {
                let cover_path = dir.join(format!("{base_name}.jpg"));
                if fs::write(&cover_path, &img_bytes).is_ok() {
                    wrote_cover = true;
                }
            }
        }
    }

    Ok(Some(ExportTrackResult {
        saved_path: audio_path.to_string_lossy().to_string(),
        wrote_cover,
        wrote_lyric,
    }))
}

#[cfg(test)]
mod tests {
    use super::{decode_lrc_bytes, parse_replay_gain_db, sanitize_filename};

    #[test]
    fn sanitize_filename_strips_windows_illegal_chars() {
        assert_eq!(
            sanitize_filename("Artist: Song?/\\*<>|"),
            "Artist_ Song_______"
        );
        assert_eq!(sanitize_filename("..."), "track");
    }

    #[test]
    fn decode_lrc_bytes_handles_utf8_and_utf16_boms() {
        let utf8_bom = [0xEF, 0xBB, 0xBF, b'[', b'0', b'0', b':', b'0', b'1', b']'];
        assert_eq!(decode_lrc_bytes(&utf8_bom).as_deref(), Some("[00:01]"));

        let mut utf16_le = vec![0xFF, 0xFE];
        for u in "[00:02]你好".encode_utf16() {
            utf16_le.extend_from_slice(&u.to_le_bytes());
        }
        assert_eq!(decode_lrc_bytes(&utf16_le).as_deref(), Some("[00:02]你好"));

        let mut utf16_be = vec![0xFE, 0xFF];
        for u in "[00:03]世界".encode_utf16() {
            utf16_be.extend_from_slice(&u.to_be_bytes());
        }
        assert_eq!(decode_lrc_bytes(&utf16_be).as_deref(), Some("[00:03]世界"));
    }

    #[test]
    fn parse_replay_gain_db_handles_units_and_clamps() {
        assert_eq!(parse_replay_gain_db("-7.25 dB"), Some(-7.25));
        assert_eq!(parse_replay_gain_db("+2.5dB"), Some(2.5));
        assert_eq!(parse_replay_gain_db("-40 dB"), Some(-24.0));
        assert_eq!(parse_replay_gain_db("invalid"), None);
    }
}
