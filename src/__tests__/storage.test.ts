import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { nextTick, reactive } from 'vue';
import Player from '@/utils/Player';
import sample from '../../contracts/playback/playback-queue.json';
import { AndroidNativeAudioSlot, syncAndroidNativeQueue } from '@/playback/native/androidAudioSlot';
import * as backends from '@/playback/client/backends';
import { slotAdapters } from '@/playback/client/slotHandoff';
import {
  exportPlaybackBackup,
  checkpointState,
  persistPlayback,
  restorePlayer,
  savePlayer,
  startPlaybackStorage,
} from '@/playback/html/storage';

vi.mock('@/store', () => ({
  default: { state: { settings: {} }, commit: vi.fn() },
}));
vi.mock('@/api/track', () => ({}));
vi.mock('@/api/lastfm', () => ({}));
vi.mock('@/utils/auth', () => ({}));
vi.mock('@/utils/db', () => ({}));
vi.mock('@/utils/request', () => ({}));
vi.mock('@/utils/common', () => ({}));

const saved = new Map<string, string>();
const write = vi.fn((key: string, value: string) => {
  saved.set(key, value);
});

function restore() {
  const player = reactive(new Player());
  restorePlayer(player);
  return player;
}

beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal('window', new EventTarget());
  vi.stubGlobal('localStorage', {
    getItem: (key: string) => saved.get(key) ?? null,
    setItem: write,
    removeItem: (key: string) => saved.delete(key),
  });
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  write.mockClear();
  saved.clear();
});

describe('播放存档', () => {
  it('同一份 D1 恢复点在 HTML、Media3 和降级副本间保持条目和主队列锚点', async () => {
    const player = reactive(new Player());
    const invoke = vi.fn().mockResolvedValueOnce({
      token: 'queue-contract',
      checkpoint: sample,
    });
    const close = await startPlaybackStorage(player, 'guest', invoke);
    const send = vi.fn(() => true);
    expect(syncAndroidNativeQueue(player, { nativeSyncQueue: send })).toBe(
      true
    );
    const wire = JSON.parse(send.mock.calls[0][0]);
    expect(wire.queue).toEqual(sample.queue);
    expect(wire.state).toEqual(checkpointState(player));
    expect(player.queueRevision).toBe(5);
    expect(player.entries.map(entry => entry.trackId)).toEqual([
      '007',
      42,
      42,
      'local:a',
    ]);
    expect(player.currentEntryId).toBe('e-3');
    const backup = exportPlaybackBackup(player);
    expect(JSON.parse(backup.player)._repeatMode).toBe('on');
    const restored = restore();
    expect(restored.repeatMode).toBe('all');
    expect(restored.queueRevision).toBe(5);
    const queue = restored._queue;
    let current = restored._entry;
    for (const id of ['e-5', 'e-6', 'e-4', 'e-2']) {
      const plan = queue.plan();
      expect(plan.entry.entryId).toBe(id);
      queue.commit(plan, current);
      current = plan.entry;
    }
    await close();
  });

  it('旧随机队列按出现顺序恢复同曲条目，拖动后读回保留当前身份', () => {
    saved.set(
      'player',
      JSON.stringify({
        _enabled: true,
        _list: [1, 2, 1],
        _shuffle: true,
        _shuffledList: [2, 1, 1],
        _shuffledCurrent: 2,
        _currentTrack: { id: 1 },
        _playNextList: [1],
        _progress: 4,
      })
    );
    saved.set('playerCurrentTrackTime', '9.5');
    const player = restore();
    const [other, first, current] = player.entries;
    expect(player.currentEntryId).toBe(current.entryId);
    expect(current.entryId).not.toBe(first.entryId);
    expect(player.upNext[0].entryId).not.toBe(current.entryId);
    expect(player.seek()).toBe(9.5);
    player.moveEntry(current.entryId, 0);
    savePlayer(player);
    const restored = restore();
    expect(restored.entries).toEqual([current, other, first]);
    expect(restored.currentEntryId).toBe(current.entryId);
    expect(restored.current).toBe(0);
    expect(restored.upNext).toEqual(player.upNext);
    restored.shuffle = false;
    expect(restored.entries).toEqual([first, other, current]);
    expect(restored.current).toBe(2);
  });

  it('随机游标越界时按原序锚定第二次出现的歌曲，并在时长内暂停', () => {
    saved.set(
      'player',
      JSON.stringify({
        _enabled: true,
        _playing: true,
        _list: [1, 2, 1],
        _current: 2,
        _shuffle: true,
        _shuffledList: [1, 1, 2],
        _shuffledCurrent: 99,
        _currentTrack: { id: 1, dt: 12500 },
        _progress: 123,
      })
    );
    const player = restore();
    expect(player.current).toBe(1);
    expect(player.currentEntryId).toBe(player.entries[1].entryId);
    expect(player.seek()).toBe(12.5);
    expect(player.playing).toBe(false);
    expect(player.playWhenReady).toBe(false);
    player.shuffle = false;
    expect(player.current).toBe(2);
  });

  it('截断的存档应回到空队列，保留原始数据', () => {
    saved.set('player', '{"_list":[');
    const player = restore();
    expect(player.enabled).toBe(false);
    expect(player.entries).toEqual([]);
    expect(write).not.toHaveBeenCalled();
  });

  it('应过滤损坏的歌曲项，修复重复条目编号和不完整的随机顺序', () => {
    saved.set(
      'player',
      JSON.stringify({
        _list: [1, null, 'local:b', 1],
        entryIds: [7, 8, 7, -1],
        _shuffle: true,
        _shuffledList: [1, 404, 1],
        _shuffledCurrent: 30,
      })
    );
    const player = restore();
    expect(player.entries.map(entry => entry.trackId)).toEqual([
      1,
      1,
      'local:b',
    ]);
    expect(new Set(player.entries.map(entry => entry.entryId)).size).toBe(3);
    expect(player.currentEntryId).toBeNull();
  });

  it('首次注册后持续监听队列变更，单独定位仅保存秒数', async () => {
    const tracks = Array.from({ length: 2000 }, (_, index) => index + 1);
    saved.set(
      'player',
      JSON.stringify({
        _enabled: true,
        _list: tracks,
        _current: 0,
        _currentTrack: { id: 1, dt: 120000 },
      })
    );
    const player = restore();
    const stop = persistPlayback(player);
    player.volume = 0.8;
    await nextTick();
    await vi.advanceTimersByTimeAsync(1000);
    expect(restore().volume).toBe(0.8);
    const initial = saved.get('player');
    write.mockClear();
    player.seek(42.5);
    await nextTick();
    await vi.advanceTimersByTimeAsync(1000);
    expect(write.mock.calls).toEqual([['playerCurrentTrackTime', '42.5']]);
    expect(saved.get('player')).toBe(initial);
    player.moveEntry(player.entries[1].entryId, 2);
    await nextTick();
    await vi.advanceTimersByTimeAsync(1000);
    const restored = restore();
    expect(restored.entries.slice(0, 3).map(entry => entry.trackId)).toEqual([
      1, 3, 2,
    ]);
    stop();
    write.mockClear();
    player.volume = 0.5;
    await nextTick();
    window.dispatchEvent(new Event('beforeunload'));
    await vi.advanceTimersByTimeAsync(1000);
    expect(write).not.toHaveBeenCalled();
  });
});

describe('原生播放恢复点', () => {
  it('Android 暂停确认迟到且交接已取消时仍保留可恢复槽位', async () => {
    let finish!: (value: unknown) => void;
    const paused = new Promise(resolve => { finish = resolve; });
    const bridge = {
      nativePrepare: vi.fn(() => ({ ok: true, slotId: 'android-1' })),
      nativeStart: vi.fn(),
      nativePause: vi.fn(() => paused),
      nativeDispose: vi.fn(() => true),
    };
    const slot = new AndroidNativeAudioSlot({ bridge, trackId: 42, entryId: 'e-1' });
    await vi.advanceTimersByTimeAsync(0);
    const released = expect(slot.release(() => false)).rejects.toThrow('SUPERSEDED');
    finish({ ok: true, playing: false, positionMs: 1200 });
    await released;
    expect(bridge.nativeDispose).not.toHaveBeenCalled();
    expect(slot.state()).toBe('loaded');
    slot.dispose();
  });

  it('失效写入权保留旧副本，明确接回后全量提交并可供原生打开失败时恢复', async () => {
    let accepted = false;
    const invoke = vi.fn(async (command: string) => {
      if (command === 'playback_open') return { token: 'lease', writerEpoch: 1, checkpoint: sample };
      if (command === 'playback_claim_writer') { accepted = true; return 2; }
      if (!accepted) throw 'STALE_WRITER';
      return true;
    });
    const player = reactive(new Player());
    const close = await startPlaybackStorage(player, 'guest', invoke);
    player._progress = 17;
    await player.saveProgress();
    expect(saved.has('playback.mirror.guest.state')).toBe(false);
    await player.claimPlaybackWriter();
    const writes = invoke.mock.calls.filter(([command]) => command === 'playback_save');
    expect(writes.at(-1)?.[1]).toMatchObject({ writerEpoch: 2, queue: sample.queue, state: { positionMs: 17000 } });
    const mirror = saved.get('playback.mirror.guest.state');
    expect(JSON.parse(mirror!).state.positionMs).toBe(17000);
    accepted = false;
    player._progress = 29;
    await player.saveProgress();
    expect(saved.get('playback.mirror.guest.state')).toBe(mirror);
    await close();
    vi.spyOn(console, 'warn').mockImplementation(() => {});
    const restored = reactive(new Player());
    await startPlaybackStorage(restored, 'guest', vi.fn().mockRejectedValue('DISK_UNAVAILABLE'));
    expect(restored.seek()).toBe(17);
    expect(restored.currentEntryId).toBe(player.currentEntryId);
  });

  it('接回租约期间合并最新待写状态，重复接回只取一次写入权', async () => {
    let writerEpoch = 1;
    let writerOwner = 'webview';
    let finishClaim!: () => void;
    let claimStarted!: () => void;
    let finishFirstWrite!: () => void;
    let firstWriteStarted!: () => void;
    const claimReady = new Promise<void>(resolve => {
      claimStarted = resolve;
    });
    const firstWriteReady = new Promise<void>(resolve => {
      firstWriteStarted = resolve;
    });
    const accepted: Array<{
      writerEpoch: number;
      queue?: unknown;
      state: Record<string, unknown>;
    }> = [];
    let newEpochWriteCount = 0;
    const invoke = vi.fn(
      async (command: string, payload?: Record<string, unknown>) => {
        if (command === 'playback_open')
          return { token: 'claim-order', writerEpoch, checkpoint: sample };
        if (command === 'playback_claim_writer') {
          claimStarted();
          await new Promise<void>(resolve => {
            finishClaim = resolve;
          });
          writerEpoch += 1;
          writerOwner = 'webview';
          return writerEpoch;
        }
        if (command === 'playback_save') {
          const requestEpoch = Number(payload?.writerEpoch);
          if (requestEpoch !== writerEpoch || writerOwner !== 'webview')
            return false;
          if (requestEpoch === 3 && newEpochWriteCount === 0) {
            newEpochWriteCount += 1;
            firstWriteStarted();
            await new Promise<void>(resolve => {
              finishFirstWrite = resolve;
            });
          }
          accepted.push({
            writerEpoch: requestEpoch,
            queue: payload?.queue,
            state: payload?.state as Record<string, unknown>,
          });
          return true;
        }
        return undefined;
      }
    );
    const player = reactive(new Player());
    const close = await startPlaybackStorage(player, 'guest', invoke);
    writerEpoch = 2;
    writerOwner = 'android';

    const claim = player.claimPlaybackWriter();
    expect(player.claimPlaybackWriter()).toBe(claim);
    await claimReady;
    player._progress = 17;
    await player.saveProgress();

    finishClaim();
    await firstWriteReady;
    player._progress = 29;
    const newestSave = player.saveProgress();
    finishFirstWrite();
    await Promise.all([claim, newestSave]);

    expect(
      invoke.mock.calls.filter(
        ([command]) => command === 'playback_claim_writer'
      )
    ).toHaveLength(1);
    expect(accepted).toHaveLength(2);
    expect(accepted[0]).toMatchObject({
      writerEpoch: 3,
      queue: sample.queue,
      state: { positionMs: 17000 },
    });
    expect(accepted[1]).toMatchObject({
      writerEpoch: 3,
      state: { positionMs: 29000 },
    });
    expect(accepted[1].queue).toBeUndefined();
    await close();
  });

  it('Android→HTML→Android 交接后依次使用最新租约保存和恢复', async () => {
    const order: string[] = [];
    let writerEpoch = 1;
    let writerOwner = 'webview';
    let committed: { queue: unknown; state: Record<string, unknown> } =
      sample as unknown as {
        queue: unknown;
        state: Record<string, unknown>;
      };
    const writes: Array<{
      writerEpoch: number;
      queue?: unknown;
      state: Record<string, unknown>;
    }> = [];
    let releaseAndroid!: () => void;
    let releaseStarted!: () => void;
    const androidReleaseStarted = new Promise<void>(resolve => {
      releaseStarted = resolve;
    });
    const invoke = vi.fn(
      async (command: string, payload?: Record<string, unknown>) => {
        if (command === 'playback_open') {
          return {
            token: 'handoff-lease',
            writerEpoch: writerOwner === 'webview' ? writerEpoch : undefined,
            checkpoint: committed,
          };
        }
        if (command === 'playback_claim_writer') {
          order.push('html.claim');
          writerEpoch += 1;
          writerOwner = 'webview';
          return writerEpoch;
        }
        if (command === 'playback_save') {
          const state = payload?.state as Record<string, unknown>;
          if (
            Number(payload?.writerEpoch) !== writerEpoch ||
            writerOwner !== 'webview'
          )
            return false;
          const saved = {
            writerEpoch,
            queue: payload?.queue,
            state,
          };
          writes.push(saved);
          committed = {
            queue: saved.queue ?? committed.queue,
            state: saved.state,
          };
          order.push('html.save');
          return true;
        }
        return undefined;
      }
    );
    const player = reactive(new Player());
    const close = await startPlaybackStorage(player, 'guest', invoke);

    // 模拟 Media3 已接管 D1，HTML 持有的 epoch 1 已失效。
    writerEpoch = 2;
    writerOwner = 'android';
    player._handoff.activeBackend = 'native';
    player._playWhenReady = true;
    player._playing = true;
    player._progress = 25;
    player._isWebAudioNeeded = vi.fn(() => false);
    player._bindSlot = vi.fn();
    player._setPlaying = vi.fn((playing: boolean) => {
      player._playing = playing;
    });

    function makeSlot(
      kind: 'html' | 'native',
      startAt: number,
      onStart?: () => void
    ) {
      let playing = false;
      let position = startAt;
      let volume = 0;
      const slot = {
        backendKind: kind === 'native' ? 'android-media3' : 'html',
        isNative: kind === 'native',
        node: null,
        state: () => 'loaded',
        playing: () => playing,
        seek: (value?: number) => {
          if (value !== undefined) position = value;
          return position;
        },
        seekConfirmed: async (positionMs: number) => {
          position = positionMs / 1000;
        },
        setGain: async (value: number) => {
          volume = value;
        },
        volume: (value?: number) => {
          if (value !== undefined) volume = value;
          return volume;
        },
        play: (onStarted?: () => void) => {
          playing = true;
          if (kind === 'native') {
            writerEpoch += 1;
            writerOwner = 'android';
            order.push('android.claim');
          } else {
            order.push('html.start');
          }
          onStart?.();
          onStarted?.();
        },
        pause: () => {
          playing = false;
          return slot;
        },
        pauseConfirmed: async () => {
          playing = false;
          return true;
        },
        release: async (shouldContinue: () => boolean = () => true) => {
          playing = false;
          if (!shouldContinue()) throw new Error('SUPERSEDED');
          if (kind === 'native') {
            order.push('android.release.pending');
            releaseStarted();
            await new Promise<void>(resolve => {
              releaseAndroid = resolve;
            });
            if (!shouldContinue()) throw new Error('SUPERSEDED');
            writerOwner = 'none';
            writerEpoch += 1;
            order.push('android.release.confirmed');
          }
          return { silent: true, positionMs: Math.round(position * 1000) };
        },
        dispose: async () => {
          playing = false;
        },
      };
      return slot;
    }

    vi.spyOn(backends, 'androidReady').mockReturnValue(true);
    vi.spyOn(backends, 'supportsNativeSource').mockReturnValue(true);
    vi.spyOn(backends, 'createPlaybackSlot').mockImplementation(
      (_owner, _job, kind, position) => makeSlot(kind, position) as never
    );
    (
      window as unknown as { __YPM_ANDROID__: { stopService: () => void } }
    ).__YPM_ANDROID__ = { stopService: vi.fn() };

    const oldAndroid = makeSlot('native', 25);
    const job = {
      entry: player._entry,
      slot: oldAndroid,
      source: { sourceUrl: 'https://audio.example/track.flac' },
      track: player._currentTrack,
    };
    player._currentPlayContext = job;
    player._slot = oldAndroid;

    const checkpoint = () => ({
      entryId: player.currentEntryId,
      trackId: player.currentTrackID,
      scope: 'guest',
      playId: player.playId,
      positionMs: Math.round(player.seek() * 1000),
      playWhenReady: player.playWhenReady,
      muted: false,
      volume: player.volume,
    });
    const toHtml = player._handoff.switchBackend({
      targetBackend: 'html',
      checkpoint: checkpoint(),
      adapters: slotAdapters(player, {} as never),
    });

    await androidReleaseStarted;
    expect(
      invoke.mock.calls.some(([command]) => command === 'playback_claim_writer')
    ).toBe(false);
    releaseAndroid();
    expect((await toHtml).ok).toBe(true);
    expect(order.indexOf('android.release.confirmed')).toBeLessThan(
      order.indexOf('html.claim')
    );
    expect(order.indexOf('html.claim')).toBeLessThan(
      order.indexOf('html.start')
    );
    expect(writes.at(-1)).toMatchObject({
      writerEpoch,
      queue: sample.queue,
      state: { positionMs: 25000 },
    });

    player._slot.seek(31);
    await player.saveProgress();
    expect(committed.state.positionMs).toBe(31000);

    const toNative = await player._handoff.switchBackend({
      targetBackend: 'native',
      checkpoint: checkpoint(),
      adapters: slotAdapters(player, {} as never),
    });
    expect(toNative.ok).toBe(true);
    const lastHtmlCommit = committed;
    player._slot.seek(47);
    await player.saveProgress();
    expect(committed).toBe(lastHtmlCommit);

    // Media3 的当前租约提交后，WebView 重新打开仍恢复到原生已提交的位置。
    committed = {
      queue: committed.queue,
      state: { ...committed.state, positionMs: 47000 },
    };
    order.push('android.save');
    const restored = reactive(new Player());
    const closeRestored = await startPlaybackStorage(restored, 'guest', invoke);
    expect(restored.seek()).toBe(47);
    expect(order.indexOf('android.claim')).toBeGreaterThan(
      order.indexOf('html.start')
    );
    await closeRestored();
    await close();
  });

  beforeEach(() => {
    saved.set(
      'player',
      JSON.stringify({
        _enabled: true,
        _list: [1, 2, 1],
        _current: 2,
        _playNextList: [3],
        _currentTrack: {
          id: 1,
          dt: 120000,
          url: 'https://example.invalid/temporary',
          cookie: 'private-session',
        },
      })
    );
    saved.set('playerCurrentTrackTime', '9.125');
  });

  async function migrate(firstWrite?: Promise<void>) {
    const invoke = vi
      .fn()
      .mockResolvedValue(undefined)
      .mockResolvedValueOnce({ token: 'first', checkpoint: null })
      .mockReturnValueOnce(firstWrite);
    const player = reactive(new Player());
    const stop = await startPlaybackStorage(player, 'account-123', invoke);
    return { invoke, player, stop };
  }

  async function pendingMigration() {
    let finish!: () => void;
    const firstWrite = new Promise<void>(resolve => {
      finish = resolve;
    });
    return { ...(await migrate(firstWrite)), finish };
  }

  it('原生存档打开失败后仍可在内存中操作，旧档保持完整', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {});
    const original = saved.get('player');
    const player = reactive(new Player());
    const invoke = vi.fn().mockRejectedValue('播放存档来自更高版本');
    await startPlaybackStorage(player, 'account-123', invoke);
    expect(player.entries).toEqual([]);
    player.volume = 0.3;
    await vi.advanceTimersByTimeAsync(1000);
    window.dispatchEvent(new Event('beforeunload'));
    expect(player.volume).toBe(0.3);
    expect(invoke).toHaveBeenCalledTimes(1);
    expect(saved.get('player')).toBe(original);
    expect(saved.get('playerCurrentTrackTime')).toBe('9.125');
  });

  it('存储写满无法记录旧档归属时跳过导入，恢复空间后可重新迁移', async () => {
    vi.spyOn(console, 'warn').mockImplementation(() => {});
    write.mockImplementationOnce(() => {
      throw new DOMException('存储已满', 'QuotaExceededError');
    });
    const { player, stop, invoke } = await migrate();
    expect(player.entries).toEqual([]);
    expect(invoke).toHaveBeenCalledTimes(1);
    stop();
    const retry = await migrate();
    expect(retry.player.entries.map(entry => entry.trackId)).toEqual([1, 2, 1]);
    expect(retry.player.seek()).toBe(9.125);
    retry.stop();
  });

  it('登录过期进入访客档时保留原账号的迁移资格', async () => {
    const guest = reactive(new Player());
    const close = await startPlaybackStorage(
      guest,
      'guest',
      null,
      'account-123'
    );
    expect(guest.entries).toEqual([]);
    close();
    const { player, stop } = await migrate();
    expect(player.currentTrack.id).toBe(1);
    expect(player.seek()).toBe(9.125);
    stop();
  });

  it('首次写盘期间连续定位只补写最后的位置，队列仅传输一次', async () => {
    const { player, invoke, stop, finish } = await pendingMigration();
    player.seek(10);
    player.seek(60);
    player.seek(20);
    expect(invoke).toHaveBeenCalledTimes(2);
    expect(invoke.mock.calls[1][1].queue.entries).toHaveLength(3);
    finish();
    await nextTick();
    expect(invoke).toHaveBeenCalledTimes(3);
    const [, payload] = invoke.mock.calls[2];
    expect(payload.queue).toBeUndefined();
    expect(payload.state.positionMs).toBe(20000);
    stop();
  });

  it('切号前提交最后的重排和定位，旧写入只使用原账号状态', async () => {
    vi.stubGlobal('document', { title: '' });
    const { player, invoke, stop, finish } = await pendingMigration();
    player.seek(31);
    player.moveEntry(player.entries[1].entryId, 0);
    const closed = stop();
    player.resetAccount();
    finish();
    await closed;
    invoke.mockResolvedValueOnce({ token: 'second', checkpoint: null });
    const close = await startPlaybackStorage(player, 'account-456', invoke);
    player.volume = 0.4;
    await vi.advanceTimersByTimeAsync(1000);
    const writes = invoke.mock.calls
      .filter(([command]) => command === 'playback_save')
      .map(([, payload]) => payload);
    expect(writes.map(payload => payload.token)).toEqual([
      'first',
      'first',
      'second',
    ]);
    expect(writes[1].state.positionMs).toBe(31000);
    expect(writes[1].queue.entries[0]).toEqual([2, 2]);
    expect(writes[2].queue.entries).toEqual([]);
    expect(writes[2].state).toMatchObject({ positionMs: 0, volume: 0.4 });
    close();
  });

  it.each([
    ['play-6', 'play-7'],
    ['play-7', 'play-8'],
  ])(
    '恢复 play-7 时按上报游标 %s 确定后续收听身份 %s',
    async (lastScrobbled, expected) => {
      const { invoke, stop } = await migrate();
      stop();
      const { queue, state } = invoke.mock.calls[1][1];
      invoke.mockResolvedValueOnce({
        token: 'second',
        checkpoint: {
          queue,
          state: { ...state, playId: 'play-7', lastScrobbled },
        },
      });
      const player = reactive(new Player());
      const close = await startPlaybackStorage(player, 'account-123', invoke);
      expect(player.playId).toBe(expected);
      player.seek(17);
      expect(invoke.mock.calls[3][1].state).toMatchObject({
        playId: expected,
        lastScrobbled,
      });
      close();
    }
  );

  it('按毫秒迁移旧档，重启后复用条目身份和插队项', async () => {
    const { invoke, player, stop } = await migrate();
    expect(invoke.mock.calls[0]).toEqual([
      'playback_open',
      { scope: 'account-123' },
    ]);
    const [command, payload] = invoke.mock.calls[1];
    expect(command).toBe('playback_save');
    expect(payload.token).toBe('first');
    expect(payload.queue.entries).toHaveLength(3);
    expect(payload.state.positionMs).toBe(9125);
    expect(JSON.stringify(payload)).not.toMatch(/temporary|private-session/);
    stop();

    const { queue, state } = payload;
    invoke.mockResolvedValueOnce({
      token: 'second',
      checkpoint: { queue, state },
    });
    const restored = reactive(new Player());
    const close = await startPlaybackStorage(restored, 'account-123', invoke);
    expect(restored.entries).toEqual(player.entries);
    expect(restored.current).toBe(2);
    expect(restored.currentEntryId).toBe(player.currentEntryId);
    expect(restored.upNext.map(entry => entry.trackId)).toEqual([3]);
    expect(restored.seek()).toBe(9.125);
    expect(restored.playWhenReady).toBe(false);
    close();
  });

  it('首写中断保留旧档，重启按原生提交点补记迁移并跳过重复导入', async () => {
    const key = 'playback.migration.account-123';
    const journal = () => JSON.parse(saved.get(key)!);
    const original = saved.get('player');
    vi.spyOn(console, 'warn').mockImplementation(() => {});
    const failed = await migrate(Promise.reject(new Error('磁盘已满')));
    await failed.stop();
    const pending = journal();
    expect(pending).toMatchObject({ step: 'pending', targetVersion: 1 });
    expect(pending.digest).toMatch(/^[a-f0-9]{32}$/);
    const { stop, invoke } = await migrate();
    await stop();
    expect(journal()).toEqual({ ...pending, step: 'committed' });
    const { queue, state } = invoke.mock.calls[1][1];
    saved.set(key, JSON.stringify(pending));
    invoke.mockClear().mockResolvedValueOnce({
      token: 'reopened',
      checkpoint: { queue, state: { ...state, positionMs: 17500 } },
    });
    const restored = reactive(new Player());
    const close = await startPlaybackStorage(restored, 'account-123', invoke);
    expect(journal().step).toBe('committed');
    expect(restored.seek()).toBe(17.5);
    expect(restored.entries).toHaveLength(3);
    expect(invoke).toHaveBeenCalledTimes(1);
    expect(saved.get('player')).toBe(original);
    await close();
  });

  it('降级副本可恢复最新随机队列、插队和位置，并排除临时地址与授权', async () => {
    const { player, stop } = await migrate();
    player.shuffle = true;
    player.seek(31.25);
    const backup = exportPlaybackBackup(player);
    expect(backup.player).not.toMatch(/temporary|private-session/);
    expect(saved.get('player')).toBe(backup.player);
    expect(saved.get('playerCurrentTrackTime')).toBe(
      backup.playerCurrentTrackTime
    );
    await stop();
    saved.set('player', backup.player);
    saved.set('playerCurrentTrackTime', backup.playerCurrentTrackTime);
    const restored = restore();
    expect(restored.entries).toEqual(player.entries);
    expect(restored.upNext).toEqual(player.upNext);
    expect(restored.currentEntryId).toBe(player.currentEntryId);
    expect(restored.seek()).toBe(31.25);
    expect(restored.playWhenReady).toBe(false);
  });

  it.each(['浏览器', '原生'])(
    '%s 切号后反复导出兼容副本，首个账号仍可单独恢复原队列和进度',
    async platform => {
      const original = saved.get('player');
      const invoke =
        platform === '原生'
          ? vi.fn(async command =>
              command === 'playback_open'
                ? { token: 'open', checkpoint: null }
                : undefined
            )
          : null;
      const first = reactive(new Player());
      const closeFirst = await startPlaybackStorage(
        first,
        'account-123',
        invoke
      );
      await closeFirst();

      saved.set(
        'player.account-456',
        JSON.stringify({
          _enabled: true,
          _list: [201, 202],
          _current: 1,
          _currentTrack: { id: 202 },
        })
      );
      const second = reactive(new Player());
      const closeSecond = await startPlaybackStorage(
        second,
        'account-456',
        null
      );
      second.seek(7);
      exportPlaybackBackup(second);
      second.seek(17);
      exportPlaybackBackup(second);
      await closeSecond();
      expect(restore().currentTrack.id).toBe(202);
      expect(restore().seek()).toBe(17);
      expect(JSON.parse(saved.get('playback.legacyBackup')!)).toEqual({
        player: original,
        playerCurrentTrackTime: '9.125',
      });

      const reopened = reactive(new Player());
      const close = await startPlaybackStorage(reopened, 'account-123', invoke);
      expect(reopened.entries).toEqual(first.entries);
      expect(reopened.upNext).toEqual(first.upNext);
      expect(reopened.currentEntryId).toBe(first.currentEntryId);
      expect(reopened.seek()).toBe(9.125);
      await close();
      const other = reactive(new Player());
      const stop = await startPlaybackStorage(other, 'account-456', null);
      expect(other.currentTrack.id).toBe(202);
      expect(other.seek()).toBe(17);
      stop();
    }
  );

  it('降级导出无法封存或写入进度时，旧版公共键保持原值', async () => {
    const { player, stop } = await migrate();
    const original = saved.get('player');
    player.seek(42);
    for (const failKey of ['playback.legacyBackup', 'playerCurrentTrackTime']) {
      write.mockImplementation((key, value) => {
        if (key === failKey) throw new Error('空间不足');
        saved.set(key, value);
      });
      expect(() => exportPlaybackBackup(player)).toThrow('空间不足');
      expect(saved.get('player')).toBe(original);
      expect(saved.get('playerCurrentTrackTime')).toBe('9.125');
    }
    write.mockImplementation((key, value) => {
      saved.set(key, value);
    });
    await stop();
  });

  it('音量和定位只更新状态，重排时才重新发送队列', async () => {
    const { invoke, player, stop } = await migrate();
    player.volume = 0.6;
    await vi.advanceTimersByTimeAsync(1000);
    player.seek(42.5);
    await vi.advanceTimersByTimeAsync(1000);
    player.moveEntry(player.entries[1].entryId, 0);
    await vi.advanceTimersByTimeAsync(1000);
    const writes = invoke.mock.calls
      .filter(([command]) => command === 'playback_save')
      .map(([, payload]) => payload);
    expect(writes).toHaveLength(4);
    expect(writes[1].queue).toBeUndefined();
    expect(writes[2].queue).toBeUndefined();
    expect(writes[2].state.positionMs).toBe(42500);
    expect(writes[3].queue.entries).not.toEqual(writes[0].queue.entries);
    expect(writes[3].revision).toBeGreaterThan(writes[2].revision);
    stop();
  });

  it('切换账号后不再导入已归属的旧档，原播放器也停止写入', async () => {
    const { invoke, player, stop } = await migrate();
    expect(player.entries).toHaveLength(3);
    stop();
    invoke.mockClear().mockResolvedValueOnce({
      token: 'second',
      checkpoint: null,
    });
    const next = reactive(new Player());
    const close = await startPlaybackStorage(next, 'account-456', invoke);
    expect(next.entries).toEqual([]);
    expect(next.upNext).toEqual([]);
    expect(next.currentEntryId).toBeNull();
    player.volume = 0.2;
    await vi.advanceTimersByTimeAsync(1000);
    expect(invoke.mock.calls).toEqual([
      ['playback_open', { scope: 'account-456' }],
    ]);
    close();
  });
});
