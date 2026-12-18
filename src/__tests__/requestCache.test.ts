import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  buildScopedCacheKey,
  createScopedRequestCache,
  isLocalTrackId,
  normalizeTrackDetailRequest,
} from '@/utils/requestCache';

const { tables, requestMock } = vi.hoisted(() => {
  function table() {
    const rows = new Map();
    return {
      rows,
      count: async () => rows.size,
      each: async (fn: (row: unknown) => void) => rows.forEach(fn),
      clear: async () => rows.clear(),
      get: async (key: string) => rows.get(key),
      put: async (row: { id: string }) => rows.set(row.id, row),
      bulkPut: async (batch: { id: string }[]) =>
        batch.forEach(row => rows.set(row.id, row)),
      bulkGet: async (keys: string[]) => keys.map(key => rows.get(key)),
      bulkDelete: async (keys: string[]) =>
        keys.forEach(key => rows.delete(key)),
      where: () => ({
        between: (lower: string, upper: string) => ({
          toArray: async () =>
            [...rows.values()].filter(
              ({ id }: any) => id >= lower && id <= upper
            ),
        }),
      }),
    };
  }
  return {
    tables: {
      trackSources: table(),
      trackDetail: table(),
      lyric: table(),
      album: table(),
    },
    requestMock: vi.fn(),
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
  default: {
    state: {
      settings: { cacheLimit: false, musicQuality: 'auto' },
      data: { user: { userId: 0 }, likedSongPlaylistID: 0 },
    },
  },
}));

vi.mock('@/utils/request', () => ({
  default: requestMock,
}));

vi.mock('@/utils/common', () => ({
  mapTrackPlayableStatus: (songs: any[]) => songs,
}));

import {
  clearTrackMemoryCaches,
  getLyric,
  getTrackCacheMetrics,
  getTrackDetail,
  peekLyricCache,
  resetTrackCacheMetrics,
} from '@/api/track';
import { clearDB, setPlaybackCacheScope } from '@/utils/db';

describe('统一请求缓存抽象与 key 规范化', () => {
  it('规范化歌曲详情请求 key 并分离本地曲目', () => {
    const normalized = normalizeTrackDetailRequest(
      ' 30, 10, local:abc, 20, 10 , '
    );
    expect(normalized.orderedIds).toEqual([
      '30',
      '10',
      'local:abc',
      '20',
      '10',
    ]);
    expect(normalized.onlineIds).toEqual(['10', '20', '30']);
    expect(normalized.localIds).toEqual(['local:abc']);
    expect(normalized.canonicalKey).toBe('10,20,30,local:abc');
    expect(isLocalTrackId(' local:1 ')).toBe(true);
    expect(
      buildScopedCacheKey({
        namespace: 'lyric',
        scope: 'account-1',
        key: 'local:1',
        isLocal: true,
      })
    ).toBe('lyric:local:local:1');
  });

  it('支持并发去重、有界 LRU 淘汰、TTL 过期错误回退与指标统计', async () => {
    let currentTime = 1000;
    let scope = 'account-1';
    let epoch = 1;
    const cache = createScopedRequestCache({
      namespace: 'unit',
      maxEntries: 2,
      ttlMs: 1000,
      getScope: () => scope,
      getEpoch: () => epoch,
      now: () => currentTime,
    });

    let resolveFirst!: (value: string) => void;
    const fetcher = vi.fn(
      () =>
        new Promise<string>(resolve => {
          resolveFirst = resolve;
        })
    );

    const p1 = cache.resolve({ key: 'a', fetcher });
    const p2 = cache.resolve({ key: 'a', fetcher });
    await vi.waitFor(() => expect(fetcher).toHaveBeenCalledTimes(1));
    resolveFirst('val-a');
    expect(await Promise.all([p1, p2])).toEqual(['val-a', 'val-a']);
    expect(fetcher).toHaveBeenCalledTimes(1);

    // 内存命中
    expect(await cache.resolve({ key: 'a', fetcher })).toBe('val-a');

    // 写入 b、c 触发 LRU 淘汰 a
    await cache.resolve({ key: 'b', fetcher: async () => 'val-b' });
    await cache.resolve({ key: 'c', fetcher: async () => 'val-c' });
    expect(cache.peek('a')).toBeNull();
    expect(cache.peek('b')).toBe('val-b');
    expect(cache.peek('c')).toBe('val-c');

    // 过期后网络失败回退陈旧缓存
    currentTime += 1500;
    const staleFallback = await cache.resolve({
      key: 'b',
      staleWhileRevalidate: false,
      fetcher: async () => {
        throw new Error('network down');
      },
    });
    expect(staleFallback).toBe('val-b');

    const metrics = cache.getMetrics();
    expect(metrics.requests).toBe(6);
    expect(metrics.deduped).toBe(1);
    expect(metrics.memoryHits).toBe(1);
    expect(metrics.evictions).toBe(1);
    expect(metrics.networkErrors).toBe(1);
    expect(metrics.fallbacks).toBe(1);
    expect(metrics.hitRate).toBeCloseTo(1 / 6);
    expect(metrics.fallbackRate).toBeCloseTo(1 / 6);
    expect(metrics.dedupRate).toBeCloseTo(1 / 6);
  });
});

describe('getTrackDetail 与 getLyric 统一缓存链路', () => {
  beforeEach(async () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date('2026-01-01T00:00:00.000Z'));
    requestMock.mockReset();
    vi.stubGlobal('localStorage', { getItem: () => null, setItem() {} });
    setPlaybackCacheScope('guest');
    await clearDB();
    clearTrackMemoryCaches();
    resetTrackCacheMetrics();
  });

  afterEach(() => {
    vi.useRealTimers();
    vi.unstubAllGlobals();
    vi.unstubAllEnvs();
  });

  it('调用方冻结歌曲或修改权限后再次命中缓存仍能投影', async () => {
    requestMock.mockResolvedValueOnce({
      songs: [{ id: 42, name: 'Title', privilege: { pl: 1 } }],
      privileges: [{ id: 42, pl: 2 }],
    });
    const first = await getTrackDetail(42);
    Object.freeze(first.songs[0]);
    first.songs[0].privilege.pl = 0;
    first.privileges[0].pl = 0;
    const second = await getTrackDetail(42);
    expect(second.songs[0]).not.toBe(first.songs[0]);
    expect(second.songs[0].privilege.pl).toBeGreaterThan(0);
    expect(second.privileges[0].pl).toBe(2);
    expect(requestMock).toHaveBeenCalledTimes(1);
  });

  it('清除后迟到结果不会重新填充缓存', async () => {
    const cache = createScopedRequestCache({ namespace: 'clear' });
    let resolve!: (value: string) => void;
    const pending = cache.resolve({
      key: '42',
      fetcher: () =>
        new Promise<string>(done => {
          resolve = done;
        }),
    });
    await vi.waitFor(() => expect(resolve).toBeTypeOf('function'));
    cache.clear();
    resolve('old');
    await pending;
    expect(cache.peek('42')).toBeNull();
  });

  it('歌曲详情按规范化 key 并发去重、按原序投影并隔离账号与本地曲目', async () => {
    setPlaybackCacheScope('account-1');
    let resolveNet!: (value: any) => void;
    requestMock.mockImplementationOnce(
      () =>
        new Promise(resolve => {
          resolveNet = resolve;
        })
    );

    const p1 = getTrackDetail('2,1,2');
    const p2 = getTrackDetail(' 1 , 2 ');
    await vi.waitFor(() => expect(requestMock).toHaveBeenCalledTimes(1));
    expect(requestMock).toHaveBeenCalledWith({
      url: '/song/detail',
      method: 'get',
      params: { ids: '1,2' },
    });

    resolveNet({
      songs: [
        { id: 1, name: 'Song 1' },
        { id: 2, name: 'Song 2' },
      ],
      privileges: [
        { id: 1, pl: 320000 },
        { id: 2, pl: 128000 },
      ],
    });

    const [r1, r2] = await Promise.all([p1, p2]);
    expect(r1.songs.map((s: any) => s.id)).toEqual([2, 1, 2]);
    expect(r2.songs.map((s: any) => s.id)).toEqual([1, 2]);

    // 纯本地曲目不发网络请求
    expect(await getTrackDetail('local:track-1')).toEqual({
      songs: [],
      privileges: [],
    });
    expect(requestMock).toHaveBeenCalledTimes(1);

    // 切换账号作用域隔离，重新发起请求
    setPlaybackCacheScope('account-2');
    requestMock.mockResolvedValueOnce({
      songs: [{ id: 1, name: 'Song 1 Account 2' }],
      privileges: [{ id: 1, pl: 999000 }],
    });
    const r3 = await getTrackDetail('1');
    expect(r3.songs[0].name).toBe('Song 1 Account 2');
    expect(requestMock).toHaveBeenCalledTimes(2);

    const metrics = getTrackCacheMetrics().trackDetail;
    expect(metrics.requests).toBe(3);
    expect(metrics.deduped).toBe(1);
    expect(metrics.networkRequests).toBe(2);
  });

  it('网页本地歌词和切换账号后的迟到失败不会触发额外请求', async () => {
    vi.stubEnv('IS_TAURI', 'false');
    await getLyric('local:9');
    expect(requestMock).not.toHaveBeenCalled();
    requestMock.mockImplementationOnce(async () => {
      setPlaybackCacheScope('account-2');
      throw new Error('旧账号请求失败');
    });
    expect((await getLyric(1)).lrc.lyric).toBe('');
    expect(requestMock).toHaveBeenCalledOnce();
    expect(getTrackCacheMetrics().lyric.endpointFallbacks).toBe(0);
    expect(peekLyricCache(1)).toBeNull();
  });

  it('歌词支持接口回退、空歌词回退、账号隔离与本地曲目隔离', async () => {
    setPlaybackCacheScope('account-1');
    requestMock
      .mockRejectedValueOnce(new Error('new endpoint failed'))
      .mockResolvedValueOnce({
        code: 200,
        lrc: { lyric: '[00:01.00]fallback lyric' },
      });

    const lyric = await getLyric(100);
    expect(lyric.lrc.lyric).toContain('fallback lyric');
    expect(peekLyricCache('100')).toEqual(lyric);

    // 再次读取命中内存缓存
    const cached = await getLyric(' 100 ');
    expect(cached).toEqual(lyric);
    expect(requestMock).toHaveBeenCalledTimes(2);

    // 切换账号后不可复用旧账号歌词
    setPlaybackCacheScope('account-2');
    expect(peekLyricCache(100)).toBeNull();
    requestMock
      .mockRejectedValueOnce(new Error('new fail'))
      .mockRejectedValueOnce(new Error('old fail'));
    const fallbackEmpty = await getLyric(100);
    expect(fallbackEmpty).toEqual({ code: 200, lrc: { lyric: '' } });

    // 本地曲目不写入持久化缓存，且 reloadLocal 绕过在途去重
    vi.stubEnv('IS_TAURI', 'true');
    let resolveLocal1!: (value: any) => void;
    requestMock
      .mockImplementationOnce(
        () =>
          new Promise(resolve => {
            resolveLocal1 = resolve;
          })
      )
      .mockResolvedValueOnce({
        code: 200,
        lrc: { lyric: '[00:01.00]local fresh' },
      });
    const l1 = getLyric('local:9');
    const l2 = getLyric('local:9', { reloadLocal: true });
    await vi.waitFor(() => expect(resolveLocal1).toBeTypeOf('function'));
    resolveLocal1({ code: 200, lrc: { lyric: '[00:01.00]local old' } });
    const [localRes1, localRes2] = await Promise.all([l1, l2]);
    expect(localRes1.lrc.lyric).toContain('local old');
    expect(localRes2.lrc.lyric).toContain('local fresh');
    expect(peekLyricCache('local:9')?.lrc.lyric).toContain('local fresh');
    expect(tables.lyric.rows.size).toBe(1);

    const metrics = getTrackCacheMetrics().lyric;
    expect(metrics.requests).toBe(5);
    expect(metrics.endpointFallbacks).toBe(2);
    expect(metrics.networkRequests).toBe(requestMock.mock.calls.length);
    expect(metrics.networkRequests).toBe(6);
    expect(metrics.memoryHits).toBe(1);
    expect(metrics.fallbacks).toBe(1);
    expect(metrics.hitRate).toBeCloseTo(1 / 5);
    expect(metrics.fallbackRate).toBeCloseTo(1 / 5);
  });
});
