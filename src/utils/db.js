import Dexie from 'dexie';
import store from '@/store';
import { fetchWithTimeout } from '@/utils/request';
import {
  extToAudioMime,
  normalizeExt,
  validateAndResolveAudioMime,
} from '@/utils/audioFormat';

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
let cacheClearEpoch = 0;
let sourceMutationSeq = 0;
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

async function deleteExcessCache() {
  const limit = store.state.settings.cacheLimit;
  if (limit === false) return;
  const maxBytes = Number(limit) * 1024 ** 2;
  let removedAny = false;
  while (tracksCacheBytes > maxBytes) {
    const batch = await db.trackSources
      .orderBy('createTime')
      .limit(16)
      .toArray();
    if (!batch.length) break;
    const keysToDelete = [];
    for (const item of batch) {
      if (tracksCacheBytes <= maxBytes) break;
      keysToDelete.push(item.id);
      tracksCacheBytes -= getSourceByteSize(item);
      tracksCacheCount--;
    }
    if (!keysToDelete.length) break;
    await db.trackSources.bulkDelete(keysToDelete);
    removedAny = true;
  }
  if (removedAny) persistSourceTotals();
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

function initCacheMaintenance() {
  queueSourceWrite(deleteExcessCache).catch(() => {});
  scheduleMetadataCleanup();
}

if (typeof window !== 'undefined') {
  if (window.requestIdleCallback) {
    window.requestIdleCallback(initCacheMaintenance, { timeout: 5000 });
  } else {
    setTimeout(initCacheMaintenance, 3000);
  }
}

export function getCacheClearEpoch() {
  return cacheClearEpoch;
}

export function getSourceCacheVersion() {
  return { clearEpoch: cacheClearEpoch, mutationSeq: sourceMutationSeq };
}

export function cacheTrackSource(
  trackInfo,
  url,
  bitRate,
  from = 'netease',
  meta = {}
) {
  if (!process.env.IS_ELECTRON) return Promise.resolve(null);
  const id = Number(trackInfo.id);
  const key = String(id);
  const downloadKey = JSON.stringify([
    key,
    from,
    meta.level || bitRate,
    meta.lxScriptId || '',
    meta.lxScriptVersion || '',
  ]);
  const { clearEpoch, mutationSeq } =
    meta.cacheVersion ?? getSourceCacheVersion();
  const wasInvalidated = () =>
    cacheClearEpoch !== clearEpoch ||
    (deletedSeqById.get(key) ?? 0) > mutationSeq;
  if (wasInvalidated()) return Promise.resolve(null);
  const pending = sourceDownloads.get(downloadKey);
  if (pending && !pending.wasInvalidated()) return pending.download;
  const name = trackInfo.name;
  const artist =
    (trackInfo.ar && trackInfo.ar[0]?.name) ||
    (trackInfo.artists && trackInfo.artists[0]?.name) ||
    'Unknown';
  // 使用 fetch + blob 让 Chromium 直接走磁盘/Blob 存储，避免 40-100MB FLAC ArrayBuffer 挤爆渲染进程 JS 堆，且具备超时保护
  const download = fetchWithTimeout(url, { method: 'GET' }, 90000)
    .then(async response => {
      if (!response.ok) return null;
      const rawBlob = await response.blob();
      if (
        !(rawBlob instanceof Blob) ||
        rawBlob.size === 0 ||
        rawBlob.size > MAX_SINGLE_SOURCE_CACHE_BYTES
      ) {
        return null;
      }
      const headerSlice = rawBlob.slice(0, Math.min(rawBlob.size, 65536));
      const headerBuf = await headerSlice.arrayBuffer();
      const contentType =
        response.headers?.get('content-type') ||
        rawBlob.type ||
        meta.mime ||
        '';
      const resolved = validateAndResolveAudioMime(
        contentType,
        headerBuf,
        meta.ext || '',
        url
      );
      if (!resolved) {
        console.warn(
          `[db.js] 跳过非音频响应缓存 👉 ${name} (Content-Type: ${contentType || 'unknown'}, size: ${rawBlob.size})`
        );
        return null;
      }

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
        id,
        source: typedBlob,
        size: typedBlob.size,
        bitRate,
        from,
        mime,
        ext,
        level,
        lxScriptId: meta.lxScriptId || '',
        lxScriptVersion: meta.lxScriptVersion || '',
        name,
        artist,
        createTime: Date.now(),
      };
      const written = await queueSourceWrite(async () => {
        if (wasInvalidated()) return false;
        const previous = await db.trackSources.get(record.id);
        if (wasInvalidated()) return false;
        await db.trackSources.put(record);
        tracksCacheBytes += record.size - getSourceByteSize(previous);
        if (!previous) tracksCacheCount++;
        persistSourceTotals();
        await deleteExcessCache();
        return true;
      });
      if (!written) return null;
      console.debug(
        `[debug][db.js] cached track 👉 ${name} by ${artist} (${mime || ext || 'audio'})`
      );
      return {
        trackID: trackInfo.id,
        bitRate,
        mime,
        ext,
        level,
        blob: typedBlob,
      };
    })
    .finally(() => {
      if (sourceDownloads.get(downloadKey)?.download === download) {
        sourceDownloads.delete(downloadKey);
      }
    });
  sourceDownloads.set(downloadKey, { download, wasInvalidated });
  return download;
}

export async function getTrackSource(id) {
  await waitPendingClear();
  const epoch = cacheClearEpoch;
  const track = await db.trackSources.get(Number(id));
  if (!track || cacheClearEpoch !== epoch) return null;
  console.debug(
    `[debug][db.js] get track from cache 👉 ${track.name} by ${track.artist}`
  );
  return track;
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

/** 删除指定歌曲的音源缓存（切换音质时使用，避免命中旧音质缓存） */
export function deleteTrackSource(id) {
  const numericId = Number(id);
  deletedSeqById.set(String(numericId), ++sourceMutationSeq);
  return queueSourceWrite(async () => {
    const previous = await db.trackSources.get(numericId);
    if (!previous) return;
    await db.trackSources.delete(numericId);
    tracksCacheBytes -= getSourceByteSize(previous);
    tracksCacheCount--;
    persistSourceTotals();
  });
}

export async function cacheTrackDetailsBulk(
  tracks,
  privileges,
  expectedClearEpoch
) {
  await waitPendingClear();
  if (expectedClearEpoch != null && expectedClearEpoch !== cacheClearEpoch)
    return;
  const updateTime = Date.now();
  return db.trackDetail
    .bulkPut(
      tracks.filter(Boolean).map(track => ({
        id: track.id,
        detail: track,
        privileges: privileges.get(track.id),
        updateTime,
      }))
    )
    .then(scheduleMetadataCleanup)
    .catch(() => {});
}

export async function getTrackDetailFromCache(ids) {
  await waitPendingClear();
  const epoch = cacheClearEpoch;
  const orderedIds = ids.map(String);
  const uniqueIds = [...new Set(orderedIds)];
  const primaryKeys = uniqueIds.map(id => {
    const number = Number(id);
    return String(number) === id && Number.isFinite(number) ? number : id;
  });
  const matches = new Map();
  const primaryRecords = await db.trackDetail.bulkGet(primaryKeys);
  const missedStringKeys = [];
  for (let i = 0; i < uniqueIds.length; i++) {
    const record = primaryRecords[i];
    if (record) {
      matches.set(uniqueIds[i], record);
    } else if (typeof primaryKeys[i] === 'number') {
      missedStringKeys.push(uniqueIds[i]);
    }
  }
  // 仅对未命中数字主键的条目回退查旧版字符串主键，避免每次查询翻倍
  if (missedStringKeys.length > 0) {
    for (const record of await db.trackDetail.bulkGet(missedStringKeys)) {
      if (record) matches.set(String(record.id), record);
    }
  }
  if (cacheClearEpoch !== epoch || matches.size !== uniqueIds.length) {
    return undefined;
  }
  const records = orderedIds.map(id => matches.get(id));
  let oldestUpdateTime = Infinity;
  for (const record of records) {
    const t = record.updateTime || 0;
    if (t < oldestUpdateTime) oldestUpdateTime = t;
  }
  return {
    songs: records.map(record => record.detail),
    privileges: records.map(record => record.privileges),
    updateTime: oldestUpdateTime === Infinity ? 0 : oldestUpdateTime,
  };
}

export async function cacheLyric(id, lyrics, expectedClearEpoch) {
  await waitPendingClear();
  if (expectedClearEpoch != null && expectedClearEpoch !== cacheClearEpoch)
    return;
  return db.lyric
    .put({
      id: Number(id),
      lyrics,
      updateTime: Date.now(),
    })
    .then(scheduleMetadataCleanup)
    .catch(() => {});
}

export async function getLyricFromCache(id) {
  await waitPendingClear();
  const epoch = cacheClearEpoch;
  const numeric = await db.lyric.get(Number(id));
  if (cacheClearEpoch !== epoch) return undefined;
  if (numeric) return numeric;
  const legacy = await db.lyric.get(String(id));
  if (cacheClearEpoch !== epoch) return undefined;
  return legacy;
}

export async function cacheAlbum(id, album, expectedClearEpoch) {
  await waitPendingClear();
  if (expectedClearEpoch != null && expectedClearEpoch !== cacheClearEpoch)
    return;
  return db.album
    .put({
      id: Number(id),
      album,
      updateTime: Date.now(),
    })
    .then(scheduleMetadataCleanup)
    .catch(() => {});
}

export async function getAlbumFromCache(id) {
  await waitPendingClear();
  const epoch = cacheClearEpoch;
  const result = await db.album.get(Number(id));
  if (cacheClearEpoch !== epoch || !result?.album) return undefined;
  return { album: result.album, updateTime: result.updateTime || 0 };
}

export async function countDBSize() {
  await sourceWriteTail;
  await initSourceTotals();
  return { bytes: tracksCacheBytes, length: tracksCacheCount };
}

export function clearDB() {
  cacheClearEpoch++;
  ++sourceMutationSeq;
  deletedSeqById.clear();
  const op = queueSourceWrite(async () => {
    await db.transaction('rw', db.tables, () =>
      Promise.all(db.tables.map(table => table.clear()))
    );
    tracksCacheBytes = 0;
    tracksCacheCount = 0;
    persistSourceTotals();
  });
  const pending = op
    .catch(() => {})
    .finally(() => {
      if (clearPending === pending) clearPending = null;
    });
  clearPending = pending;
  return op;
}
