import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => {
  const events: string[] = [];
  const unmountCallbacks: Array<() => void> = [];
  const app = {
    config: { globalProperties: {} as Record<string, unknown> },
    use: vi.fn(),
    onUnmount: vi.fn((fn: () => void) => {
      unmountCallbacks.push(fn);
    }),
    mount: vi.fn(() => {
      events.push('mount');
    }),
    unmount: vi.fn(() => {
      events.push('unmount');
      for (const fn of unmountCallbacks) fn();
    }),
  };
  const player = {
    dispose: vi.fn(() => events.push('player.dispose')),
  };
  const store = {
    state: {
      player,
      settings: { appearance: 'auto', windowBackdrop: 'none' },
    },
  };
  const router = { afterEach: vi.fn(() => vi.fn()) };
  return {
    events,
    unmountCallbacks,
    app,
    player,
    store,
    router,
    createApp: vi.fn(() => ({ ...app })),
    reportStartupFailure: vi.fn(),
    installTauriBridge: vi.fn(() => vi.fn()),
    disposeTauriBridge: vi.fn(() => events.push('disposeTauriBridge')),
    disposeIpcRenderer: vi.fn(() => events.push('disposeIpcRenderer')),
    initMobileBridge: vi.fn(() => vi.fn(() => events.push('stopMobileBridge'))),
    changeAppearance: vi.fn(),
    dailyTask: vi.fn(() => events.push('dailyTask')),
    startPlayback: vi.fn(),
    startExtensions: vi.fn(),
    startMediaControls: vi.fn(() => vi.fn(() => events.push('stopControls'))),
    startOsdLyrics: vi.fn(() => vi.fn(() => events.push('stopLyrics'))),
    startPlatformProjection: vi.fn(() =>
      vi.fn(() => events.push('stopProjection'))
    ),
    clearDB: vi.fn().mockResolvedValue(undefined),
    invoke: vi.fn().mockResolvedValue(undefined),
  };
});

vi.mock('@/utils/tauriBridge', () => ({
  installTauriBridge: mocks.installTauriBridge,
  reportStartupFailure: mocks.reportStartupFailure,
  disposeTauriBridge: mocks.disposeTauriBridge,
}));
vi.mock('vue', () => ({ createApp: mocks.createApp }));
vi.mock('../App.vue', () => ({ default: {} }));
vi.mock('../router', () => ({ default: mocks.router }));
vi.mock('../store', () => ({
  default: mocks.store,
  ensurePlayer: () => mocks.store.state.player,
}));
vi.mock('@/locale', () => ({ default: {} }));
vi.mock('@/assets/icons', () => ({ registerSvgIcons: vi.fn() }));
vi.mock('@/utils/filters', () => ({ default: {} }));
vi.mock('@/utils/common', () => ({
  changeAppearance: mocks.changeAppearance,
  dailyTask: mocks.dailyTask,
}));
vi.mock('@/utils/ipcRenderer', () => ({
  disposeIpcRenderer: mocks.disposeIpcRenderer,
}));
vi.mock('@/utils/mobile', () => ({
  initMobileBridge: mocks.initMobileBridge,
}));
vi.mock('@/playback/client/lyrics', () => ({
  startOsdLyrics: mocks.startOsdLyrics,
}));
vi.mock('@/playback/client/media', () => ({
  startMediaControls: mocks.startMediaControls,
}));
vi.mock('@/playback/client/platform', () => ({
  startPlatformProjection: mocks.startPlatformProjection,
}));
vi.mock('@/playback/client/host', () => ({
  startPlayback: mocks.startPlayback,
}));
vi.mock('@/extensions/manager', () => ({
  extensionManager: {},
  startExtensions: mocks.startExtensions,
}));
vi.mock('@/playback/html/storage', () => ({
  exportPlaybackBackup: vi.fn(),
}));
vi.mock('@/utils/db', () => ({ clearDB: mocks.clearDB }));
vi.mock('@/assets/css/global.scss', () => ({}));
vi.mock('nprogress', () => ({ default: { configure: vi.fn() } }));
vi.mock('@/assets/css/nprogress.css', () => ({}));

function createDeferred<T = () => void>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

const flush = () => new Promise(resolve => setTimeout(resolve, 0));

function setupGlobals(isTauri = 'true') {
  vi.stubEnv('IS_TAURI', isTauri);
  vi.stubEnv('IS_ANDROID', 'false');
  const mql = new EventTarget();
  const mqlAdd = vi.spyOn(mql, 'addEventListener');
  const mqlRemove = vi.spyOn(mql, 'removeEventListener');
  const win = Object.assign(new EventTarget(), {
    matchMedia: vi.fn(() => mql),
    __TAURI__: { core: { invoke: mocks.invoke } },
  }) as any;
  vi.stubGlobal('window', win);
  vi.stubGlobal('document', { cookie: '' });
  vi.stubGlobal('localStorage', { clear: vi.fn() });
  vi.stubGlobal('indexedDB', { deleteDatabase: vi.fn() });
  return { win, mql, mqlAdd, mqlRemove };
}

beforeEach(() => {
  vi.clearAllMocks();
  mocks.events.length = 0;
  mocks.unmountCallbacks.length = 0;
  mocks.startPlayback.mockResolvedValue(() =>
    mocks.events.push('stopPersistence')
  );
  mocks.startExtensions.mockResolvedValue(() =>
    mocks.events.push('stopExtensions')
  );
  mocks.initMobileBridge.mockImplementation(
    () => () => mocks.events.push('stopMobileBridge')
  );
  mocks.startMediaControls.mockImplementation(
    () => () => mocks.events.push('stopControls')
  );
  mocks.startOsdLyrics.mockImplementation(
    () => () => mocks.events.push('stopLyrics')
  );
  mocks.startPlatformProjection.mockImplementation(
    () => () => mocks.events.push('stopProjection')
  );
  mocks.invoke.mockResolvedValue(undefined);
  vi.spyOn(console, 'log').mockImplementation(() => {});
});

afterEach(() => {
  vi.unstubAllEnvs();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  vi.resetModules();
});

describe('main.js 启动与停止生命周期收敛', () => {
  it('按逆序幂等释放全部注册项并隔离单条释放异常', async () => {
    const { win, mqlAdd, mqlRemove } = setupGlobals('true');
    mocks.startPlatformProjection.mockReturnValue(() => {
      mocks.events.push('stopProjection');
      throw new Error('projection cleanup error');
    });

    const main = await import('@/main');
    await flush();

    expect(mocks.app.onUnmount).toHaveBeenCalledTimes(1);
    expect(mocks.app.mount).toHaveBeenCalledTimes(1);
    expect(mocks.dailyTask).toHaveBeenCalledTimes(1);
    expect(mqlAdd).toHaveBeenCalledTimes(1);

    mocks.events.length = 0;
    await win.resetApp();
    await win.resetApp(); // 幂等
    main.stop(); // 幂等

    expect(mocks.events).toEqual([
      'disposeIpcRenderer',
      'stopProjection',
      'stopLyrics',
      'stopControls',
      'stopMobileBridge',
      'stopExtensions',
      'stopPersistence',
      'player.dispose',
      'unmount',
      'disposeTauriBridge',
      'disposeIpcRenderer',
      'disposeTauriBridge',
      'disposeIpcRenderer',
      'disposeTauriBridge',
    ]);
    expect(mocks.player.dispose).toHaveBeenCalledTimes(1);
    expect(mqlRemove).toHaveBeenCalledTimes(1);
    expect(mocks.app.unmount).toHaveBeenCalledTimes(1);
    expect(mocks.invoke).toHaveBeenCalledWith('playback_reset');
  });

  it('startExtensions 返回 undefined 时释放不抛错，且重复 start 使用新的 Vue 应用', async () => {
    const { mqlAdd, mqlRemove } = setupGlobals('false');
    mocks.startExtensions.mockResolvedValue(undefined);

    const main = await import('@/main');
    await flush();

    const stopSecond = await main.start();
    expect(mocks.createApp).toHaveBeenCalledTimes(2);
    expect(mocks.app.onUnmount).toHaveBeenCalledTimes(2);
    mocks.unmountCallbacks[0]();
    expect(mocks.app.unmount).toHaveBeenCalledTimes(1);
    expect(mqlAdd).toHaveBeenCalledTimes(2);
    expect(mqlRemove).toHaveBeenCalledTimes(1);
    expect(mocks.player.dispose).toHaveBeenCalledTimes(1);
    expect(mocks.installTauriBridge).not.toHaveBeenCalled();

    expect(() => stopSecond()).not.toThrow();
    expect(mqlRemove).toHaveBeenCalledTimes(2);
    expect(mocks.player.dispose).toHaveBeenCalledTimes(2);
  });

  it('启动中途调用 resetApp 时中止挂载、释放迟到的 stopPersistence 并按 IS_TAURI 决定是否 playback_reset', async () => {
    const { win, mqlRemove } = setupGlobals('false');
    const playbackDeferred = createDeferred<() => void>();
    mocks.startPlayback.mockReturnValue(playbackDeferred.promise);

    await import('@/main');
    await flush();
    expect(mocks.app.mount).not.toHaveBeenCalled();

    await win.resetApp();
    expect(mocks.app.unmount).not.toHaveBeenCalled();
    expect(mocks.invoke).not.toHaveBeenCalled();
    expect(mqlRemove).toHaveBeenCalledTimes(1);

    const lateStop = vi.fn();
    playbackDeferred.resolve(lateStop);
    await flush();

    expect(lateStop).toHaveBeenCalledTimes(1);
    expect(mocks.startExtensions).not.toHaveBeenCalled();
    expect(mocks.initMobileBridge).not.toHaveBeenCalled();
    expect(mocks.app.mount).not.toHaveBeenCalled();
    expect(mocks.dailyTask).not.toHaveBeenCalled();
  });

  it('启动失败时回滚已注册监听但保留 tauriBridge 以承载致命错误上报', async () => {
    const { mqlRemove } = setupGlobals('true');
    const bootDeferred = createDeferred<() => void>();
    mocks.startPlayback.mockReturnValueOnce(bootDeferred.promise);

    const main = await import('@/main');
    await flush();

    bootDeferred.reject(new Error('storage corrupt'));
    await flush();

    expect(mocks.reportStartupFailure).toHaveBeenCalledWith(
      new Error('storage corrupt')
    );
    expect(mqlRemove).toHaveBeenCalledTimes(1);
    expect(mocks.player.dispose).toHaveBeenCalledTimes(1);
    expect(mocks.disposeTauriBridge).not.toHaveBeenCalled();
    expect(mocks.app.mount).not.toHaveBeenCalled();

    main.stop();
    expect(mocks.disposeTauriBridge).toHaveBeenCalledTimes(1);
  });

  it('旧 start 在新 start 启动后才失败时不会误清新一轮的 ipcRenderer', async () => {
    setupGlobals('true');
    const first = createDeferred<() => void>();
    mocks.startPlayback
      .mockReturnValueOnce(first.promise)
      .mockResolvedValueOnce(() => mocks.events.push('stopPersistence2'));

    const main = await import('@/main');
    await flush();

    const stopSecond = await main.start();
    mocks.disposeIpcRenderer.mockClear();

    first.reject(new Error('stale fail'));
    await flush();

    expect(mocks.reportStartupFailure).not.toHaveBeenCalled();
    expect(mocks.disposeIpcRenderer).not.toHaveBeenCalled();
    stopSecond();
  });
});
