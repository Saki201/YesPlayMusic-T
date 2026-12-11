//! 本地音乐扫描（lofty 解析元数据与内嵌封面）
//!
//! 扫描到的本地曲目缓存在白名单哈希表内，由 server.rs 通过 `/local/audio?id=...`
//! 与 `/local/cover?id=...` 同源提供（支持 HTTP Range 拖动），杜绝任意路径穿越。

use std::collections::HashMap;
use std::fs;
use std::io::{BufReader, Cursor, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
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

use crate::settings::{self, Settings};

const AUDIO_EXTS: &[&str] = &["mp3", "flac", "wav", "m4a", "aac", "ogg", "opus"];
const MAX_LOCAL_LRC_BYTES: u64 = 2 * 1024 * 1024;
const INDEX_VERSION: u32 = 2;
const MAX_COVER_BYTES: u64 = 10 * 1024 * 1024;
const COVER_SIDE: u32 = 512;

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

const COVER_CACHE_MAX: usize = 32;
static COVER_CACHE: LazyLock<Mutex<Vec<(String, Vec<u8>, String)>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));

pub fn get_entry(id: &str) -> Option<LocalTrackEntry> {
    LOCAL_TRACKS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(id)
        .cloned()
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
    let path = {
        let guard = LOCAL_TRACKS.lock().unwrap_or_else(|e| e.into_inner());
        let entry = guard.get(id)?;
        if !entry.has_cover {
            return None;
        }
        entry.path.clone()
    };
    let tagged = Probe::open(&path)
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

    if let Ok(tagged) = Probe::open(&path).and_then(|p| {
        p.options(
            ParseOptions::new()
                .read_properties(false)
                .read_cover_art(false),
        )
        .read()
    }) {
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

/// 只读封面容器头。非标准标签或无法判定的容器由 Lofty 按原有规则读取。
fn probe_cover(path: &Path, size: u64, kind: FileType) -> Option<bool> {
    let mut file = BufReader::new(fs::File::open(path).ok()?);
    match kind {
        FileType::Flac => {
            let mut signature = [0; 4];
            file.read_exact(&mut signature).ok()?;
            if &signature != b"fLaC" {
                return None;
            }
            probe_flac_cover(&mut file, size)
        }
        FileType::Mpeg | FileType::Aac => probe_id3_cover(&mut file, size),
        FileType::Mp4 => probe_mp4_cover(&mut file, size),
        FileType::Wav => probe_wav_cover(&mut file, size),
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

    let mut cover_hint = None;
    if let Ok(tagged) = Probe::open(path).and_then(|probe| {
        cover_hint = probe
            .file_type()
            .and_then(|kind| probe_cover(path, size, kind));
        probe
            .options(ParseOptions::new().read_cover_art(cover_hint.is_none()))
            .read()
    }) {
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
        let _ = crate::settings::atomic_write_bytes(index_path, text.as_bytes());
    }
}

/// 供下载完成后增量入库单个新音频文件（无需全盘重扫，并真正生效）
pub async fn upsert_single_file(app: &AppHandle, path: PathBuf) {
    let dirs = saved_dirs(app);
    if dirs.is_empty() || !path.is_file() {
        return;
    }
    let in_configured_dir = dirs.iter().any(|d| path.starts_with(Path::new(d)));
    if !in_configured_dir {
        return;
    }
    let idx_path = index_file_path(app);
    let _ = tokio::task::spawn_blocking(move || {
        let (size, mtime_secs) = file_fingerprint(&path);
        let Some(track) = parse_audio_file(&path, size, mtime_secs) else {
            return;
        };
        let list = {
            let mut guard = LOCAL_TRACKS.lock().unwrap_or_else(|e| e.into_inner());
            guard.insert(track.id.clone(), track);
            let mut items: Vec<LocalTrackEntry> = guard.values().cloned().collect();
            items.sort_by_cached_key(|entry| entry.title.to_lowercase());
            items
        };
        save_persisted_index(&idx_path, &dirs, &list);
    })
    .await;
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
    list.sort_by_cached_key(|entry| entry.title.to_lowercase());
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
    let cached_empty = LOCAL_TRACKS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_empty();
    let entries = if cached_empty && !dirs.is_empty() {
        let dirs_clone = dirs.clone();
        let idx_path = index_file_path(&app);
        let (entries, bg_refresh) = tokio::task::spawn_blocking(move || {
            // 启动优先加载持久化索引（毫秒级瞬开），随后在阻塞池外再触发增量校对避免嵌套 spawn_blocking
            if let Some(persisted) = load_persisted_index(&idx_path) {
                if persisted.dirs == dirs_clone && !persisted.tracks.is_empty() {
                    let mut map = HashMap::with_capacity(persisted.tracks.len());
                    let mut by_path = HashMap::with_capacity(persisted.tracks.len());
                    for t in &persisted.tracks {
                        map.insert(t.id.clone(), t.clone());
                        by_path.insert(t.path.clone(), t.clone());
                    }
                    *LOCAL_TRACKS.lock().unwrap_or_else(|e| e.into_inner()) = map;
                    return (persisted.tracks, Some((dirs_clone, idx_path, by_path)));
                }
            }
            let empty_cache = HashMap::new();
            let scanned = scan_dirs_incremental(&dirs_clone, &empty_cache);
            save_persisted_index(&idx_path, &dirs_clone, &scanned);
            (scanned, None)
        })
        .await
        .map_err(|e| e.to_string())?;

        if let Some((bg_dirs, bg_idx_path, by_path)) = bg_refresh {
            tokio::task::spawn_blocking(move || {
                let refreshed = scan_dirs_incremental(&bg_dirs, &by_path);
                save_persisted_index(&bg_idx_path, &bg_dirs, &refreshed);
            });
        }
        entries
    } else {
        let mut list: Vec<LocalTrackEntry> = LOCAL_TRACKS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .cloned()
            .collect();
        list.sort_by_cached_key(|entry| entry.title.to_lowercase());
        list
    };
    let tracks: Vec<Value> = entries.iter().map(entry_to_json).collect();
    Ok(json!({ "dirs": dirs, "tracks": tracks }))
}

#[cfg(test)]
mod tests {
    use super::{decode_lrc_bytes, parse_replay_gain_db};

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
        assert_eq!(super::probe_id3_cover(&mut Cursor::new(bytes), 13), Some(false));
    }

    #[test]
    fn malformed_cover_containers_fall_back_to_lofty() {
        use std::io::Cursor;
        for bytes in [b"\0\0\0\x08free\x01".as_slice(), b"\0\0\0\x01moov\0\0\0\0"] {
            assert_eq!(super::probe_mp4_cover(&mut Cursor::new(bytes), bytes.len() as u64), None);
        }
        let mut flac = vec![0, 0, 0, 34];
        flac.resize(38, 0);
        flac.extend([0x86, 0, 0, 1, 0]);
        let end = flac.len() as u64;
        assert_eq!(super::probe_flac_cover(&mut Cursor::new(flac), end), None);
        let wav = b"RIFF\x0d\0\0\0WAVEdata\x01\0\0\0\0";
        assert_eq!(super::probe_wav_cover(&mut Cursor::new(wav), wav.len() as u64), None);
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
}
