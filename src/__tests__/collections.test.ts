import { beforeEach, describe, expect, it, vi } from 'vitest';
import { reactive } from 'vue';
import { CloudPages, PlaylistPages, filterTracks } from '@/collections/tracks';

const { getTrackDetail, cloudDisk } = vi.hoisted(() => ({
  getTrackDetail: vi.fn(),
  cloudDisk: vi.fn(),
}));
vi.mock('@/api/track', () => ({ getTrackDetail }));
vi.mock('@/api/user', () => ({ cloudDisk }));

const song = (id: number) => ({ id, name: '歌曲' + id });

beforeEach(() => {
  getTrackDetail.mockReset();
  cloudDisk.mockReset();
});

describe('歌单分页', () => {
  it('首屏显示 100 首时可播放完整歌单，翻页与搜索共享请求并找到第 180 首', async () => {
    const songs = Array.from({ length: 200 }, (_, i) => song(i + 1));
    const pages = reactive(
      new PlaylistPages({ trackIds: songs, tracks: songs.slice(0, 100) })
    );
    const player = { replacePlaylist: vi.fn() };
    pages.play(player, 7, pages.items, 0);
    expect(player.replacePlaylist).toHaveBeenCalledWith(
      songs.map(track => track.id),
      7,
      'playlist',
      1,
      0
    );
    const remaining = songs.slice(100);
    getTrackDetail.mockResolvedValue({ songs: remaining });
    await Promise.all([pages.load(), pages.load(true)]);
    expect(getTrackDetail).toHaveBeenCalledOnce();
    expect(getTrackDetail).toHaveBeenCalledWith(
      remaining.map(track => track.id).join(',')
    );
    expect(filterTracks(pages.items, '歌曲180')).toEqual([song(180)]);
    expect(pages.complete).toBe(true);
  });

  it('详情乱序或缺失时，全量和筛选播放都能定位第二次出现的同曲', async () => {
    const ids = [5, 99, 7, 5];
    const pages = reactive(new PlaylistPages({ trackIds: ids.map(song) }));
    getTrackDetail.mockResolvedValue({ songs: [song(7), song(5)] });
    await pages.load(true);
    expect(getTrackDetail).toHaveBeenCalledWith('5,99,7');
    expect(pages.items).toEqual([song(5), song(7), song(5)]);
    const player = { replacePlaylist: vi.fn() };
    pages.play(player, 8, pages.items, 2);
    pages.play(player, 8, filterTracks(pages.items, '歌曲5'), 1);
    expect(player.replacePlaylist.mock.calls).toEqual([
      [ids, 8, 'playlist', 5, 3],
      [[5, 5], 8, 'playlist', 5, 1],
    ]);
  });

  it('暂停后忽略迟到的页面，失败重试从首个未加载位置继续', async () => {
    const pages = reactive(
      new PlaylistPages({ trackIds: [1, 2].map(song), tracks: [song(1)] })
    );
    getTrackDetail
      .mockResolvedValueOnce({ songs: [song(2)] })
      .mockRejectedValueOnce(new Error('网络中断'))
      .mockResolvedValueOnce({ songs: [song(2)] });
    const stale = pages.load(true);
    pages.pause();
    await stale;
    expect(pages.items).toEqual([song(1)]);
    await pages.load(true);
    expect(pages.error).toBe('网络中断');
    expect(pages.loading).toBe(false);
    await pages.load(true);
    expect(getTrackDetail.mock.calls).toEqual([['2'], ['2'], ['2']]);
    expect(pages.items).toEqual([song(1), song(2)]);
    expect(pages.error).toBe('');
  });
});

describe('云盘分页', () => {
  it('无总数时重复页中断检索，发布已收到的歌曲并从重复页重试', async () => {
    const page = (songId: number, hasMore = true) => ({
      data: [{ songId }],
      hasMore,
    });
    cloudDisk
      .mockResolvedValueOnce(page(1))
      .mockResolvedValueOnce(page(2))
      .mockResolvedValueOnce(page(3))
      .mockResolvedValueOnce(page(3))
      .mockResolvedValueOnce(page(4, false));
    const pages = reactive(new CloudPages());
    await pages.load(true);
    expect(pages.error).toBe('云盘分页未返回新歌曲');
    expect(pages.items.map(track => track.id)).toEqual([1, 2, 3]);
    await pages.load(true);
    expect(cloudDisk.mock.calls.map(([params]) => params.offset)).toEqual([
      0, 1, 2, 3, 3,
    ]);
    expect(pages.items.map(track => track.id)).toEqual([1, 2, 3, 4]);
    expect(pages.complete).toBe(true);
  });

  it('跨页重复记录按原始页长推进，去重后仍能检索第 1001 首的上传信息', async () => {
    const rows = [
      ...Array.from({ length: 200 }, (_, i) => ({ songId: i + 1 })),
      { songId: '200' },
      ...Array.from({ length: 800 }, (_, i) => ({ songId: i + 201 })),
      {
        songId: 1001,
        songName: '海面',
        artist: '林川',
        album: '听潮',
        fileName: 'WAVE.flac',
        simpleSong: { id: 1001, name: '归途' },
      },
    ];
    cloudDisk.mockImplementation(async ({ offset, limit }) => ({
      data: rows.slice(offset, offset + limit),
      count: rows.length,
    }));
    const pages = reactive(new CloudPages());
    await pages.load(true);
    expect(cloudDisk.mock.calls.map(([page]) => page.offset)).toEqual([
      0, 200, 400, 600, 800, 1000,
    ]);
    expect(pages.items).toHaveLength(1001);
    expect(pages.complete).toBe(true);
    for (const term of ['归途', '海面', '林川', '听潮', ' wave.flac ']) {
      expect(filterTracks(pages.items, term)).toMatchObject([{ id: 1001 }]);
    }
  });
});
