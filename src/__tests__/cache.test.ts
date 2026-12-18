import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  cacheAlbum,
  cacheLyric,
  cacheTrackDetailsBulk,
  cacheTrackSource,
  clearDB,
  countDBSize,
  deleteTrackSource,
  getAlbumFromCache,
  getCacheClearEpoch,
  getLyricFromCache,
  getSourceCacheVersion,
  getTrackDetailFromCache,
  getTrackSource,
  setPlaybackCacheScope,
} from '@/utils/db';

const { tables, request } = vi.hoisted(() => {
  function table() {
    const rows = new Map();
    return {
      rows,
      count: async () => rows.size,
      each: async (fn: () => void) => rows.forEach(fn),
      clear: async () => rows.clear(),
      get: async (key: string) => rows.get(key),
      where: () => ({
        between: (lower: string, upper: string) => ({
          toArray: async () =>
            [...rows.values()].filter(({ id }) => id >= lower && id <= upper),
        }),
      }),
      bulkDelete: async (keys: string[]) =>
        keys.forEach(key => rows.delete(key)),
      put: async (row: { id: string }) => rows.set(row.id, row),
      bulkPut: async (batch: { id: string }[]) =>
        batch.forEach(row => rows.set(row.id, row)),
      bulkGet: async (keys: string[]) => keys.map(key => rows.get(key)),
    };
  }
  return {
    tables: {
      trackSources: table(),
      trackDetail: table(),
      lyric: table(),
      album: table(),
    },
    request: vi.fn(),
  };
});

vi.mock('dexie', () => ({
  default: class {
    constructor() {
      Object.assign(this, tables);
    }
    tables = Object.values(tables);
    version() {
      return { stores: () => ({ upgrade() {} }) };
    }
    transaction(_mode: string, _tables: unknown[], run: () => void) {
      return run();
    }
  },
}));
vi.mock('@/store', () => ({
  default: { state: { settings: { cacheLimit: false } } },
}));

beforeEach(async () => {
  vi.useFakeTimers();
  vi.stubEnv('IS_ELECTRON', 'true');
  request.mockImplementation(
    async () =>
      new Response('RIFF0000WAVE', {
        headers: { 'Content-Type': 'audio/wav' },
      })
  );
  vi.stubGlobal('fetch', request);
  vi.stubGlobal('localStorage', { getItem: () => null, setItem() {} });
  setPlaybackCacheScope('guest');
  await clearDB();
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.unstubAllEnvs();
  request.mockReset();
});

describe('播放缓存的账号边界', () => {
  it('同一首歌的权限、歌词和专辑按账号复用，重复歌曲保留原顺序', async () => {
    setPlaybackCacheScope('account-7');
    const tracks = [{ id: 1 }, { id: 2 }];
    const privileges = new Map([[1, { pl: 320000 }]]);
    await cacheTrackDetailsBulk(tracks, privileges);
    await cacheLyric(1, { tag: 'A' });
    await cacheAlbum(1, { name: 'A' });
    for (const scope of ['guest', 'username-7', 'account-8']) {
      setPlaybackCacheScope(scope);
      expect(await getTrackDetailFromCache([1])).toBeUndefined();
      expect(await getLyricFromCache(1)).toBeUndefined();
      expect(await getAlbumFromCache(1)).toBeUndefined();
    }
    await cacheLyric(1, { tag: 'B' });
    setPlaybackCacheScope('account-7');
    expect(await getTrackDetailFromCache(['1', 2, 1])).toMatchObject({
      songs: [tracks[0], tracks[1], tracks[0]],
      privileges: [privileges.get(1), undefined, privileges.get(1)],
    });
    expect(await getLyricFromCache('1')).toMatchObject({
      lyrics: { tag: 'A' },
    });
    expect(await getAlbumFromCache(1)).toMatchObject({ album: { name: 'A' } });
  });

  it('切换后再登录原账号，旧请求仍失效，同账号重复设置保留当前请求', async () => {
    setPlaybackCacheScope('account-7');
    const epoch = getCacheClearEpoch();
    setPlaybackCacheScope('account-7');
    expect(getCacheClearEpoch()).toBe(epoch);
    await cacheLyric(1, { tag: 'A' }, epoch);
    const read = getLyricFromCache(1);
    setPlaybackCacheScope('guest');
    setPlaybackCacheScope('account-7');
    expect(await read).toBeUndefined();
    await cacheLyric(1, { tag: 'B' }, epoch);
    await cacheTrackDetailsBulk([{ id: 1 }], new Map(), epoch);
    expect(await getLyricFromCache(1)).toMatchObject({ lyrics: { tag: 'A' } });
    expect(await getTrackDetailFromCache([1])).toBeUndefined();
  });

  it('保留无账号信息的旧版记录，换号期间发起的读和删除绑定原账号', async () => {
    const rows = tables.trackSources.rows;
    rows.set(1, { id: 1 });
    rows.set('1', { id: '1' });
    expect(await getTrackSource(1)).toBeNull();
    setPlaybackCacheScope('account-7');
    expect(await getTrackSource(1)).toBeNull();
    rows.set('account-7:1', { id: 'account-7:1' });
    rows.set('account-8:1', { id: 'account-8:1' });
    const read = getTrackSource(1);
    const remove = deleteTrackSource(1);
    setPlaybackCacheScope('account-8');
    await remove;
    expect(await read).toBeNull();
    expect(await getTrackSource(1)).toEqual({ id: 'account-8:1' });
    expect([...rows.keys()]).toEqual([1, '1', 'account-8:1']);
  });

  it('合并同一音源写入，换号时终止旧下载并隔离迟到结果', async () => {
    const track = { id: 1, name: '测试' };
    const meta = { cacheVersion: getSourceCacheVersion() };
    const pending = cacheTrackSource(track, '/sample', 128000);
    expect(cacheTrackSource(track, '/sample', 128000)).toBe(pending);
    setPlaybackCacheScope('account-7');
    expect(request.mock.calls[0][1].signal.aborted).toBe(true);
    expect(await pending).toBeNull();
    expect(
      await cacheTrackSource(track, '/sample', 128000, 'netease', meta)
    ).toBeNull();
    expect(request).toHaveBeenCalledOnce();
    expect(tables.trackSources.rows.size).toBe(0);
    await cacheTrackSource(track, '/sample', 128000);
    expect(await getTrackSource(1)).toMatchObject({ bitRate: 128000 });
    setPlaybackCacheScope('guest');
    expect(await getTrackSource(1)).toBeNull();
  });

  it('清理时中止下载，磁盘写满不污染统计，重试可正常入库', async () => {
    const cache = () => cacheTrackSource({ id: 3 }, '/sample', 128000);
    const pending = cache();
    await clearDB();
    expect(request.mock.calls[0][1].signal.aborted).toBe(true);
    expect(await pending).toBeNull();
    const put = vi.spyOn(tables.trackSources, 'put');
    put.mockRejectedValueOnce(new Error('QuotaExceededError'));
    await expect(cache()).rejects.toThrow('QuotaExceededError');
    expect(await countDBSize()).toEqual({ length: 0, bytes: 0 });
    await cache();
    expect(await countDBSize()).toEqual({ length: 1, bytes: 12 });
    put.mockRestore();
  });

  it('共享下载仅在最后一位消费者退出时取消，之后允许重试', async () => {
    const one = new AbortController();
    const two = new AbortController();
    const fetchTrack = (signal: AbortSignal) =>
      cacheTrackSource({ id: 3 }, '/sample', 128000, 'netease', {}, signal);
    const pending = [fetchTrack(one.signal), fetchTrack(two.signal)];
    expect(request).toHaveBeenCalledOnce();
    const signal = request.mock.calls[0][1].signal;
    one.abort();
    expect(signal.aborted).toBe(false);
    two.abort();
    expect(signal.aborted).toBe(true);
    const retry = fetchTrack(new AbortController().signal);
    expect(await Promise.all(pending)).toEqual([null, null]);
    expect(await retry).toMatchObject({ trackID: 3 });
    expect(request).toHaveBeenCalledTimes(2);
  });

  it('同一首歌的音质和内容版本共存，损坏时只移除命中的版本', async () => {
    for (const [level, contentVersion] of [
      ['standard', 'a'],
      ['standard', 'b'],
      ['lossless', 'c'],
    ]) {
      await cacheTrackSource({ id: 1 }, '/sample', 128000, 'netease', {
        level,
        contentVersion,
      });
    }
    await cacheTrackSource({ id: 11 }, '/other', 128000);
    const versions = () => getTrackSource(1, records => records);
    const all = await versions();
    expect(all).toHaveLength(3);
    const lossless = all.find(record => record.level === 'lossless');
    await deleteTrackSource(1, lossless.id);
    expect((await versions()).map(record => record.level)).toEqual([
      'standard',
      'standard',
    ]);
    expect(await countDBSize()).toEqual({ length: 3, bytes: 36 });
  });

  it('只有覆盖完整文件的分段响应能写入音频缓存', async () => {
    const cacheRange = (range: string) => {
      request.mockResolvedValueOnce(
        new Response('RIFF0000WAVE', {
          status: 206,
          headers: { 'Content-Type': 'audio/wav', 'Content-Range': range },
        })
      );
      return cacheTrackSource({ id: 1 }, '/sample', 128000);
    };
    expect(await cacheRange('bytes 0-11/200')).toBeNull();
    expect(await getTrackSource(1)).toBeNull();
    await cacheRange('bytes 0-11/12');
    expect(await getTrackSource(1)).toMatchObject({ size: 12 });
  });

  it('网页端跳过音频文件写入', async () => {
    vi.stubEnv('IS_ELECTRON', undefined);
    expect(await cacheTrackSource({ id: 1 }, '/sample', 128000)).toBeNull();
    expect(request).not.toHaveBeenCalled();
  });
});
