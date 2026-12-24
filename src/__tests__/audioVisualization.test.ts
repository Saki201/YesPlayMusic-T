import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createSSRApp } from 'vue';
import { renderToString } from 'vue/server-renderer';
import {
  subscribeVisualization,
  renderVisualization,
} from '@/extensions/audioVisualization';
import ThemeVisualizer from '@/extensions/ThemeVisualizer.vue';
import audioEngine from '@/utils/audioEngine';
import { NativeAudioSlot } from '@/playback/native/nativeAudioSlot';
import { AndroidNativeAudioSlot } from '@/playback/native/androidAudioSlot';

const frame = new Uint8Array(65).fill(127);
let motion: EventTarget & { matches: boolean };
let doc: EventTarget & { hidden: boolean };
const advance = (ms = 0) => vi.advanceTimersByTimeAsync(ms);

beforeEach(() => {
  vi.useFakeTimers();
  doc = Object.assign(new EventTarget(), { hidden: false });
  motion = Object.assign(new EventTarget(), { matches: false });
  vi.stubGlobal('document', doc);
  vi.stubGlobal('window', {
    matchMedia: () => motion,
    location: new URL('https://app.local/'),
  });
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

function makePlayer() {
  const source = {
    current: vi.fn(() => true),
    read: vi.fn<() => unknown>(() => frame),
    dispose: vi.fn(),
  };
  return { source, openVisualizationSource: vi.fn(() => source) };
}

describe('主题可视化按需采样', () => {
  it('共享单在途读取，首帧丢弃，最后一个订阅释放时取消后续采样', async () => {
    const player = makePlayer();
    let resolve!: (frame: Uint8Array) => void;
    player.source.read.mockReturnValueOnce(frame).mockReturnValueOnce(
      new Promise(done => {
        resolve = done;
      })
    );
    const a = vi.fn();
    const b = vi.fn();
    const stop = subscribeVisualization(player, a);
    const stop2 = subscribeVisualization(player, b);
    await advance(500);
    expect(player.openVisualizationSource).toHaveBeenCalledTimes(1);
    expect(player.source.read).toHaveBeenCalledTimes(2);
    expect(a).toHaveBeenCalledWith(null);
    expect(a).not.toHaveBeenCalledWith(frame);
    stop();
    stop();
    expect(player.source.dispose).not.toHaveBeenCalled();
    resolve(frame);
    await advance();
    expect(a).not.toHaveBeenCalledWith(frame);
    expect(b).toHaveBeenCalledWith(frame);
    stop2();
    expect(player.source.dispose).toHaveBeenCalledTimes(1);
    expect(vi.getTimerCount()).toBe(0);
  });

  it('文档隐藏或减少动态效果时停止，恢复后只重建一次', async () => {
    const player = makePlayer();
    doc.hidden = true;
    const stop = subscribeVisualization(player, vi.fn());
    await advance(5000);
    expect(player.source.read).not.toHaveBeenCalled();
    doc.hidden = false;
    doc.dispatchEvent(new Event('visibilitychange'));
    await advance(100);
    expect(player.source.read).toHaveBeenCalledTimes(3);
    motion.matches = true;
    motion.dispatchEvent(new Event('change'));
    await advance(5000);
    expect(player.source.read).toHaveBeenCalledTimes(3);
    expect(player.source.dispose).toHaveBeenCalledOnce();
    motion.matches = false;
    motion.dispatchEvent(new Event('change'));
    await advance(50);
    expect(player.source.read).toHaveBeenCalledTimes(5);
    stop();
    doc.dispatchEvent(new Event('visibilitychange'));
    expect(vi.getTimerCount()).toBe(0);
  });

  it('迟到读数在切歌后和卸载后均无效', async () => {
    const player = makePlayer();
    const onData = vi.fn();
    const stop = subscribeVisualization(player, onData);
    await advance();
    player.source.current.mockReturnValueOnce(true).mockReturnValueOnce(false);
    await advance(50);
    expect(onData).toHaveBeenLastCalledWith(null);
    let resolve!: (frame: Uint8Array) => void;
    player.source.read.mockReturnValueOnce(
      new Promise(done => {
        resolve = done;
      })
    );
    await advance(100);
    stop();
    resolve(frame);
    await advance(5000);
    expect(onData).not.toHaveBeenCalledWith(frame);
    expect(vi.getTimerCount()).toBe(0);
  });

  it('硬件直通、非法帧和 IPC 异常退避，随后自动恢复', async () => {
    const player = makePlayer();
    const onData = vi.fn();
    player.source.read.mockReturnValue(Array(65).fill(-1));
    const stop = subscribeVisualization(player, onData);
    await advance(1000);
    expect(player.source.read).toHaveBeenCalledTimes(4);
    expect(onData.mock.calls.every(([v]) => v === null)).toBe(true);
    player.source.read
      .mockRejectedValueOnce(new Error('STALE_SESSION'))
      .mockReturnValue(frame);
    await advance(300);
    expect(player.source.dispose).toHaveBeenCalledOnce();
    await advance(1000);
    expect(onData).toHaveBeenCalledWith(frame);
    stop();
  });

  it('bars、wave 和 ring 分别使用频谱、峰值包络与 RMS', () => {
    const el = {
      style: { transform: '' },
      childElementCount: 2,
      children: [{ style: { transform: '' } }, { style: { transform: '' } }],
    };
    const data = new Uint8Array(65);
    data[0] = 90;
    data[1] = 255;
    data[64] = 255;
    renderVisualization(el, 'bars', data);
    expect(el.children[0].style.transform).toBe('scaleY(1.000)');
    expect(el.children[1].style.transform).toBe('scaleY(0.060)');
    renderVisualization(el, 'wave', data);
    expect(el.children[1].style.transform).toBe('scaleY(1.000)');
    renderVisualization(el, 'ring', data);
    expect(el.style.transform).toBe('scale(1.12)');
    renderVisualization(el, 'ring', null);
    expect(el.style.transform).toBe('');
  });

  it('无授权时不显示伪频谱，旧主题仍保留静态样式和 CSS 动效', async () => {
    const render = (source: string, canReadSpectrum: boolean) =>
      renderToString(
        createSSRApp(ThemeVisualizer, {
          node: { source, count: 12 },
          ctx: {
            canReadSpectrum,
            visible: true,
            positionMs: 10,
            snapshot: { playing: true, durationMs: 100 },
          },
        })
      );
    expect(await render('spectrum', false)).not.toMatch(/running|spectrum/);
    expect(await render('spectrum', true)).toContain('spectrum');
    expect(await render('progress', false)).toContain('running');
    const state = {
      spectrum: true,
      active: true,
      inView: true,
      playing: true,
      ctx: { snapshot: { muted: false, volume: 1 } },
    };
    const sampling = () => ThemeVisualizer.computed.sampling.call(state);
    expect(sampling()).toBe(true);
    state.inView = false;
    expect(sampling()).toBe(false);
    state.inView = true;
    state.ctx.snapshot.muted = true;
    expect(sampling()).toBe(false);
    state.ctx.snapshot.muted = false;
    state.playing = false;
    expect(sampling()).toBe(false);
  });
});

describe('音频旁路', () => {
  it('无 CORS 不接管输出，同源直通复用特征数组并完全释放采集分支', () => {
    const track = { stop: vi.fn() };
    const el = {
      src: 'https://external.test/music',
      captureStream: vi.fn(() => ({
        getAudioTracks: () => [track],
        getTracks: () => [track],
      })),
    };
    expect(audioEngine.openVisualization(el)).toBeNull();
    expect(el.captureStream).not.toHaveBeenCalled();
    const source = { connect: vi.fn(), disconnect: vi.fn() };
    const close = vi.fn(async () => {});
    const analyser = {
      frequencyBinCount: 512,
      getByteFrequencyData(data: Uint8Array) {
        data[1] = 240;
        data[511] = 90;
      },
      getFloatTimeDomainData(data: Float32Array) {
        data.fill(-0.5);
      },
    };
    window.AudioContext = class {
      state = 'running';
      createMediaStreamSource = () => source;
      createAnalyser = () => analyser;
      close = close;
    } as any;
    el.src = '/local/music';
    const tap = audioEngine.openVisualization(el)!;
    const data = tap.read()!;
    expect(tap.read()).toBe(data);
    expect(data).toHaveLength(65);
    expect([data[0], data[1], data[32], data[33], data[64]]).toEqual([
      128, 240, 90, 128, 128,
    ]);
    expect(source.connect).toHaveBeenCalledWith(analyser);
    tap.dispose();
    tap.dispose();
    expect(tap.read()).toBeNull();
    expect(source.disconnect).toHaveBeenCalledWith(analyser);
    expect(close).toHaveBeenCalledOnce();
    expect(track.stop).toHaveBeenCalledOnce();
  });

  it('已挂载 EQ 时仅移除分析器，不关闭播放上下文', () => {
    const el = { captureStream: vi.fn() };
    const analyser = { frequencyBinCount: 512 };
    const limiter = { connect: vi.fn(), disconnect: vi.fn() };
    const ctx = { createAnalyser: () => analyser, close: vi.fn() };
    const tap = audioEngine.openVisualization.call(
      { attachedNodes: new WeakSet([el]), ctx, limiter },
      el
    );
    expect(el.captureStream).not.toHaveBeenCalled();
    expect(limiter.connect).toHaveBeenCalledWith(analyser);
    tap.dispose();
    expect(limiter.disconnect).toHaveBeenCalledWith(analyser);
    expect(ctx.close).not.toHaveBeenCalled();
  });

  it('原生槽仅在播放时查询当前标识，老版本 Android 桥允许无该能力', async () => {
    const slotId = 'slot-12';
    const invoke = vi.fn(async () => Array.from(frame));
    const nativeReadSpectrum = vi.fn(() => JSON.stringify(Array.from(frame)));
    const slot = {
      playing: () => true,
      _slotId: slotId,
      _invoke: invoke,
      _bridge: { nativeReadSpectrum },
    };
    expect(await NativeAudioSlot.prototype.readSpectrum.call(slot)).toEqual(
      Array.from(frame)
    );
    expect(invoke).toHaveBeenCalledWith('audio_read_spectrum', { slotId });
    expect(AndroidNativeAudioSlot.prototype.readSpectrum.call(slot)).toEqual(
      Array.from(frame)
    );
    expect(nativeReadSpectrum).toHaveBeenCalledWith(slotId);
    expect(
      AndroidNativeAudioSlot.prototype.readSpectrum.call({
        ...slot,
        _bridge: {},
      })
    ).toBeNull();
    slot.playing = () => false;
    expect(AndroidNativeAudioSlot.prototype.readSpectrum.call(slot)).toBeNull();
    expect(NativeAudioSlot.prototype.readSpectrum.call(slot)).toBeNull();
    expect(invoke).toHaveBeenCalledOnce();
    expect(nativeReadSpectrum).toHaveBeenCalledOnce();
  });
});
