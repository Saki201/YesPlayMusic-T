import { markRaw } from 'vue';
import { getTrackDetail } from '@/api/track';
import { cloudDisk } from '@/api/user';

const collator = new Intl.Collator('zh-Hans-CN');
const contains = (value, term) =>
  typeof value === 'string' && value.toLowerCase().includes(term);
function matchesArtists(artists, term) {
  if (!artists?.length) return false;
  if (artists.length > 1 && term.includes(' '))
    return contains(artists.map(artist => artist?.name).join(' '), term);
  return artists.some(artist => contains(artist?.name, term));
}

export function filterTracks(
  tracks,
  query,
  sort = 'default',
  direction = 'asc'
) {
  const term = query.trim().toLowerCase();
  const matches = term
    ? tracks.filter(
        track =>
          contains(track.name, term) ||
          contains(track.al?.name, term) ||
          matchesArtists(track.ar, term) ||
          contains(track.fileName, term) ||
          contains(track.songName, term) ||
          contains(track.artist, term) ||
          contains(track.albumName, term)
      )
    : tracks;
  if (sort === 'default') return matches;
  const ordered = term ? matches : matches.slice();
  const sign = direction === 'asc' ? 1 : -1;
  const field = track => (sort === 'artist' ? track.ar?.[0]?.name : track.name);
  return ordered.sort((a, b) => {
    if (sort === 'duration') return ((a.dt || 0) - (b.dt || 0)) * sign;
    return collator.compare(field(a) || '', field(b) || '') * sign;
  });
}

// 远端只按集合和游标取数据。关键词和排序只作用于当前快照，共用在途页。
class TrackPages {
  items = Object.freeze([]);
  buffered = markRaw([]);
  cursor = 0;
  total = null;
  complete = false;
  error = '';
  pending = null;
  exhaustive = false;
  generation = 0;

  get loading() {
    return Boolean(this.pending);
  }

  progress(matches) {
    if (this.complete)
      return matches === 0 ? '没有匹配的歌曲' : '共 ' + matches + ' 首';
    const count =
      this.total == null ? this.cursor : this.cursor + ' / ' + this.total;
    const label = this.error
      ? '加载中断'
      : this.loading
        ? matches == null
          ? '正在加载'
          : '正在检索'
        : '已加载';
    const progress = label + ' ' + count;
    if (matches == null || this.buffered.length) return progress;
    return progress + ' · 匹配 ' + matches + ' 首';
  }

  // 连续检索时按已显示数量成倍发布快照，避免每页都复制、筛选和排序全部曲目。
  publish() {
    if (!this.buffered.length) return;
    this.items = Object.freeze(this.items.concat(this.buffered));
    this.buffered.length = 0;
  }

  pause() {
    this.generation++;
    this.pending = null;
    this.exhaustive = false;
    this.publish();
  }

  load(all = false) {
    this.exhaustive = all;
    if (!this.complete && !this.pending) {
      this.error = '';
      this.pending = this.readPages(this.generation);
    }
    return this.pending;
  }

  async readPages(generation) {
    try {
      do {
        const page = await this.nextPage();
        if (generation !== this.generation) return;
        this.append(page);
        if (this.buffered.length >= this.items.length) this.publish();
      } while (this.exhaustive && !this.complete);
    } catch (err) {
      if (generation === this.generation)
        this.error = err.message || '加载歌曲失败';
    } finally {
      if (generation === this.generation) {
        this.publish();
        this.pending = null;
      }
    }
  }
}

// 游标按歌单中的原始位置推进。空详情标记为已查询，重复 ID 共享详情并保留各自位置。
export class PlaylistPages extends TrackPages {
  details = markRaw(new Map());
  positions = markRaw([]);
  constructor(playlist) {
    super();
    this.resetOrder(playlist.trackIds, playlist.tracks);
  }

  async nextPage() {
    const ids = new Set();
    for (let i = this.cursor; i < this.total && ids.size < 100; i++) {
      const id = String(this.ids[i]);
      if (!this.details.has(id)) ids.add(id);
    }
    const { songs } = await getTrackDetail([...ids].join(','));
    return { songs, ids };
  }

  append({ songs, ids }) {
    if (ids) for (const id of ids) this.details.set(id, null);
    for (const track of songs) {
      if (track) this.details.set(String(track.id), Object.freeze(track));
    }
    let end = this.cursor;
    while (end < this.total) {
      const track = this.details.get(String(this.ids[end]));
      if (track === undefined) break;
      if (track) {
        this.buffered.push(track);
        this.positions.push(end);
      }
      end++;
    }
    this.cursor = end;
    this.complete = end === this.total;
  }

  play(player, playlistId, rows, index) {
    const full = rows === this.items;
    const ids = full ? this.ids : rows.map(t => t.id);
    if (!ids.length) return;
    const start =
      index == null ? undefined : full ? this.positions[index] : index;
    player.replacePlaylist(ids, playlistId, 'playlist', ids[start], start);
  }

  remove(playlist, removed) {
    this.pause();
    playlist.trackIds = Object.freeze(
      playlist.trackIds.filter(row => !removed.has(String(row.id)))
    );
    playlist.trackCount = playlist.trackIds.length;
    this.resetOrder(playlist.trackIds);
    for (const id of removed) this.details.delete(id);
  }

  resetOrder(trackIds, songs = []) {
    this.ids = Object.freeze(trackIds.map(row => row.id));
    this.total = this.ids.length;
    this.positions.length = 0;
    this.cursor = 0;
    this.items = Object.freeze([]);
    this.append({ songs });
    this.publish();
  }
}

const CLOUD_PAGE_SIZE = 200;

// 云盘上传记录可能没有匹配的在线歌曲。将可检索字段投影为列表的统一曲目格式。
function cloudTrack(row, id) {
  const song = row.simpleSong;
  return Object.freeze({
    ...song,
    id,
    name: song?.name || row.songName || row.fileName,
    ar: song?.ar?.length ? song.ar : [{ name: row.artist || '' }],
    al: song?.al || { name: row.album || '' },
    fileName: row.fileName,
    songName: row.songName,
    artist: row.artist,
    albumName: row.album,
    playable: song?.playable ?? true,
  });
}

export class CloudPages extends TrackPages {
  seen = markRaw(new Set());

  async nextPage() {
    const result = await cloudDisk({
      limit: CLOUD_PAGE_SIZE,
      offset: this.cursor,
    });
    if (!Array.isArray(result.data))
      throw new Error(result.message || '获取云盘失败');
    return result;
  }

  append({ data, count, hasMore }) {
    const end = this.cursor + data.length;
    const total = count == null ? this.total : Number(count);
    const more =
      hasMore ??
      (total != null ? end < total : data.length === CLOUD_PAGE_SIZE);
    const previousSize = this.seen.size;
    for (const row of data) {
      const id = row?.songId ?? row?.simpleSong?.id;
      if (id == null || this.seen.has(String(id))) continue;
      this.seen.add(String(id));
      this.buffered.push(cloudTrack(row, id));
    }
    // 有明确剩余范围时允许整页重叠，缺少边界时避免永远请求同一批记录。
    const canAdvance = data.length && total != null && end < total;
    if (more && !canAdvance && this.seen.size === previousSize)
      throw new Error('云盘分页未返回新歌曲');
    this.total = total;
    this.complete = !more;
    this.cursor = end;
  }
}
