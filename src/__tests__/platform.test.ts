import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { markRaw, nextTick, reactive, shallowRef } from 'vue';
import { PlaybackCoordinator } from '@/playback/client/session';
import { startPlatformProjection } from '@/playback/client/platform';
import { mobileState, syncAndroidPlayback } from '@/utils/mobile';

vi.mock('@/utils/mobile', () => ({
  mobileState: { isMobile: false },
  isAndroidEnv: () => mobileState.isMobile,
  syncAndroidPlayback: vi.fn(() => true),
}));

const invoke = vi.fn();
const unsubscribe = vi.fn();
const on = vi.fn(
  (_channel: string, _listener: (e: object, v: unknown) => void) => unsubscribe
);
const ipcRenderer = { on, invoke: vi.fn().mockResolvedValue(false) };
let stop: () => void;

function createPlayer() {
  return reactive({
    currentTrack: { id: 1, name: 'A', dt: 90000, al: { picUrl: '' } },
    playId: 'play-1',
    seekSeq: 0,
    status: 'paused',
    playing: false,
    loading: false,
    seek: vi.fn(() => 3),
  });
}

beforeEach(() => {
  vi.useFakeTimers();
  vi.clearAllMocks();
  mobileState.isMobile = false;
  invoke.mockReset().mockResolvedValue(undefined);
  ipcRenderer.invoke.mockReset().mockResolvedValue(false);
  vi.stubGlobal(
    'window',
    Object.assign(new EventTarget(), {
      __TAURI__: {
        core: {
          invoke(command: string, args: any) {
            if (command === 'ipc_send' && args.channel === 'osdIsOpen') {
              return ipcRenderer.invoke(args.channel);
            }
            return invoke(command, args);
          },
        },
        event: {
          listen: (channel: string, receive: (event: object) => void) =>
            on(channel, (_, payload) => receive({ payload })),
        },
      },
    })
  );
});

afterEach(() => {
  stop();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

const flush = () => vi.advanceTimersByTimeAsync(0);
const lastState = () => invoke.mock.calls.at(-1)?.[1].state;

describe('播放状态投影', () => {
  it('真实协调器取得写入令牌后才同步，暂停交接和旧令牌迟到失败均立即重建基线', async () => {
    const player = Object.assign(createPlayer(), {
      loadGeneration: 0,
      queueRevision: 0,
    });
    const session = markRaw(
      new PlaybackCoordinator(player, { sessionId: 's-1' })
    );
    Object.assign(player, { session });
    stop = startPlatformProjection(player);
    expect(invoke).not.toHaveBeenCalled();
    session.bindHost(invoke, 'first');
    await flush();
    expect(invoke).toHaveBeenCalledWith('update_player_state', {
      state: expect.objectContaining({
        sessionId: 's-1',
        revision: 0,
        loadGeneration: 0,
        playId: 'play-1',
        playing: false,
      }),
      projection: { protocolVersion: 1, token: 'first', sequence: 1, epoch: 0 },
    });
    let reject!: (err: Error) => void;
    invoke.mockReturnValueOnce(
      new Promise((_, fail) => {
        reject = fail;
      })
    );
    session.reset({ sessionId: 's-2', preserveResults: true });
    await flush();
    expect(lastState().sessionId).toBe('s-2');
    session.bindHost(invoke, 'second');
    await flush();
    reject(new Error('STALE_SESSION'));
    await flush();
    expect(invoke).toHaveBeenCalledTimes(3);
    expect(invoke.mock.calls[2][1]).toMatchObject({
      state: {
        sessionId: 's-2',
        revision: 0,
        loadGeneration: 0,
        playing: false,
        currentTrack: { id: 1 },
      },
      projection: { token: 'second', sequence: 3, epoch: 1 },
    });
    expect(lastState()).not.toHaveProperty('token');
    session.dispose();
  });

  it('后台槽位只在许可变化时增量发送，交接中撤回许可', async () => {
    const player = reactive({
      ...createPlayer(),
      playing: true,
      backgroundSlotId: 'native-1',
      session: {
        state: { value: { activeBackend: 'native', sessionPhase: 'active' } },
      },
    });
    stop = startPlatformProjection(player);
    await flush();
    expect(lastState().backgroundSlotId).toBe('native-1');
    await vi.advanceTimersByTimeAsync(1500);
    expect(lastState()).toEqual({ progress: 3 });
    player.session.state.value.sessionPhase = 'switching';
    await flush();
    expect(lastState()).toEqual({ progress: 3, backgroundSlotId: null });
    player.backgroundSlotId = 'native-2';
    player.session.state.value.sessionPhase = 'active';
    await flush();
    expect(lastState()).toEqual({ progress: 3, backgroundSlotId: 'native-2' });
  });

  it('网页环境不读取进度，不安装定时器和桌面监听', () => {
    vi.stubGlobal('window', new EventTarget());
    const player = createPlayer();
    player.playing = true;
    stop = startPlatformProjection(player);
    expect(player.seek).not.toHaveBeenCalled();
    expect(on).not.toHaveBeenCalled();
    expect(vi.getTimerCount()).toBe(0);
  });

  it('首次全量同步，暂停无采样，播放期间按歌词窗口状态切换频率', async () => {
    const player = createPlayer();
    stop = startPlatformProjection(player);
    await vi.advanceTimersByTimeAsync(30000);
    expect(player.seek).toHaveBeenCalledTimes(1);
    expect(lastState()).toEqual({
      currentTrack: expect.objectContaining({ id: 1, name: 'A' }),
      playing: false,
      loading: false,
      progress: 3,
    });
    player.playing = true;
    await flush();
    expect(lastState()).toEqual({ playing: true, progress: 3 });
    player.seek.mockReturnValue(4.5);
    await vi.advanceTimersByTimeAsync(1500);
    expect(invoke).toHaveBeenCalledTimes(3);
    expect(lastState()).toEqual({ progress: 4.5 });
    const notify = on.mock.calls[0][1];
    notify({}, { open: true });
    await vi.advanceTimersByTimeAsync(1000);
    expect(invoke).toHaveBeenCalledTimes(6);
    player.status = 'buffering';
    await vi.advanceTimersByTimeAsync(5000);
    expect(invoke).toHaveBeenCalledTimes(7);
    expect(lastState()).toEqual({
      playing: false,
      loading: true,
      progress: 4.5,
    });
    player.status = 'playing';
    await flush();
    expect(lastState()).toEqual({
      playing: true,
      loading: false,
      progress: 4.5,
    });
    stop();
    expect(unsubscribe).toHaveBeenCalledTimes(1);
    player.playing = false;
    await vi.advanceTimersByTimeAsync(20000);
    expect(invoke).toHaveBeenCalledTimes(8);
    expect(vi.getTimerCount()).toBe(0);
  });

  it('在途 IPC 合并变更，迟到的确认无法覆盖新状态', async () => {
    let resolve!: () => void;
    invoke.mockReturnValueOnce(new Promise<void>(done => (resolve = done)));
    const player = createPlayer();
    stop = startPlatformProjection(player);
    player.loading = true;
    await nextTick();
    player.seekSeq++;
    player.seek.mockReturnValue(12);
    await nextTick();
    player.loading = false;
    player.seekSeq++;
    player.seek.mockReturnValue(60);
    await nextTick();
    expect(invoke).toHaveBeenCalledTimes(1);
    resolve();
    await flush();
    expect(invoke).toHaveBeenCalledTimes(2);
    expect(lastState()).toEqual({ progress: 60, seeked: true });
    player.currentTrack.name = '同曲补齐详情';
    await flush();
    expect(lastState()).toEqual({
      progress: 60,
      currentTrack: expect.objectContaining({ name: '同曲补齐详情' }),
    });
  });

  it('暂停定位失败后重传完整基线，清空曲目时显式发送 null', async () => {
    const player = createPlayer();
    stop = startPlatformProjection(player);
    await flush();
    invoke.mockRejectedValueOnce(new Error('IPC'));
    player.seekSeq++;
    player.seek.mockReturnValue(42);
    await flush();
    expect(lastState()).toEqual({ progress: 42, seeked: true });
    await vi.advanceTimersByTimeAsync(500);
    expect(lastState()).toEqual({
      progress: 42,
      seeked: true,
      playing: false,
      loading: false,
      currentTrack: expect.objectContaining({ id: 1 }),
    });
    player.currentTrack.name = '';
    await flush();
    expect(lastState()).toEqual({ currentTrack: null, progress: 42 });
    expect(vi.getTimerCount()).toBe(0);
  });

  it('Android 在暂停定位时立即校准，等待重试期间保留强制定位', async () => {
    mobileState.isMobile = true;
    const player = createPlayer();
    stop = startPlatformProjection(player);
    await flush();
    expect(on).not.toHaveBeenCalled();
    vi.mocked(syncAndroidPlayback).mockReturnValueOnce(false);
    player.seekSeq++;
    player.seek.mockReturnValue(24);
    await flush();
    expect(syncAndroidPlayback).toHaveBeenCalledTimes(2);
    await vi.advanceTimersByTimeAsync(10000);
    expect(syncAndroidPlayback).toHaveBeenCalledTimes(3);
    expect(syncAndroidPlayback).toHaveBeenLastCalledWith(
      player.currentTrack,
      24,
      false,
      true
    );
    expect(vi.getTimerCount()).toBe(0);
  });

  it('任务栏只提交最新歌曲的封面，联网时可立即重发失败任务', async () => {
    const images: FakeImage[] = [];
    class FakeImage {
      src = '';
      onload: (() => Promise<void>) | null = null;
      onerror: (() => void) | null = null;
      removeAttribute = vi.fn();
      width = 128;
      height = 128;
      constructor() {
        images.push(this);
      }
    }
    vi.stubGlobal('Image', FakeImage);
    vi.stubGlobal('document', {
      createElement: () => ({
        getContext: () => ({ drawImage: vi.fn() }),
        toDataURL: () => 'data:image/jpeg;base64,xyz',
      }),
    });
    const player = createPlayer();
    player.currentTrack.al.picUrl = '/old';
    stop = startPlatformProjection(player);
    await flush();
    player.currentTrack.al.picUrl = '/new';
    await flush();
    expect(images[0].onload).toBeNull();
    expect(images[1].src).toBe('/new');
    images[1].onerror!();
    window.dispatchEvent(new Event('online'));
    invoke.mockResolvedValueOnce(true);
    await images[2].onload!();
    expect(invoke).toHaveBeenLastCalledWith('set_taskbar_cover', {
      url: '/new',
      dataBase64: 'xyz',
    });
    await vi.advanceTimersByTimeAsync(60000);
    expect(images).toHaveLength(3);
  });

  it('在途回退、桌面端后端切换与 online 不发重复 IPC，失败时不绕过退避', async () => {
    let resolveFirst!: () => void;
    invoke.mockReturnValueOnce(new Promise<void>(r => (resolveFirst = r)));
    const player = reactive({
      ...createPlayer(),
      session: {
        state: { value: { activeBackend: 'html', sessionPhase: 'active' } },
      },
    });
    stop = startPlatformProjection(player);
    player.loading = true;
    await nextTick();
    player.loading = false;
    await nextTick();
    window.dispatchEvent(new Event('online'));
    resolveFirst();
    await flush();
    expect(invoke).toHaveBeenCalledTimes(1);

    player.session.state.value.activeBackend = 'native';
    await flush();
    expect(invoke).toHaveBeenCalledTimes(1);

    let rejectSecond!: (err: Error) => void;
    invoke.mockReturnValueOnce(
      new Promise<void>((_, reject) => (rejectSecond = reject))
    );
    player.seekSeq++;
    player.seek.mockReturnValue(18);
    await nextTick();
    expect(invoke).toHaveBeenCalledTimes(2);
    player.loading = true;
    await nextTick();
    rejectSecond(new Error('IPC'));
    await flush();
    expect(invoke).toHaveBeenCalledTimes(2);
    await vi.advanceTimersByTimeAsync(499);
    expect(invoke).toHaveBeenCalledTimes(2);
    await vi.advanceTimersByTimeAsync(1);
    expect(invoke).toHaveBeenCalledTimes(3);
    expect(lastState()).toEqual({
      currentTrack: expect.objectContaining({ id: 1 }),
      playing: false,
      loading: true,
      progress: 18,
      seeked: true,
    });
  });

  it('播放中采样在途不空转、事件后重置周期、不抢占退避且耗尽后停止', async () => {
    let resolveFirst!: () => void;
    invoke.mockReturnValueOnce(new Promise<void>(r => (resolveFirst = r)));
    const player = createPlayer();
    player.playing = true;
    stop = startPlatformProjection(player);
    await vi.advanceTimersByTimeAsync(1000);
    expect(vi.getTimerCount()).toBe(0);
    expect(invoke).toHaveBeenCalledTimes(1);
    resolveFirst();
    await flush();
    await vi.advanceTimersByTimeAsync(400);
    player.seekSeq++;
    player.seek.mockReturnValue(20);
    await flush();
    expect(invoke).toHaveBeenCalledTimes(2);
    await vi.advanceTimersByTimeAsync(1000);
    expect(invoke).toHaveBeenCalledTimes(2);
    await vi.advanceTimersByTimeAsync(500);
    expect(invoke).toHaveBeenCalledTimes(3);

    let resolveSlow!: () => void;
    invoke.mockReturnValueOnce(new Promise<void>(r => (resolveSlow = r)));
    await vi.advanceTimersByTimeAsync(1500);
    expect(invoke).toHaveBeenCalledTimes(4);
    await vi.advanceTimersByTimeAsync(2000);
    expect(vi.getTimerCount()).toBe(0);
    resolveSlow();
    await flush();
    expect(invoke).toHaveBeenCalledTimes(5);

    invoke.mockRejectedValue(new Error('IPC'));
    await vi.advanceTimersByTimeAsync(1500);
    expect(invoke).toHaveBeenCalledTimes(6);
    await vi.advanceTimersByTimeAsync(499);
    expect(invoke).toHaveBeenCalledTimes(6);
    await vi.advanceTimersByTimeAsync(1);
    expect(invoke).toHaveBeenCalledTimes(7);
    await vi.advanceTimersByTimeAsync(1499);
    expect(invoke).toHaveBeenCalledTimes(7);
    await vi.advanceTimersByTimeAsync(1);
    expect(invoke).toHaveBeenCalledTimes(8);
    await vi.advanceTimersByTimeAsync(4999);
    expect(invoke).toHaveBeenCalledTimes(8);
    await vi.advanceTimersByTimeAsync(1);
    expect(invoke).toHaveBeenCalledTimes(9);
    await vi.advanceTimersByTimeAsync(30000);
    expect(invoke).toHaveBeenCalledTimes(9);
    expect(vi.getTimerCount()).toBe(0);

    invoke.mockReset().mockResolvedValue(undefined);
    window.dispatchEvent(new Event('online'));
    await flush();
    expect(invoke).toHaveBeenCalledTimes(1);
    expect(lastState().currentTrack).toEqual(
      expect.objectContaining({ id: 1 })
    );
    await vi.advanceTimersByTimeAsync(1500);
    expect(invoke).toHaveBeenCalledTimes(2);
  });

  it('OSD 初始化与切换不重发或重置同周期定时器，在途开启去重且容忍空载荷', async () => {
    let resolveOsd!: (open: boolean) => void;
    ipcRenderer.invoke.mockReturnValueOnce(
      new Promise<boolean>(r => (resolveOsd = r))
    );
    const player = createPlayer();
    player.playing = true;
    stop = startPlatformProjection(player);
    await flush();
    await vi.advanceTimersByTimeAsync(200);
    resolveOsd(false);
    await flush();
    await vi.advanceTimersByTimeAsync(1300);
    expect(invoke).toHaveBeenCalledTimes(2);
    stop();

    invoke.mockClear();
    on.mockClear();
    let resolveOsdLate!: (open: boolean) => void;
    ipcRenderer.invoke.mockReturnValueOnce(
      new Promise<boolean>(r => (resolveOsdLate = r))
    );
    stop = startPlatformProjection(player);
    await flush();
    const notify = on.mock.calls[0][1];
    expect(() => notify({}, undefined)).not.toThrow();
    expect(() => notify({}, null)).not.toThrow();
    resolveOsdLate(true);
    await flush();
    await vi.advanceTimersByTimeAsync(499);
    expect(invoke).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(1);
    expect(invoke).toHaveBeenCalledTimes(2);
    stop();

    invoke.mockClear();
    on.mockClear();
    ipcRenderer.invoke.mockResolvedValueOnce(true);
    stop = startPlatformProjection(player);
    await flush();
    expect(invoke).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(500);
    expect(invoke).toHaveBeenCalledTimes(2);
    stop();

    invoke.mockClear();
    on.mockClear();
    let resolveFirst!: () => void;
    invoke.mockReturnValueOnce(new Promise<void>(r => (resolveFirst = r)));
    stop = startPlatformProjection(player);
    on.mock.calls[0][1]({}, { open: true });
    resolveFirst();
    await flush();
    expect(invoke).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(500);
    expect(invoke).toHaveBeenCalledTimes(2);
  });

  it('释放后迟到回调不触发 IPC 或重启定时器，同封面在途切歌不重复加载', async () => {
    const images: FakeImage[] = [];
    class FakeImage {
      src = '';
      onload: (() => Promise<void>) | null = null;
      onerror: (() => void) | null = null;
      removeAttribute = vi.fn();
      width = 128;
      height = 128;
      constructor() {
        images.push(this);
      }
    }
    vi.stubGlobal('Image', FakeImage);
    vi.stubGlobal('document', {
      createElement: () => ({
        getContext: () => ({ drawImage: vi.fn() }),
        toDataURL: () => 'data:image/jpeg;base64,xyz',
      }),
    });

    let resolvePublish!: () => void;
    let resolveOsd!: (open: boolean) => void;
    invoke.mockReturnValueOnce(new Promise<void>(r => (resolvePublish = r)));
    ipcRenderer.invoke.mockReturnValueOnce(
      new Promise<boolean>(r => (resolveOsd = r))
    );
    const player = createPlayer();
    player.playing = true;
    player.currentTrack.al.picUrl = '/a';
    stop = startPlatformProjection(player);
    const notify = on.mock.calls[0][1];
    player.loading = true;
    await nextTick();
    stop();
    stop();
    expect(unsubscribe).toHaveBeenCalledTimes(1);
    resolvePublish();
    resolveOsd(true);
    notify({}, true);
    await flush();
    expect(invoke).toHaveBeenCalledTimes(1);
    expect(images).toHaveLength(0);
    expect(vi.getTimerCount()).toBe(0);

    invoke.mockClear();
    let rejectPublish!: (err: Error) => void;
    invoke.mockReturnValueOnce(
      new Promise<void>((_, reject) => (rejectPublish = reject))
    );
    stop = startPlatformProjection(player);
    stop();
    rejectPublish(new Error('IPC'));
    await flush();
    expect(vi.getTimerCount()).toBe(0);

    invoke.mockClear();
    player.playing = false;
    stop = startPlatformProjection(player);
    await flush();
    expect(images).toHaveLength(1);
    invoke.mockResolvedValueOnce(true);
    await images[0].onload!();

    let resolveMid!: () => void;
    invoke.mockReturnValueOnce(new Promise<void>(r => (resolveMid = r)));
    player.currentTrack = { id: 2, name: 'B', dt: 90000, al: { picUrl: '/a' } };
    await nextTick();
    player.currentTrack = { id: 3, name: 'C', dt: 90000, al: { picUrl: '/a' } };
    await nextTick();
    resolveMid();
    await flush();
    expect(images).toHaveLength(1);

    player.currentTrack = { id: 4, name: 'D', dt: 90000, al: { picUrl: '/b' } };
    await flush();
    expect(images).toHaveLength(2);
    const staleLoad = images[1].onload!;
    const staleError = images[1].onerror!;
    const callsBeforeStop = invoke.mock.calls.length;
    stop();
    await staleLoad();
    staleError();
    expect(invoke).toHaveBeenCalledTimes(callsBeforeStop);
    expect(vi.getTimerCount()).toBe(0);

    let resolveCover!: (accepted: boolean) => void;
    invoke.mockReset().mockResolvedValue(undefined);
    stop = startPlatformProjection(player);
    await flush();
    invoke.mockReturnValueOnce(new Promise<boolean>(r => (resolveCover = r)));
    const coverTask = images[2].onload!();
    stop();
    resolveCover(false);
    await coverTask;
    await vi.advanceTimersByTimeAsync(10000);
    expect(images).toHaveLength(3);
    expect(vi.getTimerCount()).toBe(0);
  });

  it('Android 播放中同步失败遵守退避且耗尽停止，IPC 耗尽仍保留 15s 同步', async () => {
    mobileState.isMobile = true;
    vi.mocked(syncAndroidPlayback).mockReturnValue(false);
    const player = createPlayer();
    player.playing = true;
    stop = startPlatformProjection(player);
    await flush();
    expect(syncAndroidPlayback).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(500);
    expect(syncAndroidPlayback).toHaveBeenCalledTimes(2);
    await vi.advanceTimersByTimeAsync(1500);
    expect(syncAndroidPlayback).toHaveBeenCalledTimes(3);
    await vi.advanceTimersByTimeAsync(5000);
    expect(syncAndroidPlayback).toHaveBeenCalledTimes(4);
    await vi.advanceTimersByTimeAsync(30000);
    expect(syncAndroidPlayback).toHaveBeenCalledTimes(4);
    stop();

    vi.mocked(syncAndroidPlayback).mockReturnValue(true).mockClear();
    invoke.mockRejectedValue(new Error('IPC'));
    stop = startPlatformProjection(player);
    await flush();
    await vi.advanceTimersByTimeAsync(7000);
    const invokeCount = invoke.mock.calls.length;
    expect(syncAndroidPlayback).toHaveBeenCalledTimes(1);
    await vi.advanceTimersByTimeAsync(8000);
    expect(invoke).toHaveBeenCalledTimes(invokeCount);
    expect(syncAndroidPlayback).toHaveBeenCalledTimes(2);
    stop();

    vi.mocked(syncAndroidPlayback).mockReturnValue(true).mockClear();
    invoke.mockReset().mockResolvedValue(undefined);
    const nativePlayer = reactive({
      ...createPlayer(),
      playing: true,
      activeBackend: 'native',
    });
    stop = startPlatformProjection(nativePlayer);
    await flush();
    await vi.advanceTimersByTimeAsync(30000);
    expect(syncAndroidPlayback).not.toHaveBeenCalled();
  });

  it('只读投影不触发 session 写入，按事件去重并拒绝旧 sessionId/revision/loadGeneration/playId', async () => {
    const listeners = new Set<(event: Record<string, unknown>) => void>();
    const sync = vi.fn();
    const getSnapshot = vi.fn();
    const state = shallowRef({
      playing: false,
      status: 'paused',
      loading: false,
      playId: 'play-2' as string | null,
      seekSeq: 0,
      loadGeneration: 2,
      sessionPhase: 'active',
      activeBackend: 'html',
    });
    const session = {
      protocolVersion: 1,
      sessionId: 's-1',
      revision: 1,
      state,
      sync,
      getSnapshot,
      subscribe: vi.fn((fn: (event: Record<string, unknown>) => void) => {
        listeners.add(fn);
        return () => listeners.delete(fn);
      }),
    };
    const emit = (event: Record<string, unknown>) => {
      for (const fn of listeners) fn(event);
    };
    const player = reactive({
      ...createPlayer(),
      playId: 'play-2' as string | null,
      loadGeneration: 2,
      session,
    });
    stop = startPlatformProjection(player);
    await flush();
    expect(sync).not.toHaveBeenCalled();
    expect(getSnapshot).not.toHaveBeenCalled();
    expect(invoke).toHaveBeenCalledTimes(1);
    expect(lastState()).toEqual({
      currentTrack: expect.objectContaining({ id: 1, name: 'A' }),
      sessionId: 's-1',
      revision: 1,
      loadGeneration: 2,
      playId: 'play-2',
      playing: false,
      loading: false,
      progress: 3,
    });

    // stateChanged 与 Vue watch 同轮提交只发送一次 IPC
    session.revision = 2;
    state.value = { ...state.value, playing: true, status: 'playing' };
    emit({
      protocolVersion: 1,
      sessionId: 's-1',
      revision: 2,
      type: 'stateChanged',
      payload: { ...state.value, sessionId: 's-1', revision: 2 },
    });
    await nextTick();
    await flush();
    expect(invoke).toHaveBeenCalledTimes(2);
    expect(lastState()).toEqual({
      sessionId: 's-1',
      revision: 2,
      playing: true,
      progress: 3,
    });

    // 非投影字段（如音量）推进 revision 时不发 IPC 也不额外读进度
    const seekCount = player.seek.mock.calls.length;
    session.revision = 3;
    state.value = { ...state.value };
    emit({
      protocolVersion: 1,
      sessionId: 's-1',
      revision: 3,
      type: 'stateChanged',
      payload: { ...state.value, sessionId: 's-1', revision: 3 },
    });
    await nextTick();
    expect(invoke).toHaveBeenCalledTimes(2);
    expect(player.seek).toHaveBeenCalledTimes(seekCount);

    // 拒绝旧 sessionId、缺省 sessionId、旧协议版本、重复/旧 revision、旧 loadGeneration 与旧 playId
    const staleEvents = [
      { sessionId: 's-old', revision: 99, payload: { playing: false } },
      { revision: 99, payload: { playing: false } },
      {
        protocolVersion: 99,
        sessionId: 's-1',
        revision: 4,
        payload: { playing: false },
      },
      { sessionId: 's-1', revision: 3, payload: { playing: false } },
      { sessionId: 's-1', revision: 2, payload: { playing: false } },
      {
        sessionId: 's-1',
        revision: 4,
        payload: { playing: false, loadGeneration: 1 },
      },
      {
        sessionId: 's-1',
        revision: 4,
        payload: { playing: false, playId: 'play-1' },
      },
    ];
    for (const event of staleEvents) {
      emit({ type: 'stateChanged', ...event });
    }
    await nextTick();
    expect(invoke).toHaveBeenCalledTimes(2);
    expect(lastState().playing).toBe(true);

    // 同修订补齐曲目元数据仍会发布
    player.currentTrack.name = '补齐标题';
    await flush();
    expect(invoke).toHaveBeenCalledTimes(3);
    expect(lastState()).toEqual({
      sessionId: 's-1',
      revision: 3,
      currentTrack: expect.objectContaining({ name: '补齐标题' }),
      progress: 3,
    });

    // stop 后退订并忽略迟到事件
    stop();
    expect(listeners.size).toBe(0);
    emit({
      sessionId: 's-1',
      revision: 5,
      type: 'stateChanged',
      payload: { playing: false },
    });
    await flush();
    expect(invoke).toHaveBeenCalledTimes(3);
  });

  it('会话重置后迟到的旧会话确认或失败不覆盖新基线且不阻塞新会话', async () => {
    const images: { src: string; removeAttribute: ReturnType<typeof vi.fn> }[] =
      [];
    vi.stubGlobal(
      'Image',
      class {
        src = '';
        onload = null;
        onerror = null;
        removeAttribute = vi.fn();
        constructor() {
          images.push(this);
        }
      }
    );
    const listeners = new Set<(event: Record<string, unknown>) => void>();
    const state = shallowRef({
      playing: true,
      status: 'playing',
      loading: false,
      playId: 'play-3' as string | null,
      seekSeq: 1,
      loadGeneration: 4,
      sessionPhase: 'active',
      activeBackend: 'html',
    });
    const session = {
      sessionId: 's-1',
      revision: 5,
      state,
      subscribe: (fn: (event: Record<string, unknown>) => void) => {
        listeners.add(fn);
        return () => listeners.delete(fn);
      },
    };
    const emit = (event: Record<string, unknown>) => {
      for (const fn of listeners) fn(event);
    };
    let resolveOld!: () => void;
    invoke.mockReturnValueOnce(new Promise<void>(r => (resolveOld = r)));
    const player = reactive({
      ...createPlayer(),
      currentTrack: { id: 1, name: 'Old', dt: 90000, al: { picUrl: '/old' } },
      playId: 'play-3' as string | null,
      seekSeq: 1,
      loadGeneration: 4,
      playing: true,
      session,
    });
    stop = startPlatformProjection(player);
    expect(invoke).toHaveBeenCalledTimes(1);

    // 在途期间切换到新会话 s-2 且 revision 归零
    session.sessionId = 's-2';
    session.revision = 0;
    player.currentTrack = { id: 0, name: '', dt: 0, al: { picUrl: '' } };
    player.seek.mockReturnValue(0);
    state.value = {
      playing: false,
      status: 'idle',
      loading: false,
      playId: null,
      seekSeq: 0,
      loadGeneration: 5,
      sessionPhase: 'active',
      activeBackend: 'html',
    };
    emit({
      sessionId: 's-2',
      revision: 0,
      type: 'stateChanged',
      payload: { ...state.value, sessionId: 's-2', revision: 0 },
    });
    resolveOld();
    await flush();

    // 旧封面未加载，且立即发送新会话完整基线（无 seeked）
    expect(images).toHaveLength(0);
    expect(invoke).toHaveBeenCalledTimes(2);
    expect(lastState()).toEqual({
      sessionId: 's-2',
      revision: 0,
      loadGeneration: 5,
      playId: null,
      currentTrack: null,
      playing: false,
      loading: false,
      progress: 0,
    });

    // 已退役的 s-1 回放被拒绝
    emit({
      sessionId: 's-1',
      revision: 99,
      type: 'stateChanged',
      payload: { playing: true },
    });
    await flush();
    expect(invoke).toHaveBeenCalledTimes(2);

    // s-2 失败时若已切到 s-3，s-3 不继承退避
    let rejectSecond!: (err: Error) => void;
    invoke.mockReturnValueOnce(new Promise<void>((_, r) => (rejectSecond = r)));
    session.revision = 1;
    state.value = { ...state.value, loading: true };
    emit({
      sessionId: 's-2',
      revision: 1,
      type: 'stateChanged',
      payload: { ...state.value, sessionId: 's-2', revision: 1 },
    });
    expect(invoke).toHaveBeenCalledTimes(3);
    session.sessionId = 's-3';
    session.revision = 0;
    state.value = { ...state.value, loading: false };
    emit({
      sessionId: 's-3',
      revision: 0,
      type: 'stateChanged',
      payload: { ...state.value, sessionId: 's-3', revision: 0 },
    });
    rejectSecond(new Error('IPC'));
    await flush();
    expect(invoke).toHaveBeenCalledTimes(4);
    expect(lastState().sessionId).toBe('s-3');
  });

  it('Android 会话切空时停止旧服务，且以会话 activeBackend 为准', async () => {
    mobileState.isMobile = true;
    const stopService = vi.fn();
    (window as unknown as Record<string, unknown>).__YPM_ANDROID__ = {
      stopService,
    };
    const listeners = new Set<(event: Record<string, unknown>) => void>();
    const state = shallowRef({
      playing: true,
      status: 'playing',
      loading: false,
      playId: 'play-1' as string | null,
      seekSeq: 0,
      loadGeneration: 1,
      sessionPhase: 'active',
      activeBackend: 'html',
    });
    const session = {
      sessionId: 's-1',
      revision: 0,
      state,
      subscribe: (fn: (event: Record<string, unknown>) => void) => {
        listeners.add(fn);
        return () => listeners.delete(fn);
      },
    };
    const emit = (event: Record<string, unknown>) => {
      for (const fn of listeners) fn(event);
    };
    const player = reactive({
      ...createPlayer(),
      playing: true,
      activeBackend: 'html',
      session,
    });
    stop = startPlatformProjection(player);
    await flush();
    expect(syncAndroidPlayback).toHaveBeenCalledTimes(1);

    // 同轮事件 + watch 不重复调用 syncAndroidPlayback
    session.revision = 1;
    state.value = { ...state.value, seekSeq: 1 };
    emit({
      sessionId: 's-1',
      revision: 1,
      type: 'stateChanged',
      payload: { ...state.value, sessionId: 's-1', revision: 1 },
    });
    await nextTick();
    await flush();
    expect(syncAndroidPlayback).toHaveBeenCalledTimes(2);

    // 切到 native 后停止调用 legacy syncAndroidPlayback
    session.revision = 2;
    state.value = { ...state.value, activeBackend: 'native' };
    emit({
      sessionId: 's-1',
      revision: 2,
      type: 'stateChanged',
      payload: { ...state.value, sessionId: 's-1', revision: 2 },
    });
    await vi.advanceTimersByTimeAsync(20000);
    expect(syncAndroidPlayback).toHaveBeenCalledTimes(2);

    // 切回 html 再切空会话时停用旧服务
    session.revision = 3;
    state.value = { ...state.value, activeBackend: 'html' };
    emit({
      sessionId: 's-1',
      revision: 3,
      type: 'stateChanged',
      payload: { ...state.value, sessionId: 's-1', revision: 3 },
    });
    await flush();
    expect(syncAndroidPlayback).toHaveBeenCalledTimes(3);

    session.sessionId = 's-2';
    session.revision = 0;
    player.currentTrack = { id: 0, name: '', dt: 0, al: { picUrl: '' } };
    state.value = { ...state.value, playing: false, playId: null };
    emit({
      sessionId: 's-2',
      revision: 0,
      type: 'stateChanged',
      payload: { ...state.value, sessionId: 's-2', revision: 0 },
    });
    await flush();
    expect(stopService).toHaveBeenCalledTimes(1);
  });
});
