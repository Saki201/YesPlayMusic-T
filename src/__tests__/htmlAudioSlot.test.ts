import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { isReactive, reactive } from 'vue';
import { HtmlAudioSlot, createAudioSlot } from '@/utils/htmlAudioSlot';

type ListenerFn = (event: Event) => void;

class MockAudio extends EventTarget {
  src = '';
  crossOrigin: string | null = null;
  preload = '';
  volume = 1;
  paused = true;
  ended = false;
  readyState = 0;
  duration = 120;
  seeking = false;
  error: { code: number } | null = null;
  oncanplay: ListenerFn | null = null;
  onloadedmetadata: ListenerFn | null = null;
  onended: ListenerFn | null = null;
  onerror: ListenerFn | null = null;
  onpause: ListenerFn | null = null;
  onwaiting: ListenerFn | null = null;
  onplaying: ListenerFn | null = null;
  onseeked: ListenerFn | null = null;

  private _currentTime = 0;
  currentTimeWrites: number[] = [];
  onSetCurrentTime: ((value: number, audio: MockAudio) => void) | null = null;
  onLoad: ((audio: MockAudio) => void) | null = null;
  onPause: ((audio: MockAudio) => void) | null = null;
  activeListeners = new Map<string, Set<ListenerFn>>();
  recordedListeners = new Map<string, ListenerFn[]>();

  get currentTime() {
    return this._currentTime;
  }

  set currentTime(value: number) {
    this.currentTimeWrites.push(value);
    if (this.onSetCurrentTime) {
      this.onSetCurrentTime(value, this);
      return;
    }
    this._currentTime = value;
  }

  setRawTime(value: number) {
    this._currentTime = value;
  }

  override addEventListener(
    type: string,
    listener: EventListenerOrEventListenerObject | null,
    options?: boolean | AddEventListenerOptions
  ) {
    super.addEventListener(type, listener, options);
    if (typeof listener === 'function') {
      let set = this.activeListeners.get(type);
      if (!set) {
        set = new Set();
        this.activeListeners.set(type, set);
      }
      set.add(listener);
      let list = this.recordedListeners.get(type);
      if (!list) {
        list = [];
        this.recordedListeners.set(type, list);
      }
      list.push(listener);
    }
  }

  override removeEventListener(
    type: string,
    listener: EventListenerOrEventListenerObject | null,
    options?: boolean | EventListenerOptions
  ) {
    super.removeEventListener(type, listener, options);
    if (typeof listener === 'function') {
      this.activeListeners.get(type)?.delete(listener);
    }
  }

  listenerCount(type?: string) {
    if (type) return this.activeListeners.get(type)?.size ?? 0;
    let total = 0;
    for (const set of this.activeListeners.values()) total += set.size;
    return total;
  }

  emit(type: string) {
    const event = new Event(type);
    this.dispatchEvent(event);
    const handler = Reflect.get(this, `on${type}`) as ListenerFn | null;
    handler?.call(this, event);
  }

  ready(duration = this.duration) {
    this.duration = duration;
    this.readyState = 4;
    this.emit('canplay');
  }

  load() {
    this.onLoad?.(this);
  }

  pause() {
    if (this.onPause) {
      this.onPause(this);
      return;
    }
    this.paused = true;
  }

  removeAttribute(name: string) {
    if (name === 'src') this.src = '';
  }
}

function createLoadedSlot(options: { src?: string; duration?: number } = {}) {
  const slot = new HtmlAudioSlot({
    src: options.src ?? 'mock://track.flac',
    volume: 0.8,
  });
  const audio = slot.node as unknown as MockAudio;
  audio.ready(options.duration ?? 120);
  return { slot, audio };
}

beforeEach(() => {
  vi.useFakeTimers();
  vi.stubGlobal('Audio', MockAudio);
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('HtmlAudioSlot.seekConfirmed', () => {
  it('已在目标位置容差内时走快路径，不写 currentTime、不注册监听器、不建定时器', async () => {
    const { slot, audio } = createLoadedSlot();
    audio.setRawTime(12.02);

    await expect(slot.seekConfirmed(12000)).resolves.toBe(12020);
    expect(audio.currentTimeWrites).toEqual([]);
    expect(audio.listenerCount()).toBe(0);
    expect(audio.recordedListeners.size).toBe(0);
    expect(vi.getTimerCount()).toBe(0);
  });

  it('currentTime 赋值后同步到达目标时立即 resolve，且不遗留监听器与定时器', async () => {
    const { slot, audio } = createLoadedSlot();

    await expect(slot.seekConfirmed(30500)).resolves.toBe(30500);
    expect(audio.currentTimeWrites).toEqual([30.5]);
    expect(audio.listenerCount()).toBe(0);
    expect(vi.getTimerCount()).toBe(0);

    await expect(slot.seekConfirmed(999000)).resolves.toBe(120000);
    await expect(slot.seekConfirmed(-500)).resolves.toBe(0);
    await expect(slot.seekConfirmed(Number.NaN)).resolves.toBe(0);
  });

  it('异步 seek 忽略 seeking 期间的提前/迟到 seeked，并在确认落点后清理资源', async () => {
    const { slot, audio } = createLoadedSlot();
    audio.onSetCurrentTime = (value, node) => {
      node.setRawTime(value);
      node.seeking = true;
    };

    const pending = slot.seekConfirmed(25000);
    let settled = false;
    void pending.then(() => {
      settled = true;
    });

    expect(audio.listenerCount()).toBeGreaterThan(0);
    expect(vi.getTimerCount()).toBe(1);

    audio.dispatchEvent(new Event('seeked'));
    await Promise.resolve();
    expect(settled).toBe(false);

    audio.seeking = false;
    audio.setRawTime(25.03);
    audio.dispatchEvent(new Event('seeked'));

    await expect(pending).resolves.toBe(25030);
    expect(audio.listenerCount()).toBe(0);
    expect(vi.getTimerCount()).toBe(0);
  });

  it('seeked 落点偏差超阈值或 currentTime 抛错时 reject 并清理监听器与定时器', async () => {
    const { slot, audio } = createLoadedSlot();
    audio.onSetCurrentTime = (value, node) => {
      node.setRawTime(value);
      node.seeking = true;
    };

    const drifted = slot.seekConfirmed(40000);
    audio.seeking = false;
    audio.setRawTime(40.06);
    audio.dispatchEvent(new Event('seeked'));
    await expect(drifted).rejects.toThrow('SEEK_FAILED');
    expect(audio.listenerCount()).toBe(0);
    expect(vi.getTimerCount()).toBe(0);

    const boom = new Error('INVALID_STATE');
    audio.onSetCurrentTime = () => {
      throw boom;
    };
    await expect(slot.seekConfirmed(50000)).rejects.toBe(boom);
    expect(audio.listenerCount()).toBe(0);
    expect(vi.getTimerCount()).toBe(0);
  });

  it.each(['onerror', 'emit-error', 'error', 'abort', 'emptied'] as const)(
    '等待期间发生 %s 时 reject SEEK_FAILED 并清理监听器与定时器',
    async trigger => {
      const { slot, audio } = createLoadedSlot();
      const onError = vi.fn();
      slot.onError = onError;
      audio.onSetCurrentTime = (value, node) => {
        node.setRawTime(value);
        node.seeking = true;
      };

      const pending = slot.seekConfirmed(18000);
      if (trigger === 'onerror') {
        audio.error = { code: 3 };
        audio.onerror?.(new Event('error'));
        expect(onError).toHaveBeenCalledTimes(1);
        expect(onError).toHaveBeenCalledWith(3);
      } else if (trigger === 'emit-error') {
        audio.error = { code: 4 };
        audio.emit('error');
        expect(onError).toHaveBeenCalledTimes(1);
        expect(onError).toHaveBeenCalledWith(4);
      } else {
        if (trigger === 'error') audio.onerror = null;
        audio.dispatchEvent(new Event(trigger));
      }

      await expect(pending).rejects.toThrow('SEEK_FAILED');
      expect(audio.listenerCount()).toBe(0);
      expect(vi.getTimerCount()).toBe(0);
    }
  );

  it('ended 在未落点且 !seeking 时失败，在 seeking 期间被忽略，在已落点到尾部时成功', async () => {
    const { slot, audio } = createLoadedSlot({ duration: 100 });
    audio.onSetCurrentTime = (value, node) => {
      node.setRawTime(value);
      node.seeking = true;
    };

    const truncated = slot.seekConfirmed(60000);
    audio.seeking = false;
    audio.setRawTime(20);
    audio.dispatchEvent(new Event('ended'));
    await expect(truncated).rejects.toThrow('SEEK_FAILED');
    expect(audio.listenerCount()).toBe(0);

    const staleEnded = slot.seekConfirmed(30000);
    slot.onEnd = vi.fn();
    audio.emit('ended');
    expect(slot.onEnd).not.toHaveBeenCalled();
    audio.seeking = false;
    audio.setRawTime(30);
    audio.dispatchEvent(new Event('seeked'));
    await expect(staleEnded).resolves.toBe(30000);

    const toEnd = slot.seekConfirmed(100000);
    audio.seeking = false;
    audio.setRawTime(100);
    audio.emit('ended');
    expect(slot.onEnd).toHaveBeenCalledOnce();
    await expect(toEnd).resolves.toBe(100000);
    expect(audio.listenerCount()).toBe(0);
    expect(vi.getTimerCount()).toBe(0);
  });

  it('非 loaded、已有 audio.error、readyState 为 0 或赋值后置位 error 时不挂起', async () => {
    const loadingSlot = new HtmlAudioSlot({ src: 'mock://loading.mp3' });
    await expect(loadingSlot.seekConfirmed(1000)).rejects.toThrow(
      'STALE_SESSION'
    );

    const { slot, audio } = createLoadedSlot();
    audio.setRawTime(10);
    audio.error = { code: 2 };
    await expect(slot.seekConfirmed(10000)).rejects.toThrow('SEEK_FAILED');
    expect(audio.listenerCount()).toBe(0);

    audio.error = null;
    audio.readyState = 0;
    await expect(slot.seekConfirmed(10000)).rejects.toThrow('SEEK_FAILED');
    expect(audio.listenerCount()).toBe(0);

    audio.readyState = 4;
    audio.onSetCurrentTime = (value, node) => {
      node.setRawTime(value);
      node.error = { code: 4 };
    };
    await expect(slot.seekConfirmed(20000)).rejects.toThrow('SEEK_FAILED');
    expect(audio.listenerCount()).toBe(0);
    expect(vi.getTimerCount()).toBe(0);
  });

  it('挂起无 seeked 时单次超时（不建周期轮询）并清理，超时后迟到事件不误触发', async () => {
    const intervalSpy = vi.spyOn(globalThis, 'setInterval');
    const { slot, audio } = createLoadedSlot();
    audio.onSetCurrentTime = (value, node) => {
      node.setRawTime(value);
      node.seeking = true;
    };

    const hung = slot.seekConfirmed(15000);
    const hungAssertion = expect(hung).rejects.toThrow('SEEK_FAILED');
    expect(intervalSpy).not.toHaveBeenCalled();

    const staleSeeked = audio.recordedListeners.get('seeked')?.[0];
    audio.dispatchEvent(new Event('stalled'));
    audio.dispatchEvent(new Event('suspend'));

    await vi.advanceTimersByTimeAsync(9999);
    expect(audio.listenerCount()).toBeGreaterThan(0);

    await vi.advanceTimersByTimeAsync(1);
    await hungAssertion;
    expect(audio.listenerCount()).toBe(0);
    expect(vi.getTimerCount()).toBe(0);

    const next = slot.seekConfirmed(45000);
    audio.seeking = false;
    audio.setRawTime(15);
    staleSeeked?.(new Event('seeked'));

    audio.setRawTime(45);
    audio.dispatchEvent(new Event('seeked'));
    await expect(next).resolves.toBe(45000);
    expect(audio.listenerCount()).toBe(0);
    expect(vi.getTimerCount()).toBe(0);
  });

  it('短暂 stalled 后在超时前收到 seeked 可正常成功', async () => {
    const { slot, audio } = createLoadedSlot();
    audio.onSetCurrentTime = (value, node) => {
      node.setRawTime(value);
      node.seeking = true;
    };

    const pending = slot.seekConfirmed(22000);
    audio.dispatchEvent(new Event('stalled'));
    await vi.advanceTimersByTimeAsync(4000);
    audio.seeking = false;
    audio.dispatchEvent(new Event('seeked'));

    await expect(pending).resolves.toBe(22000);
    expect(audio.listenerCount()).toBe(0);
    expect(vi.getTimerCount()).toBe(0);
  });

  it('被新 seekConfirmed 或 seek(pos) 取代时立即 reject SUPERSEDED，旧回调与旧定时器不干扰新请求', async () => {
    const { slot, audio } = createLoadedSlot();
    audio.onSetCurrentTime = (value, node) => {
      node.setRawTime(value);
      node.seeking = true;
    };

    const first = slot.seekConfirmed(10000);
    const firstAssertion = expect(first).rejects.toThrow('SUPERSEDED');
    const firstSeeked = audio.recordedListeners.get('seeked')?.[0];
    const firstError = audio.recordedListeners.get('error')?.[0];

    // 只读 seek() 不应取消在途 seekConfirmed
    expect(slot.seek()).toBe(10);
    expect(audio.listenerCount()).toBeGreaterThan(0);

    await vi.advanceTimersByTimeAsync(6000);
    const second = slot.seekConfirmed(50000);
    await firstAssertion;
    expect(vi.getTimerCount()).toBe(1);

    // 即使手动触发已保存的旧监听器，也不得影响第二次定位
    audio.seeking = false;
    audio.setRawTime(10);
    firstSeeked?.(new Event('seeked'));
    firstError?.(new Event('error'));
    audio.seeking = true;

    // 推进 5000ms（已超过 first 的 10000ms，未超过 second 的 10000ms）
    await vi.advanceTimersByTimeAsync(5000);
    expect(audio.listenerCount()).toBeGreaterThan(0);

    audio.seeking = false;
    audio.setRawTime(50);
    audio.dispatchEvent(new Event('seeked'));
    await expect(second).resolves.toBe(50000);
    expect(audio.listenerCount()).toBe(0);
    expect(vi.getTimerCount()).toBe(0);

    // 写入 seek(pos) 也应立即取代在途 seekConfirmed
    const third = slot.seekConfirmed(70000);
    slot.seek(80);
    await expect(third).rejects.toThrow('SUPERSEDED');
    expect(audio.currentTime).toBe(80);
    expect(audio.listenerCount()).toBe(0);
    expect(vi.getTimerCount()).toBe(0);
  });

  it('currentTime setter 同步重入替换或卸载时不会泄漏定时器或覆盖新等待者', async () => {
    const { slot, audio } = createLoadedSlot();
    let reentered: Promise<number> | null = null;
    audio.onSetCurrentTime = (value, node) => {
      node.setRawTime(value);
      node.seeking = true;
      if (value === 10) {
        reentered = slot.seekConfirmed(35000);
      }
    };

    await expect(slot.seekConfirmed(10000)).rejects.toThrow('SUPERSEDED');
    expect(vi.getTimerCount()).toBe(1);
    audio.seeking = false;
    audio.dispatchEvent(new Event('seeked'));
    await expect(reentered).resolves.toBe(35000);
    expect(audio.listenerCount()).toBe(0);
    expect(vi.getTimerCount()).toBe(0);

    const second = createLoadedSlot();
    second.audio.onSetCurrentTime = (value, node) => {
      node.setRawTime(value);
      node.seeking = true;
      second.slot.unload();
    };
    await expect(second.slot.seekConfirmed(12000)).rejects.toThrow('CANCELLED');
    expect(second.audio.listenerCount()).toBe(0);
    expect(vi.getTimerCount()).toBe(0);
  });

  it.each(['unload', 'dispose', 'release'] as const)(
    '%s 期间即使 load() 同步触发 abort/emptied/error，仍以 CANCELLED 结束并清零监听器与定时器',
    async method => {
      const { slot, audio } = createLoadedSlot();
      audio.paused = false;
      audio.onSetCurrentTime = (value, node) => {
        node.setRawTime(value);
        node.seeking = true;
      };
      audio.onLoad = node => {
        node.emit('abort');
        node.emit('emptied');
        node.emit('error');
      };

      const pending = slot.seekConfirmed(33000);
      const savedCanplay = audio.oncanplay;
      const savedMetadata = audio.onloadedmetadata;
      const savedEnded = audio.onended;
      const savedError = audio.onerror;
      const onReady = vi.fn();
      const onEnd = vi.fn();
      const onError = vi.fn();

      const result = slot[method]();
      if (method === 'release') {
        expect(result).toEqual({ silent: true, positionMs: 33000 });
      }
      await expect(pending).rejects.toThrow('CANCELLED');
      expect(audio.listenerCount()).toBe(0);
      expect(vi.getTimerCount()).toBe(0);
      expect(slot.state()).toBe('unloaded');

      // 迟到的旧属性回调不得复活已卸载槽位或触发回调
      slot.onReady = onReady;
      slot.onEnd = onEnd;
      slot.onError = onError;
      savedCanplay?.(new Event('canplay'));
      savedMetadata?.(new Event('loadedmetadata'));
      savedEnded?.(new Event('ended'));
      savedError?.(new Event('error'));
      expect(slot.state()).toBe('unloaded');
      expect(onReady).not.toHaveBeenCalled();
      expect(onEnd).not.toHaveBeenCalled();
      expect(onError).not.toHaveBeenCalled();
      await expect(slot.seekConfirmed(1000)).rejects.toThrow('STALE_SESSION');

      // 重复卸载保持幂等
      slot.unload();
      slot.dispose();
    }
  );

  it('保留 release PAUSE_FAILED、未就绪 seek 暂存及 createAudioSlot markRaw 契约', () => {
    const slot = createAudioSlot({ src: 'mock://raw.flac', volume: 0.5 }, true);
    expect(isReactive(reactive({ slot }).slot)).toBe(false);
    const audio = slot.node as unknown as MockAudio;
    expect(audio.crossOrigin).toBe('anonymous');

    slot.seek(14.5);
    expect(slot.seek()).toBe(14.5);
    expect(audio.currentTimeWrites).toEqual([]);

    audio.ready(120);
    expect(audio.currentTime).toBe(14.5);

    audio.paused = false;
    audio.onPause = () => {};
    expect(() => slot.release()).toThrow('PAUSE_FAILED');
    expect(slot.state()).toBe('loaded');
  });
});
