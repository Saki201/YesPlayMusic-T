import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { activeLyricIndex, createLyricsDocument } from '@/utils/lyrics';

const { getLyric, peekLyricCache } = vi.hoisted(() => ({
  getLyric: vi.fn(),
  peekLyricCache: vi.fn(),
}));

vi.mock('@/api/track', () => ({
  getLyric,
  peekLyricCache,
}));

import { startOsdLyrics } from '@/playback/client/lyrics';

const track = { id: 1, ar: [{ name: '林川' }] };
const channel = (lyric: string) => ({ lyric });

describe('歌词文档', () => {
  it('增强 LRC 的偏移同时作用于行和词，末尾时标结束最后一个词', () => {
    const { lines } = createLyricsDocument(
      {
        lrc: channel(
          '[offset:+200]\n[00:01.00]<00:01.00>你<00:01.50>好<00:02.00>'
        ),
      },
      track
    );
    expect(lines).toMatchObject([
      {
        content: '你好',
        time: 0.8,
        words: [
          { t: 0.8, end: 1.3, txt: '你' },
          { t: 1.3, end: 1.8, txt: '好' },
        ],
      },
    ]);
  });

  it('副轨默认继承主轨偏移，显式零偏移按副轨时间对齐', () => {
    const { lines } = createLyricsDocument(
      {
        lrc: channel('[offset:+1000]\n[00:02.00]春\n[00:03.00]夏'),
        tlyric: channel('[00:02.00]spring'),
        romalrc: channel('[offset:0]\n[00:02.00]natsu'),
      },
      track
    );
    expect(lines).toMatchObject([
      { time: 1, translation: 'spring', romanization: null },
      { time: 2, translation: null, romanization: 'natsu' },
    ]);
  });

  it('旧合并歌词去除重复展示的译文后保留原始声部和词末时标', () => {
    const { lines } = createLyricsDocument(
      {
        lrc: channel('[00:01.00]<00:01.00>春<00:01.50>\n[00:01.00]spring'),
        tlyric: channel('[00:01.00]spring'),
      },
      track
    );
    expect(lines).toMatchObject([
      {
        content: '春',
        translation: 'spring',
        voices: [{ content: '春' }, { content: 'spring' }],
        words: [{ t: 1, end: 1.5, txt: '春' }],
      },
    ]);
  });

  it('多标签复用歌词，首句前和切行瞬间返回正确索引', () => {
    const { lines } = createLyricsDocument(
      { lrc: channel('[00:03.00][00:01.00]回声') },
      track
    );
    expect(lines).toMatchObject([
      { time: 1, content: '回声' },
      { time: 3, content: '回声' },
    ]);
    expect(activeLyricIndex(lines, 0.999)).toBe(-1);
    expect(activeLyricIndex(lines, 1)).toBe(0);
    expect(activeLyricIndex(lines, 2.999)).toBe(0);
    expect(activeLyricIndex(lines, 3)).toBe(1);
  });

  it('同一时刻的声部归入一行，保留各声部且无译文', () => {
    const { lines, hasTranslation } = createLyricsDocument(
      { lrc: channel('[00:01.00]向前\n[00:01.00]向南\n[00:03.00]相遇') },
      track
    );
    expect(lines).toHaveLength(2);
    expect(lines[0].voices).toHaveLength(2);
    expect(lines[0].translation).toBeNull();
    expect(hasTranslation).toBe(false);
    expect(activeLyricIndex(lines, 3)).toBe(1);
  });

  it('相邻短句缺译时，保留下一句稍有偏差的译文', () => {
    const { lines, hasTranslation } = createLyricsDocument(
      {
        lrc: channel('[00:01.00]先\n[00:01.40]后'),
        tlyric: channel('[00:01.35]later'),
      },
      track
    );
    expect(hasTranslation).toBe(true);
    expect(lines).toMatchObject([
      { translation: null },
      { translation: 'later' },
    ]);
  });

  it('YRC 区分绝对与相对词时标，并优先匹配同时间轴的副歌词', () => {
    const { lines } = createLyricsDocument(
      {
        lrc: channel('[00:02.00]旧原文'),
        yrc: channel('[2000,500](2000,500,0)日\n[3000,500]<0,500,0>月'),
        tlyric: channel('[00:02.00]旧译'),
        ytlrc: channel('[00:02.00]太阳'),
        romalrc: channel('[00:02.00]old'),
        yromalrc: channel('[00:02.00]hi'),
      },
      track
    );
    expect(lines).toMatchObject([
      {
        time: 2,
        end: 2.5,
        words: [{ t: 2, end: 2.5, txt: '日' }],
        translation: '太阳',
        romanization: 'hi',
      },
      { time: 3, end: 3.5, words: [{ t: 3, end: 3.5, txt: '月' }] },
    ]);
  });

  it('缺少译文时罗马音仍可独立显示', () => {
    const result = createLyricsDocument(
      { lrc: channel('[00:01.00]月'), romalrc: channel('[00:01.00]tsuki') },
      track
    );
    expect(result).toMatchObject({
      hasTranslation: false,
      hasRomanization: true,
      lines: [{ translation: null, romanization: 'tsuki' }],
    });
  });

  it('仅有作者署名和纯音乐提示时应无活动行', () => {
    const { lines } = createLyricsDocument(
      { lrc: channel('[00:00.00]作曲：林川\n[00:01.00]纯音乐，请欣赏') },
      track
    );
    expect(lines).toEqual([]);
    expect(activeLyricIndex(lines, 1)).toBe(-1);
  });
});

interface Deferred<T> {
  promise: Promise<T>;
  resolve: (value: T | PromiseLike<T>) => void;
  reject: (reason?: unknown) => void;
}

function deferred<T = void>(): Deferred<T> {
  let resolve!: Deferred<T>['resolve'];
  let reject!: Deferred<T>['reject'];
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

type OsdHandler = (event: unknown) => Promise<void> | void;

const flush = () => new Promise<void>(resolve => setTimeout(resolve, 0));

function createPlayer(currentTrack: any = { ...track }) {
  return {
    currentTrack,
    get currentTrackID() {
      return this.currentTrack?.id ?? 0;
    },
  };
}

describe('OSD 歌词订阅', () => {
  const stops: Array<() => void> = [];
  const unhandled: unknown[] = [];
  const onUnhandled = (reason: unknown) => {
    unhandled.push(reason);
  };

  function setupTauri(overrides: Record<string, unknown> = {}) {
    const unlisten = vi.fn();
    let handler: OsdHandler | undefined;
    const listen = vi.fn((_event: string, cb: OsdHandler) => {
      handler = cb;
      return Promise.resolve(unlisten);
    });
    const emitTo = vi.fn().mockResolvedValue(undefined);
    const event = { listen, emitTo, ...overrides };
    vi.stubGlobal('window', { __TAURI__: { event } });
    return {
      event,
      listen,
      emitTo,
      unlisten,
      getHandler: () => handler,
    };
  }

  function start(player: any) {
    const stop = startOsdLyrics(player);
    stops.push(stop);
    return stop;
  }

  beforeEach(() => {
    vi.clearAllMocks();
    stops.length = 0;
    unhandled.length = 0;
    process.on('unhandledRejection', onUnhandled);
  });

  afterEach(async () => {
    while (stops.length) stops.pop()?.();
    await flush();
    process.off('unhandledRejection', onUnhandled);
    vi.unstubAllEnvs();
    vi.unstubAllGlobals();
    expect(unhandled).toEqual([]);
  });

  it('缺少事件通道、缺少 listen 或 Android 环境下安全返回空清理函数', () => {
    const player = createPlayer();
    vi.stubGlobal('window', {});
    expect(() => startOsdLyrics(player)()).not.toThrow();

    vi.stubGlobal('window', { __TAURI__: { event: {} } });
    expect(() => startOsdLyrics(player)()).not.toThrow();

    const { listen } = setupTauri();
    vi.stubEnv('IS_ANDROID', 'true');
    expect(() => startOsdLyrics(player)()).not.toThrow();
    expect(listen).not.toHaveBeenCalled();
    expect(getLyric).not.toHaveBeenCalled();
  });

  it('按既有协议发布歌词文档，并丢弃并发旧请求与切歌后的旧结果', async () => {
    const { listen, emitTo, unlisten, getHandler } = setupTauri();
    const player = createPlayer({ id: 10, ar: [{ name: '林川' }] });
    const stop = start(player);
    await flush();

    expect(listen).toHaveBeenCalledWith(
      'osd-lyrics-request',
      expect.any(Function),
      { target: 'main' }
    );

    const first = deferred<any>();
    const second = deferred<any>();
    getLyric.mockReturnValueOnce(first.promise);
    getLyric.mockReturnValueOnce(second.promise);

    const handler = getHandler()!;
    const p1 = handler({ payload: { id: 10, seq: 1 } });
    const p2 = handler({ payload: { id: 10, seq: 2 } });

    second.resolve({
      lrc: channel('[00:01.00]晴'),
      tlyric: channel('[00:01.00]clear'),
      romalrc: channel('[00:01.00]hare'),
    });
    await p2;

    first.resolve({ lrc: channel('[00:01.00]旧') });
    await p1;

    expect(emitTo).toHaveBeenCalledTimes(1);
    expect(emitTo).toHaveBeenCalledWith('lyrics', 'osd-lyrics-document', {
      id: 10,
      seq: 2,
      lines: [
        {
          time: 1,
          end: expect.any(Number),
          txt: '晴',
          words: null,
          tr: 'clear',
        },
      ],
    });

    const switched = deferred<any>();
    getLyric.mockReturnValueOnce(switched.promise);
    const p3 = handler({ payload: { id: 10, seq: 3 } });
    player.currentTrack = { id: 11 };
    switched.resolve({ lrc: channel('[00:01.00]过期') });
    await p3;

    expect(emitTo).toHaveBeenCalledTimes(1);

    stop();
    stop();
    expect(unlisten).toHaveBeenCalledTimes(1);
  });

  it('监听未注册完成即销毁时，注册完成后立即释放且重复销毁只释放一次', async () => {
    const registration = deferred<() => void>();
    const unlisten = vi.fn();
    let handler: OsdHandler | undefined;
    setupTauri({
      listen: vi.fn((_event: string, cb: OsdHandler) => {
        handler = cb;
        return registration.promise;
      }),
    });

    const stop = start(createPlayer());
    stop();
    stop();
    expect(unlisten).not.toHaveBeenCalled();

    registration.resolve(unlisten);
    await flush();
    expect(unlisten).toHaveBeenCalledTimes(1);

    stop();
    await flush();
    expect(unlisten).toHaveBeenCalledTimes(1);

    await handler?.({ payload: { id: track.id, seq: 1 } });
    expect(getLyric).not.toHaveBeenCalled();
  });

  it('销毁后忽略迟到请求，且在途请求迟到返回时不再发布', async () => {
    const registration = deferred<() => void>();
    const unlisten = vi.fn();
    let handler: OsdHandler | undefined;
    const { emitTo } = setupTauri({
      listen: vi.fn((_event: string, cb: OsdHandler) => {
        handler = cb;
        return registration.promise;
      }),
    });

    const pendingLyric = deferred<any>();
    getLyric.mockReturnValueOnce(pendingLyric.promise);

    const stop = start(createPlayer({ id: 20 }));
    const inFlight = handler!({ payload: { id: 20, seq: 1 } });
    expect(getLyric).toHaveBeenCalledTimes(1);

    stop();
    await handler!({ payload: { id: 20, seq: 2 } });
    expect(getLyric).toHaveBeenCalledTimes(1);

    pendingLyric.resolve({ lrc: channel('[00:01.00]迟到') });
    await inFlight;
    expect(emitTo).not.toHaveBeenCalled();

    registration.resolve(unlisten);
    await flush();
    expect(unlisten).toHaveBeenCalledTimes(1);
  });

  it('listen 异步拒绝或同步抛出时不产生未处理异常且屏蔽后续回调', async () => {
    const reg1 = deferred<() => void>();
    let rejectedHandler: OsdHandler | undefined;
    const { emitTo: emit1 } = setupTauri({
      listen: vi.fn((_event: string, cb: OsdHandler) => {
        rejectedHandler = cb;
        return reg1.promise;
      }),
    });
    const stop1 = start(createPlayer({ id: 30 }));
    stop1();
    reg1.reject(new Error('listen failed before settle'));
    await flush();

    const reg2 = deferred<() => void>();
    setupTauri({
      listen: vi.fn((_event: string, cb: OsdHandler) => {
        rejectedHandler = cb;
        return reg2.promise;
      }),
    });
    start(createPlayer({ id: 30 }));
    reg2.reject(new Error('listen failed without stop'));
    await flush();
    await rejectedHandler?.({ payload: { id: 30, seq: 1 } });

    let syncHandler: OsdHandler | undefined;
    const { emitTo: emit2 } = setupTauri({
      listen: vi.fn((_event: string, cb: OsdHandler) => {
        syncHandler = cb;
        throw new Error('listen sync boom');
      }),
    });
    let stopSync!: () => void;
    expect(() => {
      stopSync = start(createPlayer({ id: 30 }));
    }).not.toThrow();
    expect(() => {
      stopSync();
      stopSync();
    }).not.toThrow();
    await syncHandler?.({ payload: { id: 30, seq: 2 } });

    expect(getLyric).not.toHaveBeenCalled();
    expect(emit1).not.toHaveBeenCalled();
    expect(emit2).not.toHaveBeenCalled();
  });

  it('unlisten 同步抛出、异步拒绝或非函数时安全结束且不产生未处理异常', async () => {
    const syncThrowUnlisten = vi.fn(() => {
      throw new Error('unlisten sync boom');
    });
    setupTauri({ listen: vi.fn().mockResolvedValue(syncThrowUnlisten) });
    const stop1 = start(createPlayer());
    await flush();
    expect(() => stop1()).not.toThrow();
    expect(() => stop1()).not.toThrow();
    expect(syncThrowUnlisten).toHaveBeenCalledTimes(1);

    const asyncRejectUnlisten = vi
      .fn()
      .mockRejectedValue(new Error('unlisten async boom'));
    setupTauri({ listen: vi.fn().mockResolvedValue(asyncRejectUnlisten) });
    const stop2 = start(createPlayer());
    await flush();
    expect(() => stop2()).not.toThrow();
    await flush();
    expect(asyncRejectUnlisten).toHaveBeenCalledTimes(1);

    const pendingReg1 = deferred<() => void>();
    const lateSyncThrow = vi.fn(() => {
      throw new Error('late unlisten sync boom');
    });
    setupTauri({ listen: vi.fn(() => pendingReg1.promise) });
    const stop3 = start(createPlayer());
    stop3();
    pendingReg1.resolve(lateSyncThrow);
    await flush();
    expect(lateSyncThrow).toHaveBeenCalledTimes(1);

    const pendingReg2 = deferred<() => Promise<void>>();
    const lateAsyncReject = vi
      .fn()
      .mockRejectedValue(new Error('late unlisten async boom'));
    setupTauri({ listen: vi.fn(() => pendingReg2.promise) });
    const stop4 = start(createPlayer());
    stop4();
    pendingReg2.resolve(lateAsyncReject);
    await flush();
    expect(lateAsyncReject).toHaveBeenCalledTimes(1);

    setupTauri({ listen: vi.fn().mockResolvedValue(undefined) });
    const stop5 = start(createPlayer());
    await flush();
    expect(() => stop5()).not.toThrow();
  });

  it('getLyric 与 emitTo 同步抛出或异步拒绝时不产生未处理异常且不影响后续请求', async () => {
    const { emitTo, getHandler } = setupTauri();
    start(createPlayer({ id: 40 }));
    await flush();
    const handler = getHandler()!;

    getLyric.mockRejectedValueOnce(new Error('lyric reject'));
    await expect(
      handler({ payload: { id: 40, seq: 1 } })
    ).resolves.toBeUndefined();

    getLyric.mockImplementationOnce(() => {
      throw new Error('lyric sync throw');
    });
    await expect(
      handler({ payload: { id: 40, seq: 2 } })
    ).resolves.toBeUndefined();
    expect(emitTo).not.toHaveBeenCalled();

    getLyric.mockResolvedValueOnce({ lrc: { lyric: 123 } });
    await expect(
      handler({ payload: { id: 40, seq: 3 } })
    ).resolves.toBeUndefined();
    expect(emitTo).not.toHaveBeenCalled();
    getLyric.mockResolvedValue({ lrc: channel('[00:01.00]风') });
    emitTo.mockRejectedValueOnce(new Error('window closed'));
    await expect(
      handler({ payload: { id: 40, seq: 3 } })
    ).resolves.toBeUndefined();

    emitTo.mockImplementationOnce(() => {
      throw new Error('emit sync throw');
    });
    await expect(
      handler({ payload: { id: 40, seq: 4 } })
    ).resolves.toBeUndefined();

    await expect(
      handler({ payload: { id: 40, seq: 5 } })
    ).resolves.toBeUndefined();
    expect(emitTo).toHaveBeenCalledTimes(3);
    expect(emitTo).toHaveBeenLastCalledWith(
      'lyrics',
      'osd-lyrics-document',
      expect.objectContaining({ id: 40, seq: 5 })
    );
  });

  it('空曲目、缺失 payload 与请求期间切为空曲目时不拉取也不发布', async () => {
    const { emitTo, getHandler } = setupTauri();
    const player = createPlayer(null);
    start(player);
    await flush();
    const handler = getHandler()!;

    for (const emptyTrack of [null, undefined, {}, { id: 0 }, { id: '' }]) {
      player.currentTrack = emptyTrack;
      await handler(undefined);
      await handler({});
      await handler({ payload: null });
      await handler({ payload: { id: (emptyTrack as any)?.id, seq: 1 } });
      await handler({ payload: { id: 50, seq: 2 } });
    }

    player.currentTrack = { id: 50 };
    await handler(undefined);
    await handler({ payload: null });
    await handler({ payload: { id: 99, seq: 3 } });
    expect(getLyric).not.toHaveBeenCalled();
    expect(emitTo).not.toHaveBeenCalled();

    const pending = deferred<any>();
    getLyric.mockReturnValueOnce(pending.promise);
    const req = handler({ payload: { id: 50, seq: 4 } });
    player.currentTrack = { id: 0 };
    pending.resolve({ lrc: channel('[00:01.00]清空') });
    await req;
    expect(emitTo).not.toHaveBeenCalled();

    const plainPlayer: any = { currentTrack: { id: 51 }, currentTrackID: 51 };
    const { emitTo: emitPlain, getHandler: getPlainHandler } = setupTauri();
    start(plainPlayer);
    await flush();
    const plainPending = deferred<any>();
    getLyric.mockReturnValueOnce(plainPending.promise);
    const plainReq = getPlainHandler()!({ payload: { id: 51, seq: 1 } });
    plainPlayer.currentTrack = null;
    plainPending.resolve({ lrc: channel('[00:01.00]空对象') });
    await plainReq;
    expect(emitPlain).not.toHaveBeenCalled();
  });
});
