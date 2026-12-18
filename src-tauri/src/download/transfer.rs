use super::coordinator::*;
use super::events::*;
use super::metadata::*;
use super::persistence::*;
use super::*;

#[derive(Debug)]
pub(crate) enum ExactPublishErr {
    AlreadyExists,
    Fatal(String),
}

#[cfg(windows)]
pub(crate) fn rename_without_overwrite(source: &Path, dest: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::{MoveFileExW, MOVE_FILE_FLAGS};

    let wide = |path: &Path| {
        path.as_os_str()
            .encode_wide()
            .chain([0])
            .collect::<Vec<_>>()
    };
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
pub(crate) fn rename_without_overwrite(source: &Path, dest: &Path) -> io::Result<()> {
    use rustix::fs::{renameat_with, RenameFlags, CWD};
    renameat_with(CWD, source, CWD, dest, RenameFlags::NOREPLACE).map_err(Into::into)
}

#[cfg(not(any(
    windows,
    target_os = "linux",
    target_os = "android",
    target_vendor = "apple"
)))]
pub(crate) fn rename_without_overwrite(_source: &Path, _dest: &Path) -> io::Result<()> {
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
fn windows_identity(
    info: &windows::Win32::Storage::FileSystem::BY_HANDLE_FILE_INFORMATION,
) -> String {
    let vol = info.dwVolumeSerialNumber;
    let idx = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
    format!("win:{vol:08x}:{idx:016x}")
}

#[cfg(windows)]
fn path_file_info(
    path: &Path,
) -> io::Result<windows::Win32::Storage::FileSystem::BY_HANDLE_FILE_INFORMATION> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    };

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

pub(crate) fn file_identity(path: &Path) -> Option<String> {
    #[cfg(windows)]
    {
        path_file_info(path)
            .ok()
            .map(|info| windows_identity(&info))
    }
    #[cfg(unix)]
    {
        fs::symlink_metadata(path)
            .ok()
            .map(|meta| unix_identity(&meta))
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
pub(crate) enum TempKind {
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

pub(crate) fn file_md5_stream(file: &mut fs::File) -> io::Result<String> {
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

pub(crate) fn is_owned_publish_temp_name(path: &Path) -> bool {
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
pub(super) fn stage_publish_file(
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
    let id = windows_file_info(&file)
        .ok()
        .map(|info| windows_identity(&info));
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
        let wide = temp
            .path
            .as_os_str()
            .encode_wide()
            .chain([0])
            .collect::<Vec<_>>();
        if file_identity(&temp.path).as_deref() != Some(&temp.id) {
            return Err("发布暂存文件已被替换".to_string());
        }
        unsafe { SetFileAttributesW(PCWSTR(wide.as_ptr()), FILE_ATTRIBUTE_NORMAL) }
            .map_err(|err| format!("更新发布暂存文件属性失败: {err}"))?;
    }
    file.sync_all()
        .map_err(|err| format!("刷盘发布暂存文件失败: {err}"))?;
    drop(file);
    if let (Ok(meta), Ok(md5)) = (fs::symlink_metadata(&temp.path), file_md5_path(&temp.path)) {
        temp.len = Some(meta.len());
        temp.md5 = md5;
    }
    Ok(temp)
}

/// 返回是否通过重命名消耗了暂存路径。
pub(crate) fn publish_file(source: &Path, dest: &Path, expected_id: &str) -> io::Result<bool> {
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
pub(super) fn publish_exact_dest_pair_atomic(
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
        if let Some(temp) = lrc_temp
            .as_deref_mut()
            .filter(|_| err.kind() == ErrorKind::AlreadyExists)
        {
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
                return Err(ExactPublishErr::Fatal(
                    "音频同名冲突后无法恢复歌词暂存".to_string(),
                ));
            }
        }
        return Err(classify(err, "音频"));
    }
    Ok(())
}

pub(crate) fn publish_destinations<'a>(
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

struct ResolvedDownloadSource {
    url: String,
    headers: Vec<(String, String)>,
    actual_quality: String,
    source_label: String,
    hint_ext: String,
}

pub(crate) fn is_trial_song_item(info: &Value) -> bool {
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

pub(crate) fn quality_downgrade_levels(requested: &str) -> &'static [&'static str] {
    match requested.trim().to_ascii_lowercase().as_str() {
        "auto" | "hires" => &["hires", "lossless", "exhigh", "higher", "standard"],
        "lossless" => &["lossless", "exhigh", "higher", "standard"],
        "exhigh" => &["exhigh", "higher", "standard"],
        "higher" => &["higher", "standard"],
        "standard" => &["standard"],
        _ => &["lossless", "exhigh", "higher", "standard"],
    }
}

pub(crate) fn level_display_label(level: &str, br: u64, ext: &str) -> String {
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
    let body = crate::playback::official_url(track_id, level, cookie, proxy, None, None)
        .await
        .ok()?;
    let info = body.pointer("/data/0")?;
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
            let cookie = crate::playback::current_cookie(app);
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

pub(crate) async fn run_download_task(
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
        mark_queue_dirty();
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

// 文件实际长度才是断点，持久化的进度可能早于最后一次写盘。
pub(super) async fn resume_offset(task: &DownloadTask, url: &str) -> Option<u64> {
    if task.resume_part_file.is_empty()
        || task.resume_url != url
        || task.resume_final_url.is_empty()
        || !is_strong_etag(&task.resume_etag)
        || task.resume_total_bytes > MAX_AUDIO_DOWNLOAD_BYTES
    {
        return None;
    }
    let meta = tokio::fs::metadata(&task.resume_part_file).await.ok()?;
    (meta.is_file() && meta.len() > 0 && meta.len() < task.resume_total_bytes).then_some(meta.len())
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
    let initial_offset = resume_offset(task_snapshot, &resolved.url)
        .await
        .unwrap_or(0);
    let part_path = if initial_offset > 0 {
        PathBuf::from(&task_snapshot.resume_part_file)
    } else {
        if !task_snapshot.resume_part_file.is_empty() && task_snapshot.resume_url != resolved.url {
            let _ = tokio::fs::remove_file(&task_snapshot.resume_part_file).await;
        }
        stage_root.join(format!(".ypm-dl-{stage_key}-g{run_gen}-s{stage_idx}.part"))
    };

    let max_attempts = if initial_offset > 0 { 2 } else { 1 };
    let mut last_attempt_err = String::new();

    for attempt in 0..max_attempts {
        let attempt_range = attempt == 0 && initial_offset > 0;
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
                    let etag_ok =
                        is_strong_etag(&resp_etag) && resp_etag == task_snapshot.resume_etag;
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
                if let Some(task) = coord
                    .tasks
                    .iter_mut()
                    .find(|task| task.id == task_id && task.run_gen == run_gen)
                {
                    task.total_bytes = total_bytes;
                    task.downloaded_bytes = downloaded;
                    task.resume_final_url = final_url_str.clone();
                    task.resume_etag = persist_etag;
                    task.resume_total_bytes = total_bytes;
                }
            }
            // 记录强 ETag 与可续传路径。字节级进度只更新内存。
            mark_queue_dirty();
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
                last_attempt_err =
                    format!("音频流未完整接收（本段已收 {received_this_resp} / 声明 {exp} 字节）");
                if resumed {
                    let _ = tokio::fs::remove_file(&part_path).await;
                    continue;
                }
                return Err(CandidateDownloadErr::TryNext(last_attempt_err));
            }
        }

        if total_bytes > 0 && downloaded != total_bytes {
            last_attempt_err =
                format!("音频流未完整接收（已接收 {downloaded} / 共 {total_bytes} 字节）");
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

    Err(CandidateDownloadErr::TryNext(
        if last_attempt_err.is_empty() {
            "音频流下载失败".to_string()
        } else {
            last_attempt_err
        },
    ))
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
    if has_login_cookie(&crate::playback::current_cookie(app)) {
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
    let lyric_cookie = crate::playback::current_cookie(app);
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

pub(crate) struct PendingPublication {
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

pub(crate) fn publish_task_blocking(
    app: &AppHandle,
    task_id: &str,
    run_gen: u64,
    publication: PendingPublication,
) -> Result<DownloadTask, String> {
    let target = ensure_safe_target_dir(&publication.root, &publication.rel_parts)?;
    let root =
        fs::canonicalize(&publication.root).map_err(|err| format!("检查发布根目录失败: {err}"))?;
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
            Some(stage_publish_file(
                &target,
                TempKind::Audio,
                |file| io::copy(&mut fs::File::open(&publication.source)?, file).map(|_| ()),
                |temp| {
                    snapshot[index].pending_publish_audio_temp = Some(temp.clone());
                    persist_wal(&snapshot)
                },
            )?)
        };
        let mut lrc_temp = publication
            .lrc
            .as_deref()
            .map(|text| {
                stage_publish_file(
                    &target,
                    TempKind::Lrc,
                    |file| file.write_all(text.as_bytes()),
                    |temp| {
                        snapshot[index].pending_publish_lrc_temp = Some(temp.clone());
                        persist_wal(&snapshot)
                    },
                )
            })
            .transpose()?;

        let audio_source = audio_temp
            .as_ref()
            .map_or(publication.source.as_path(), |temp| &temp.path);
        let measure = |path: &Path, temp: Option<&PublishTemp>| {
            let meta =
                fs::symlink_metadata(path).map_err(|err| format!("读取待发布文件失败: {err}"))?;
            let id = file_identity(path)
                .filter(|id| meta.is_file() && temp.is_none_or(|temp| &temp.id == id))
                .ok_or_else(|| "无法验证待发布文件的身份".to_string())?;
            // 复用 stage_publish_file 已算出的 MD5，消除跨卷大文件第二次全量读盘哈希
            let md5 = match temp {
                Some(t) if !t.md5.is_empty() && t.len == Some(meta.len()) => t.md5.clone(),
                _ => file_md5_path(path).map_err(|err| format!("计算待发布文件摘要失败: {err}"))?,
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
            for (audio, lrc) in publish_destinations(
                &target,
                &publication.stem,
                &publication.ext,
                lrc_temp.is_some(),
            ) {
                if fs::symlink_metadata(&audio).is_ok()
                    || lrc
                        .as_ref()
                        .is_some_and(|path| fs::symlink_metadata(path).is_ok())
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
                task.pending_publish_lrc = lrc
                    .as_ref()
                    .map(|path| path.to_string_lossy().into_owned())
                    .unwrap_or_default();
                task.pending_publish_lrc_len = lrc_len;
                task.pending_publish_lrc_id.clone_from(&lrc_id);
                task.pending_publish_lrc_md5.clone_from(&lrc_md5);
                persist_wal(&snapshot)?;

                match publish_exact_dest_pair_atomic(
                    audio_source,
                    lrc_temp.as_mut(),
                    &snapshot[index],
                    &root,
                ) {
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
            task.android_publish_name = audio
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            task.android_publish_token = generate_publish_token();
        }
        #[cfg(not(target_os = "android"))]
        {
            task.status = "completed".to_string();
            task.percent = 100.0;
            task.finished_at = now_secs();
            task.raw_track = Value::Null;
        }
        persist_queue_snapshot(app, &snapshot)
            .map_err(|err| format!("保存下载队列状态失败: {err}"))?;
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
pub(crate) fn android_publish_payload(task: &DownloadTask) -> Value {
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
pub(crate) fn recover_pending_file(
    path: &Path,
    root: Option<&Path>,
    expected_len: u64,
    expected_id: &str,
    expected_md5: &str,
) -> bool {
    recover_publish_file(
        path,
        root,
        Some(expected_len),
        expected_id,
        expected_md5,
        false,
    )
}

pub(super) fn recover_publish_temp(temp: &PublishTemp, root: Option<&Path>) -> bool {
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
pub(crate) fn remove_publish_file(
    path: &Path,
    root: &Path,
    len: Option<u64>,
    id: &str,
    md5: &str,
    allow_pre_create_empty: bool,
) -> io::Result<()> {
    use std::ffi::OsString;
    use std::os::windows::{ffi::OsStringExt, fs::OpenOptionsExt, io::AsRawHandle};
    use windows::Win32::{
        Foundation::{BOOLEAN, HANDLE},
        Storage::FileSystem::{
            FileDispositionInfo, GetFinalPathNameByHandleW, SetFileInformationByHandle, DELETE,
            FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_DISPOSITION_INFO,
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_READ, FILE_NAME_NORMALIZED,
            FILE_READ_ATTRIBUTES, FILE_SHARE_READ,
        },
    };

    let can_match_md5 = !md5.is_empty() && len.is_some();
    let pre_info = path_file_info(path)?;
    let pre_size = (u64::from(pre_info.nFileSizeHigh) << 32) | u64::from(pre_info.nFileSizeLow);
    let pre_id_matches = !id.is_empty() && windows_identity(&pre_info) == id;
    let pre_empty_temp =
        allow_pre_create_empty && pre_size == 0 && is_owned_publish_temp_name(path);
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
        let count =
            unsafe { GetFinalPathNameByHandleW(handle, &mut wide, FILE_NAME_NORMALIZED) } as usize;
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
    let disposition = FILE_DISPOSITION_INFO {
        DeleteFile: BOOLEAN(1),
    };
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
pub(crate) fn remove_publish_file(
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

pub(super) fn cleanup_publish_temp(temp: &mut Option<PublishTemp>, root: Option<&Path>) -> bool {
    if temp
        .as_ref()
        .is_none_or(|temp| recover_publish_temp(temp, root))
    {
        *temp = None;
        true
    } else {
        false
    }
}

pub(crate) fn has_publish_wal(task: &DownloadTask) -> bool {
    !task.pending_publish_audio.is_empty()
        || !task.pending_publish_lrc.is_empty()
        || task.pending_publish_audio_temp.is_some()
        || task.pending_publish_lrc_temp.is_some()
}

pub(crate) fn recover_publish_task(task: &mut DownloadTask, current_root: Option<&Path>) -> bool {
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
