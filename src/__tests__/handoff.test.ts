import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { reactive } from 'vue';
import { BackendHandoffCoordinator } from '@/playback/client/handoff';
import { NativeAudioSlot } from '@/playback/native/nativeAudioSlot';
import { PlaybackSession } from '@/playback/client/session';

const storage = new Map<string, string>();

beforeEach(() => {
  storage.clear();
  vi.stubGlobal('localStorage', {
    getItem: (k: string) => storage.get(k) ?? null,
    setItem: (k: string, v: string) => storage.set(k, String(v)),
    removeItem: (k: string) => storage.delete(k),
  });
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('PB-06 事务型后端交接与回滚', () => {
  it('严格执行静默预备 → 释放旧后端 → 授予独占令牌，并冻结交接期队列写入', async () => {
    const coordinator = new BackendHandoffCoordinator('html');
    const order: string[] = [];
    let releasePrepare!: () => void;

    const fakePlayer = reactive({
      duration: 200,
      loadGeneration: 1,
      queueRevision: 5,
      currentEntryId: 'e-2',
      pendingEntryId: null,
      playId: 'play-9',
      status: 'playing',
      playing: true,
      loading: false,
      playWhenReady: true,
      seekSeq: 0,
      volume: 0.7,
      repeatMode: 'off',
      shuffle: false,
      reversed: false,
      lastError: null,
      get sessionPhase() {
        return coordinator.phase;
      },
      get activeBackend() {
        return coordinator.activeBackend;
      },
      get outputInfo() {
        return {
          backend:
            coordinator.activeBackend === 'native' ? 'wasapi-shared' : 'html',
          mode: coordinator.activeBackend === 'native' ? 'shared' : 'system',
          sampleRateHz: coordinator.activeBackend === 'native' ? 48000 : null,
          verified: false,
        };
      },
      seek: () => 42.25,
      entries: [{ entryId: 'e-2', trackId: 100 }],
      upNext: [],
      execute: vi.fn(),
    });
    const session = new PlaybackSession(fakePlayer);

    const switchPromise = coordinator.switchBackend({
      targetBackend: 'native',
      checkpoint: {
        entryId: 'e-2',
        playId: 'play-9',
        lastScrobbled: 'play-8',
        positionMs: 42250,
        playWhenReady: true,
        muted: false,
        volume: 0.7,
      },
      adapters: {
        html: {
          prepare: async () => null,
          release: async () => {
            order.push('html.release');
            return { positionMs: 42800, silent: true };
          },
          takeover: async () => ({ positionMs: 42800, playing: true }),
          dispose: async () => {},
        },
        native: {
          prepare: async () => {
            order.push('native.prepare');
            await new Promise<void>(r => {
              releasePrepare = r;
            });
            return { slotId: 'native-1' };
          },
          release: async () => ({ positionMs: 42800, silent: true }),
          takeover: async (token, ctx) => {
            order.push(`native.takeover#${token}@${ctx.positionMs}`);
            return { positionMs: ctx.positionMs, playing: ctx.playWhenReady };
          },
          dispose: async () => {
            order.push('native.dispose');
          },
        },
      },
    });

    // 交接冻结期常规队列写入必须返回 SWITCH_IN_PROGRESS
    expect(coordinator.isSwitching).toBe(true);
    const blocked = session.send('enqueue', { trackId: 999 });
    expect(blocked.status).toBe('failed');
    expect(blocked.error).toBe('SWITCH_IN_PROGRESS');

    releasePrepare();
    const res = await switchPromise;
    expect(res.ok).toBe(true);
    expect(res.activeBackend).toBe('native');
    expect(res.positionMs).toBe(42800);
    expect(res.playId).toBe('play-9');
    expect(res.lastScrobbled).toBe('play-8');
    expect(order).toEqual([
      'native.prepare',
      'html.release',
      'native.takeover#2@42800',
    ]);
    expect(session.getSnapshot().output.backend).toBe('wasapi-shared');
    expect(session.getSnapshot().output.sampleRateHz).toBe(48000);
    session.dispose();
  });

  it('交接期间注入暂停、静音和停止意图时，新后端严格遵守最新指令', async () => {
    const coordinator = new BackendHandoffCoordinator('html');
    let finishPrepare!: () => void;
    let observedTakeover: Record<string, unknown> | null = null;

    const p1 = coordinator.switchBackend({
      targetBackend: 'native',
      checkpoint: {
        positionMs: 12000,
        playWhenReady: true,
        muted: false,
        volume: 0.8,
      },
      adapters: {
        html: {
          prepare: async () => null,
          release: async () => ({ positionMs: 12500, silent: true }),
          takeover: async () => ({ positionMs: 12500, playing: false }),
          dispose: async () => {},
        },
        native: {
          prepare: async () => {
            await new Promise<void>(r => {
              finishPrepare = r;
            });
            return {};
          },
          release: async () => ({ positionMs: 12500, silent: true }),
          takeover: async (_token, ctx) => {
            observedTakeover = ctx;
            return { positionMs: ctx.positionMs, playing: ctx.playWhenReady };
          },
          dispose: async () => {},
        },
      },
    });

    coordinator.recordControlIntent('pause');
    coordinator.recordControlIntent('mute');
    finishPrepare();
    const r1 = await p1;
    expect(r1.ok).toBe(true);
    expect(observedTakeover?.playWhenReady).toBe(false);
    expect(observedTakeover?.muted).toBe(true);
    expect(r1.playing).toBe(false);

    // 交接期注入 stop 立即取消接管
    let finish2!: () => void;
    const disposed = vi.fn(async () => {});
    const p2 = coordinator.switchBackend({
      targetBackend: 'html',
      checkpoint: {
        positionMs: 12500,
        playWhenReady: true,
        muted: false,
        volume: 0.8,
      },
      adapters: {
        native: {
          prepare: async () => null,
          release: async () => ({ positionMs: 12500, silent: true }),
          takeover: async () => ({ positionMs: 12500, playing: false }),
          dispose: async () => {},
        },
        html: {
          prepare: async () => {
            await new Promise<void>(r => {
              finish2 = r;
            });
            return {};
          },
          release: async () => ({ positionMs: 12500, silent: true }),
          takeover: vi.fn(),
          dispose: disposed,
        },
      },
    });
    coordinator.recordControlIntent('stop');
    finish2();
    const r2 = await p2;
    expect(r2.ok).toBe(false);
    expect(r2.cancelled).toBe(true);
    expect(disposed).toHaveBeenCalledTimes(1);
    expect(coordinator.activeBackend).toBe('native');
  });

  it('旧后端无法确认静默时严禁双出声；接管失败自动回滚最多一次；重启按交接日志安全暂停恢复', async () => {
    const coordinator = new BackendHandoffCoordinator('html');
    const nativeTakeover = vi.fn();
    const nativeDispose = vi.fn(async () => {});

    // 1. 旧后端无法确认静默 -> 中止接管
    const rNotSilent = await coordinator.switchBackend({
      targetBackend: 'native',
      checkpoint: {
        positionMs: 5000,
        playWhenReady: true,
        muted: false,
        volume: 1,
      },
      adapters: {
        html: {
          prepare: async () => null,
          release: async () => ({ positionMs: 5000, silent: false }),
          takeover: async () => ({ positionMs: 5000, playing: false }),
          dispose: async () => {},
        },
        native: {
          prepare: async () => ({}),
          release: async () => ({ positionMs: 5000, silent: true }),
          takeover: nativeTakeover,
          dispose: nativeDispose,
        },
      },
    });
    expect(rNotSilent.ok).toBe(false);
    expect(rNotSilent.error).toBe('HANDOFF_FAILED');
    expect(nativeTakeover).not.toHaveBeenCalled();
    expect(nativeDispose).toHaveBeenCalledTimes(1);

    // 2. 候选接管失败 -> 撤销候选输出权并重建旧后端（安全暂停）
    const rebuild = vi.fn(async () => {});
    const rFail = await coordinator.switchBackend({
      targetBackend: 'native',
      checkpoint: {
        positionMs: 8000,
        playWhenReady: true,
        muted: false,
        volume: 1,
      },
      adapters: {
        html: {
          prepare: async () => null,
          release: async () => ({ positionMs: 8400, silent: true }),
          takeover: async () => ({ positionMs: 8400, playing: false }),
          rebuild,
          dispose: async () => {},
        },
        native: {
          prepare: async () => ({}),
          release: async () => ({ positionMs: 8400, silent: true }),
          takeover: async () => {
            throw new Error('DEVICE_BUSY');
          },
          dispose: nativeDispose,
        },
      },
    });
    expect(rFail.ok).toBe(false);
    expect(rFail.recovered).toBe(true);
    expect(rFail.playWhenReady).toBe(false);
    expect(rebuild).toHaveBeenCalledTimes(1);
    expect(coordinator.activeBackend).toBe('html');

    // 自动回切次数已达上限 1 次，拒绝再次自动回切
    const rCap = await coordinator.switchBackend({
      targetBackend: 'native',
      checkpoint: { positionMs: 8400, playWhenReady: false },
      adapters: { html: {} as never, native: {} as never },
      isAutoFallback: true,
    });
    expect(rCap.ok).toBe(false);
    expect(rCap.fallbackExhausted).toBe(true);

    // 3. 中断重启后从持久化日志安全暂停恢复
    storage.set(
      'ypm.playback.handoff.v1',
      JSON.stringify({
        stage: 'taking_over',
        from: 'html',
        to: 'native',
        positionMs: 19300,
        entryId: 'e-5',
        playId: 'play-11',
        lastScrobbled: 'play-10',
      })
    );
    const rebooted = new BackendHandoffCoordinator('native');
    const recovered = rebooted.recoverInterruptedHandoff();
    expect(recovered).toEqual({
      recoveredFromInterruption: true,
      backend: 'html',
      positionMs: 19300,
      playWhenReady: false,
      entryId: 'e-5',
      playId: 'play-11',
      lastScrobbled: 'play-10',
    });
    expect(rebooted.activeBackend).toBe('html');
    expect(storage.has('ypm.playback.handoff.v1')).toBe(false);
  });
});

describe('WIN-01 原生音频槽位生命周期与设备断连暂停', () => {
  it('完成准备、启动、定位、暂停、设备断连触发与幂等卸载', async () => {
    const invoke = vi.fn(
      async (cmd: string, args?: Record<string, unknown>) => {
        if (cmd === 'audio_prepare') {
          return {
            slotId: 'native-42',
            durationMs: 180000,
            positionMs: 10000,
            signalChain: {
              output: {
                backend: 'wasapi-shared',
                sampleRateHz: 48000,
                underruns: 0,
              },
            },
          };
        }
        if (cmd === 'audio_start') {
          return { slotId: 'native-42', positionMs: 10000, playing: true };
        }
        if (cmd === 'audio_seek') {
          return Number(args?.positionMs || 0);
        }
        if (cmd === 'audio_pause') {
          return { slotId: 'native-42', positionMs: 35000, playing: false };
        }
        return undefined;
      }
    );

    const slot = new NativeAudioSlot({
      src: '/local/audio?id=local:1',
      localTrackId: 'local:1',
      initialPositionSec: 10,
      volume: 0.6,
      invoke,
    });
    const onReady = vi.fn();
    const onDeviceLost = vi.fn();
    slot.onReady = onReady;
    slot.onDeviceLost = onDeviceLost;

    await Promise.resolve();
    await Promise.resolve();
    expect(onReady).toHaveBeenCalledTimes(1);
    expect(slot.state()).toBe('loaded');
    expect(slot.duration()).toBe(180);

    const onStarted = vi.fn();
    await slot.play(onStarted);
    expect(onStarted).toHaveBeenCalledTimes(1);
    expect(slot.playing()).toBe(true);

    slot.seek(35);
    expect(invoke).toHaveBeenCalledWith('audio_seek', {
      slotId: 'native-42',
      positionMs: 35000,
      seekSeq: 1,
    });

    slot._handleDeviceLost();
    expect(slot.playing()).toBe(false);
    expect(onDeviceLost).toHaveBeenCalledTimes(1);

    slot.unload();
    slot.unload();
    const disposeCalls = invoke.mock.calls.filter(
      ([c]) => c === 'audio_dispose'
    );
    expect(disposeCalls).toHaveLength(1);
  });
});
