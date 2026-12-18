//! 本地音乐扫描（lofty 解析元数据与内嵌封面）
//!
//! 扫描到的本地曲目缓存在白名单哈希表内，由 server.rs 通过 `/local/audio?id=...`
//! 与 `/local/cover?id=...` 同源提供（支持 HTTP Range 拖动），杜绝任意路径穿越。

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{BufReader, Cursor, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::UNIX_EPOCH;

use lofty::config::ParseOptions;
use lofty::file::FileType;
use lofty::prelude::*;
use lofty::probe::Probe;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};
#[cfg(desktop)]
use tauri_plugin_dialog::DialogExt;
use walkdir::WalkDir;

use crate::lyrics::{self, MAX_LRC_BYTES};
use crate::settings::{self, Settings};

mod index_store;

use index_store::{
    load_persisted_index as load_persisted_index_store, persist_batch_delta, persist_single_upsert,
    repair_journal_tail, save_full_snapshot, LocalIndex, DEFAULT_COMPACTION_POLICY,
};

const AUDIO_EXTS: &[&str] = &["mp3", "flac", "wav", "m4a", "aac", "ogg", "opus"];
const MAX_COVER_BYTES: u64 = 10 * 1024 * 1024;
const COVER_SIDE: u32 = 512;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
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

static LOCAL_INDEX: Mutex<Option<Arc<LocalIndex>>> = Mutex::new(None);
static INDEX_WRITER: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn current_index() -> Option<Arc<LocalIndex>> {
    LOCAL_INDEX
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

fn publish_index(index: LocalIndex) -> Arc<LocalIndex> {
    let index = Arc::new(index);
    let previous = LOCAL_INDEX
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .replace(Arc::clone(&index));
    drop(previous);
    index
}

const COVER_CACHE_MAX: usize = 32;
static COVER_CACHE: LazyLock<Mutex<Vec<(String, Vec<u8>, String)>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));

pub fn get_entry(id: &str) -> Option<Arc<LocalTrackEntry>> {
    current_index()?.get(id).cloned()
}

pub fn resolve_local_track_path(
    app: &AppHandle,
    rt: &tokio::runtime::Handle,
    id: &str,
) -> Option<PathBuf> {
    if let Some(entry) = get_entry(id) {
        return Some(entry.path.clone());
    }
    let index = rt.block_on(ensure_index(app)).ok()?;
    index.get(id).map(|e| e.path.clone())
}

/// 无需 Tauri AppHandle，从内存索引或磁盘增量索引（快照 + `.journal`）一次读取本地音轨条目（供 Android 无头媒体服务使用）。
#[cfg(any(target_os = "android", test))]
pub fn resolve_local_entry_from_dir(app_data_dir: &Path, id: &str) -> Option<Arc<LocalTrackEntry>> {
    if let Some(entry) = get_entry(id) {
        return Some(entry);
    }
    let loaded = load_persisted_index_store(&app_data_dir.join("local-music-index.json"), None)?;
    loaded.index.get(id).cloned()
}

/// 无需 Tauri AppHandle，直接从内存索引或磁盘增量索引定位本地音轨路径（供 Android 无头媒体服务使用）。
#[cfg(any(target_os = "android", test))]
#[cfg_attr(target_os = "android", allow(dead_code))]
pub fn resolve_local_path_from_dir(app_data_dir: &Path, id: &str) -> Option<PathBuf> {
    resolve_local_entry_from_dir(app_data_dir, id).map(|entry| entry.path.clone())
}

#[cfg(test)]
pub(crate) fn append_test_entry(dir: &Path, entry: LocalTrackEntry) {
    let path = dir.join("local-music-index.json");
    let saved = load_persisted_index_store(&path, None).unwrap();
    let (_, stats) = persist_single_upsert(
        &saved.index,
        Arc::new(entry),
        &path,
        DEFAULT_COMPACTION_POLICY,
    )
    .unwrap();
    assert!(stats.appended_journal);
}

/// 按需从本地音频文件读取内嵌封面，并带 32 条有界 LRU 内存缓存避免列表滚动重复解码
pub fn read_cover(id: &str) -> Option<(Vec<u8>, String)> {
    {
        let mut cache = COVER_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(pos) = cache.iter().position(|(k, _, _)| k == id) {
            let item = cache.remove(pos);
            let res = (item.1.clone(), item.2.clone());
            cache.push(item);
            return Some(res);
        }
    }
    let entry = get_entry(id)?;
    if !entry.has_cover {
        return None;
    }
    let path = &entry.path;
    let tagged = Probe::open(path)
        .ok()?
        .options(ParseOptions::new().read_properties(false))
        .read()
        .ok()?;
    let tag = tagged.primary_tag().or_else(|| tagged.first_tag())?;
    let pic = tag.pictures().first()?;
    if pic.data().is_empty() || pic.data().len() as u64 > MAX_COVER_BYTES {
        return None;
    }
    let mime = pic
        .mime_type()
        .map(|mime| mime.as_str())
        .unwrap_or("image/jpeg");
    let result = local_cover_bytes(pic.data(), mime)?;
    {
        let mut cache = COVER_CACHE.lock().unwrap_or_else(|e| e.into_inner());
        if cache.len() >= COVER_CACHE_MAX {
            cache.remove(0);
        }
        cache.push((id.to_string(), result.0.clone(), result.1.clone()));
    }
    Some(result)
}

fn local_cover_bytes(bytes: &[u8], mime: &str) -> Option<(Vec<u8>, String)> {
    let reader = || image::ImageReader::new(Cursor::new(bytes)).with_guessed_format();
    let Ok((w, h)) = reader().ok()?.into_dimensions() else {
        // 保留浏览器能够直接解码的其他格式，如原始 GIF 封面。
        return Some((bytes.to_vec(), mime.to_owned()));
    };
    if w <= COVER_SIDE && h <= COVER_SIDE {
        return Some((bytes.to_vec(), mime.to_owned()));
    }
    let mut reader = reader().ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let scaled = reader.decode().ok()?.thumbnail(COVER_SIDE, COVER_SIDE);
    let mut output = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut output, 86)
        .encode_image(&scaled)
        .ok()?;
    Some((output, "image/jpeg".to_string()))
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
        let needed =
            unsafe { MultiByteToWideChar(936, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, None) };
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

fn read_lrc_file(path: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(MAX_LRC_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_LRC_BYTES {
        return None;
    }
    decode_lrc_bytes(&bytes).filter(|s| !s.trim().is_empty())
}

fn embedded_lyric(path: &Path) -> Option<String> {
    let tagged = Probe::open(path)
        .ok()?
        .options(
            ParseOptions::new()
                .read_properties(false)
                .read_cover_art(false),
        )
        .read()
        .ok()?;
    tagged.tags().iter().find_map(|tag| {
        let text = tag.get_string(&ItemKey::Lyrics)?.trim();
        (!text.is_empty() && text.len() as u64 <= MAX_LRC_BYTES).then(|| text.to_owned())
    })
}

pub async fn read_lyric(app: &AppHandle, id: &str) -> Option<Value> {
    let entry = ensure_index(app).await.ok()?.get(id)?.clone();
    tokio::task::spawn_blocking(move || lyric_for_file(&entry.path))
        .await
        .ok()?
}

/// 同名外挂文本优先于内嵌标签，独立译文和罗马音优先于下载时的通道。
fn lyric_for_file(path: &Path) -> Option<Value> {
    let text = find_sidecar_lrc(path)
        .and_then(|file| read_lrc_file(&file))
        .or_else(|| embedded_lyric(path))?;
    let mut result = lyrics::read(&text);
    for (name, timed) in [("tlyric", "ytlrc"), ("romalrc", "yromalrc")] {
        if let Some(text) = read_lrc_file(&path.with_extension(format!("{name}.lrc"))) {
            result[name] = json!({"lyric": text});
            result[timed] = Value::Null;
        }
    }
    Some(result)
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

fn file_fingerprint(meta: fs::Metadata) -> (u64, u64) {
    let size = meta.len();
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    (size, mtime)
}

/// 只读封面容器头。非标准标签或无法判定的容器由 Lofty 按原有规则读取。
fn probe_cover(file: &mut (impl Read + Seek), size: u64, kind: FileType) -> Option<bool> {
    match kind {
        FileType::Flac => {
            let mut signature = [0; 4];
            file.read_exact(&mut signature).ok()?;
            if &signature != b"fLaC" {
                return None;
            }
            probe_flac_cover(file, size)
        }
        FileType::Mpeg | FileType::Aac => probe_id3_cover(file, size),
        FileType::Mp4 => probe_mp4_cover(file, size),
        FileType::Wav => probe_wav_cover(file, size),
        _ => None,
    }
}

fn probe_flac_cover(file: &mut (impl Read + Seek), end: u64) -> Option<bool> {
    let mut first = true;
    while file.stream_position().ok()?.checked_add(4)? <= end {
        let mut block = [0; 4];
        file.read_exact(&mut block).ok()?;
        let block_type = block[0] & 0x7f;
        let len = u32::from_be_bytes([0, block[1], block[2], block[3]]) as u64;
        let next = file.stream_position().ok()?.checked_add(len)?;
        if next > end
            || block_type > 6
            || (first && (block_type != 0 || len != 34))
            || (!first && block_type == 0)
            || (block_type == 2 && len < 4)
            || (block_type == 3 && len % 18 != 0)
            || (block_type == 5 && len < 396)
        {
            return None;
        }
        first = false;
        if block_type == 6 {
            return (len > 32 && len <= MAX_COVER_BYTES + 64 * 1024).then_some(true);
        }
        if block_type == 4 && probe_vorbis_cover(file, next)? {
            return Some(true);
        }
        if block[0] & 0x80 != 0 {
            return Some(false);
        }
        file.seek(SeekFrom::Start(next)).ok()?;
    }
    None
}

fn probe_vorbis_cover(file: &mut (impl Read + Seek), end: u64) -> Option<bool> {
    fn read_len(file: &mut impl Read) -> Option<u64> {
        let mut len = [0; 4];
        file.read_exact(&mut len).ok()?;
        Some(u32::from_le_bytes(len).into())
    }
    if file.stream_position().ok()?.checked_add(4)? > end {
        return None;
    }
    let vendor_len = read_len(file)?;
    let comments = file.stream_position().ok()?.checked_add(vendor_len)?;
    if comments.checked_add(4)? > end {
        return None;
    }
    file.seek(SeekFrom::Start(comments)).ok()?;
    for _ in 0..read_len(file)? {
        if file.stream_position().ok()?.checked_add(4)? > end {
            return None;
        }
        let len = read_len(file)?;
        let next = file.stream_position().ok()?.checked_add(len)?;
        if next > end {
            return None;
        }
        let mut prefix = [0; 23]; // METADATA_BLOCK_PICTURE=
        let prefix_len = prefix.len().min(len as usize);
        file.read_exact(&mut prefix[..prefix_len]).ok()?;
        let prefix = &prefix[..prefix_len];
        if len <= (MAX_COVER_BYTES * 4 / 3) + 64 * 1024
            && (prefix.eq_ignore_ascii_case(b"METADATA_BLOCK_PICTURE=")
                || prefix
                    .get(..9)
                    .is_some_and(|key| key.eq_ignore_ascii_case(b"COVERART=")))
        {
            return Some(true);
        }
        file.seek(SeekFrom::Start(next)).ok()?;
    }
    (file.stream_position().ok()? == end).then_some(false)
}

fn syncsafe(bytes: &[u8]) -> Option<u64> {
    bytes.iter().try_fold(0, |value, &byte| {
        (byte < 128).then_some((value << 7) | u64::from(byte))
    })
}

fn probe_id3_cover(file: &mut (impl Read + Seek), end: u64) -> Option<bool> {
    if file.stream_position().ok()?.checked_add(10)? > end {
        return None;
    }
    let mut tag = [0; 10];
    file.read_exact(&mut tag).ok()?;
    // 扩展头、反同步、页脚和未知标志由 Lofty 处理。
    if &tag[..3] != b"ID3" || tag[4] == 0xff || tag[5] & !0x20 != 0 {
        return None;
    }
    let tag_end = file
        .stream_position()
        .ok()?
        .checked_add(syncsafe(&tag[6..])?)?;
    if tag_end > end {
        return None;
    }
    let frame_header = match tag[3] {
        2 => 6,
        3 | 4 => 10,
        _ => return None,
    };
    let id_len = if tag[3] == 2 { 3 } else { 4 };
    loop {
        let start = file.stream_position().ok()?;
        let remaining = tag_end.checked_sub(start)?;
        if remaining == 0 {
            break;
        }
        let mut frame = [0; 10];
        let header_bytes = remaining.min(frame_header as u64) as usize;
        file.read_exact(&mut frame[..header_bytes]).ok()?;
        if frame[0] == 0 {
            // 限制快探测的填充检查，避免把非零尾部或截断帧误判为填充。
            if remaining > 64 * 1024 || frame.iter().any(|&byte| byte != 0) {
                return None;
            }
            let mut padding = [0; 1024];
            let mut left = remaining - header_bytes as u64;
            while left > 0 {
                let count = left.min(padding.len() as u64) as usize;
                file.read_exact(&mut padding[..count]).ok()?;
                if padding[..count].iter().any(|&byte| byte != 0) {
                    return None;
                }
                left -= count as u64;
            }
            break;
        }
        if header_bytes != frame_header
            || !frame[..id_len]
                .iter()
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
        {
            return None;
        }
        let len = match tag[3] {
            2 => u32::from_be_bytes([0, frame[3], frame[4], frame[5]]).into(),
            3 => u32::from_be_bytes(frame[4..8].try_into().ok()?).into(),
            _ => syncsafe(&frame[4..8])?,
        };
        let next = file.stream_position().ok()?.checked_add(len)?;
        if next > tag_end || len == 0 {
            return None;
        }
        if (tag[3] == 2 && &frame[..3] == b"PIC") || (tag[3] != 2 && &frame[..4] == b"APIC") {
            if tag[3] != 2 && frame[9] != 0 {
                return None;
            }
            return (len <= MAX_COVER_BYTES + 64 * 1024).then_some(true);
        }
        file.seek(SeekFrom::Start(next)).ok()?;
    }
    if tag_end == end {
        return Some(false);
    }
    if end.checked_sub(tag_end)? < 3 {
        return None;
    }
    let mut next = [0; 3];
    file.seek(SeekFrom::Start(tag_end)).ok()?;
    file.read_exact(&mut next).ok()?;
    // 仅在随后的内容具有 MPEG/ADTS 帧同步字时确认无封面。
    // 堆叠 ID3（ID3）、页脚（3DI）和其他尾部格式均交由 Lofty。
    (next[0] == 0xff && next[1] & 0xe0 == 0xe0).then_some(false)
}

fn probe_mp4_cover(file: &mut (impl Read + Seek), end: u64) -> Option<bool> {
    fn atoms(file: &mut (impl Read + Seek), end: u64, depth: u8) -> Option<bool> {
        loop {
            let start = file.stream_position().ok()?;
            if start == end {
                return Some(false);
            }
            if start.checked_add(8)? > end {
                return None;
            }
            let mut hdr = [0; 8];
            file.read_exact(&mut hdr).ok()?;
            let declared = u32::from_be_bytes(hdr[..4].try_into().ok()?);
            let len = match declared {
                0 => end - start,
                1 => {
                    if start.checked_add(16)? > end {
                        return None;
                    }
                    let mut extended = [0; 8];
                    file.read_exact(&mut extended).ok()?;
                    u64::from_be_bytes(extended)
                }
                len => u64::from(len),
            };
            let next = start.checked_add(len)?;
            let data_start = file.stream_position().ok()?;
            if next < data_start || next > end {
                return None;
            }
            let kind = &hdr[4..];
            if kind == b"covr" {
                let mut data = [0; 16];
                if next - data_start <= data.len() as u64
                    || next - data_start > MAX_COVER_BYTES + 64 * 1024
                {
                    return None;
                }
                file.read_exact(&mut data).ok()?;
                let data_len = u32::from_be_bytes(data[..4].try_into().ok()?) as u64;
                return (&data[4..8] == b"data" && data_len == next - data_start).then_some(true);
            }
            if matches!(kind, b"moov" | b"udta" | b"meta" | b"ilst") {
                if depth == 0 {
                    return None;
                }
                if kind == b"meta" {
                    if next < data_start.checked_add(4)? {
                        return None;
                    }
                    let mut flags = [0; 4];
                    file.read_exact(&mut flags).ok()?;
                    if flags != [0; 4] {
                        return None;
                    }
                }
                if atoms(file, next, depth - 1)? {
                    return Some(true);
                }
            }
            file.seek(SeekFrom::Start(next)).ok()?;
        }
    }
    atoms(file, end, 5)
}

fn probe_wav_cover(file: &mut (impl Read + Seek), end: u64) -> Option<bool> {
    if end < 12 {
        return None;
    }
    let mut riff = [0; 12];
    file.read_exact(&mut riff).ok()?;
    if &riff[..4] != b"RIFF"
        || &riff[8..] != b"WAVE"
        || u64::from(u32::from_le_bytes(riff[4..8].try_into().ok()?)) + 8 != end
    {
        return None;
    }
    while file.stream_position().ok()?.checked_add(8)? <= end {
        let mut chunk = [0; 8];
        file.read_exact(&mut chunk).ok()?;
        let len = u32::from_le_bytes(chunk[4..].try_into().ok()?) as u64;
        let next = file.stream_position().ok()?.checked_add(len)?;
        let padded = next.checked_add(len % 2)?;
        if padded > end {
            return None;
        }
        if (chunk[..4].eq_ignore_ascii_case(b"id3 ") || chunk[..4].eq_ignore_ascii_case(b"id3\0"))
            && probe_id3_cover(file, next)?
        {
            return Some(true);
        }
        file.seek(SeekFrom::Start(padded)).ok()?;
    }
    (file.stream_position().ok()? == end).then_some(false)
}

fn audio_extension(path: &Path) -> Option<String> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    AUDIO_EXTS.contains(&ext.as_str()).then_some(ext)
}

fn parse_audio_file(
    path: &Path,
    id: String,
    ext: String,
    size: u64,
    mtime_secs: u64,
) -> LocalTrackEntry {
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

    // 封面探测和标签解析共用一次打开的文件，即使探测中途失败也要回到文件头。
    let tagged = FileType::from_path(path).and_then(|kind| {
        let mut file = BufReader::new(fs::File::open(path).ok()?);
        let cover_hint = probe_cover(&mut file, size, kind);
        file.rewind().ok()?;
        let tagged = Probe::with_file_type(file, kind)
            .options(ParseOptions::new().read_cover_art(cover_hint.is_none()))
            .read()
            .ok()?;
        Some((tagged, cover_hint))
    });
    if let Some((tagged, cover_hint)) = tagged {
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
            has_cover = cover_hint.unwrap_or_else(|| {
                tag.pictures().first().is_some_and(|pic| {
                    !pic.data().is_empty() && pic.data().len() as u64 <= MAX_COVER_BYTES
                })
            });
            let (tg, ag) = extract_replay_gain(tag);
            replay_gain_track_db = tg;
            replay_gain_album_db = ag;
        }
    }

    LocalTrackEntry {
        id,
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
    }
}

fn index_file_path(app: &AppHandle) -> PathBuf {
    settings::app_data_dir(app).join("local-music-index.json")
}

fn load_persisted_index(index_path: &Path, dirs: &[String]) -> Option<LocalIndex> {
    let loaded = load_persisted_index_store(index_path, Some(dirs))?;
    if loaded.recovered_corrupt_tail {
        eprintln!("[local_music] 索引日志尾部损坏，已恢复完整记录");
    } else if loaded.ignored_stale_journal {
        eprintln!("[local_music] 已跳过旧快照的增量日志");
    }
    Some(repair_journal_tail(&loaded.index, index_path).unwrap_or(loaded.index))
}

fn library_json(index: &LocalIndex) -> Value {
    let mut entries: Vec<_> = index.iter_tracks().collect();
    entries.sort_by_cached_key(|entry| entry.title.to_lowercase());
    let tracks = entries.into_iter().map(|e| entry_to_json(e)).collect();
    let mut result = json!({ "dirs": index.dirs() });
    result["tracks"] = Value::Array(tracks);
    result
}

fn lookup_json(index: &LocalIndex, ids: &[String]) -> Vec<Value> {
    ids.iter()
        .filter_map(|id| index.get(id))
        .map(|entry| entry_to_json(entry))
        .collect()
}

/// 下载入库前先读原索引，避免未打开曲库时只保存新下载的一首歌。
pub async fn upsert_single_file(app: &AppHandle, path: PathBuf) {
    if !saved_dirs(app).iter().any(|d| path.starts_with(d)) || ensure_index(app).await.is_err() {
        return;
    }
    let writer = INDEX_WRITER.lock().await;
    let idx_path = index_file_path(app);
    let _ = tokio::task::spawn_blocking(move || {
        let _writer = writer;
        let Some(index) = current_index() else { return };
        if !index.dirs().iter().any(|d| path.starts_with(d)) {
            return;
        }
        let Some(ext) = audio_extension(&path) else {
            return;
        };
        let Ok(meta) = path.metadata() else { return };
        if !meta.is_file() {
            return;
        }
        let (size, mtime_secs) = file_fingerprint(meta);
        let track = parse_audio_file(&path, path_id(&path), ext, size, mtime_secs);
        match persist_single_upsert(
            &index,
            Arc::new(track),
            &idx_path,
            DEFAULT_COMPACTION_POLICY,
        ) {
            Ok((next, _)) => {
                publish_index(next);
            }
            Err(err) => eprintln!("[local_music] 单曲索引写入失败: {err}"),
        }
    })
    .await;
}

fn scan_and_persist_dirs(
    dirs: Vec<String>,
    previous: Option<&LocalIndex>,
    index_path: &Path,
) -> Result<LocalIndex, String> {
    let incremental = previous.filter(|index| index.dirs() == dirs);
    let mut tracks = HashMap::new();
    let mut seen = HashSet::new();
    let mut upserts = Vec::new();
    for dir in &dirs {
        for entry in WalkDir::new(dir).follow_links(false).max_depth(8) {
            let entry = match entry {
                Ok(entry) => entry,
                Err(err)
                    if err
                        .io_error()
                        .is_some_and(|io| io.kind() == std::io::ErrorKind::NotFound) =>
                {
                    continue
                }
                Err(err) => return Err(format!("扫描本地音乐目录失败: {err}")),
            };
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            let Some(ext) = audio_extension(path) else {
                continue;
            };
            let id = path_id(path);
            if incremental.is_some() {
                if !seen.insert(id.clone()) {
                    continue;
                }
            } else if tracks.contains_key(&id) {
                continue;
            }
            let meta = entry
                .metadata()
                .map_err(|err| format!("读取音频文件信息失败: {err}"))?;
            let (size, mtime_secs) = file_fingerprint(meta);
            let cached = previous
                .and_then(|index| index.get(&id))
                .filter(|track| size > 0 && track.size == size && track.mtime_secs == mtime_secs);
            if let Some(track) = cached {
                if incremental.is_none() {
                    tracks.insert(id, Arc::clone(track));
                }
                continue;
            }
            let track = Arc::new(parse_audio_file(path, id, ext, size, mtime_secs));
            if incremental.is_some() {
                upserts.push(track);
            } else {
                tracks.insert(track.id.clone(), track);
            }
        }
    }
    let (next, _) = if let Some(index) = incremental {
        let deletes = index
            .iter_tracks()
            .filter(|track| !seen.contains(&track.id))
            .map(|track| track.id.clone())
            .collect();
        persist_batch_delta(
            index,
            upserts,
            deletes,
            index_path,
            DEFAULT_COMPACTION_POLICY,
        )?
    } else {
        save_full_snapshot(&LocalIndex::from_full_tracks(dirs, tracks), index_path)?
    };
    Ok(next)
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
        let existing = saved_dirs(&app);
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

// 首次命中磁盘快照即可播放。后台校对只在该快照仍有效时启动。
async fn ensure_index(app: &AppHandle) -> Result<Arc<LocalIndex>, String> {
    if let Some(index) = current_index() {
        return Ok(index);
    }
    let writer = INDEX_WRITER.lock().await;
    if let Some(index) = current_index() {
        return Ok(index);
    }
    let dirs = saved_dirs(app);
    let path = index_file_path(app);
    let (index, refresh) = tokio::task::spawn_blocking(move || {
        let _writer = writer;
        if dirs.is_empty() {
            let empty = LocalIndex::from_full_tracks(dirs, HashMap::new());
            return Ok::<_, String>((publish_index(empty), None));
        }
        if let Some(saved) = load_persisted_index(&path, &dirs) {
            return Ok((publish_index(saved), Some(path)));
        }
        let index = scan_and_persist_dirs(dirs, None, &path)?;
        Ok((publish_index(index), None))
    })
    .await
    .map_err(|e| e.to_string())??;
    if let Some(path) = refresh {
        tokio::spawn(refresh_index(Arc::clone(&index), path));
    }
    Ok(index)
}

async fn refresh_index(previous: Arc<LocalIndex>, path: PathBuf) {
    let writer = INDEX_WRITER.lock().await;
    if !current_index().is_some_and(|idx| Arc::ptr_eq(&idx, &previous)) {
        return;
    }
    let _ = tokio::task::spawn_blocking(move || {
        let _writer = writer;
        match scan_and_persist_dirs(previous.dirs().to_vec(), Some(&previous), &path) {
            Ok(next) => {
                publish_index(next);
            }
            Err(err) => eprintln!("[local_music] 后台刷新失败: {err}"),
        }
    })
    .await;
}

#[tauri::command]
pub async fn scan_local_music(app: AppHandle, dirs: Vec<String>) -> Result<Value, String> {
    let dirs: Vec<_> = dirs
        .into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let writer = INDEX_WRITER.lock().await;
    tokio::task::spawn_blocking(move || {
        let path = index_file_path(&app);
        let previous = current_index().or_else(|| load_persisted_index(&path, &dirs).map(Arc::new));
        let index = scan_and_persist_dirs(dirs, previous.as_deref(), &path)?;
        app.state::<Settings>()
            .set_root("localMusicDirs", json!(index.dirs()));
        let index = publish_index(index);
        drop(writer);
        let library = library_json(&index);
        #[cfg(all(windows, feature = "audio-benchmark"))]
        let library = {
            let mut library = library;
            if let Some(times) = app.try_state::<crate::StartupTimes>() {
                library["startup"] = json!(times.inner());
            }
            library
        };
        Ok(library)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn get_local_music(app: AppHandle) -> Result<Value, String> {
    let index = ensure_index(&app).await?;
    tokio::task::spawn_blocking(move || library_json(&index))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_local_tracks(app: AppHandle, ids: Vec<String>) -> Result<Vec<Value>, String> {
    if ids.len() > 100 {
        return Err("本地曲目每批最多查询 100 首".into());
    }
    let index = ensure_index(&app).await?;
    Ok(lookup_json(&index, &ids))
}

#[cfg(test)]
mod tests {
    use super::{decode_lrc_bytes, parse_replay_gain_db};

    #[test]
    fn sidecar_channels_override_downloaded_lyrics() {
        let dir = std::env::temp_dir().join(format!("ypm-lrc-{:016x}", rand::random::<u64>()));
        std::fs::create_dir(&dir).unwrap();
        let audio = dir.join("A.wav");
        let lrc = dir.join("A.LRC");
        let trans = dir.join("A.tlyric.lrc");
        let roma = dir.join("A.romalrc.lrc");
        let input = serde_json::json!({
            "lrc": "[00:01.00]Hello",
            "tlyric": "[00:01.00]原译",
            "ytlrc": "[00:01.00]旧译"
        });
        std::fs::write(&lrc, crate::lyrics::export(&input, true).unwrap()).unwrap();
        std::fs::write(&trans, "[00:01.00]你好").unwrap();
        std::fs::write(&roma, "[00:01.00]ni hao").unwrap();
        let out = super::lyric_for_file(&audio).unwrap();
        assert_eq!(out["lrc"]["lyric"], "[00:01.00]Hello");
        assert_eq!(out["tlyric"]["lyric"], "[00:01.00]你好");
        assert!(out["ytlrc"].is_null());
        assert_eq!(out["romalrc"]["lyric"], "[00:01.00]ni hao");
        for file in [lrc, trans, roma] {
            std::fs::remove_file(file).unwrap();
        }
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn cold_index_reuses_metadata_and_resolves_only_known_ids_in_order() {
        use std::fs;
        use std::sync::Arc;
        let dir = std::env::temp_dir().join(format!("ypm-index-{:016x}", rand::random::<u64>()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("index.json");
        let dirs = vec![dir.to_string_lossy().into_owned()];
        let first = dir.join("A.wav");
        let second = dir.join("B.wav");
        fs::write(&first, b"a").unwrap();
        fs::write(&second, b"b").unwrap();
        let a = super::path_id(&first);
        let b = super::path_id(&second);
        super::scan_and_persist_dirs(dirs.clone(), None, &path).unwrap();
        assert!(super::load_persisted_index(&path, &[]).is_none());
        let saved = super::load_persisted_index(&path, &dirs).unwrap();
        let result = super::lookup_json(
            &saved,
            &[b.clone(), "local:unknown".into(), a.clone(), b.clone()],
        );
        let names: Vec<_> = result.iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["B", "A", "B"]);
        fs::remove_file(&second).unwrap();
        let fresh = super::scan_and_persist_dirs(dirs.clone(), Some(&saved), &path).unwrap();
        assert!(Arc::ptr_eq(fresh.get(&a).unwrap(), saved.get(&a).unwrap()));
        assert!(!fresh.contains_key(&b));
        fs::remove_file(&first).unwrap();
        super::scan_and_persist_dirs(dirs.clone(), Some(&fresh), &path).unwrap();
        let restored = super::load_persisted_index(&path, &dirs).unwrap();
        assert_eq!(restored.len(), 0);
        fs::remove_file(super::index_store::journal_path_for(&path)).unwrap();
        fs::remove_file(path).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn cover_probes_read_id3_and_flac_headers_without_the_picture_payload() {
        use std::io::{Cursor, Seek};
        let mut header = b"ID3".to_vec();
        header.extend([3, 0, 0, 0, 0, 0, 30]);
        header.extend(b"APIC");
        header.extend([0, 0, 0, 20, 0, 0]);
        let mut id3 = Cursor::new(header);
        assert_eq!(super::probe_id3_cover(&mut id3, 40), Some(true));
        assert_eq!(id3.stream_position().unwrap(), 20);

        let mut flac = vec![0, 0, 0, 34];
        flac.resize(38, 0);
        flac.extend([0x86, 0x00, 0x40, 0x00]);
        let mut flac = Cursor::new(flac);
        assert_eq!(super::probe_flac_cover(&mut flac, 42 + 16384), Some(true));
        assert_eq!(flac.stream_position().unwrap(), 42);
        flac.set_position(0);
        assert_eq!(super::probe_flac_cover(&mut flac, 10), None);
    }

    #[test]
    fn stacked_id3_tags_and_ambiguous_trailers_fall_back_to_lofty() {
        use std::io::Cursor;
        let empty_tag = b"ID3\x03\0\0\0\0\0\0";
        let cover_tag = b"ID3\x03\0\0\0\0\0\x0bAPIC\0\0\0\x01\0\0\0";
        for suffix in [&cover_tag[..], &b"3DI\x04\0\x10\0\0\0\0"[..], &b"ID"[..]] {
            let bytes = [empty_tag.as_slice(), suffix].concat();
            let end = bytes.len() as u64;
            assert_eq!(super::probe_id3_cover(&mut Cursor::new(bytes), end), None);
        }
        let bytes = [empty_tag.as_slice(), &b"\xff\xfb\x90"[..]].concat();
        assert_eq!(
            super::probe_id3_cover(&mut Cursor::new(bytes), 13),
            Some(false)
        );
    }

    #[test]
    fn malformed_cover_containers_fall_back_to_lofty() {
        use std::io::Cursor;
        for bytes in [b"\0\0\0\x08free\x01".as_slice(), b"\0\0\0\x01moov\0\0\0\0"] {
            assert_eq!(
                super::probe_mp4_cover(&mut Cursor::new(bytes), bytes.len() as u64),
                None
            );
        }
        let mut flac = vec![0, 0, 0, 34];
        flac.resize(38, 0);
        flac.extend([0x86, 0, 0, 1, 0]);
        let end = flac.len() as u64;
        assert_eq!(super::probe_flac_cover(&mut Cursor::new(flac), end), None);
        let wav = b"RIFF\x0d\0\0\0WAVEdata\x01\0\0\0\0";
        assert_eq!(
            super::probe_wav_cover(&mut Cursor::new(wav), wav.len() as u64),
            None
        );
    }

    #[test]
    fn oversized_local_covers_are_served_as_smaller_jpegs() {
        use std::io::Cursor;
        let mut png = Cursor::new(Vec::new());
        let cover = image::DynamicImage::new_rgb8(800, 600);
        cover.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let (data, mime) = super::local_cover_bytes(&png.into_inner(), "image/png").unwrap();
        assert_eq!(mime, "image/jpeg");
        let decoded = image::load_from_memory(&data).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (512, 384));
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

    fn make_test_track(root: &std::path::Path, idx: usize, title: &str) -> super::LocalTrackEntry {
        let path = root.join(format!("track_{idx:05}.mp3"));
        super::LocalTrackEntry {
            id: format!("local:test-{idx:05}"),
            path,
            title: title.to_string(),
            artist: format!("Artist {idx}"),
            album: format!("Album {}", idx % 50),
            duration_ms: 180_000 + idx as u64,
            bitrate: 320,
            ext: "mp3".to_string(),
            has_cover: idx % 2 == 0,
            size: 4_000_000 + idx as u64,
            mtime_secs: 1_700_000_000 + idx as u64,
            replay_gain_track_db: Some(-3.5),
            replay_gain_album_db: None,
        }
    }

    fn temp_index_dir(tag: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("ypm-idx-{tag}-{:016x}", rand::random::<u64>()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn incremental_index_large_library_single_upsert_avoids_full_rewrite_and_copy() {
        use super::index_store::{
            journal_path_for, load_persisted_index, persist_single_upsert, save_full_snapshot,
            LocalIndex, DEFAULT_COMPACTION_POLICY,
        };
        use std::collections::HashMap;
        use std::sync::Arc;

        let dir = temp_index_dir("large-single");
        let index_path = dir.join("local-music-index.json");
        let dirs = vec![dir.to_string_lossy().to_string()];

        let total = 20_000usize;
        let mut map = HashMap::with_capacity(total);
        for number in 0..total {
            let track = make_test_track(&dir, number, &format!("Song {number}"));
            map.insert(track.id.clone(), Arc::new(track));
        }
        let (base_index, snap_stats) = save_full_snapshot(
            &LocalIndex::from_full_tracks(dirs.clone(), map),
            &index_path,
        )
        .unwrap();
        let snapshot = std::fs::read(&index_path).unwrap();
        let snapshot_bytes = snapshot.len() as u64;
        assert!(snap_stats.rewrote_snapshot);
        assert!(snapshot_bytes > 200_000);

        let base_ptr = base_index.base_arc_ptr();
        let added = Arc::new(make_test_track(&dir, total, "Newly Downloaded"));
        let (next_index, stats) = persist_single_upsert(
            &base_index,
            Arc::clone(&added),
            &index_path,
            DEFAULT_COMPACTION_POLICY,
        )
        .unwrap();

        assert_eq!(
            next_index.base_arc_ptr(),
            base_ptr,
            "不应拷贝全量 base 哈希表"
        );
        assert!(stats.reused_base_map);
        assert!(!stats.rewrote_snapshot);
        assert!(stats.appended_journal);
        let journal = journal_path_for(&index_path);
        let added_bytes = std::fs::metadata(&journal).unwrap().len();
        assert_eq!(added_bytes, stats.bytes_written);
        assert_eq!(stats.write_calls, 1);
        assert!(
            stats.bytes_written < 2048 && stats.bytes_written * 100 < snapshot_bytes,
            "单曲追加写入字节过大: written={}, snapshot={}",
            stats.bytes_written,
            snapshot_bytes
        );
        let updated = Arc::new(make_test_track(&dir, 42, "Updated Song"));
        let (changed, update) = persist_single_upsert(
            &next_index,
            Arc::clone(&updated),
            &index_path,
            DEFAULT_COMPACTION_POLICY,
        )
        .unwrap();
        let final_bytes = std::fs::metadata(&journal).unwrap().len();
        let update_bytes = final_bytes - added_bytes;
        assert_eq!(update_bytes, update.bytes_written);
        assert!(update_bytes < 2048);
        assert_eq!(update.write_calls, 1);
        assert_eq!(changed.base_arc_ptr(), base_ptr);
        assert_eq!(base_index.get(&updated.id).unwrap().title, "Song 42");
        let (_, repeat) = persist_single_upsert(
            &changed,
            Arc::clone(&updated),
            &index_path,
            DEFAULT_COMPACTION_POLICY,
        )
        .unwrap();
        assert_eq!((repeat.write_calls, repeat.bytes_written), (0, 0));
        assert_eq!(std::fs::metadata(&journal).unwrap().len(), final_bytes);
        assert!(std::fs::read(&index_path).unwrap() == snapshot);
        eprintln!(
            "曲目={total} 快照={snapshot_bytes} 新增={added_bytes} 更新={update_bytes} 重复={} 写入次数={}/{}/{}",
            repeat.bytes_written, stats.write_calls, update.write_calls, repeat.write_calls
        );
        let reloaded = load_persisted_index(&index_path, Some(&dirs)).unwrap();
        assert_eq!(reloaded.index.len(), total + 1);
        assert_eq!(
            reloaded.index.get(&updated.id).unwrap().title,
            updated.title
        );
        assert_eq!(
            super::resolve_local_path_from_dir(&dir, &added.id).as_ref(),
            Some(&added.path)
        );
        assert_eq!(
            reloaded.index.get(&added.id).map(|t| t.title.as_str()),
            Some("Newly Downloaded")
        );
        assert_eq!(
            super::resolve_local_entry_from_dir(&dir, &added.id)
                .map(|t| t.title.clone())
                .as_deref(),
            Some("Newly Downloaded")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scan_batch_survives_failed_append_and_bad_checksum() {
        use super::index_store::journal_path_for;
        use super::{load_persisted_index, path_id, scan_and_persist_dirs};
        use std::fs;

        let dir = temp_index_dir("scan-batch");
        let dirs = vec![dir.to_string_lossy().into_owned()];
        let path = dir.join("local-music-index.json");
        let journal = journal_path_for(&path);
        let first = dir.join("first.wav");
        let second = dir.join("second.wav");
        let third = dir.join("third.wav");
        fs::write(&first, b"first").unwrap();
        let base = scan_and_persist_dirs(dirs.clone(), None, &path).unwrap();
        scan_and_persist_dirs(dirs.clone(), Some(&base), &path).unwrap();
        assert!(!journal.exists());
        fs::remove_file(&first).unwrap();
        fs::write(&second, b"second").unwrap();
        fs::create_dir(&journal).unwrap();
        assert!(scan_and_persist_dirs(dirs.clone(), Some(&base), &path).is_err());
        fs::remove_dir(&journal).unwrap();
        let saved = load_persisted_index(&path, &dirs).unwrap();
        assert!(saved.contains_key(&path_id(&first)));
        assert!(!saved.contains_key(&path_id(&second)));

        let next = scan_and_persist_dirs(dirs.clone(), Some(&saved), &path).unwrap();
        let prefix = fs::read(&journal).unwrap();
        fs::remove_file(&second).unwrap();
        fs::write(&third, b"third").unwrap();
        scan_and_persist_dirs(dirs.clone(), Some(&next), &path).unwrap();
        let mut bytes = fs::read(&journal).unwrap();
        let title = bytes[prefix.len()..]
            .windows(5)
            .position(|part| part == b"third")
            .unwrap();
        bytes[prefix.len() + title] = b'T';
        fs::write(&journal, bytes).unwrap();
        let recovered = load_persisted_index(&path, &dirs).unwrap();
        assert_eq!(fs::read(&journal).unwrap(), prefix);
        assert!(!recovered.contains_key(&path_id(&first)));
        assert!(recovered.contains_key(&path_id(&second)));
        assert!(!recovered.contains_key(&path_id(&third)));
        scan_and_persist_dirs(dirs.clone(), Some(&recovered), &path).unwrap();
        let latest = load_persisted_index(&path, &dirs).unwrap();
        assert_eq!(latest.len(), 1);
        assert!(latest.contains_key(&path_id(&third)));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn incremental_index_legacy_v2_compatibility_and_bounded_compaction() {
        use super::index_store::{
            journal_path_for, load_persisted_index, persist_single_upsert, CompactionPolicy,
            INDEX_VERSION,
        };
        use std::sync::Arc;

        let dir = temp_index_dir("legacy-v2");
        let index_path = dir.join("local-music-index.json");
        let dirs = vec![dir.to_string_lossy().to_string()];

        let t0 = make_test_track(&dir, 0, "Legacy Zero");
        let legacy_json = serde_json::json!({
            "version": INDEX_VERSION,
            "dirs": dirs,
            "tracks": [t0],
        });
        std::fs::write(&index_path, serde_json::to_vec(&legacy_json).unwrap()).unwrap();

        let loaded = load_persisted_index(&index_path, Some(&dirs)).unwrap();
        assert_eq!(loaded.index.meta().base_generation, 0);
        assert_eq!(loaded.index.len(), 1);

        let policy = CompactionPolicy {
            max_journal_ops: 2,
            max_journal_bytes: 64 * 1024,
            max_delta_entries: 4,
        };
        let t1 = Arc::new(make_test_track(&dir, 1, "Added One"));
        let (idx1, st1) = persist_single_upsert(&loaded.index, t1, &index_path, policy).unwrap();
        assert!(st1.appended_journal && !st1.rewrote_snapshot);

        let t2 = Arc::new(make_test_track(&dir, 2, "Added Two"));
        let (idx2, st2) = persist_single_upsert(&idx1, t2, &index_path, policy).unwrap();
        assert!(st2.appended_journal && !st2.rewrote_snapshot);

        let t3 = Arc::new(make_test_track(&dir, 3, "Triggers Compaction"));
        let (idx3, st3) = persist_single_upsert(&idx2, t3, &index_path, policy).unwrap();
        assert!(st3.rewrote_snapshot && st3.compacted);
        assert_eq!(idx3.delta_len(), 0);
        assert!(idx3.meta().base_generation != 0);
        assert!(!journal_path_for(&index_path).exists());

        let reloaded = load_persisted_index(&index_path, Some(&dirs)).unwrap();
        assert_eq!(reloaded.index.len(), 4);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn incremental_index_corrupt_tail_stale_journal_and_batch_fault_recovery() {
        use super::index_store::{
            journal_path_for, load_persisted_index, persist_batch_delta, persist_single_upsert,
            persist_single_upsert_with_fault, repair_journal_tail, save_full_snapshot,
            CompactionPolicy, FaultInjection, LocalIndex, DEFAULT_COMPACTION_POLICY,
        };
        use std::collections::HashMap;
        use std::sync::Arc;

        let dir = temp_index_dir("faults");
        let index_path = dir.join("local-music-index.json");
        let dirs = vec![dir.to_string_lossy().to_string()];

        let t0 = Arc::new(make_test_track(&dir, 0, "Base Track"));
        let mut map = HashMap::new();
        map.insert(t0.id.clone(), Arc::clone(&t0));
        let (idx0, _) = save_full_snapshot(
            &LocalIndex::from_full_tracks(dirs.clone(), map),
            &index_path,
        )
        .unwrap();

        let t1 = Arc::new(make_test_track(&dir, 1, "Committed One"));
        let (idx1, _) = persist_single_upsert(
            &idx0,
            Arc::clone(&t1),
            &index_path,
            DEFAULT_COMPACTION_POLICY,
        )
        .unwrap();

        let t2 = Arc::new(make_test_track(&dir, 2, "Crashed Partial"));
        let journal = journal_path_for(&index_path);
        let prefix = std::fs::read(&journal).unwrap();
        for skip_rollback in [false, true] {
            let err = super::index_store::persist_batch_delta_impl(
                &idx1,
                vec![Arc::clone(&t2)],
                vec![t0.id.clone()],
                &index_path,
                DEFAULT_COMPACTION_POLICY,
                FaultInjection::FailJournalAfterBytes {
                    prefix_bytes: 100,
                    skip_rollback,
                },
            );
            assert!(err.is_err());
            if !skip_rollback {
                assert_eq!(std::fs::read(&journal).unwrap(), prefix);
            }
        }

        let loaded = load_persisted_index(&index_path, Some(&dirs)).unwrap();
        assert!(loaded.recovered_corrupt_tail);
        assert_eq!(loaded.index.len(), 2);
        assert!(loaded.index.contains_key(&t0.id));
        assert!(loaded.index.contains_key(&t1.id));
        assert!(!loaded.index.contains_key(&t2.id));
        assert!(super::resolve_local_entry_from_dir(&dir, &t0.id).is_some());
        assert_eq!(std::fs::read(&journal).unwrap().len(), prefix.len() + 100);

        let repaired = repair_journal_tail(&loaded.index, &index_path).unwrap();
        assert!(!repaired.meta().journal_needs_truncate);

        assert_eq!(std::fs::read(&journal).unwrap(), prefix);
        let t3 = Arc::new(make_test_track(&dir, 3, "Batch Added"));
        let (idx_batch, st_batch) = persist_batch_delta(
            &repaired,
            vec![Arc::clone(&t3)],
            vec![t0.id.clone()],
            &index_path,
            DEFAULT_COMPACTION_POLICY,
        )
        .unwrap();
        assert!(st_batch.appended_journal && !st_batch.rewrote_snapshot);
        assert_eq!(idx_batch.len(), 2);
        assert!(!idx_batch.contains_key(&t0.id));
        assert!(idx_batch.contains_key(&t3.id));

        let restarted = load_persisted_index(&index_path, Some(&dirs)).unwrap();
        assert!(!restarted.index.contains_key(&t0.id));
        assert!(restarted.index.contains_key(&t3.id));
        assert!(super::resolve_local_entry_from_dir(&dir, &t0.id).is_none());
        let compact_policy = CompactionPolicy {
            max_journal_ops: 1,
            max_journal_bytes: 64 * 1024,
            max_delta_entries: 1,
        };
        let t4 = Arc::new(make_test_track(&dir, 4, "After Compaction"));
        assert!(persist_single_upsert_with_fault(
            &idx_batch,
            Arc::clone(&t4),
            &index_path,
            compact_policy,
            FaultInjection::FailSnapshotWrite,
        )
        .is_err());
        let previous = load_persisted_index(&index_path, Some(&dirs)).unwrap();
        assert_eq!(previous.index.len(), idx_batch.len());
        assert!(!previous.index.contains_key(&t4.id));
        let (idx_compacted, st_compacted) = persist_single_upsert_with_fault(
            &idx_batch,
            Arc::clone(&t4),
            &index_path,
            compact_policy,
            FaultInjection::FailJournalRemoveAfterCompaction,
        )
        .unwrap();
        assert!(st_compacted.rewrote_snapshot);
        assert!(journal_path_for(&index_path).exists());

        let after_restart = load_persisted_index(&index_path, Some(&dirs)).unwrap();
        assert!(after_restart.ignored_stale_journal);
        assert_eq!(after_restart.index.len(), idx_compacted.len());
        assert!(after_restart.index.contains_key(&t4.id));
        assert!(!after_restart.index.contains_key(&t0.id));

        // 用同名目录模拟旧日志暂不可删除，失败后仍可从已提交的快照重试。
        let journal = journal_path_for(&index_path);
        std::fs::remove_file(&journal).unwrap();
        std::fs::create_dir(&journal).unwrap();
        assert!(repair_journal_tail(&idx_compacted, &index_path).is_err());
        std::fs::remove_dir(&journal).unwrap();
        let clean = repair_journal_tail(&idx_compacted, &index_path).unwrap();
        assert!(!clean.meta().journal_needs_truncate);
        assert!(clean.contains_key(&t4.id));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
