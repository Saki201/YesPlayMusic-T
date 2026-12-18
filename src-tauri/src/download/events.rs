use super::coordinator::{
    is_active, load_config, resolve_download_root, CoordinatorState, COORDINATOR, PROGRESS_ACTIVE,
    QUEUE_TRANSACTION,
};
use super::*;

fn is_empty_str(s: &&str) -> bool {
    s.is_empty()
}

fn is_false(b: &bool) -> bool {
    !*b
}

fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

fn is_zero_f32(v: &f32) -> bool {
    *v == 0.0
}

/// 精简后的任务 IPC 视图：省略空字符串、false、0 等默认值字段以显著降低 IPC 序列化字节数，
/// 前端 `downloadClient.js` 在合入快照时补齐默认值，保持完整向后兼容。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DownloadTaskView<'a> {
    pub(crate) id: &'a str,
    pub(crate) track_id: &'a str,
    pub(crate) title: &'a str,
    #[serde(skip_serializing_if = "is_empty_str")]
    pub(crate) artist: &'a str,
    #[serde(skip_serializing_if = "is_empty_str")]
    pub(crate) album: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) track_number: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) year: Option<u32>,
    #[serde(skip_serializing_if = "is_zero_u64")]
    pub(crate) duration_ms: u64,
    #[serde(skip_serializing_if = "is_empty_str")]
    pub(crate) cover_url: &'a str,
    #[serde(skip_serializing_if = "is_empty_str")]
    pub(crate) list_name: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) list_index: Option<u32>,
    #[serde(skip_serializing_if = "is_empty_str")]
    pub(crate) folder_mode: &'a str,
    #[serde(skip_serializing_if = "is_empty_str")]
    pub(crate) requested_quality: &'a str,
    #[serde(skip_serializing_if = "is_empty_str")]
    pub(crate) actual_quality: &'a str,
    #[serde(skip_serializing_if = "is_empty_str")]
    pub(crate) source_label: &'a str,
    pub(crate) status: &'a str,
    #[serde(skip_serializing_if = "is_zero_u64")]
    pub(crate) downloaded_bytes: u64,
    #[serde(skip_serializing_if = "is_zero_u64")]
    pub(crate) total_bytes: u64,
    #[serde(skip_serializing_if = "is_zero_u64")]
    pub(crate) speed_bytes_per_sec: u64,
    #[serde(skip_serializing_if = "is_zero_f32")]
    pub(crate) percent: f32,
    #[serde(skip_serializing_if = "is_empty_str")]
    pub(crate) saved_path: &'a str,
    #[serde(skip_serializing_if = "is_empty_str")]
    pub(crate) relative_dir: &'a str,
    #[serde(skip_serializing_if = "is_empty_str")]
    pub(crate) ext: &'a str,
    #[serde(skip_serializing_if = "is_empty_str")]
    pub(crate) error: &'a str,
    #[serde(skip_serializing_if = "is_false")]
    pub(crate) wrote_cover: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub(crate) wrote_lyric: bool,
    #[serde(skip_serializing_if = "is_false")]
    pub(crate) wrote_lrc_file: bool,
    #[serde(skip_serializing_if = "is_empty_str")]
    pub(crate) android_uri: &'a str,
    #[serde(skip_serializing_if = "is_empty_str")]
    pub(crate) android_publish_state: &'a str,
    #[serde(skip_serializing_if = "is_empty_str")]
    pub(crate) android_publish_mime: &'a str,
    #[serde(skip_serializing_if = "is_empty_str")]
    pub(crate) android_publish_name: &'a str,
    #[serde(skip_serializing_if = "is_empty_str")]
    pub(crate) android_publish_token: &'a str,
    #[serde(skip_serializing_if = "is_zero_u64")]
    pub(crate) created_at: u64,
    #[serde(skip_serializing_if = "is_zero_u64")]
    pub(crate) finished_at: u64,
    #[serde(skip_serializing_if = "is_zero_u64")]
    pub(crate) run_gen: u64,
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
pub(crate) struct DownloadStatePayload<'a> {
    #[serde(rename = "rev")]
    pub(crate) rev: u64,
    #[serde(rename = "progressRev")]
    pub(crate) progress_rev: u64,
    pub(crate) config: DownloadConfig,
    pub(crate) effective_dir: String,
    pub(crate) summary: DownloadSummary,
    pub(crate) tasks: Vec<DownloadTaskView<'a>>,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DownloadSummary {
    pub(crate) active: usize,
    pub(crate) completed: usize,
    pub(crate) failed: usize,
    pub(crate) total: usize,
    pub(crate) total_speed: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DownloadProgressDelta<'a> {
    #[serde(rename = "rev")]
    pub(crate) rev: u64,
    #[serde(rename = "baseStateRev")]
    pub(crate) base_state_rev: u64,
    pub(crate) summary: DownloadSummary,
    pub(crate) updates: Vec<DownloadProgressUpdate<'a>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DownloadProgressUpdate<'a> {
    pub(crate) id: &'a str,
    pub(crate) status: &'a str,
    pub(crate) downloaded_bytes: u64,
    pub(crate) total_bytes: u64,
    pub(crate) speed_bytes_per_sec: u64,
    pub(crate) percent: f32,
}

pub(crate) fn summarize(tasks: &[DownloadTask]) -> DownloadSummary {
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

pub(crate) fn build_state_payload(app: &AppHandle, advance: bool) -> Value {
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

pub(crate) fn state_payload(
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

pub(crate) fn emit_state(app: &AppHandle) -> Value {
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

pub(crate) fn progress_delta(
    rev: u64,
    base_state_rev: u64,
    tasks: &[DownloadTask],
) -> DownloadProgressDelta<'_> {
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

pub(crate) fn emit_progress(app: &AppHandle) {
    // 确保进度引用的结构版本与任务列表来自同一个已完成事务。
    let Ok(_transaction) = QUEUE_TRANSACTION.try_lock() else {
        return;
    };
    let payload = next_progress_payload(&mut COORDINATOR.lock().unwrap());
    if let Some(payload) = payload {
        let _ = app.emit("download-progress", payload);
    }
}

pub(crate) fn next_progress_payload(coord: &mut CoordinatorState) -> Option<Value> {
    let rev = coord.progress_rev + 1;
    let delta = progress_delta(rev, coord.state_rev, &coord.tasks);
    if delta.updates.is_empty() {
        return None;
    }
    let payload = serde_json::to_value(delta).ok()?;
    coord.progress_rev = rev;
    Some(payload)
}
