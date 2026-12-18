use super::coordinator::*;
use super::*;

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
    trimmed = trimmed
        .chars()
        .take(100)
        .collect::<String>()
        .trim_end_matches(['.', ' '])
        .to_string();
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

    let effective_folder_mode =
        if matches!(task.folder_mode.as_str(), "list" | "artist_album" | "flat") {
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
pub(crate) fn ensure_safe_target_dir(root: &Path, rel_parts: &[String]) -> Result<PathBuf, String> {
    fs::create_dir_all(root).map_err(|e| format!("创建下载根目录失败: {e}"))?;
    let canon_root = fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let mut cur = canon_root.clone();
    for part in rel_parts {
        let safe = sanitize_path_segment(part, "列表");
        let p = Path::new(&safe);
        if p.components().any(|c| !matches!(c, Component::Normal(_))) {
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
        if (c0 == b'{' || c0 == b'[') && matches!(c1, b'"' | b'{' | b'[' | b'}' | b']') {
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

pub(crate) async fn fetch_track_lyric(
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
    if let Ok(response) = client.lyric_new(&q).await {
        if let Some(text) = crate::lyrics::export(&response.body, merge_trans) {
            return Some(text);
        }
    }
    crate::lyrics::export(&client.lyric(&q).await.ok()?.body, merge_trans)
}

// =========================================================================
// 封面拉取标准化 + lofty 0.22 标签写入（ID3v2 / FLAC / M4A / Ogg）
// =========================================================================

type CoverArt = Arc<(Vec<u8>, MimeType)>;
type CoverCacheEntry = Arc<tokio::sync::Mutex<Option<CoverArt>>>;
type CoverCache = VecDeque<(String, CoverCacheEntry)>;
static COVER_CACHE: Mutex<CoverCache> = Mutex::new(VecDeque::new());

pub(crate) async fn fetch_cover_image(cover_url: &str, proxy: Option<&str>) -> Option<CoverArt> {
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

pub(crate) fn normalize_cover_bytes(raw: Vec<u8>) -> Option<(Vec<u8>, MimeType)> {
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
pub(crate) async fn read_file_prefix(path: &Path, max_bytes: usize) -> Vec<u8> {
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
pub(crate) fn ensure_flac_writable_metadata_layout(path: &Path) -> Result<(), String> {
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
