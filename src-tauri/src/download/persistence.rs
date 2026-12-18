use super::coordinator::{queue_file_path, APP_CELL, COORDINATOR};
use super::*;

pub(crate) const FLUSH_DEBOUNCE_MS: u64 = 50;
pub(crate) const FLUSH_RETRY_DELAYS_MS: &[u64] = &[80, 240, 600];

#[derive(Default)]
pub(crate) struct PersistenceMetrics {
    pub(crate) disk_writes: AtomicU64,
    pub(crate) full_serializations: AtomicU64,
    pub(crate) flush_retries: AtomicU64,
    pub(crate) dirty_marks: AtomicU64,
}

pub(crate) struct QueuePersistence {
    dirty_rev: AtomicU64,
    flushed_rev: watch::Sender<u64>,
    flush_notify: Notify,
    write_lock: Mutex<()>,
    pub(crate) metrics: PersistenceMetrics,
}

impl QueuePersistence {
    pub(super) fn new() -> Self {
        Self {
            dirty_rev: AtomicU64::new(0),
            flushed_rev: watch::channel(0).0,
            flush_notify: Notify::new(),
            write_lock: Mutex::new(()),
            metrics: PersistenceMetrics::default(),
        }
    }

    pub(crate) fn mark_dirty(&self) -> u64 {
        self.metrics.dirty_marks.fetch_add(1, Ordering::Relaxed);
        let rev = self.dirty_rev.fetch_add(1, Ordering::AcqRel) + 1;
        self.flush_notify.notify_one();
        rev
    }

    pub(crate) fn has_pending(&self) -> bool {
        self.dirty_rev.load(Ordering::Acquire) > *self.flushed_rev.borrow()
    }

    pub(crate) fn dirty_rev(&self) -> u64 {
        self.dirty_rev.load(Ordering::Acquire)
    }

    fn advance_flushed(&self, rev: u64) {
        // 快照和后台写入共用 write_lock，修订号按提交顺序推进。
        self.flushed_rev.send_replace(rev);
    }

    pub(super) async fn wait_for_flush(&self, revision: u64) -> Result<(), String> {
        let mut saved = self.flushed_rev.subscribe();
        tokio::time::timeout(
            Duration::from_secs(3),
            saved.wait_for(|&rev| rev >= revision),
        )
        .await
        .map_err(|_| "下载队列保存超时，仍在后台重试".to_string())?
        .map_err(|_| "下载队列写入线程已停止".to_string())?;
        Ok(())
    }
}

pub(crate) static PERSISTENCE: LazyLock<QueuePersistence> = LazyLock::new(QueuePersistence::new);

pub(crate) fn mark_queue_dirty() -> u64 {
    PERSISTENCE.mark_dirty()
}

pub(crate) fn write_tasks_to_path_with_retry<F>(
    path: &Path,
    tasks: &[DownloadTask],
    retry_delays_ms: &[u64],
    mut writer: F,
    metrics: Option<&PersistenceMetrics>,
) -> Result<(), String>
where
    F: FnMut(&Path, &[u8]) -> Result<(), String>,
{
    let bytes = serde_json::to_vec(tasks).map_err(|e| format!("序列化下载队列失败: {e}"))?;
    if let Some(m) = metrics {
        m.full_serializations.fetch_add(1, Ordering::Relaxed);
    }

    let mut attempt = 0usize;
    loop {
        match writer(path, &bytes) {
            Ok(()) => {
                if let Some(m) = metrics {
                    m.disk_writes.fetch_add(1, Ordering::Relaxed);
                }
                return Ok(());
            }
            Err(err) => {
                if attempt >= retry_delays_ms.len() {
                    return Err(err);
                }
                if let Some(m) = metrics {
                    m.flush_retries.fetch_add(1, Ordering::Relaxed);
                }
                let delay = retry_delays_ms[attempt];
                attempt += 1;
                if delay > 0 {
                    std::thread::sleep(Duration::from_millis(delay));
                }
            }
        }
    }
}

/// 同步可靠写入指定快照（用于 WAL 发布前日志、发布完成态及启动恢复）
pub(crate) fn persist_queue_snapshot(
    app: &AppHandle,
    tasks: &[DownloadTask],
) -> Result<(), String> {
    let _write_guard = PERSISTENCE.write_lock.lock().unwrap();
    let target_rev = PERSISTENCE.dirty_rev();
    let path = queue_file_path(app);
    write_tasks_to_path_with_retry(
        &path,
        tasks,
        FLUSH_RETRY_DELAYS_MS,
        settings::atomic_write_bytes,
        Some(&PERSISTENCE.metrics),
    )?;
    PERSISTENCE.advance_flushed(target_rev);
    Ok(())
}

/// 同步刷新当前队列中所有未落盘的 dirty revision（锁外序列化与写盘）
pub(crate) fn flush_pending_sync(app: &AppHandle) -> Result<(), String> {
    PERSISTENCE.flush(&queue_file_path(app), &COORDINATOR)
}

impl QueuePersistence {
    pub(super) fn flush(&self, path: &Path, queue: &Mutex<CoordinatorState>) -> Result<(), String> {
        let _writer = self.write_lock.lock().unwrap();
        if !self.has_pending() {
            return Ok(());
        }
        let (revision, tasks) = {
            let coord = queue.lock().unwrap();
            (self.dirty_rev(), coord.tasks.clone())
        };
        write_tasks_to_path_with_retry(
            path,
            &tasks,
            FLUSH_RETRY_DELAYS_MS,
            settings::atomic_write_bytes,
            Some(&self.metrics),
        )?;
        self.advance_flushed(revision);
        Ok(())
    }
}

/// 异步可靠刷新关键状态（例如 Android 发布确认等必须落盘的节点）
pub(crate) async fn persist_queue(app: &AppHandle) -> Result<(), String> {
    PERSISTENCE.mark_dirty();
    let app = app.clone();
    tokio::task::spawn_blocking(move || flush_pending_sync(&app))
        .await
        .map_err(|err| format!("下载队列写入线程异常退出: {err}"))?
}

/// 后台批量 flush 循环：debounce 合并高频写入 + 锁外序列化写盘 + 失败重试
pub(crate) fn spawn_persistence_loop(app: AppHandle) {
    tauri::async_runtime::spawn(async move {
        loop {
            PERSISTENCE.flush_notify.notified().await;
            tokio::time::sleep(Duration::from_millis(FLUSH_DEBOUNCE_MS)).await;
            let mut backoff = 1;
            while PERSISTENCE.has_pending() {
                let app = app.clone();
                match tokio::task::spawn_blocking(move || flush_pending_sync(&app)).await {
                    Ok(Ok(())) => break,
                    Ok(Err(err)) => eprintln!("[download] 保存队列失败: {err}"),
                    Err(err) => eprintln!("[download] 队列写入线程异常: {err}"),
                }
                // 磁盘恢复后即使再无队列变更，也要重试尚未确认的版本。
                tokio::time::sleep(Duration::from_secs(backoff)).await;
                backoff = (backoff * 2).min(30);
            }
        }
    });
}

/// 应用退出时可靠刷新所有未落盘的下载队列变更（供 lib.rs 退出钩子调用）
pub fn flush_on_exit(app: &AppHandle) -> Result<(), String> {
    flush_pending_sync(app)
}

/// 无参版退出刷新接口：若下载模块已初始化，则同步刷新未落盘变更
pub fn flush_on_exit_best_effort() {
    if let Some(app) = APP_CELL.get() {
        if let Err(err) = flush_on_exit(app) {
            eprintln!("[download] 退出刷新下载队列失败: {err}");
        }
    }
}
