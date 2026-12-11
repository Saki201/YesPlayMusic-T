import request from '@/utils/request';
import { mapTrackPlayableStatus } from '@/utils/common';
import { cacheAlbum, getAlbumFromCache, getCacheClearEpoch } from '@/utils/db';

const ALBUM_TTL_MS = 30 * 60 * 1000;
const albumRequests = new Map();

/**
 * 获取专辑内容（带 TTL 缓存与并发请求去重）
 * @param {number} id
 */
export function getAlbum(id) {
  const key = String(id);
  const clearEpoch = getCacheClearEpoch();
  const pending = albumRequests.get(key);
  if (pending && pending.clearEpoch === clearEpoch) {
    return pending.promise;
  }

  const fetchLatest = () =>
    request({
      url: '/album',
      method: 'get',
      params: { id },
    }).then(data => {
      cacheAlbum(id, data, clearEpoch);
      data.songs = mapTrackPlayableStatus(data.songs);
      return data;
    });

  const promise = getAlbumFromCache(id)
    .catch(() => undefined)
    .then(entry => {
      if (entry?.album) {
        entry.album.songs = mapTrackPlayableStatus(entry.album.songs);
        if (Date.now() - entry.updateTime >= ALBUM_TTL_MS) {
          fetchLatest().catch(() => {});
        }
        return entry.album;
      }
      return fetchLatest();
    })
    .finally(() => {
      if (albumRequests.get(key)?.promise === promise) {
        albumRequests.delete(key);
      }
    });

  albumRequests.set(key, { promise, clearEpoch });
  return promise;
}

/**
 * 全部新碟
 * 说明 : 登录后调用此接口 ,可获取全部新碟
 * - limit - 返回数量 , 默认为 30
 * - offset - 偏移数量，用于分页 , 如 :( 页数 -1)*30, 其中 30 为 limit 的值 , 默认为 0
 * - area - ALL:全部,ZH:华语,EA:欧美,KR:韩国,JP:日本
 * @param {Object} params
 * @param {number} params.limit
 * @param {number=} params.offset
 * @param {string} params.area
 */
export function newAlbums(params) {
  return request({
    url: '/album/new',
    method: 'get',
    params,
  });
}

/**
 * 专辑动态信息
 * 说明 : 调用此接口 , 传入专辑 id, 可获得专辑动态信息,如是否收藏,收藏数,评论数,分享数
 * - id - 专辑id
 * @param {number} id
 */
export function albumDynamicDetail(id) {
  return request({
    url: '/album/detail/dynamic',
    method: 'get',
    params: { id, timestamp: new Date().getTime() },
  });
}

/**
 * 收藏/取消收藏专辑
 * 说明 : 调用此接口,可收藏/取消收藏专辑
 * - id - 返专辑 id
 * - t - 1 为收藏,其他为取消收藏
 * @param {Object} params
 * @param {number} params.id
 * @param {number} params.t
 */
export function likeAAlbum(params) {
  return request({
    url: '/album/sub',
    method: 'post',
    params,
  });
}
