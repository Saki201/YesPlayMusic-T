//! 本地曲库增量索引存储引擎（快照 + 有界校验日志）
//!
//! 设计目标：
//! - 大曲库单曲新增/更新/删除：内存中通过 `Arc<base>` + 有界 `delta` 覆盖层实现 O(1) 共享，
//!   不拷贝全量曲目表；磁盘上仅向 `.journal` 尾部追加单条带长度与 CRC32 校验的记录，
//!   不重写全量 `local-music-index.json`。
//! - 兼容旧版 v2 快照：无 `generation` 字段的旧 `local-music-index.json` 可直接加载，
//!   并以 `(base_generation = 0, base_size, base_digest, dirs)` 绑定增量日志，无需先重写旧快照。
//! - 崩溃与损坏容错：
//!   - 原子快照通过新随机非零 `generation` + `base_digest` 逻辑失效旧日志，
//!     即使在快照替换后、旧日志删除前崩溃也不会重放过期日志。
//!   - 日志单条记录采用 `YPMJ1 <len> <crc32> <json>\n` 帧格式及递增 `seq`，
//!     部分写失败立即截断回滚，意外断电遗留的损坏尾部在重启重放时保留完整已提交前缀并自动修复。
//! - 有界合并：当日志条数、日志字节数或内存覆盖层条目数超过阈值时自动触发全量合并压缩。

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};

use super::LocalTrackEntry;
use crate::settings;

pub(crate) const INDEX_VERSION: u32 = 2;
const JOURNAL_VERSION: u32 = 1;
const JOURNAL_MAGIC: &[u8] = b"YPMJ1";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CompactionPolicy {
    pub(crate) max_journal_ops: usize,
    pub(crate) max_journal_bytes: u64,
    pub(crate) max_delta_entries: usize,
}

pub(crate) const DEFAULT_COMPACTION_POLICY: CompactionPolicy = CompactionPolicy {
    max_journal_ops: 128,
    max_journal_bytes: 256 * 1024,
    max_delta_entries: 128,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PersistStats {
    pub(crate) write_calls: usize,
    pub(crate) bytes_written: u64,
    pub(crate) rewrote_snapshot: bool,
    pub(crate) appended_journal: bool,
    pub(crate) compacted: bool,
    pub(crate) reused_base_map: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct PersistenceMeta {
    pub(crate) base_generation: u64,
    pub(crate) base_size: u64,
    pub(crate) base_digest: u64,
    pub(crate) has_base_snapshot: bool,
    pub(crate) journal_ops: usize,
    pub(crate) journal_valid_bytes: u64,
    pub(crate) journal_needs_truncate: bool,
}

pub(crate) struct LoadResult {
    pub(crate) index: LocalIndex,
    pub(crate) recovered_corrupt_tail: bool,
    pub(crate) ignored_stale_journal: bool,
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) enum FaultInjection {
    #[default]
    None,
    /// 追加日志时仅写入前 `prefix_bytes` 字节后注入 I/O 失败；`skip_rollback` 为 true 模拟硬崩溃残留损坏尾部。
    FailJournalAfterBytes {
        prefix_bytes: usize,
        skip_rollback: bool,
    },
    /// 合并/全量快照写入失败（原快照与原日志须保持完整）。
    FailSnapshotWrite,
    /// 快照原子替换成功后，删除旧日志失败（模拟替换后立即崩溃，遗留过期日志）。
    FailJournalRemoveAfterCompaction,
}

fn is_zero_u64(v: &u64) -> bool {
    *v == 0
}

#[derive(Serialize, Deserialize)]
pub(crate) struct PersistedLocalIndex<T> {
    pub(crate) version: u32,
    #[serde(default, skip_serializing_if = "is_zero_u64")]
    pub(crate) generation: u64,
    pub(crate) dirs: Vec<String>,
    pub(crate) tracks: Vec<T>,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum JournalRecord {
    Header {
        version: u32,
        base_generation: u64,
        base_size: u64,
        base_digest: String,
        dirs: Vec<String>,
    },
    Upsert {
        seq: u64,
        track: LocalTrackEntry,
    },
    Delete {
        seq: u64,
        id: String,
    },
    Batch {
        seq: u64,
        #[serde(default)]
        upserts: Vec<LocalTrackEntry>,
        #[serde(default)]
        deletes: Vec<String>,
    },
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum JournalRecordRef<'a> {
    Header {
        version: u32,
        base_generation: u64,
        base_size: u64,
        base_digest: String,
        dirs: &'a [String],
    },
    Batch {
        seq: u64,
        #[serde(skip_serializing_if = "<[_]>::is_empty")]
        upserts: &'a [&'a LocalTrackEntry],
        #[serde(skip_serializing_if = "<[_]>::is_empty")]
        deletes: &'a [String],
    },
}

/// 分层内存曲库索引：`base` 为不可变共享底座，`delta` 为有界增量覆盖层（`Some` 表示新增/更新，`None` 表示删除墓碑）。
#[derive(Clone)]
pub(crate) struct LocalIndex {
    dirs: Vec<String>,
    base: Arc<HashMap<String, Arc<LocalTrackEntry>>>,
    delta: Arc<HashMap<String, Option<Arc<LocalTrackEntry>>>>,
    track_count: usize,
    meta: PersistenceMeta,
}

impl LocalIndex {
    pub(crate) fn from_full_tracks(
        dirs: Vec<String>,
        tracks: HashMap<String, Arc<LocalTrackEntry>>,
    ) -> Self {
        let track_count = tracks.len();
        Self {
            dirs,
            base: Arc::new(tracks),
            delta: Arc::new(HashMap::new()),
            track_count,
            meta: PersistenceMeta::default(),
        }
    }

    pub(crate) fn dirs(&self) -> &[String] {
        &self.dirs
    }

    pub(crate) fn get(&self, id: &str) -> Option<&Arc<LocalTrackEntry>> {
        if let Some(entry) = self.delta.get(id) {
            return entry.as_ref();
        }
        self.base.get(id)
    }

    #[cfg(test)]
    pub(crate) fn contains_key(&self, id: &str) -> bool {
        self.get(id).is_some()
    }

    pub(crate) fn iter_tracks(&self) -> impl Iterator<Item = &Arc<LocalTrackEntry>> {
        let base_iter = self.base.iter().filter_map(|(k, v)| {
            if self.delta.contains_key(k) {
                None
            } else {
                Some(v)
            }
        });
        let delta_iter = self.delta.values().filter_map(|v| v.as_ref());
        base_iter.chain(delta_iter)
    }

    #[cfg(test)]
    pub(crate) fn meta(&self) -> &PersistenceMeta {
        &self.meta
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.track_count
    }

    #[cfg(test)]
    pub(crate) fn base_arc_ptr(&self) -> *const HashMap<String, Arc<LocalTrackEntry>> {
        Arc::as_ptr(&self.base)
    }

    #[cfg(test)]
    pub(crate) fn delta_len(&self) -> usize {
        self.delta.len()
    }

    fn with_meta(&self, meta: PersistenceMeta) -> Self {
        Self {
            dirs: self.dirs.clone(),
            base: Arc::clone(&self.base),
            delta: Arc::clone(&self.delta),
            track_count: self.track_count,
            meta,
        }
    }

    /// 在不拷贝 `base` 哈希表的前提下构造下一代内存快照。
    fn with_delta_applied(
        &self,
        upserts: &[Arc<LocalTrackEntry>],
        deletes: &[String],
        next_meta: PersistenceMeta,
    ) -> Self {
        let mut next_delta = (*self.delta).clone();
        let mut next_count = self.track_count;

        for id in deletes {
            apply_delete_raw(&self.base, &mut next_delta, &mut next_count, id);
        }
        for track in upserts {
            apply_upsert_raw(
                &self.base,
                &mut next_delta,
                &mut next_count,
                Arc::clone(track),
            );
        }

        Self {
            dirs: self.dirs.clone(),
            base: Arc::clone(&self.base),
            delta: Arc::new(next_delta),
            track_count: next_count,
            meta: next_meta,
        }
    }

    fn compacted_base(&self) -> Arc<HashMap<String, Arc<LocalTrackEntry>>> {
        if self.delta.is_empty() {
            return Arc::clone(&self.base);
        }
        let mut merged = HashMap::with_capacity(self.track_count);
        for track in self.iter_tracks() {
            merged.insert(track.id.clone(), Arc::clone(track));
        }
        Arc::new(merged)
    }
}

pub(crate) fn journal_path_for(index_path: &Path) -> PathBuf {
    let mut name = index_path
        .file_name()
        .map(|s| s.to_os_string())
        .unwrap_or_else(|| std::ffi::OsString::from("local-music-index.json"));
    name.push(".journal");
    index_path.with_file_name(name)
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xedb8_8320u32 & mask);
        }
    }
    !crc
}

fn format_digest(digest: u64) -> String {
    format!("{digest:016x}")
}

fn parse_digest(hex: &str) -> Option<u64> {
    if hex.len() != 16 {
        return None;
    }
    u64::from_str_radix(hex, 16).ok()
}

fn next_generation(prev: u64) -> u64 {
    loop {
        let candidate = rand::random::<u64>();
        if candidate != 0 && candidate != prev {
            return candidate;
        }
    }
}

fn encode_frame(record: &JournalRecordRef<'_>, out: &mut Vec<u8>) -> Result<(), String> {
    let payload = serde_json::to_vec(record).map_err(|e| format!("序列化增量索引记录失败: {e}"))?;
    let crc = crc32_ieee(&payload);
    let header = format!("YPMJ1 {} {:08x} ", payload.len(), crc);
    out.reserve(header.len() + payload.len() + 1);
    out.extend_from_slice(header.as_bytes());
    out.extend_from_slice(&payload);
    out.push(b'\n');
    Ok(())
}

fn parse_frame(line: &[u8]) -> Option<JournalRecord> {
    let rest = line.strip_prefix(JOURNAL_MAGIC)?;
    let rest = rest.strip_prefix(b" ")?;
    let sp1 = rest.iter().position(|&b| b == b' ')?;
    let len_str = std::str::from_utf8(&rest[..sp1]).ok()?;
    if len_str.is_empty() || !len_str.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let declared_len: usize = len_str.parse().ok()?;
    let after_len = &rest[sp1 + 1..];
    let sp2 = after_len.iter().position(|&b| b == b' ')?;
    let crc_str = std::str::from_utf8(&after_len[..sp2]).ok()?;
    if crc_str.len() != 8 || !crc_str.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let declared_crc = u32::from_str_radix(crc_str, 16).ok()?;
    let payload = &after_len[sp2 + 1..];
    if payload.len() != declared_len {
        return None;
    }
    if crc32_ieee(payload) != declared_crc {
        return None;
    }
    serde_json::from_slice(payload).ok()
}

fn file_stat_stamp(path: &Path) -> Option<(u64, u128)> {
    let meta = fs::metadata(path).ok()?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    Some((meta.len(), mtime))
}

fn remove_journal(journal_path: &Path) -> std::io::Result<()> {
    let mut retries = 0;
    loop {
        match fs::remove_file(journal_path) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(_) if retries < 2 => {
                retries += 1;
                std::thread::sleep(std::time::Duration::from_millis(10 * retries));
            }
            Err(err) => return Err(err),
        }
    }
}

/// 读取持久化快照并重放匹配的增量日志（纯只读，可安全供 Android 无头服务或并发读路径调用）。
pub(crate) fn load_persisted_index(
    index_path: &Path,
    expected_dirs: Option<&[String]>,
) -> Option<LoadResult> {
    let journal_path = journal_path_for(index_path);

    for _ in 0..2 {
        let before_stat = file_stat_stamp(index_path);
        let raw = fs::read(index_path).ok()?;
        let saved: PersistedLocalIndex<LocalTrackEntry> = serde_json::from_slice(&raw).ok()?;
        if saved.version != INDEX_VERSION {
            return None;
        }
        if let Some(dirs) = expected_dirs {
            if saved.dirs != dirs {
                return None;
            }
        }

        let base_size = raw.len() as u64;
        let base_digest = fnv1a_64(&raw);
        let base_generation = saved.generation;
        let base: HashMap<String, Arc<LocalTrackEntry>> = saved
            .tracks
            .into_iter()
            .map(|track| (track.id.clone(), Arc::new(track)))
            .collect();
        let mut track_count = base.len();

        let mut journal_bytes = Vec::new();
        let has_journal = match File::open(&journal_path) {
            Ok(file) => {
                file.take(DEFAULT_COMPACTION_POLICY.max_journal_bytes + 1)
                    .read_to_end(&mut journal_bytes)
                    .ok()?;
                true
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => false,
            Err(_) => return None,
        };
        // 快照与日志分两次读取，合并线程可能在两次读取之间替换快照。
        if file_stat_stamp(index_path) != before_stat {
            continue;
        }

        let mut delta: HashMap<String, Option<Arc<LocalTrackEntry>>> = HashMap::new();
        let mut pos = 0usize;
        let mut valid_end_offset = 0u64;
        let mut journal_ops = 0usize;
        let mut expected_seq = 1u64;
        let mut header_ok = false;
        let mut recovered_corrupt_tail = false;

        while pos < journal_bytes.len() {
            let Some(rel_nl) = journal_bytes[pos..].iter().position(|&b| b == b'\n') else {
                recovered_corrupt_tail = true;
                break;
            };
            let line = &journal_bytes[pos..pos + rel_nl];
            let next_pos = pos + rel_nl + 1;

            if next_pos as u64 > DEFAULT_COMPACTION_POLICY.max_journal_bytes
                || journal_ops >= DEFAULT_COMPACTION_POLICY.max_journal_ops
            {
                recovered_corrupt_tail = true;
                break;
            }
            let Some(record) = parse_frame(line) else {
                recovered_corrupt_tail = true;
                break;
            };

            if !header_ok {
                match record {
                    JournalRecord::Header {
                        version,
                        base_generation: hdr_gen,
                        base_size: hdr_size,
                        base_digest: hdr_digest,
                        dirs: hdr_dirs,
                    } if version == JOURNAL_VERSION
                        && hdr_gen == base_generation
                        && hdr_size == base_size
                        && parse_digest(&hdr_digest) == Some(base_digest)
                        && hdr_dirs == saved.dirs =>
                    {
                        header_ok = true;
                        pos = next_pos;
                        valid_end_offset = pos as u64;
                        continue;
                    }
                    _ => break,
                }
            }

            let record_seq = match &record {
                JournalRecord::Upsert { seq, .. }
                | JournalRecord::Delete { seq, .. }
                | JournalRecord::Batch { seq, .. } => *seq,
                JournalRecord::Header { .. } => {
                    recovered_corrupt_tail = true;
                    break;
                }
            };
            if record_seq != expected_seq {
                recovered_corrupt_tail = true;
                break;
            }

            match record {
                JournalRecord::Upsert { track, .. } => {
                    apply_upsert_raw(&base, &mut delta, &mut track_count, Arc::new(track));
                }
                JournalRecord::Delete { id, .. } => {
                    apply_delete_raw(&base, &mut delta, &mut track_count, &id);
                }
                JournalRecord::Batch {
                    upserts, deletes, ..
                } => {
                    for id in deletes {
                        apply_delete_raw(&base, &mut delta, &mut track_count, &id);
                    }
                    for track in upserts {
                        apply_upsert_raw(&base, &mut delta, &mut track_count, Arc::new(track));
                    }
                }
                JournalRecord::Header { .. } => unreachable!(),
            }

            pos = next_pos;
            valid_end_offset = pos as u64;
            journal_ops += 1;
            expected_seq += 1;
        }

        return Some(LoadResult {
            index: LocalIndex {
                dirs: saved.dirs,
                base: Arc::new(base),
                delta: Arc::new(delta),
                track_count,
                meta: PersistenceMeta {
                    base_generation,
                    base_size,
                    base_digest,
                    has_base_snapshot: true,
                    journal_ops,
                    journal_valid_bytes: if journal_ops == 0 {
                        0
                    } else {
                        valid_end_offset
                    },
                    journal_needs_truncate: has_journal
                        && (recovered_corrupt_tail || journal_ops == 0),
                },
            },
            recovered_corrupt_tail,
            ignored_stale_journal: has_journal && !header_ok && !recovered_corrupt_tail,
        });
    }

    None
}

fn apply_upsert_raw(
    base: &HashMap<String, Arc<LocalTrackEntry>>,
    delta: &mut HashMap<String, Option<Arc<LocalTrackEntry>>>,
    track_count: &mut usize,
    track: Arc<LocalTrackEntry>,
) {
    let existed = match delta.get(&track.id) {
        Some(Some(_)) => true,
        Some(None) => false,
        None => base.contains_key(&track.id),
    };
    if !existed {
        *track_count += 1;
    }
    delta.insert(track.id.clone(), Some(track));
}

fn apply_delete_raw(
    base: &HashMap<String, Arc<LocalTrackEntry>>,
    delta: &mut HashMap<String, Option<Arc<LocalTrackEntry>>>,
    track_count: &mut usize,
    id: &str,
) {
    let existed = match delta.get(id) {
        Some(Some(_)) => true,
        Some(None) => false,
        None => base.contains_key(id),
    };
    if existed {
        *track_count = track_count.saturating_sub(1);
        if base.contains_key(id) {
            delta.insert(id.to_string(), None);
        } else {
            delta.remove(id);
        }
    }
}

/// 清理过期日志或截断损坏尾部，保持磁盘日志干净无残余。
pub(crate) fn repair_journal_tail(
    current: &LocalIndex,
    index_path: &Path,
) -> Result<LocalIndex, String> {
    if !current.meta.journal_needs_truncate {
        return Ok(current.clone());
    }
    let journal_path = journal_path_for(index_path);
    if current.meta.journal_ops == 0 {
        remove_journal(&journal_path).map_err(|err| format!("清理旧曲库日志失败: {err}"))?;
    } else {
        let file = OpenOptions::new()
            .write(true)
            .open(&journal_path)
            .map_err(|err| format!("打开待修复索引日志失败: {err}"))?;
        file.set_len(current.meta.journal_valid_bytes)
            .map_err(|e| format!("截断损坏增量日志尾部失败: {e}"))?;
        file.sync_data()
            .map_err(|err| format!("修复增量索引日志失败: {err}"))?;
    }
    let mut next_meta = current.meta.clone();
    next_meta.journal_needs_truncate = false;
    Ok(current.with_meta(next_meta))
}

/// 全量写入快照文件（`local-music-index.json`）并移除旧增量日志。
pub(crate) fn save_full_snapshot(
    index: &LocalIndex,
    index_path: &Path,
) -> Result<(LocalIndex, PersistStats), String> {
    #[cfg(test)]
    {
        save_full_snapshot_impl(index, index_path, FaultInjection::None)
    }
    #[cfg(not(test))]
    {
        save_full_snapshot_impl(index, index_path)
    }
}

fn save_full_snapshot_impl(
    index: &LocalIndex,
    index_path: &Path,
    #[cfg(test)] fault: FaultInjection,
) -> Result<(LocalIndex, PersistStats), String> {
    #[cfg(test)]
    if matches!(fault, FaultInjection::FailSnapshotWrite) {
        return Err("注入故障：全量快照写入失败".into());
    }

    let compacted_base = index.compacted_base();
    let generation = next_generation(index.meta.base_generation);
    let payload = PersistedLocalIndex {
        version: INDEX_VERSION,
        generation,
        dirs: index.dirs.clone(),
        tracks: compacted_base.values().map(Arc::as_ref).collect(),
    };
    let bytes = serde_json::to_vec(&payload).map_err(|e| format!("序列化本地曲库快照失败: {e}"))?;
    settings::atomic_write_bytes(index_path, &bytes)?;

    let journal_path = journal_path_for(index_path);
    let had_delta = !index.delta.is_empty() || index.meta.journal_ops > 0;

    #[cfg(test)]
    let skip_remove = matches!(fault, FaultInjection::FailJournalRemoveAfterCompaction);
    #[cfg(not(test))]
    let skip_remove = false;

    // 快照已原子提交，清理失败时保留修复标记，下一次刷新再试。
    let needs_cleanup = skip_remove || remove_journal(&journal_path).is_err();

    let next_meta = PersistenceMeta {
        base_generation: generation,
        base_size: bytes.len() as u64,
        base_digest: fnv1a_64(&bytes),
        has_base_snapshot: true,
        journal_ops: 0,
        journal_valid_bytes: 0,
        journal_needs_truncate: needs_cleanup,
    };
    let track_count = compacted_base.len();
    let next = LocalIndex {
        dirs: index.dirs.clone(),
        base: compacted_base,
        delta: Arc::new(HashMap::new()),
        track_count,
        meta: next_meta,
    };
    let stats = PersistStats {
        write_calls: 1,
        bytes_written: bytes.len() as u64,
        rewrote_snapshot: true,
        appended_journal: false,
        compacted: had_delta,
        reused_base_map: index.delta.is_empty(),
    };
    Ok((next, stats))
}

fn encode_journal_append(
    current: &LocalIndex,
    record: &JournalRecordRef<'_>,
) -> Result<Vec<u8>, String> {
    let mut buf = Vec::with_capacity(512);
    if current.meta.journal_ops == 0 {
        let header = JournalRecordRef::Header {
            version: JOURNAL_VERSION,
            base_generation: current.meta.base_generation,
            base_size: current.meta.base_size,
            base_digest: format_digest(current.meta.base_digest),
            dirs: &current.dirs,
        };
        encode_frame(&header, &mut buf)?;
    }
    encode_frame(record, &mut buf)?;
    Ok(buf)
}

struct JournalWriter {
    file: File,
    calls: usize,
}

impl Write for JournalWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.calls += 1;
        self.file.write(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

fn append_journal_bytes(
    current: &LocalIndex,
    index_path: &Path,
    buf: &[u8],
    #[cfg(test)] fault: FaultInjection,
) -> Result<Option<PersistStats>, String> {
    let journal_path = journal_path_for(index_path);
    let offset = current.meta.journal_valid_bytes;
    let mut file = match OpenOptions::new()
        .write(true)
        .create(offset == 0)
        .truncate(false)
        .open(&journal_path)
    {
        Ok(file) => file,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(format!("打开增量索引日志失败: {err}")),
    };
    let len = file.metadata().map_err(|err| err.to_string())?.len();
    if len < offset {
        return Ok(None);
    }
    if len > offset {
        file.set_len(offset)
            .map_err(|err| format!("截断增量索引日志失败: {err}"))?;
    }
    file.seek(SeekFrom::Start(offset))
        .map_err(|err| err.to_string())?;
    let mut writer = JournalWriter { file, calls: 0 };
    let result = (|| -> std::io::Result<()> {
        #[cfg(test)]
        if let FaultInjection::FailJournalAfterBytes { prefix_bytes, .. } = fault {
            writer.write_all(&buf[..prefix_bytes.min(buf.len())])?;
            return Err(std::io::Error::other("注入故障：增量日志部分写入失败"));
        }
        writer.write_all(buf)?;
        writer.file.sync_data()
    })();
    if let Err(err) = result {
        #[cfg(test)]
        if matches!(
            fault,
            FaultInjection::FailJournalAfterBytes {
                skip_rollback: true,
                ..
            }
        ) {
            return Err(err.to_string());
        }
        writer
            .file
            .set_len(offset)
            .and_then(|_| writer.file.sync_data())
            .map_err(|rollback| format!("增量索引写入失败: {err}，回滚失败: {rollback}"))?;
        return Err(format!("增量索引写入失败: {err}"));
    }
    Ok(Some(PersistStats {
        write_calls: writer.calls,
        bytes_written: buf.len() as u64,
        appended_journal: true,
        reused_base_map: true,
        ..Default::default()
    }))
}

/// 单曲新增或更新：不拷贝全量 `base`，默认仅向增量日志追加单条记录；超界时触发有界合并。
pub(crate) fn persist_single_upsert(
    current: &LocalIndex,
    track: Arc<LocalTrackEntry>,
    index_path: &Path,
    policy: CompactionPolicy,
) -> Result<(LocalIndex, PersistStats), String> {
    persist_batch_delta(current, vec![track], Vec::new(), index_path, policy)
}

#[cfg(test)]
pub(crate) fn persist_single_upsert_with_fault(
    current: &LocalIndex,
    track: Arc<LocalTrackEntry>,
    index_path: &Path,
    policy: CompactionPolicy,
    fault: FaultInjection,
) -> Result<(LocalIndex, PersistStats), String> {
    persist_batch_delta_impl(current, vec![track], Vec::new(), index_path, policy, fault)
}

/// 批量扫描差异落盘：无变化零写入，小批量走单条原子 `batch` 日志，超界走有界全量合并。
pub(crate) fn persist_batch_delta(
    current: &LocalIndex,
    upserts: Vec<Arc<LocalTrackEntry>>,
    deletes: Vec<String>,
    index_path: &Path,
    policy: CompactionPolicy,
) -> Result<(LocalIndex, PersistStats), String> {
    persist_batch_delta_impl(
        current,
        upserts,
        deletes,
        index_path,
        policy,
        #[cfg(test)]
        FaultInjection::None,
    )
}

pub(super) fn persist_batch_delta_impl(
    current: &LocalIndex,
    upserts: Vec<Arc<LocalTrackEntry>>,
    deletes: Vec<String>,
    index_path: &Path,
    policy: CompactionPolicy,
    #[cfg(test)] fault: FaultInjection,
) -> Result<(LocalIndex, PersistStats), String> {
    let upserts: Vec<_> = upserts
        .into_iter()
        .filter(|track| current.get(&track.id) != Some(track))
        .collect();
    if upserts.is_empty() && deletes.is_empty() && current.meta.has_base_snapshot {
        let repaired = repair_journal_tail(current, index_path)?;
        return Ok((
            repaired,
            PersistStats {
                reused_base_map: true,
                ..Default::default()
            },
        ));
    }

    let mut next = current.with_delta_applied(&upserts, &deletes, current.meta.clone());
    if current.meta.has_base_snapshot
        && current.meta.journal_ops < policy.max_journal_ops
        && next.delta.len() <= policy.max_delta_entries
    {
        let refs: Vec<_> = upserts.iter().map(Arc::as_ref).collect();
        let record = JournalRecordRef::Batch {
            seq: current.meta.journal_ops as u64 + 1,
            upserts: &refs,
            deletes: &deletes,
        };
        let encoded = encode_journal_append(current, &record)?;
        let total = current.meta.journal_valid_bytes + encoded.len() as u64;
        if total <= policy.max_journal_bytes {
            if let Some(stats) = append_journal_bytes(
                current,
                index_path,
                &encoded,
                #[cfg(test)]
                fault,
            )? {
                next.meta.journal_ops += 1;
                next.meta.journal_valid_bytes = total;
                next.meta.journal_needs_truncate = false;
                return Ok((next, stats));
            }
        }
    }
    save_full_snapshot_impl(
        &next,
        index_path,
        #[cfg(test)]
        fault,
    )
}
