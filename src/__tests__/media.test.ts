import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { startMediaControls } from '@/playback/client/media';
import { PlaybackCoordinator } from '@/playback/client/session';
import { mobileState } from '@/utils/mobile';

vi.mock('@/utils/mobile', () => ({
  mobileState: { isMobile: false },
  isAndroidEnv: () => mobileState.isMobile,
}));

function mockNativeMedia() {
  const handlers = new Map<string, (event: { payload: unknown }) => void>();
  Object.assign(window, {
    __TAURI__: {
      core: { invoke: vi.fn() },
      event: {
        listen(channel: string, callback: (event: { payload: unknown }) => void) {
          handlers.set(channel, callback);
          return () => handlers.delete(channel);
        },
      },
    },
  });
  return handlers;
}

function createStore() {
  const unsubscribe = vi.fn();
  const player = {
    currentTrack: { id: 1 },
    setPlaying: vi.fn(),
    playOrPause: vi.fn(),
    setDucked: vi.fn(),
    playNextTrack: vi.fn(),
    session: {
      subscribe: vi.fn(() => unsubscribe),
      getSnapshot: () => ({
        playId: 'play-1',
        playing: true,
        durationMs: 120000,
        positionMs: 12500,
      }),
    },
  };
  return { state: { player }, unsubscribe };
}

beforeEach(() => {
  vi.stubGlobal('window', new EventTarget());
  vi.stubGlobal('navigator', {});
  mobileState.isMobile = false;
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('系统媒体控制', () => {
  it('浏览器明确指定播放或暂停时，重复命令应保持相同目标', () => {
    const store = createStore();
    const { player } = store.state;
    const actions = new Map<string, () => void>();
    const media = {
      setActionHandler(name: string, handler: (() => void) | null) {
        if (handler) actions.set(name, handler);
        else actions.delete(name);
      },
      setPositionState: vi.fn(),
      playbackState: 'none',
    };
    vi.stubGlobal('navigator', { mediaSession: media });
    const stop = startMediaControls(store);
    expect(media.playbackState).toBe('playing');
    expect(media.setPositionState).toHaveBeenCalledWith({
      duration: 120,
      position: 12.5,
      playbackRate: 1,
    });
    for (const action of ['play', 'play', 'pause', 'pause']) {
      actions.get(action)!();
    }
    expect(player.setPlaying.mock.calls).toEqual([
      [true],
      [true],
      [false],
      [false],
    ]);
    expect(player.playOrPause).not.toHaveBeenCalled();
    stop();
    expect(actions.size).toBe(0);
    expect(media.playbackState).toBe('none');
    expect(store.unsubscribe).toHaveBeenCalledOnce();
  });

  it('键盘回退路径重挂后每次只切一首，并忽略长按重复事件', () => {
    const store = createStore();
    const nextKey = (repeat = false) => {
      const event = Object.assign(new Event('keydown'), {
        code: 'MediaTrackNext',
        repeat,
      });
      window.dispatchEvent(event);
    };
    const unmount = startMediaControls(store);
    nextKey();
    unmount();
    nextKey();
    const stop = startMediaControls(store);
    nextKey(true);
    nextKey();
    expect(store.state.player.playNextTrack).toHaveBeenCalledTimes(2);
    stop();
  });

  it('Windows 的媒体命令直接抵达协调器，退出时释放全部监听', () => {
    const store = createStore();
    const handlers = mockNativeMedia();
    const stop = startMediaControls(store);
    const receive = handlers.get('media-control')!;
    receive({ payload: { action: 'play' } });
    receive({ payload: { action: 'pause' } });
    receive({ payload: { action: 'next' } });
    expect(store.state.player.setPlaying.mock.calls).toEqual([[true], [false]]);
    expect(store.state.player.playNextTrack).toHaveBeenCalledOnce();
    expect(store.state.player.playOrPause).not.toHaveBeenCalled();
    stop();
    expect(handlers.size).toBe(0);
  });

  it('歌词窗口命令重复投递只切一次，交接后拒绝旧会话命令', () => {
    const handlers = mockNativeMedia();
    const player = {
      playing: false,
      playWhenReady: false,
      loadGeneration: 0,
      seek: () => 0,
      execute: vi.fn((type, payload) => {
        if (type === 'setPlaying')
          player.playing = player.playWhenReady = payload.playing;
      }),
    };
    const session = new PlaybackCoordinator(player, { sessionId: 's-1' });
    const stop = startMediaControls({
      state: { player: Object.assign(player, { session }) },
    });
    const receive = handlers.get('media-control')!;
    const envelope = {
      protocolVersion: 1,
      sessionId: 's-1',
      clientId: 'window:lyrics',
    };
    for (const action of ['next', 'next', 'toggle', 'toggle']) {
      receive({ payload: { ...envelope, action, commandId: action } });
    }
    expect(player.playing).toBe(true);
    session.reset({ preserveResults: true });
    receive({ payload: { ...envelope, action: 'next', commandId: 'late' } });
    expect(player.execute.mock.calls).toEqual([
      ['next', {}],
      ['setPlaying', { playing: true }],
    ]);
    stop();
    session.dispose();
  });

  it('Android 临时降音量与恢复应走独立控制，卸载后移除回调', () => {
    mobileState.isMobile = true;
    Object.assign(window, { __TAURI__: { core: {} } });
    const store = createStore();
    const { player } = store.state;
    const stop = startMediaControls(store);
    const command = Reflect.get(window, '__YPM_ANDROID_CMD__');
    command('duck');
    command('unduck');
    expect(player.setDucked.mock.calls).toEqual([[true], [false]]);
    expect(player.setPlaying).not.toHaveBeenCalled();
    expect(player.session.subscribe).not.toHaveBeenCalled();
    stop();
    expect(window).not.toHaveProperty('__YPM_ANDROID_CMD__');
  });
});
