import Dexie from 'dexie';
import store from '@/store';
import {
  extToAudioMime,
  normalizeExt,
  validateAndResolveAudioMime,
} from '@/utils/audioFormat';
import { isLocalTrackId, normalizeTrackId } from '@/utils/requestCache';

const db = new Dexie('yesplaymusic');

db.version(4).stores({
  trackDetail: '&id, updateTime',
  lyric: '&id, updateTime',
  album: '&id, updateTime',
});

db.version(3)
  .stores({
    trackSources: '&id, createTime',
  })
  .upgrade(tx =>
    tx
      .table('trackSources')
      .toCollection()
      .modify(
        track => !track.createTime && (track.createTime = new Date().getTime())
      )
  );

db.version(1).stores({
  trackSources: '&id',
});

let tracksCacheBytes = 0;
let tracksCacheCount = 0;
let sourceTotalsReady;
let sourceWriteTail = Promise.resolve();
let clearPending = null;

async function waitPendingClear() {
  while (clearPending) {
    const pending = clearPending;
    await pending;
    if (clearPending === pending) break;
  }
}
const sourceDownloads = new Map();
const deletedSeqById = new Map();
let playbackScope = 'guest';
let cacheClearEpoch = 0;
let sourceMutationSeq = 0;

// v4 表使用内联主键。旧数字键和纯数字字符串没有账号归属，保留原记录供旧版读取。
function cacheKey(id) {
  return playbackScope + ':' + normalizeTrackId(id);
}

export function getPlaybackCacheScope() {
  return playbackScope;
}

function invalidateCacheRequests() {
  cacheClearEpoch++;
  deletedSeqById.clear();
  cancelAudioDownloads();
}

function cancelAudioDownloads() {
  for (const { controller } of sourceDownloads.values()) controller.abort();
  sourceDownloads.clear();
}

export function setPlaybackCacheScope(scope) {
  if (scope === playbackScope) return;
  playbackScope = scope;
  invalidateCacheRequests();
}

// 仅限制单个音源文件，总缓存容量仍由用户设置的 cacheLimit 决定。
const MAX_SINGLE_SOURCE_CACHE_BYTES = 100 * 1024 * 1024;
const metadataLimits = { trackDetail: 5000, lyric: 1000, album: 500 };
let metadataCleanupTimer;

function getSourceByteSize(record) {
  return (
    record?.size ?? record?.source?.size ?? record?.source?.byteLength ?? 0
  );
}

const CACHE_TOTALS_KEY = 'ypm_track_cache_totals_v1';

function readPersistedTotals() {
  try {
    const raw = localStorage.getItem(CACHE_TOTALS_KEY);
    if (!raw) return null;
    const parsed = JSON.parse(raw);
    if (
      typeof parsed?.bytes === 'number' &&
      parsed.bytes >= 0 &&
      typeof parsed?.count === 'number' &&
      parsed.count >= 0
    ) {
      return parsed;
    }
  } catch {
    /* ignore */
  }
  return null;
}

function persistSourceTotals() {
  try {
    localStorage.setItem(
      CACHE_TOTALS_KEY,
      JSON.stringify({
        bytes: Math.max(0, tracksCacheBytes),
        count: Math.max(0, tracksCacheCount),
      })
    );
  } catch {
    /* ignore */
  }
}

function initSourceTotals() {
  if (!sourceTotalsReady) {
    sourceTotalsReady = (async () => {
      const actualCount = await db.trackSources.count();
      const persisted = readPersistedTotals();
      if (persisted && persisted.count === actualCount) {
        tracksCacheBytes = persisted.bytes;
        tracksCacheCount = persisted.count;
        return;
      }
      let bytes = 0;
      let count = 0;
      await db.trackSources.each(track => {
        bytes += getSourceByteSize(track);
        count++;
      });
      tracksCacheBytes = bytes;
      tracksCacheCount = count;
      persistSourceTotals();
    })().catch(error => {
      sourceTotalsReady = undefined;
      throw error;
    });
  }
  return sourceTotalsReady;
}

function queueSourceWrite(write) {
  const result = sourceWriteTail.then(async () => {
    await initSourceTotals();
    return write();
  });
  sourceWriteTail = result.catch(() => {});
  return result;
}

async function syncNativeCache(clear = false) {
  const core = process.env.IS_TAURI && globalThis.__TAURI__?.core;
  if (!core) return;
  const { cacheLimit, automaticallyCacheSongs } = store.state.settings;
  const limitBytes = cacheLimit
    ? Math.max(0, Number(cacheLimit) * 1024 ** 2 - tracksCacheBytes)
    : null;
  return core.invoke('playback_cache', {
    clear,
    enabled: Boolean(automaticallyCacheSongs),
    limitBytes,
  });
}

async function deleteExcessCache() {
  const limit = store.state.settings.cacheLimit;
  const maxBytes = limit ? Number(limit) * 1024 ** 2 : Infinity;
  let removedAny = false;
  while (tracksCacheBytes > maxBytes) {
    const batch = await db.trackSources
      .orderBy('createTime')
      .limit(16)
      .toArray();
    if (!batch.length) break;
    const keysToDelete = [];
    let removedBytes = 0;
    for (const item of batch) {
      if (tracksCacheBytes - removedBytes <= maxBytes) break;
      keysToDelete.push(item.id);
      removedBytes += getSourceByteSize(item);
    }
    if (!keysToDelete.length) break;
    await db.trackSources.bulkDelete(keysToDelete);
    tracksCacheBytes -= removedBytes;
    tracksCacheCount -= keysToDelete.length;
    removedAny = true;
  }
  if (removedAny) persistSourceTotals();
  await syncNativeCache();
}

function scheduleMetadataCleanup() {
  if (metadataCleanupTimer != null) return;
  metadataCleanupTimer = setTimeout(() => {
    metadataCleanupTimer = null;
    const clean = async (name, limit) => {
      const table = db.table(name);
      await db.transaction('rw', table, async () => {
        const excess = (await table.count()) - limit;
        if (excess <= 0) return;
        const keys = await table
          .orderBy('updateTime')
          .limit(excess)
          .primaryKeys();
        await table.bulkDelete(keys);
      });
    };
    Promise.all(
      Object.entries(metadataLimits).map(([name, limit]) => clean(name, limit))
    ).catch(() => {});
  }, 30000);
}

export function updateCachePolicy() {
  if (!store.state.settings.automaticallyCacheSongs) cancelAudioDownloads();
  queueSourceWrite(deleteExcessCache).catch(() =>
    console.warn('[播放] 缓存维护失败')
  );
}

if (typeof window !== 'undefined') {
  if (window.requestIdleCallback) {
    window.requestIdleCallback(scheduleMetadataCleanup, { timeout: 5000 });
  } else {
    setTimeout(scheduleMetadataCleanup, 3000);
  }
}

export function getCacheClearEpoch() {
  return cacheClearEpoch;
}

export function getSourceCacheVersion() {
  return { clearEpoch: cacheClearEpoch, mutationSeq: sourceMutationSeq };
}

function shareDownload(task, signal) {
  task.consumers++;
  if (!signal) return task.download;
  const release = () => {
    if (--task.consumers === 0) task.controller.abort();
  };
  signal.addEventListener('abort', release, { once: true });
  return task.download.finally(() =>
    signal.removeEventListener('abort', release)
  );
}

export function cacheTrackSource(
  trackInfo,
  url,
  bitRate,
  from = 'netease',
  meta = {},
  signal
) {
  if (!process.env.IS_ELECTRON || signal?.aborted) return Promise.resolve(null);
  const id = cacheKey(trackInfo.id);
  const downloadKey =
    id +
    '!' +
    JSON.stringify([
      from,
      meta.level || bitRate,
      meta.ext || meta.mime || '',
      meta.lxScriptId || '',
      meta.lxScriptVersion || '',
      meta.contentVersion || '',
    ]);
  const { clearEpoch, mutationSeq } =
    meta.cacheVersion ?? getSourceCacheVersion();
  const wasInvalidated = () =>
    cacheClearEpoch !== clearEpoch ||
    (deletedSeqById.get(id) ?? 0) > mutationSeq;
  if (wasInvalidated()) return Promise.resolve(null);
  const pending = sourceDownloads.get(downloadKey);
  if (pending && !pending.controller.signal.aborted)
    return shareDownload(pending, signal);
  // 超时和账号撤销都要覆盖响应体读取，避免切换后继续下载大文件。
  const controller = new AbortController();
  const timeout = setTimeout(() => controller.abort(), 90000);
  const download = fetch(url, { signal: controller.signal })
    .then(async response => {
      if (!response.ok || controller.signal.aborted || wasInvalidated())
        return null;
      const length = Number(response.headers.get('content-length'));
      if (length > MAX_SINGLE_SOURCE_CACHE_BYTES) {
        controller.abort();
        return null;
      }
      const rawBlob = await response.blob();
      clearTimeout(timeout);
      if (
        controller.signal.aborted ||
        rawBlob.size === 0 ||
        rawBlob.size > MAX_SINGLE_SOURCE_CACHE_BYTES
      ) {
        return null;
      }
      if (
        response.status === 206 &&
        response.headers.get('content-range') !==
          `bytes 0-${rawBlob.size - 1}/${rawBlob.size}`
      )
        return null;
      const headerBuf = await rawBlob.slice(0, 65536).arrayBuffer();
      const contentType =
        response.headers.get('content-type') || rawBlob.type || meta.mime || '';
      const resolved = validateAndResolveAudioMime(
        contentType,
        headerBuf,
        meta.ext || '',
        url
      );
      if (!resolved) return null;

      const mime = resolved.mime || extToAudioMime(meta.ext);
      const ext = resolved.ext || normalizeExt(meta.ext);
      const level = String(meta.level || '')
        .trim()
        .toLowerCase();
      const typedBlob =
        mime && rawBlob.type !== mime
          ? rawBlob.slice(0, rawBlob.size, mime)
          : rawBlob;

      const record = {
        id: downloadKey,
        source: typedBlob,
        size: typedBlob.size,
        bitRate,
        from,
        mime,
        ext,
        level,
        lxScriptId: meta.lxScriptId || '',
        lxScriptVersion: meta.lxScriptVersion || '',
        createTime: Date.now(),
      };
      const written = await queueSourceWrite(async () => {
        if (controller.signal.aborted || wasInvalidated()) return false;
        const previous = await db.trackSources.get(record.id);
        if (controller.signal.aborted || wasInvalidated()) return false;
        await db.trackSources.put(record);
        tracksCacheBytes += record.size - getSourceByteSize(previous);
        if (!previous) tracksCacheCount++;
        persistSourceTotals();
        await deleteExcessCache();
        return true;
      });
      if (!written || wasInvalidated()) return null;
      return {
        cacheKey: downloadKey,
        trackID: trackInfo.id,
        bitRate,
        mime,
        ext,
        level,
        blob: typedBlob,
      };
    })
    .catch(error => {
      if (controller.signal.aborted) return null;
      throw error;
    })
    .finally(() => {
      clearTimeout(timeout);
      if (sourceDownloads.get(downloadKey)?.download === download) {
        sourceDownloads.delete(downloadKey);
      }
    });
  const task = { id, download, controller, consumers: 0 };
  sourceDownloads.set(downloadKey, task);
  return shareDownload(task, signal);
}

// 同一范围内包含过渡版单键和当前各来源、质量、编码与版本的记录。
function sourceVariants(key) {
  return db.trackSources
    .where('id')
    .between(key, key + '!\uffff', true, true)
    .toArray();
}

export async function getTrackSource(id, select) {
  const epoch = cacheClearEpoch;
  const key = cacheKey(id);
  const seq = sourceMutationSeq;
  await waitPendingClear();
  const records = await sourceVariants(key);
  if (
    !records.length ||
    cacheClearEpoch !== epoch ||
    deletedSeqById.get(key) > seq
  )
    return null;
  records.sort((a, b) => b.createTime - a.createTime);
  return select ? select(records) : records[0];
}

/** 将旧版的 ArrayBuffer 缓存迁移到 Blob，避免后续播放重复分配大块内存。 */
export function migrateTrackSourceToBlob(
  record,
  typedBlob,
  mime = '',
  ext = ''
) {
  if (!record || !(typedBlob instanceof Blob)) return Promise.resolve();
  return queueSourceWrite(async () => {
    const previous = await db.trackSources.get(record.id);
    if (
      !previous ||
      previous.createTime !== record.createTime ||
      previous.source instanceof Blob
    )
      return;
    await db.trackSources.put({
      ...previous,
      source: typedBlob,
      size: typedBlob.size,
      mime: mime || previous.mime || typedBlob.type || '',
      ext: ext || previous.ext || '',
    });
    tracksCacheBytes += typedBlob.size - getSourceByteSize(previous);
    persistSourceTotals();
  }).catch(() => {});
}

/** 解码失败时仅删除命中的版本。 */
export function deleteTrackSource(id, variant) {
  const key = cacheKey(id);
  if (variant && variant !== key && !variant.startsWith(key + '!'))
    return Promise.resolve();
  deletedSeqById.set(key, ++sourceMutationSeq);
  for (const [downloadKey, pending] of sourceDownloads) {
    if (pending.id !== key || (variant && variant !== downloadKey)) continue;
    pending.controller.abort();
    sourceDownloads.delete(downloadKey);
  }
  return queueSourceWrite(async () => {
    const records = variant
      ? [await db.trackSources.get(variant)].filter(Boolean)
      : await sourceVariants(key);
    if (!records.length) return;
    await db.trackSources.bulkDelete(records.map(record => record.id));
    for (const record of records) tracksCacheBytes -= getSourceByteSize(record);
    tracksCacheCount -= records.length;
    persistSourceTotals();
  });
}

export async function cacheTrackDetailsBulk(
  tracks,
  privileges,
  expectedClearEpoch = cacheClearEpoch
) {
  await waitPendingClear();
  if (expectedClearEpoch !== cacheClearEpoch) return;
  const onlineTracks = tracks.filter(
    track => track && track.id != null && !isLocalTrackId(track.id)
  );
  if (!onlineTracks.length) return;
  const updateTime = Date.now();
  return db.trackDetail
    .bulkPut(
      onlineTracks.map(track => {
        const normalizedId = normalizeTrackId(track.id);
        return {
          id: cacheKey(normalizedId),
          detail: track,
          privileges:
            privileges?.get(track.id) ?? privileges?.get(normalizedId),
          updateTime,
        };
      })
    )
    .then(scheduleMetadataCleanup)
    .catch(() => {});
}

export async function getTrackDetailFromCache(ids) {
  const epoch = cacheClearEpoch;
  await waitPendingClear();
  if (epoch !== cacheClearEpoch) return;
  const orderedIds = ids.map(normalizeTrackId).filter(Boolean);
  if (!orderedIds.length) return;
  if (orderedIds.some(isLocalTrackId)) return;
  const uniqueIds = [...new Set(orderedIds)];
  const records = await db.trackDetail.bulkGet(uniqueIds.map(cacheKey));
  if (epoch !== cacheClearEpoch) return;
  const matches = new Map();
  let oldestUpdateTime = Infinity;
  for (let i = 0; i < uniqueIds.length; i++) {
    const record = records[i];
    if (!record) return;
    matches.set(uniqueIds[i], record);
    oldestUpdateTime = Math.min(oldestUpdateTime, record.updateTime || 0);
  }
  return {
    songs: orderedIds.map(id => matches.get(id).detail),
    privileges: orderedIds.map(id => matches.get(id).privileges),
    updateTime: oldestUpdateTime === Infinity ? 0 : oldestUpdateTime,
  };
}

async function cacheMetadata(table, id, fields, epoch = cacheClearEpoch) {
  await waitPendingClear();
  if (epoch !== cacheClearEpoch) return;
  return table
    .put({ id: cacheKey(id), ...fields, updateTime: Date.now() })
    .then(scheduleMetadataCleanup)
    .catch(() => {});
}

async function readMetadata(table, id) {
  const epoch = cacheClearEpoch;
  const key = cacheKey(id);
  await waitPendingClear();
  const result = await table.get(key);
  if (epoch === cacheClearEpoch) return result;
}

export function cacheLyric(id, lyrics, expectedClearEpoch) {
  if (isLocalTrackId(id)) return Promise.resolve();
  return cacheMetadata(db.lyric, id, { lyrics }, expectedClearEpoch);
}

export function getLyricFromCache(id) {
  if (isLocalTrackId(id)) return Promise.resolve(undefined);
  return readMetadata(db.lyric, id);
}

export function cacheAlbum(id, album, expectedClearEpoch) {
  return cacheMetadata(db.album, id, { album }, expectedClearEpoch);
}

export async function getAlbumFromCache(id) {
  const result = await readMetadata(db.album, id);
  if (!result?.album) return;
  return { album: result.album, updateTime: result.updateTime || 0 };
}

export async function countDBSize() {
  await sourceWriteTail;
  await initSourceTotals();
  const native = await syncNativeCache();
  return {
    bytes: tracksCacheBytes + (native?.bytes || 0),
    length: tracksCacheCount + (native?.length || 0),
  };
}

export function clearDB() {
  invalidateCacheRequests();
  const op = queueSourceWrite(async () => {
    await db.transaction('rw', db.tables, () =>
      Promise.all(db.tables.map(table => table.clear()))
    );
    tracksCacheBytes = 0;
    tracksCacheCount = 0;
    persistSourceTotals();
    await syncNativeCache(true);
  });
  const pending = op
    .catch(() => {})
    .finally(() => {
      if (clearPending === pending) clearPending = null;
    });
  clearPending = pending;
  return op;
}
