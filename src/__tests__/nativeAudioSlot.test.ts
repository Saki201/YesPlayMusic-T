import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { NativeAudioSlot } from '@/playback/native/nativeAudioSlot';

const slots: NativeAudioSlot[] = [];
const flush = () => vi.advanceTimersByTimeAsync(0);

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

beforeEach(() => {
  vi.useFakeTimers();
});

afterEach(async () => {
  await Promise.all(slots.splice(0).map(slot => slot.dispose().catch(() => {})));
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

describe('NativeAudioSlot 会话隔离与事件/轮询去重', () => {
  it('事件注册同步失败时仍能播放、降级读钟并释放原生槽', async () => {
    const listen = () => {
      throw new Error('事件桥不可用');
    };
    vi.stubGlobal('window', { __TAURI__: { event: { listen } } });
    const slotId = 'win-fallback';
    const invoke = vi.fn(async (command: string) => {
      if (command === 'audio_prepare') return { slotId, durationMs: 120000 };
      return { slotId, positionMs: 0, playing: true };
    });
    const slot = new NativeAudioSlot({ src: 'a.wav', invoke });
    slots.push(slot);
    await flush();
    expect(slot.state()).toBe('loaded');
    expect(slot.canWake).toBe(false);
    await slot.play();
    await vi.advanceTimersByTimeAsync(1500);
    expect(invoke).toHaveBeenCalledWith('audio_read_clock', { slotId });
    await slot.dispose();
    expect(invoke).toHaveBeenCalledWith('audio_dispose', { slotId });
  });

  it('拒绝旧 sessionId、loadGeneration、playId 与重复/旧 revision 的事件和回执', async () => {
    let listener: ((event: unknown) => void) | null = null;
    const unlisten = vi.fn();
    vi.stubGlobal('window', {
      __TAURI__: {
        event: {
          listen: vi.fn(async (_name, fn) => {
            listener = fn;
            return unlisten;
          }),
        },
      },
    });
    const invoke = vi.fn(async (cmd: string) => {
      if (cmd === 'audio_prepare') {
        return {
          slotId: 'win-1',
          sessionId: 's-2',
          loadGeneration: 3,
          playId: 'play-4',
          revision: 5,
          durationMs: 120000,
          positionMs: 1000,
        };
      }
      if (cmd === 'audio_read_clock') {
        return {
          slotId: 'win-1',
          sessionId: 's-2',
          loadGeneration: 3,
          playId: 'play-4',
          revision: 6,
          positionMs: 9000,
          playing: true,
        };
      }
      return undefined;
    });
    const slot = new NativeAudioSlot({
      src: 'a.wav',
      invoke,
      sessionId: 's-2',
      loadGeneration: 3,
      playId: 'play-4',
    });
    slots.push(slot);
    await flush();
    expect(slot.state()).toBe('loaded');

    // 空载荷或旧身份事件在派发前被拒绝，不触发 audio_read_clock
    expect(() => listener?.(null)).not.toThrow();
    expect(() => listener?.({ payload: null })).not.toThrow();
    for (const stale of [
      { slotId: 'win-1', sessionId: 's-1' },
      { slotId: 'win-1', loadGeneration: 2 },
      { slotId: 'win-1', loadGeneration: 4 },
      { slotId: 'win-1', playId: 'play-3' },
      { slotId: 'win-1', revision: 4 },
      { slotId: 'win-1', revision: 5 },
    ]) {
      listener?.({ payload: stale });
    }
    await flush();
    expect(invoke.mock.calls.filter(([c]) => c === 'audio_read_clock')).toHaveLength(0);

    // 只有部分状态的事件应补读，避免用缺失的 positionMs 将进度清零。
    listener?.({
      payload: {
        slotId: 'win-1',
        sessionId: 's-2',
        loadGeneration: 3,
        playId: 'play-4',
        revision: 6,
        playing: true,
      },
    });
    await flush();
    expect(invoke.mock.calls.filter(([c]) => c === 'audio_read_clock')).toHaveLength(1);
    expect(slot.seek()).toBe(9);

    // 重复 revision=6 事件被拒绝
    listener?.({ payload: { slotId: 'win-1', revision: 6 } });
    await flush();
    expect(invoke.mock.calls.filter(([c]) => c === 'audio_read_clock')).toHaveLength(1);

    // 返回旧身份的 audio_read_clock 被丢弃，不回退进度或触发终态
    const onEnd = vi.fn();
    slot.onEnd = onEnd;
    for (const badClock of [
      { slotId: 'win-other', positionMs: 100, ended: true },
      { slotId: 'win-1', sessionId: 's-1', positionMs: 100, ended: true },
      { slotId: 'win-1', loadGeneration: 2, positionMs: 100, ended: true },
      { slotId: 'win-1', playId: 'play-3', positionMs: 100, ended: true },
      { slotId: 'win-1', revision: 5, positionMs: 100, ended: true },
    ]) {
      invoke.mockResolvedValueOnce(badClock);
      expect(await slot.reconcile()).toBeNull();
    }
    expect(slot.seek()).toBe(9);
    expect(onEnd).not.toHaveBeenCalled();

    // 切换上下文到 play-5 后，旧 play-4 被退役
    slot.setSessionContext({ playId: 'play-5' });
    invoke.mockResolvedValueOnce({
      slotId: 'win-1',
      playId: 'play-4',
      positionMs: 0,
      ended: true,
    });
    expect(await slot.reconcile()).toBeNull();
    expect(onEnd).not.toHaveBeenCalled();

    // 释放最后一个槽后卸载事件监听
    await slot.dispose();
    expect(unlisten).toHaveBeenCalledOnce();
  });

  it('audio_prepare 返回不匹配会话身份时立即释放并报错', async () => {
    const invoke = vi.fn(async (cmd: string) => {
      if (cmd === 'audio_prepare') {
        return { slotId: 'win-stale', sessionId: 's-old', durationMs: 10000 };
      }
      return undefined;
    });
    const slot = new NativeAudioSlot({ src: 'a.wav', invoke, sessionId: 's-new' });
    slots.push(slot);
    const onError = vi.fn();
    slot.onError = onError;
    await flush();
    expect(slot.state()).toBe('unloaded');
    expect(onError).toHaveBeenCalledWith('STALE_SESSION');
    expect(invoke).toHaveBeenCalledWith('audio_dispose', { slotId: 'win-stale' });
  });

  it('统一事件与轮询的 in-flight 去重，定位期间事件延后补读且在途不空转', async () => {
    const reads: ReturnType<typeof deferred<Record<string, unknown>>>[] = [];
    const seekGate = deferred<number>();
    const invoke = vi.fn(async (cmd: string) => {
      if (cmd === 'audio_prepare') return { slotId: 'win-2', durationMs: 120000 };
      if (cmd === 'audio_start') return { slotId: 'win-2', playing: true, positionMs: 0 };
      if (cmd === 'audio_seek') return seekGate.promise;
      if (cmd === 'audio_read_clock') {
        const d = deferred<Record<string, unknown>>();
        reads.push(d);
        return d.promise;
      }
      return undefined;
    });
    const slot = new NativeAudioSlot({ src: 'a.wav', invoke });
    slots.push(slot);
    await flush();
    await slot.play();

    // 1500ms 轮询发起 1 次读钟；期间重复轮询与多次事件合并为最多 1 次补读
    await vi.advanceTimersByTimeAsync(1500);
    expect(reads).toHaveLength(1);
    const pPoll = slot.reconcile(false);
    const pEv1 = slot.reconcile(true);
    const pEv2 = slot.reconcile(true);
    expect(pEv1).toBe(pPoll);
    expect(pEv2).toBe(pPoll);
    expect(reads).toHaveLength(1);

    // 读钟在途超过 3000ms 时不额外启动轮询
    await vi.advanceTimersByTimeAsync(3000);
    expect(reads).toHaveLength(1);

    // 首次读钟完成后不应用中间值，只补读一次最新值
    reads[0].resolve({ slotId: 'win-2', positionMs: 1500, playing: true });
    await flush();
    expect(reads).toHaveLength(2);
    reads[1].resolve({ slotId: 'win-2', positionMs: 4600, playing: true });
    await expect(pPoll).resolves.toMatchObject({ positionMs: 4600 });
    expect(slot.seek()).toBeCloseTo(4.6);

    // 定位期间事件在定位结束后触发一次补读
    const seeking = slot.seekConfirmed(20000);
    await slot.reconcile(true);
    expect(reads).toHaveLength(2);
    seekGate.resolve(20000);
    await seeking;
    await flush();
    expect(reads).toHaveLength(3);
    reads[2].resolve({ slotId: 'win-2', positionMs: 20100, playing: true });
    await flush();
    expect(slot.seek()).toBeCloseTo(20.1);
  });

  it('在途读钟期间播放令牌变化后，挂起的刷新会丢弃旧读数并补读一次', async () => {
    const reads: ReturnType<typeof deferred<Record<string, unknown>>>[] = [];
    const invoke = vi.fn(async (cmd: string) => {
      if (cmd === 'audio_prepare') return { slotId: 'win-3', durationMs: 120000 };
      if (cmd === 'audio_start') return { slotId: 'win-3', playing: true, positionMs: 0 };
      if (cmd === 'audio_pause') return { slotId: 'win-3', playing: false, positionMs: 500 };
      if (cmd === 'audio_read_clock') {
        const d = deferred<Record<string, unknown>>();
        reads.push(d);
        return d.promise;
      }
      return undefined;
    });
    const slot = new NativeAudioSlot({ src: 'a.wav', invoke });
    slots.push(slot);
    await flush();
    await slot.play();
    const pending = slot.reconcile(false);
    expect(reads).toHaveLength(1);

    await slot.pauseConfirmed();
    await slot.play();
    void slot.reconcile(true);

    const onEnd = vi.fn();
    slot.onEnd = onEnd;
    reads[0].resolve({ slotId: 'win-3', positionMs: 120000, ended: true });
    await flush();
    expect(onEnd).not.toHaveBeenCalled();
    expect(reads).toHaveLength(2);

    reads[1].resolve({ slotId: 'win-3', positionMs: 600, playing: true });
    await expect(pending).resolves.toMatchObject({ positionMs: 600 });
  });

  it('终态回调最多触发一次，且已卸载槽不注册淡出定时器', async () => {
    const invoke = vi.fn(async (cmd: string) => {
      if (cmd === 'audio_prepare') return { slotId: 'win-4', durationMs: 10000 };
      if (cmd === 'audio_schedule_transition') throw new Error('BUSY');
      return undefined;
    });
    const slot = new NativeAudioSlot({ src: 'a.wav', invoke });
    const next = new NativeAudioSlot({ src: 'b.wav', invoke });
    slots.push(slot, next);
    await flush();

    await expect(slot.scheduleTransition(next, 500, () => true)).rejects.toThrow('BUSY');
    expect(next._transitionFromId).toBeNull();

    const onDeviceLost = vi.fn();
    slot.onDeviceLost = onDeviceLost;
    slot._handleDeviceLost();
    slot._handleDeviceLost();
    expect(onDeviceLost).toHaveBeenCalledTimes(1);

    await slot.dispose();
    const onFadeDone = vi.fn();
    slot.fade(1, 0, 200, onFadeDone);
    await vi.advanceTimersByTimeAsync(500);
    expect(onFadeDone).not.toHaveBeenCalled();
  });

  it('事件优先时钟：事件直推零 IPC 读钟、支持 seekSeq/终态去重与区间循环，30s 稳态 IPC 显著下降', async () => {
    let listener: ((event: unknown) => void) | null = null;
    vi.stubGlobal('window', {
      __TAURI__: {
        event: {
          listen: vi.fn(async (_name, fn) => {
            listener = fn;
            return vi.fn();
          }),
        },
      },
    });
    let readCount = 0;
    const invoke = vi.fn(async (cmd: string, args?: Record<string, unknown>) => {
      if (cmd === 'audio_prepare') {
        return { slotId: 'win-ev', durationMs: 120000, positionMs: 0, revision: 1 };
      }
      if (cmd === 'audio_start') {
        return { slotId: 'win-ev', playing: true, positionMs: 0, revision: 2 };
      }
      if (cmd === 'audio_seek') {
        return Number(args?.positionMs ?? 0);
      }
      if (cmd === 'audio_set_range_loop') {
        return 5000;
      }
      if (cmd === 'audio_read_clock') {
        readCount++;
        return {
          slotId: 'win-ev',
          positionMs: 10000 * readCount,
          durationMs: 120000,
          playing: true,
          revision: 100 + readCount,
        };
      }
      return undefined;
    });

    const slot = new NativeAudioSlot({ src: 'a.wav', invoke });
    slots.push(slot);
    await flush();
    await slot.play();
    expect(slot.canWake).toBe(true);

    // 事件自带完整时钟载荷时直接应用，不发 audio_read_clock
    listener?.({
      payload: {
        slotId: 'win-ev',
        positionMs: 5200,
        durationMs: 120000,
        playing: true,
        revision: 3,
        seekSeq: 0,
      },
    });
    await flush();
    expect(readCount).toBe(0);
    expect(slot.seek()).toBeCloseTo(5.2, 2);

    // 区间循环下，本地推进时钟仍按区间取模回绕
    await slot.setRangeLoop({ startMs: 5000, endMs: 8000 });
    await vi.advanceTimersByTimeAsync(4500);
    expect(slot.seek()).toBeCloseTo(6.5, 1);

    // 取消区间循环并定位后，旧 seekSeq 的迟到事件被拦截
    await slot.setRangeLoop(null);
    // 设置和清除区间不会改变原生 seekSeq，后续推送仍需更新锚点。
    listener?.({
      payload: {
        slotId: 'win-ev', positionMs: 8600, playing: true, revision: 4, seekSeq: 0,
      },
    });
    expect(slot.seek()).toBeCloseTo(8.6, 1);
    await slot.seekConfirmed(20000);
    listener?.({
      payload: {
        slotId: 'win-ev',
        positionMs: 6000,
        playing: true,
        revision: 5,
        seekSeq: 0,
      },
    });
    expect(slot.seek()).toBeCloseTo(20, 1);

    // 观察 30 秒稳态播放的 watchdog IPC 次数（10s 一次，共 3 次，远低于原 1.5s 轮询的 20 次）
    readCount = 0;
    await vi.advanceTimersByTimeAsync(30000);
    expect(readCount).toBe(3);

    // 事件直推终态只触发一次 onEnd，且不额外读钟
    const onEnd = vi.fn();
    slot.onEnd = onEnd;
    listener?.({
      payload: {
        slotId: 'win-ev',
        positionMs: 120000,
        durationMs: 120000,
        playing: false,
        ended: true,
        revision: 200,
        seekSeq: 3,
      },
    });
    listener?.({
      payload: {
        slotId: 'win-ev',
        positionMs: 120000,
        durationMs: 120000,
        playing: false,
        ended: true,
        revision: 201,
        seekSeq: 3,
      },
    });
    expect(onEnd).toHaveBeenCalledTimes(1);
    expect(readCount).toBe(3);
  });
});
