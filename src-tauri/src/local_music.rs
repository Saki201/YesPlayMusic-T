//! 本地音乐扫描（lofty 解析元数据与内嵌封面）与单曲导出（音频 + 封面 + .lrc）
//!
//! 扫描到的本地曲目缓存在白名单哈希表内，由 server.rs 通过 `/local/audio?id=...`
//! 与 `/local/cover?id=...` 同源提供（支持 HTTP Range 拖动），杜绝任意路径穿越。

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

use base64::Engine as _;
use lofty::prelude::*;
use lofty::probe::Probe;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::DialogExt;
use walkdir::WalkDir;

use crate::settings::Settings;

const AUDIO_EXTS: &[&str] = &["mp3", "flac", "wav", "m4a", "aac", "ogg", "opus"];
const MAX_EXPORT_DOWNLOAD_BYTES: usize = 200 * 1024 * 1024;

#[derive(Clone)]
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
    })
}

fn parse_audio_file(path: &Path) -> Option<LocalTrackEntry> {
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
    })
}

fn scan_dirs_blocking(dirs: &[String]) -> Vec<LocalTrackEntry> {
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
            if let Some(track) = parse_audio_file(entry.path()) {
                if !map.contains_key(&track.id) {
                    map.insert(track.id.clone(), track.clone());
                    list.push(track);
                }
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
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_title("选择本地音乐文件夹")
        .pick_folder(move |folder| {
            let path = folder.and_then(|f| f.into_path().ok()).map(|p| p.to_string_lossy().to_string());
            let _ = tx.send(path);
        });
    rx.await.ok().flatten()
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
    let entries = tauri::async_runtime::spawn_blocking(move || scan_dirs_blocking(&dirs_clone))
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
        tauri::async_runtime::spawn_blocking(move || scan_dirs_blocking(&dirs_clone))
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
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_title("选择单曲导出目录（将同时保存封面与 .lrc 歌词）")
        .pick_folder(move |folder| {
            let path = folder.and_then(|f| f.into_path().ok());
            let _ = tx.send(path);
        });
    let Some(dir) = rx.await.ok().flatten() else {
        return Ok(None);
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
    use super::sanitize_filename;

    #[test]
    fn sanitize_filename_strips_windows_illegal_chars() {
        assert_eq!(
            sanitize_filename("Artist: Song?/\\*<>|"),
            "Artist_ Song_______"
        );
        assert_eq!(sanitize_filename("..."), "track");
    }
}
