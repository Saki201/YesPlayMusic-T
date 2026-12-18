/**
 * 轻量曲目标识与展示元数据纯函数工具。
 * 无运行时/Store/Vue 副作用，供视图层、播放领域模块与存储层共同复用。
 */

/**
 * 判断曲目 ID 是否为本地曲目标识（以 `local:` 开头）。
 * @param {unknown} id
 * @returns {boolean}
 */
export function isLocalTrackId(id) {
  return typeof id === 'string' && id.startsWith('local:');
}

/**
 * 判断曲目对象是否为本地曲目。
 * @param {Record<string, any> | null | undefined} track
 * @returns {boolean}
 */
export function isLocalTrack(track) {
  return Boolean(track?._local || isLocalTrackId(track?.id));
}

/**
 * 格式化曲目歌手列表。
 * @param {Record<string, any> | null | undefined} track
 * @param {string} [separator]
 * @returns {string}
 */
export function formatTrackArtists(track, separator = ' / ') {
  const list = track?.ar || track?.artists;
  if (!Array.isArray(list)) return '';
  return list
    .map(artist => artist?.name)
    .filter(Boolean)
    .join(separator);
}

/**
 * 提取主歌手名称。
 * @param {Record<string, any> | null | undefined} track
 * @returns {string}
 */
export function getPrimaryArtistName(track) {
  return track?.ar?.[0]?.name || track?.artists?.[0]?.name || '';
}

/**
 * 提取专辑名称。
 * @param {Record<string, any> | null | undefined} track
 * @returns {string}
 */
export function getTrackAlbumName(track) {
  return track?.al?.name || track?.album?.name || '';
}

/**
 * 提取原始封面 URL。
 * @param {Record<string, any> | null | undefined} track
 * @returns {string}
 */
export function getTrackCoverUrl(track) {
  return track?.al?.picUrl || track?.album?.picUrl || '';
}
