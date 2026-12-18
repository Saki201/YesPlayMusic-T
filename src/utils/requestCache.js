/**
 * 统一请求缓存与 Key 规范化模块
 * 提供并发去重、TTL 过期、有界 LRU 淘汰、错误回退、账号/本地隔离及可观测指标。
 */

import { isLocalTrackId as isLocalId } from '@/playback/trackId';

export function normalizeTrackId(id) {
  if (id == null) return '';
  return String(id).trim();
}

export function isLocalTrackId(id) {
  return isLocalId(normalizeTrackId(id));
}

export function normalizeScope(scope) {
  const normalized = scope == null ? '' : String(scope).trim();
  return normalized || 'guest';
}

export function normalizeTrackDetailRequest(ids) {
  const rawList = Array.isArray(ids)
    ? ids
    : String(ids ?? '')
        .split(',')
        .map(item => item.trim());
  const orderedIds = rawList.map(normalizeTrackId).filter(Boolean);
  const uniqueIds = [...new Set(orderedIds)];
  const sortedUniqueIds = [...uniqueIds].sort((a, b) =>
    a < b ? -1 : a > b ? 1 : 0
  );
  const localIds = sortedUniqueIds.filter(isLocalTrackId);
  const onlineIds = sortedUniqueIds.filter(id => !isLocalTrackId(id));
  return {
    orderedIds,
    uniqueIds,
    sortedUniqueIds,
    canonicalKey: sortedUniqueIds.join(','),
    localIds,
    onlineIds,
    hasLocal: localIds.length > 0,
    allLocal: sortedUniqueIds.length > 0 && onlineIds.length === 0,
  };
}

export function buildScopedCacheKey({
  namespace,
  scope = 'guest',
  key,
  isLocal = false,
}) {
  const ns = String(namespace || 'default').trim();
  const normalizedKey = normalizeTrackId(key);
  if (!normalizedKey) return '';
  if (isLocal) {
    return `${ns}:local:${normalizedKey}`;
  }
  return `${ns}:${normalizeScope(scope)}:${normalizedKey}`;
}

function createEmptyMetrics() {
  return {
    requests: 0,
    memoryHits: 0,
    persistentHits: 0,
    staleHits: 0,
    misses: 0,
    deduped: 0,
    networkRequests: 0,
    networkErrors: 0,
    endpointFallbacks: 0,
    fallbacks: 0,
    evictions: 0,
  };
}

/**
 * 创建带作用域隔离、有界 LRU、TTL 过期、并发去重与错误回退的统一请求缓存。
 */
export function createScopedRequestCache({
  namespace,
  maxEntries = 64,
  ttlMs = 15 * 60 * 1000,
  getTtl = null,
  getScope = () => 'guest',
  getEpoch = () => 0,
  now = () => Date.now(),
  isCacheable = value => value != null,
} = {}) {
  const memory = new Map();
  const inflight = new Map();
  const metrics = createEmptyMetrics();

  function resolveTtl(value) {
    const resolved = typeof getTtl === 'function' ? getTtl(value) : ttlMs;
    return typeof resolved === 'number' && resolved >= 0 ? resolved : ttlMs;
  }

  function scopedKey(key, { isLocal = false, scope } = {}) {
    return buildScopedCacheKey({
      namespace,
      scope: scope ?? getScope(),
      key,
      isLocal,
    });
  }

  function touchEntry(fullKey, entry) {
    if (memory.has(fullKey)) {
      memory.delete(fullKey);
    } else if (memory.size >= maxEntries) {
      const oldestKey = memory.keys().next().value;
      if (oldestKey !== undefined) {
        memory.delete(oldestKey);
        metrics.evictions++;
      }
    }
    memory.set(fullKey, entry);
  }

  function getMemoryEntry(fullKey, epoch) {
    const entry = memory.get(fullKey);
    if (!entry) return null;
    if (entry.epoch !== epoch) {
      memory.delete(fullKey);
      return null;
    }
    return entry;
  }

  function isFresh(entry, timestamp) {
    if (!entry) return false;
    return timestamp - entry.updateTime < resolveTtl(entry.data);
  }

  function peek(key, { isLocal = false, scope, allowStale = false } = {}) {
    const fullKey = scopedKey(key, { isLocal, scope });
    if (!fullKey) return null;
    const epoch = getEpoch();
    const entry = getMemoryEntry(fullKey, epoch);
    if (!entry) return null;
    if (!allowStale && !isFresh(entry, now())) {
      return null;
    }
    touchEntry(fullKey, entry);
    return entry.data;
  }

  function set(
    key,
    data,
    { isLocal = false, scope, epoch = getEpoch(), updateTime = now() } = {}
  ) {
    if (!isCacheable(data)) return;
    if (epoch !== getEpoch()) return;
    const fullKey = scopedKey(key, { isLocal, scope });
    if (!fullKey) return;
    touchEntry(fullKey, { data, updateTime, epoch });
  }

  function clear() {
    memory.clear();
    inflight.clear();
  }

  function resetMetrics() {
    Object.assign(metrics, createEmptyMetrics());
  }

  function getMetrics() {
    const requests = metrics.requests;
    const totalHits = metrics.memoryHits + metrics.persistentHits;
    return {
      ...metrics,
      size: memory.size,
      maxEntries,
      hitRate: requests > 0 ? totalHits / requests : 0,
      fallbackRate: requests > 0 ? metrics.fallbacks / requests : 0,
      dedupRate: requests > 0 ? metrics.deduped / requests : 0,
    };
  }

  async function resolve({
    key,
    isLocal = false,
    scope = getScope(),
    bypassCache = false,
    bypassInflight = false,
    readPersistent = null,
    writePersistent = null,
    fetcher,
    fallbackValue = null,
    staleWhileRevalidate = true,
  }) {
    metrics.requests++;
    const epoch = getEpoch();
    const fullKey = scopedKey(key, { isLocal, scope });
    if (!fullKey) {
      return typeof fallbackValue === 'function'
        ? fallbackValue()
        : fallbackValue;
    }

    if (!bypassInflight) {
      const pending = inflight.get(fullKey);
      if (pending && pending.epoch === epoch) {
        metrics.deduped++;
        return pending.promise;
      }
    }

    const memEntry = bypassCache ? null : getMemoryEntry(fullKey, epoch);
    const currentNow = now();
    if (memEntry && isFresh(memEntry, currentNow)) {
      metrics.memoryHits++;
      touchEntry(fullKey, memEntry);
      return memEntry.data;
    }

    // 只有本次请求仍拥有该缓存键，才允许写回。刷新和清除都会撤销旧请求。
    const current = () =>
      inflight.get(fullKey)?.promise === promise && epoch === getEpoch();
    let backgroundRefresh = null;

    // 接口切换会多发一次请求，和最终返回过期数据或空值分别计数。
    const beginEndpointFallback = () => {
      if (!current()) return false;
      metrics.endpointFallbacks++;
      metrics.networkRequests++;
      return true;
    };
    const runFetch = async staleCandidate => {
      metrics.networkRequests++;
      try {
        const freshData = await fetcher({
          epoch,
          fullKey,
          beginEndpointFallback,
        });
        if (current() && isCacheable(freshData)) {
          set(key, freshData, { isLocal, scope, epoch, updateTime: now() });
          if (typeof writePersistent === 'function') {
            Promise.resolve()
              .then(() => writePersistent(freshData, epoch))
              .catch(() => {});
          }
        }
        return freshData;
      } catch (error) {
        metrics.networkErrors++;
        if (staleCandidate != null) {
          metrics.fallbacks++;
          return staleCandidate;
        }
        if (typeof fallbackValue === 'function') {
          metrics.fallbacks++;
          return fallbackValue(error);
        }
        if (fallbackValue !== null && fallbackValue !== undefined) {
          metrics.fallbacks++;
          return fallbackValue;
        }
        throw error;
      }
    };

    const load = async () => {
      let cachedEntry = memEntry;
      let fromPersistent = false;
      if (
        !cachedEntry &&
        !bypassCache &&
        typeof readPersistent === 'function'
      ) {
        const persisted = await Promise.resolve()
          .then(() => readPersistent(epoch))
          .catch(() => null);
        if (epoch !== getEpoch()) {
          throw new Error('STALE_SESSION');
        }
        if (persisted && isCacheable(persisted.data)) {
          cachedEntry = {
            data: persisted.data,
            updateTime: persisted.updateTime || 0,
            epoch,
          };
          fromPersistent = true;
        }
      }

      if (cachedEntry && current()) {
        const fresh = isFresh(cachedEntry, now());
        if (fresh || staleWhileRevalidate) {
          if (fromPersistent) metrics.persistentHits++;
          else metrics.memoryHits++;
          touchEntry(fullKey, cachedEntry);
          if (!fresh) {
            metrics.staleHits++;
            backgroundRefresh = runFetch(cachedEntry.data).catch(() => {});
          }
          return cachedEntry.data;
        }
      }
      metrics.misses++;
      return runFetch(cachedEntry?.data ?? null);
    };

    const forgetInflight = () => {
      if (inflight.get(fullKey)?.promise === promise) {
        inflight.delete(fullKey);
      }
    };

    const promise = Promise.resolve()
      .then(load)
      .finally(() => {
        if (backgroundRefresh) {
          backgroundRefresh.then(forgetInflight);
        } else {
          forgetInflight();
        }
      });

    inflight.set(fullKey, { promise, epoch });
    return promise;
  }

  return {
    scopedKey,
    peek,
    set,
    resolve,
    clear,
    getMetrics,
    resetMetrics,
  };
}
