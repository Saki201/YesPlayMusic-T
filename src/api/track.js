import store from '@/store';
import request from '@/utils/request';
import { getCookie } from '@/utils/auth';
import { mapTrackPlayableStatus } from '@/utils/common';
import { LEVEL_TO_BR, resolveQualityLevel } from '@/utils/audioFormat';
import {
  cacheTrackDetail,
  getTrackDetailFromCache,
  cacheLyric,
  getLyricFromCache,
} from '@/utils/db';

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

/**
 * 获取歌曲详情
 * 说明 : 调用此接口 , 传入音乐 id(支持多个 id, 用 , 隔开), 可获得歌曲详情(注意:歌曲封面现在需要通过专辑内容接口获取)
 * @param {string} ids - 音乐 id, 例如 ids=405998841,33894312
 */
export function getTrackDetail(ids) {
  const fetchLatest = () => {
    return request({
      url: '/song/detail',
      method: 'get',
      params: {
        ids,
      },
    }).then(data => {
      data.songs.map(song => {
        const privileges = data.privileges.find(t => t.id === song.id);
        cacheTrackDetail(song, privileges);
      });
      data.songs = mapTrackPlayableStatus(data.songs, data.privileges);
      return data;
    });
  };
  // 复用同一次刷新请求，避免缓存未命中时发双倍请求；
  // 后台刷新分支显式吞掉异常，避免触发全局 unhandledrejection 写 error.log
  const latestPromise = fetchLatest();
  latestPromise.catch(() => {});

  let idsInArray = [String(ids)];
  if (typeof ids === 'string') {
    idsInArray = ids.split(',');
  }

  return getTrackDetailFromCache(idsInArray).then(result => {
    if (result) {
      result.songs = mapTrackPlayableStatus(result.songs, result.privileges);
    }
    return result ?? latestPromise;
  });
}

const LYRIC_MEM_CACHE_MAX = 32;
const lyricMemCache = new Map();

function rememberLyric(id, data) {
  if (id == null || !data) return;
  const key = String(id);
  if (lyricMemCache.has(key)) {
    lyricMemCache.delete(key);
  } else if (lyricMemCache.size >= LYRIC_MEM_CACHE_MAX) {
    const firstKey = lyricMemCache.keys().next().value;
    lyricMemCache.delete(firstKey);
  }
  lyricMemCache.set(key, data);
}

/** 同步读取内存歌词缓存，供全屏歌词首次挂载第 0 帧即确定有词/无词布局，杜绝横向跳动 */
export function peekLyricCache(id) {
  if (id == null) return null;
  return lyricMemCache.get(String(id)) ?? null;
}

/**
 * 获取歌词
 * 说明 : 调用此接口 , 传入音乐 id 可获得对应音乐的歌词 ( 不需要登录 )
 * @param {number|string} id - 音乐 id
 */
export function getLyric(id) {
  if (String(id || '').startsWith('local:')) {
    if (!process.env.IS_TAURI) {
      const empty = { code: 200, lrc: { lyric: '' } };
      rememberLyric(id, empty);
      return Promise.resolve(empty);
    }
    return request({
      baseURL: '',
      url: '/local/lyric',
      method: 'get',
      params: { id },
    })
      .then(res => {
        rememberLyric(id, res);
        return res;
      })
      .catch(() => {
        const empty = { code: 200, lrc: { lyric: '' } };
        rememberLyric(id, empty);
        return empty;
      });
  }

  const fetchLatest = () => {
    return request({
      url: '/lyric/new',
      method: 'get',
      params: {
        id,
      },
    })
      .then(result => {
        const hasLyric =
          result?.yrc?.lyric || result?.lrc?.lyric || result?.tlyric?.lyric;
        if (hasLyric) {
          cacheLyric(id, result);
          rememberLyric(id, result);
          return result;
        }
        return request({
          url: '/lyric',
          method: 'get',
          params: { id },
        }).then(fallback => {
          cacheLyric(id, fallback);
          rememberLyric(id, fallback);
          return fallback;
        });
      })
      .catch(() =>
        request({
          url: '/lyric',
          method: 'get',
          params: { id },
        }).then(fallback => {
          cacheLyric(id, fallback);
          rememberLyric(id, fallback);
          return fallback;
        })
      );
  };

  const latestPromise = fetchLatest();
  latestPromise.catch(() => {});

  return getLyricFromCache(id).then(result => {
    if (result) {
      rememberLyric(id, result);
      return result;
    }
    return latestPromise;
  });
}

/**
 * 新歌速递
 * 说明 : 调用此接口 , 可获取新歌速递
 * @param {number} type - 地区类型 id, 对应以下: 全部:0 华语:7 欧美:96 日本:8 韩国:16
 */
export function topSong(type) {
  return request({
    url: '/top/song',
    method: 'get',
    params: {
      type,
    },
  });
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
  params.timestamp = new Date().getTime();
  return request({
    url: '/like',
    method: 'get',
    params,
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
function buildLoopbackCookieFallback() {
  const pairs = [];
  for (const key of ['MUSIC_U', '__csrf', 'NMTID', 'JSESSIONID-WYYY']) {
    const val = getCookie(key);
    if (val) pairs.push(`${key}=${val}`);
  }
  return pairs.join('; ');
}

function getProxyUrlForScrobble() {
  const proxy = store.state.settings?.proxyConfig || {};
  if (
    ['HTTP', 'HTTPS'].includes(proxy.protocol) &&
    proxy.server &&
    proxy.port
  ) {
    return `${proxy.protocol}://${proxy.server}:${proxy.port}`;
  }
  return '';
}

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
    cookie: buildLoopbackCookieFallback(),
    proxy: getProxyUrlForScrobble(),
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
