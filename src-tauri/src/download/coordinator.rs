use super::events::*;
use super::persistence::*;
use super::transfer::*;
use super::*;

pub(crate) struct CoordinatorState {
    pub(crate) state_rev: u64,
    pub(crate) progress_rev: u64,
    pub(crate) tasks: Vec<DownloadTask>,
    pub(crate) running_count: usize,
    pub(crate) active_workers: HashSet<String>,
    pub(crate) pending_resume: HashSet<String>,
    pub(crate) deferred_part_cleanup: HashMap<String, String>,
    pub(crate) active_cancels: HashMap<String, (u64, watch::Sender<bool>)>,
}

impl CoordinatorState {
    pub(super) fn pause_task(&mut self, task_id: &str) {
        self.pending_resume.remove(task_id);
        if let Some(t) = self.tasks.iter_mut().find(|t| t.id == task_id) {
            if matches!(
                t.status.as_str(),
                "queued" | "resolving" | "downloading" | "tagging"
            ) {
                t.status = "paused".to_string();
                t.speed_bytes_per_sec = 0;
            }
        }
        if let Some((_, tx)) = self.active_cancels.get(task_id) {
            let _ = tx.send(true);
        }
    }

    pub(super) fn cancel_task(&mut self, task_id: &str) -> Option<String> {
        let mut part_to_clean = None;
        self.pending_resume.remove(task_id);
        let worker_active = self.active_workers.contains(task_id);
        if let Some(t) = self.tasks.iter_mut().find(|t| t.id == task_id) {
            // 若旧 worker 仍在收尾释放句柄，交由 worker 退出时删除 .part，避免 Windows 共享锁冲突
            if !worker_active && !t.resume_part_file.is_empty() {
                part_to_clean = Some(std::mem::take(&mut t.resume_part_file));
            }
            t.status = "cancelled".to_string();
            t.android_publish_state.clear();
            t.android_publish_token.clear();
            t.speed_bytes_per_sec = 0;
        }
        if let Some((_, tx)) = self.active_cancels.get(task_id) {
            let _ = tx.send(true);
        }
        part_to_clean
    }

    pub(super) fn resume_task(&mut self, task_id: &str) {
        let Some(task) = self.tasks.iter_mut().find(|t| t.id == task_id) else {
            return;
        };
        if matches!(task.status.as_str(), "paused" | "failed" | "cancelled") {
            task.status = "queued".to_string();
            task.error.clear();
            task.android_publish_state.clear();
            task.android_publish_token.clear();
            if self.active_workers.contains(task_id) {
                self.pending_resume.insert(task_id.to_owned());
            }
        }
    }

    pub(crate) fn new() -> Self {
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

pub(crate) static NEXT_TASK_SEQ: AtomicU64 = AtomicU64::new(1);

pub(crate) fn generate_unique_task_id(track_id: &str, ts: u64) -> String {
    let seq = NEXT_TASK_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut rnd = [0u8; 4];
    rand::thread_rng().fill_bytes(&mut rnd);
    format!("dl_{track_id}_{ts}_{seq}_{}", hex::encode(rnd))
}

/// 生成独立、定长（16 hex）且绝不被截断的暂存文件名标识
pub(crate) fn stage_key_for_task(task_id: &str) -> String {
    let digest = Md5::digest(task_id.as_bytes());
    hex::encode(&digest[..8])
}

#[cfg(target_os = "android")]
pub(crate) fn generate_publish_token() -> String {
    let seq = NEXT_TASK_SEQ.fetch_add(1, Ordering::Relaxed);
    let mut rnd = [0u8; 8];
    rand::thread_rng().fill_bytes(&mut rnd);
    format!("pub_{seq}_{}", hex::encode(rnd))
}

pub(crate) static COORDINATOR: LazyLock<Mutex<CoordinatorState>> =
    LazyLock::new(|| Mutex::new(CoordinatorState::new()));
pub(crate) static PROGRESS_ACTIVE: LazyLock<watch::Sender<bool>> =
    LazyLock::new(|| watch::channel(false).0);
pub(crate) static SCHEDULER_NOTIFY: LazyLock<Arc<Notify>> =
    LazyLock::new(|| Arc::new(Notify::new()));
// Android 端限制并发写标签为 1，避免多首大体积无损 FLAC 同时在 lofty 中展开造成内存峰值过高
#[cfg(target_os = "android")]
pub(crate) static TAGGING_SEM: LazyLock<Arc<Semaphore>> =
    LazyLock::new(|| Arc::new(Semaphore::new(1)));
#[cfg(not(target_os = "android"))]
pub(crate) static TAGGING_SEM: LazyLock<Arc<Semaphore>> =
    LazyLock::new(|| Arc::new(Semaphore::new(2)));
pub(crate) static APP_CELL: OnceLock<AppHandle> = OnceLock::new();
// 序列化结构变更与 WAL 事务，COORDINATOR 仅保护短时内存访问。
pub(crate) static QUEUE_TRANSACTION: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
pub(crate) static RECOVERY: LazyLock<watch::Sender<Option<Result<(), String>>>> =
    LazyLock::new(|| watch::channel(None).0);

pub(crate) async fn ensure_recovered() -> Result<(), String> {
    let mut ready = RECOVERY.subscribe();
    let ready = ready
        .wait_for(Option::is_some)
        .await
        .map_err(|err| format!("下载队列恢复状态不可用: {err}"))?;
    ready.as_ref().expect("已等待恢复结果").clone()
}

pub(crate) async fn queue_transaction() -> Result<tokio::sync::MutexGuard<'static, ()>, String> {
    ensure_recovered().await?;
    Ok(QUEUE_TRANSACTION.lock().await)
}

pub(crate) fn now_secs() -> u64 {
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

pub(crate) fn queue_file_path(app: &AppHandle) -> PathBuf {
    settings::app_data_dir(app).join(QUEUE_FILE_NAME)
}

pub(crate) fn staging_dir(app: &AppHandle) -> PathBuf {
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

pub(crate) fn is_active(status: &str) -> bool {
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

fn recover_queue(app: &AppHandle) -> Result<(), String> {
    let root = fs::canonicalize(resolve_download_root(app, &load_config(app))).ok();
    let (loaded, changed) =
        recover_tasks(&queue_file_path(app), &staging_dir(app), root.as_deref())?;
    if changed {
        persist_queue_snapshot(app, &loaded)?;
    }
    COORDINATOR.lock().unwrap().tasks = loaded;
    Ok(())
}

pub(super) fn recover_tasks(
    path: &Path,
    stage: &Path,
    root: Option<&Path>,
) -> Result<(Vec<DownloadTask>, bool), String> {
    // 读取失败时保留快照和断点，避免把损坏的队列当成首次启动。
    let mut loaded: Vec<DownloadTask> = match fs::read(path) {
        Ok(bytes) => {
            serde_json::from_slice(&bytes).map_err(|e| format!("解析下载队列失败: {e}"))?
        }
        Err(err) if err.kind() == ErrorKind::NotFound => Vec::new(),
        Err(err) => return Err(format!("读取下载队列失败: {err}")),
    };
    let mut active_parts = HashSet::new();
    let mut changed = false;
    for task in &mut loaded {
        if task.status == "completed" && !task.raw_track.is_null() {
            task.raw_track = Value::Null;
            changed = true;
        }
        changed |= recover_publish_task(task, root);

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
        if matches!(task.status.as_str(), "paused" | "queued" | "failed")
            && !task.resume_part_file.is_empty()
        {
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
    if let Ok(entries) = fs::read_dir(stage) {
        for entry in entries.flatten() {
            let p = entry.path();
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if (name.ends_with(".part") || name.starts_with(".ypm-tag-")) && p.is_file() {
                let p_str = p.to_string_lossy().to_string();
                if !active_parts.contains(&p_str) {
                    let _ = fs::remove_file(&p);
                }
            }
        }
    }

    Ok((loaded, changed))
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
            .map_err(|err| format!("下载队列恢复线程异常退出: {err}"))
            .and_then(|result| result);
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
        spawn_persistence_loop(app_loop.clone());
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

pub(crate) fn queued_track_ids(tasks: &[DownloadTask], list_name: &str) -> HashSet<String> {
    tasks
        .iter()
        .filter(|task| {
            task.list_name == list_name && (task.status == "paused" || is_active(&task.status))
        })
        .map(|task| task.track_id.clone())
        .collect()
}

// 先发布带修订号的快照，释放事务锁后等待批量写盘，避免并发命令互相阻塞。
async fn commit_queue_change(
    app: &AppHandle,
    transaction: tokio::sync::MutexGuard<'_, ()>,
) -> Result<Value, String> {
    let revision = mark_queue_dirty();
    let state = emit_state(app);
    drop(transaction);
    PERSISTENCE.wait_for_flush(revision).await?;
    Ok(state)
}

#[tauri::command]
pub async fn download_enqueue(app: AppHandle, req: EnqueueBatchRequest) -> Result<Value, String> {
    let transaction = queue_transaction().await?;
    // 入队批次沿用当前原生会话，忽略旧客户端随任务提交的凭据。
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
    let state = if added > 0 {
        SCHEDULER_NOTIFY.notify_one();
        commit_queue_change(&app, transaction).await?
    } else {
        emit_state(&app)
    };

    Ok(json!({
        "added": added,
        "skipped": skipped,
        "state": state,
    }))
}

#[tauri::command]
pub async fn download_pause_task(app: AppHandle, task_id: String) -> Result<Value, String> {
    let transaction = queue_transaction().await?;
    {
        let mut coord = COORDINATOR.lock().unwrap();
        coord.pause_task(&task_id);
    }
    commit_queue_change(&app, transaction).await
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
    let transaction = queue_transaction().await?;
    let _ = cookie;
    #[cfg(target_os = "android")]
    let mut republish_payload: Option<Value> = None;
    #[cfg(target_os = "android")]
    let existing = existing_android_stage_files(Some(&task_id)).await;

    {
        let mut coord = COORDINATOR.lock().unwrap();
        #[cfg(target_os = "android")]
        if let Some(t) = coord.tasks.iter_mut().find(|t| t.id == task_id) {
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
            }
        }
        coord.resume_task(&task_id);
    }
    #[cfg(target_os = "android")]
    if let Some(payload) = republish_payload {
        let _ = app.emit("download-android-publish", payload);
    }
    SCHEDULER_NOTIFY.notify_one();
    commit_queue_change(&app, transaction).await
}

#[tauri::command]
pub async fn download_cancel_task(app: AppHandle, task_id: String) -> Result<Value, String> {
    let transaction = queue_transaction().await?;
    let part_to_clean = COORDINATOR.lock().unwrap().cancel_task(&task_id);
    if let Some(p) = part_to_clean {
        let _ = tokio::fs::remove_file(p).await;
    }
    commit_queue_change(&app, transaction).await
}

#[tauri::command]
pub async fn download_remove_task(app: AppHandle, task_id: String) -> Result<Value, String> {
    let transaction = queue_transaction().await?;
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
    if let Some(p) = part_to_clean {
        let _ = tokio::fs::remove_file(p).await;
    }
    commit_queue_change(&app, transaction).await
}

#[tauri::command]
pub async fn download_pause_all(app: AppHandle) -> Result<Value, String> {
    let transaction = queue_transaction().await?;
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
    commit_queue_change(&app, transaction).await
}

#[tauri::command]
pub async fn download_resume_all(app: AppHandle, cookie: Option<String>) -> Result<Value, String> {
    let transaction = queue_transaction().await?;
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
    SCHEDULER_NOTIFY.notify_one();
    commit_queue_change(&app, transaction).await
}

#[tauri::command]
pub async fn download_retry_failed(
    app: AppHandle,
    cookie: Option<String>,
) -> Result<Value, String> {
    let transaction = queue_transaction().await?;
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
    #[cfg(target_os = "android")]
    for payload in republish_list {
        let _ = app.emit("download-android-publish", payload);
    }
    SCHEDULER_NOTIFY.notify_one();
    commit_queue_change(&app, transaction).await
}

#[tauri::command]
pub async fn download_clear_completed(app: AppHandle) -> Result<Value, String> {
    let transaction = queue_transaction().await?;
    {
        let mut coord = COORDINATOR.lock().unwrap();
        coord.tasks.retain(|t| {
            has_publish_wal(t) || !matches!(t.status.as_str(), "completed" | "cancelled")
        });
    }
    commit_queue_change(&app, transaction).await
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
