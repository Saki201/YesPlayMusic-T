import store from '@/store';
import { lyricText } from '@/utils/lyrics';
import request from '@/utils/request';
import { isTauriEnv } from '@/utils/platformAdapter';
import { buildSessionCookie } from '@/utils/auth';
import { resolveOfficialTrack } from '@/playback/client/host';
import { mapTrackPlayableStatus } from '@/utils/common';
import { LEVEL_TO_BR, resolveQualityLevel } from '@/utils/audioFormat';
import {
  cacheTrackDetailsBulk,
  getTrackDetailFromCache,
  cacheLyric,
  getLyricFromCache,
  getCacheClearEpoch,
  getPlaybackCacheScope,
} from '@/utils/db';
import {
  createScopedRequestCache,
  isLocalTrackId,
  normalizeTrackDetailRequest,
  normalizeTrackId,
} from '@/utils/requestCache';

/**
 * 获取音乐 url
 * 优先请求 /api/song/url/v1（按 standard / higher / exhigh / lossless / hires 标准 level），
 * 若接口异常或未返回有效播放链接，再回退旧接口 /song/url。
 * !!!未登录状态返回试听片段(返回字段包含被截取的正常歌曲的开始时间和结束时间)
 * @param {string|number} id - 音乐的 id，例如 id=405998841,33894312
 * @param {string|number|null} [levelOverride] - 可选覆盖音质/level（用于降级重试）
 */
export async function getMP3(id, levelOverride = null) {
  const level = resolveQualityLevel(
    levelOverride ?? store.state.settings?.musicQuality ?? 'auto'
  );
  const fallbackBr = LEVEL_TO_BR[level] || '320000';
  if (process.env.IS_TAURI) {
    const native = resolveOfficialTrack({
      id: String(id),
      level,
      fallbackBr: String(fallbackBr),
      cacheAudio: Boolean(store.state.settings.automaticallyCacheSongs),
      realIp:
        process.env.VUE_APP_REAL_IP ||
        (store.state.settings.enableRealIP
          ? store.state.settings.realIP
          : null),
    });
    if (native) return native;
  }

  try {
    const res = await request({
      url: '/song/url/v1',
      method: 'get',
      params: {
        id,
        level,
      },
    });
    if (
      Array.isArray(res?.data) &&
      res.data.some(item => item && typeof item.url === 'string' && item.url)
    ) {
      return res;
    }
  } catch (err) {
    console.warn(
      `[track.js] /song/url/v1 请求失败(level=${level})，回退旧 /song/url`,
      err
    );
  }

  return request({
    url: '/song/url',
    method: 'get',
    params: {
      id,
      br: fallbackBr,
    },
  });
}

const TRACK_DETAIL_TTL_MS = 15 * 60 * 1000;
const TRACK_DETAIL_MEM_CACHE_MAX = 64;
const trackDetailCache = createScopedRequestCache({
  namespace: 'trackDetail',
  maxEntries: TRACK_DETAIL_MEM_CACHE_MAX,
  ttlMs: TRACK_DETAIL_TTL_MS,
  getScope: getPlaybackCacheScope,
  getEpoch: getCacheClearEpoch,
  isCacheable: data => Array.isArray(data?.songs),
});

function projectTrackDetailResponse(data, orderedIds) {
  if (!data || !Array.isArray(data.songs)) {
    return { songs: [], privileges: [] };
  }
  const songById = new Map();
  const privilegeById = new Map();
  for (const song of data.songs) {
    if (song && song.id != null) {
      songById.set(normalizeTrackId(song.id), song);
    }
  }
  for (const privilege of data.privileges || []) {
    if (privilege && privilege.id != null) {
      privilegeById.set(normalizeTrackId(privilege.id), privilege);
    }
  }
  const songs = [];
  const privileges = [];
  for (const id of orderedIds) {
    const song = songById.get(id);
    if (!song) continue;
    // 列表会冻结歌曲对象，可播放状态投影还会合并权限，缓存中保留原始响应。
    const copy = { ...song };
    if (song.privilege) copy.privilege = { ...song.privilege };
    songs.push(copy);
    const privilege = privilegeById.get(id);
    if (privilege !== undefined) {
      privileges.push({ ...privilege });
    }
  }
  return {
    ...data,
    songs: mapTrackPlayableStatus(songs, privileges),
    privileges,
  };
}

/**
 * 获取歌曲详情（带 TTL 缓存与并发请求去重，缓存新鲜时跳过冗余网络请求）
 * @param {string|number} ids - 音乐 id, 例如 ids=405998841,33894312
 */
export function getTrackDetail(ids) {
  const normalized = normalizeTrackDetailRequest(ids);
  if (!normalized.orderedIds.length || normalized.allLocal) {
    return Promise.resolve({ songs: [], privileges: [] });
  }
  const requestIds = normalized.onlineIds;
  const canonicalOnlineKey = requestIds.join(',');

  return trackDetailCache
    .resolve({
      key: canonicalOnlineKey,
      readPersistent: async () => {
        const record = await getTrackDetailFromCache(requestIds);
        if (!record) return null;
        return {
          data: record,
          updateTime: record.updateTime || 0,
        };
      },
      writePersistent: (data, epoch) => {
        const privilegeById = new Map(
          (data.privileges || [])
            .filter(Boolean)
            .map(item => [normalizeTrackId(item.id), item])
        );
        return cacheTrackDetailsBulk(data.songs, privilegeById, epoch);
      },
      fetcher: async () => {
        const data = await request({
          url: '/song/detail',
          method: 'get',
          params: { ids: canonicalOnlineKey },
        });
        if (!Array.isArray(data?.songs)) {
          throw new Error(data?.message || data?.msg || '未获取到歌曲详情');
        }
        return data;
      },
      staleWhileRevalidate: true,
    })
    .then(data => projectTrackDetailResponse(data, normalized.orderedIds));
}

const LYRIC_MEM_CACHE_MAX = 32;
const LYRIC_TTL_MS = 15 * 60 * 1000;
const EMPTY_LYRIC_TTL_MS = 30_000;
const hasLyrics = result =>
  Boolean(lyricText(result?.yrc) || lyricText(result?.lrc));
const lyricTtl = result =>
  hasLyrics(result) ? LYRIC_TTL_MS : EMPTY_LYRIC_TTL_MS;
const lyricCache = createScopedRequestCache({
  namespace: 'lyric',
  maxEntries: LYRIC_MEM_CACHE_MAX,
  ttlMs: LYRIC_TTL_MS,
  getTtl: lyricTtl,
  getScope: getPlaybackCacheScope,
  getEpoch: getCacheClearEpoch,
  isCacheable: data => Boolean(data && typeof data === 'object'),
});

/** 同步读取内存歌词缓存，供全屏歌词首次挂载第 0 帧即确定有词/无词布局，杜绝横向跳动 */
export function peekLyricCache(id) {
  const normalizedId = normalizeTrackId(id);
  if (!normalizedId) return null;
  return lyricCache.peek(normalizedId, {
    isLocal: isLocalTrackId(normalizedId),
    allowStale: true,
  });
}

/**
 * 获取歌词
 * 说明 : 调用此接口 , 传入音乐 id 可获得对应音乐的歌词 ( 不需要登录 )
 * @param {number|string} id - 音乐 id
 */
export function getLyric(id, { reloadLocal = false } = {}) {
  const normalizedId = normalizeTrackId(id);
  const empty = { code: 200, lrc: { lyric: '' } };
  if (!normalizedId) return Promise.resolve(empty);
  const local = isLocalTrackId(normalizedId);
  if (local && !isTauriEnv()) return Promise.resolve(empty);

  return lyricCache.resolve({
    key: normalizedId,
    isLocal: local,
    bypassCache: local,
    bypassInflight: local && reloadLocal,
    readPersistent: local
      ? null
      : async () => {
          const record = await getLyricFromCache(normalizedId);
          if (!record || !hasLyrics(record.lyrics)) return null;
          return {
            data: record.lyrics,
            updateTime: record.updateTime || 0,
          };
        },
    writePersistent: local
      ? null
      : (data, epoch) => {
          if (hasLyrics(data)) {
            return cacheLyric(normalizedId, data, epoch);
          }
          return undefined;
        },
    fetcher: async ({ beginEndpointFallback }) => {
      if (local) {
        const result = await request({
          baseURL: '',
          url: '/local/lyric',
          method: 'get',
          params: { id: normalizedId },
          headers: reloadLocal ? { 'Cache-Control': 'no-cache' } : undefined,
        });
        return result || empty;
      }
      let result = await request({
        url: '/lyric/new',
        method: 'get',
        params: { id: normalizedId },
      }).catch(() => null);
      if (!hasLyrics(result)) {
        if (!beginEndpointFallback()) return empty;
        result = await request({
          url: '/lyric',
          method: 'get',
          params: { id: normalizedId },
        });
      }
      return result || empty;
    },
    fallbackValue: () => ({ code: 200, lrc: { lyric: '' } }),
    staleWhileRevalidate: !local,
  });
}

export function getTrackCacheMetrics() {
  return {
    trackDetail: trackDetailCache.getMetrics(),
    lyric: lyricCache.getMetrics(),
  };
}

export function resetTrackCacheMetrics() {
  trackDetailCache.resetMetrics();
  lyricCache.resetMetrics();
}

export function clearTrackMemoryCaches() {
  trackDetailCache.clear();
  lyricCache.clear();
}

/**
 * 喜欢音乐
 * 说明 : 调用此接口 , 传入音乐 id, 可喜欢该音乐
 * - id - 歌曲 id
 * - like - 默认为 true 即喜欢 , 若传 false, 则取消喜欢
 * @param {Object} params
 * @param {number} params.id
 * @param {boolean=} [params.like]
 */
export function likeATrack(params) {
  return request({
    url: '/like',
    method: 'get',
    params: {
      ...params,
      timestamp: Date.now(),
    },
  });
}

/**
 * 听歌打卡
 * 说明 : 调用此接口 , 传入音乐 id, 来源 id，歌曲时间 time，更新听歌排行数据
 * - id - 歌曲 id
 * - sourceid - 歌单或专辑 id
 * - time - 歌曲播放时间,单位为秒
 * @param {Object} params
 * @param {number} params.id
 * @param {number} params.sourceid
 * @param {number=} params.time
 */
function buildScrobblePostBody(params) {
  return {
    ...params,
    id: Number(params.id) || 0,
    sourceid: params.sourceid != null ? String(params.sourceid) : '',
    time: Number(params.time) || 0,
    total: Number(params.total) || 0,
    bitrate: Number(params.bitrate) || 0,
    fee: Number(params.fee) || 0,
    vipType: params.vipType != null ? String(params.vipType) : '',
    cookie: buildSessionCookie(),
  };
}

export function scrobble(params) {
  if (process.env.IS_TAURI) {
    return request({
      baseURL: '',
      url: '/scrobble-eapi',
      method: 'post',
      data: buildScrobblePostBody(params),
    });
  }
  const query = {
    ...params,
    timestamp: new Date().getTime(),
  };
  return request({
    url: '/scrobble',
    method: 'get',
    params: query,
  });
}

export function scrobbleBeacon(params) {
  if (
    !process.env.IS_TAURI ||
    typeof navigator === 'undefined' ||
    typeof navigator.sendBeacon !== 'function'
  ) {
    return false;
  }
  try {
    const blob = new Blob([JSON.stringify(buildScrobblePostBody(params))], {
      type: 'application/json',
    });
    return navigator.sendBeacon('/scrobble-eapi', blob);
  } catch (_) {
    return false;
  }
}
