import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const ipcMocks = vi.hoisted(() => ({
  store: {
    state: { showLyrics: false },
    commit: vi.fn(),
    dispatch: vi.fn(),
  },
  authGetSession: vi.fn(),
}));

vi.mock('@/store', () => ({ default: ipcMocks.store }));
vi.mock('@/api/lastfm', () => ({ authGetSession: ipcMocks.authGetSession }));
vi.mock('@/assets/css/mobile.scss', () => ({}));

function createFakeElement() {
  const attrs = new Map<string, string>();
  return {
    setAttribute: vi.fn((k: string, v: string) => attrs.set(k, String(v))),
    getAttribute: vi.fn((k: string) => (attrs.has(k) ? attrs.get(k)! : null)),
    hasAttribute: vi.fn((k: string) => attrs.has(k)),
    removeAttribute: vi.fn((k: string) => {
      attrs.delete(k);
    }),
    style: { setProperty: vi.fn() },
    attrs,
  };
}

function createFakeWindow(extra: Record<string, unknown> = {}) {
  const target = new EventTarget();
  const addSpy = vi.spyOn(target, 'addEventListener');
  const removeSpy = vi.spyOn(target, 'removeEventListener');
  const win = Object.assign(target, {
    location: { origin: 'http://tauri.localhost' },
    innerWidth: 1280,
    innerHeight: 800,
    history: { length: 1 },
    navigator: { userAgent: 'Mozilla/5.0 (Windows NT 10.0; Win64; x64)' },
    ...extra,
  }) as any;
  return { win, addSpy, removeSpy };
}

function createDeferred<T = void>() {
  let resolve!: (value: T | PromiseLike<T>) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

const flushMicrotasks = () => new Promise(resolve => setTimeout(resolve, 0));

beforeEach(() => {
  vi.clearAllMocks();
  ipcMocks.store.state.showLyrics = false;
});

afterEach(async () => {
  vi.useRealTimers();
  vi.unstubAllEnvs();
  vi.unstubAllGlobals();
  vi.resetModules();
});

describe('platformAdapter 环境判断与幂等生命周期', () => {
  it('统一解析布尔与字符串环境变量，正确区分 "false" 与 "true"', async () => {
    const adapter = await import('@/utils/platformAdapter');

    expect(adapter.readEnvFlag(true)).toBe(true);
    expect(adapter.readEnvFlag('true')).toBe(true);
    expect(adapter.readEnvFlag(' TRUE ')).toBe(true);
    expect(adapter.readEnvFlag(false)).toBe(false);
    expect(adapter.readEnvFlag('false')).toBe(false);
    expect(adapter.readEnvFlag('')).toBe(false);
    expect(adapter.readEnvFlag('1')).toBe(false);
    expect(adapter.readEnvFlag(undefined)).toBe(false);

    vi.stubEnv('IS_TAURI', 'false');
    vi.stubEnv('IS_ELECTRON', 'false');
    vi.stubEnv('IS_ANDROID', 'false');
    expect(adapter.isTauriEnv()).toBe(false);
    expect(adapter.isElectronEnv()).toBe(false);
    expect(adapter.isAndroidBuildEnv()).toBe(false);
    expect(adapter.isDesktopTauriEnv()).toBe(false);

    const { win } = createFakeWindow();
    vi.stubEnv('IS_TAURI', 'true');
    expect(adapter.isTauriEnv()).toBe(true);
    expect(adapter.isDesktopTauriEnv(win)).toBe(true);

    vi.stubEnv('IS_ANDROID', 'true');
    expect(adapter.isAndroidBuildEnv()).toBe(true);
    expect(adapter.isAndroidEnv(win)).toBe(true);
    expect(adapter.isDesktopTauriEnv(win)).toBe(false);
  });

  it('DisposableScope 按 LIFO 释放、隔离异常、幂等且立即释放迟到注册', async () => {
    const { createDisposableScope } = await import('@/utils/platformAdapter');
    const order: string[] = [];
    const errors: unknown[] = [];
    const scope = createDisposableScope({ onError: err => errors.push(err) });

    scope.add(() => order.push('first'));
    const early = scope.add(() => order.push('early'));
    scope.add(() => {
      order.push('boom');
      throw new Error('fail');
    });
    scope.add(() => order.push('last'));
    scope.add(null);
    scope.add(undefined);

    expect(scope.size).toBe(4);
    early();
    early();
    expect(scope.size).toBe(3);

    scope.dispose();
    scope.dispose();
    expect(scope.disposed).toBe(true);
    expect(scope.size).toBe(0);
    expect(order).toEqual(['early', 'last', 'boom', 'first']);
    expect(errors).toHaveLength(1);

    const late = vi.fn();
    scope.add(late);
    expect(late).toHaveBeenCalledTimes(1);
  });

  it('事件监听释放保持幂等并在取消后阻断回调', async () => {
    const { addEventListenerDisposable } =
      await import('@/utils/platformAdapter');
    const legacyListeners = new Set<() => void>();
    const legacyMql = {
      addListener: vi.fn((fn: () => void) => legacyListeners.add(fn)),
      removeListener: vi.fn((fn: () => void) => legacyListeners.delete(fn)),
    };
    const onChange = vi.fn();
    const stopLegacy = addEventListenerDisposable(
      legacyMql,
      'change',
      onChange
    );
    for (const fn of legacyListeners) fn();
    expect(onChange).toHaveBeenCalledTimes(1);
    stopLegacy();
    stopLegacy();
    expect(legacyMql.removeListener).toHaveBeenCalledTimes(1);
    expect(legacyListeners.size).toBe(0);
  });

  it('listenTauriEvent 在 Promise 解析前提前释放时会立即调用 unlisten 且吞掉 reject', async () => {
    const { listenTauriEvent } = await import('@/utils/platformAdapter');
    const deferred = createDeferred<() => Promise<void>>();
    let registeredHandler: ((e: { payload: unknown }) => void) | undefined;
    const unlisten = vi.fn(() => Promise.reject(new Error('already gone')));
    const eventApi = {
      listen: vi.fn((_name: string, cb: (e: { payload: unknown }) => void) => {
        registeredHandler = cb;
        return deferred.promise;
      }),
    };
    const handler = vi.fn();
    const stop = listenTauriEvent(eventApi, 'test-event', handler);
    expect(eventApi.listen).toHaveBeenCalledWith(
      'test-event',
      expect.any(Function)
    );

    stop();
    stop();
    registeredHandler?.({ payload: 1 });
    expect(handler).not.toHaveBeenCalled();

    deferred.resolve(unlisten);
    await flushMicrotasks();
    expect(unlisten).toHaveBeenCalledTimes(1);
  });
});

describe('tauriBridge 安装、兼容门面与清理', () => {
  it('IS_TAURI 为 "false" 时不自动安装且 installTauriBridge 返回空 disposer', async () => {
    vi.stubEnv('IS_TAURI', 'false');
    const { win, addSpy } = createFakeWindow();
    vi.stubGlobal('window', win);

    const mod = await import('@/utils/tauriBridge');
    expect(win.require).toBeUndefined();
    expect(addSpy).not.toHaveBeenCalled();
    expect(mod.isTauriBridgeInstalled(win)).toBe(false);

    const stop = mod.installTauriBridge(win);
    expect(win.require).toBeUndefined();
    stop();
  });

  it('IS_TAURI 为 "true" 时自动安装、重复安装幂等、卸载后完整恢复 window 并释放全部监听', async () => {
    vi.stubEnv('IS_TAURI', 'true');
    const invoke = vi.fn().mockResolvedValue('ok');
    const unlisten = vi.fn();
    const listen = vi.fn().mockResolvedValue(unlisten);
    const originalOpen = vi.fn(() => 'same-origin-win');
    const { win, addSpy, removeSpy } = createFakeWindow({
      open: originalOpen,
      __TAURI__: { core: { invoke }, event: { listen } },
    });
    vi.stubGlobal('window', win);

    const mod = await import('@/utils/tauriBridge');
    expect(mod.isTauriBridgeInstalled(win)).toBe(true);
    expect(addSpy).toHaveBeenCalledTimes(3); // error, unhandledrejection, keydown

    // 同模块重复安装不重复挂监听
    const stop1 = mod.installTauriBridge(win);
    const stop2 = mod.installTauriBridge(win);
    expect(stop1).toBe(stop2);
    expect(addSpy).toHaveBeenCalledTimes(3);

    // 外部链接拦截与前缀伪造防护
    expect(win.open('https://example.com/a')).toBeNull();
    expect(win.open('http://tauri.localhost.evil.com/x')).toBeNull();
    expect(invoke).toHaveBeenCalledWith('ipc_send', {
      channel: 'openExternal',
      args: ['https://example.com/a'],
    });
    expect(invoke).toHaveBeenCalledWith('ipc_send', {
      channel: 'openExternal',
      args: ['http://tauri.localhost.evil.com/x'],
    });
    expect(win.open('http://tauri.localhost/local')).toBe('same-origin-win');
    expect(originalOpen).toHaveBeenCalledTimes(1);

    // 不再注入已废弃的 window.require 模拟；统一通过 platformAdapter.ipc 调用
    expect(win.require).toBeUndefined();
    const { getPlatformAdapter } = await import('@/utils/platformAdapter');
    const { ipc } = getPlatformAdapter();
    await ipc.invoke('get_local_music');
    expect(invoke).toHaveBeenLastCalledWith('get_local_music');
    await ipc.invoke('unblock-music', 'kuwo', { id: 7 }, { br: 320 });
    expect(invoke).toHaveBeenLastCalledWith('unblock_music', {
      sourceListString: 'kuwo',
      ncmTrack: { id: 7 },
      context: { br: 320 },
    });
    await ipc.invoke('lx_get_state', { verbose: true });
    expect(invoke).toHaveBeenLastCalledWith('lx_get_state', { verbose: true });
    await ipc.invoke('scan_local_music', ['D:/music']);
    expect(invoke).toHaveBeenLastCalledWith('scan_local_music', {
      dirs: ['D:/music'],
    });

    // 监听事件并在卸载后停止接收快捷键分发
    const cb = vi.fn();
    const stopSearch = ipc.on('search', cb);
    await flushMicrotasks();

    // 卸载且幂等
    stop1();
    stop1();
    expect(mod.isTauriBridgeInstalled(win)).toBe(false);
    expect(win.require).toBeUndefined();
    expect(win.open).toBe(originalOpen);
    expect(removeSpy).toHaveBeenCalledTimes(3);

    win.dispatchEvent(
      Object.assign(new Event('keydown'), { ctrlKey: true, key: 'f' })
    );
    expect(cb).not.toHaveBeenCalled();
    stopSearch();
    expect(unlisten).toHaveBeenCalledTimes(1);

    // 重新安装后快捷键自动恢复分发
    const stop3 = mod.installTauriBridge(win);
    const cbAfter = vi.fn();
    const stopCb = ipc.on('search', cbAfter);
    win.dispatchEvent(
      Object.assign(new Event('keydown'), { ctrlKey: true, key: 'f' })
    );
    expect(cbAfter).toHaveBeenCalledTimes(1);
    stopCb();
    stop3();
  });

  it('同回调重复注册时重复调用首个 disposer 不误删第二次注册，且支持 once 与迭代期自注销', async () => {
    vi.stubEnv('IS_TAURI', 'true');
    const { win } = createFakeWindow({
      __TAURI__: {
        core: { invoke: vi.fn().mockRejectedValue(new Error('log fail')) },
        event: { listen: vi.fn().mockResolvedValue(vi.fn()) },
      },
    });
    vi.stubGlobal('window', win);
    const mod = await import('@/utils/tauriBridge');
    const { getPlatformAdapter } = await import('@/utils/platformAdapter');
    const { ipc } = getPlatformAdapter();

    const shared = vi.fn();
    const d1 = ipc.on('search', shared);
    const d2 = ipc.on('search', shared);
    d1();
    d1(); // 幂等，不得误删 d2

    const selfRemoving = vi.fn(() => stopSelf());
    const stopSelf = ipc.on('search', selfRemoving);
    const afterSelf = vi.fn();
    ipc.on('search', afterSelf);
    const onceCb = vi.fn();
    ipc.once('search', onceCb);

    const pressFind = () =>
      win.dispatchEvent(
        Object.assign(new Event('keydown'), { ctrlKey: true, key: 'f' })
      );
    pressFind();
    expect(shared).toHaveBeenCalledTimes(1);
    expect(selfRemoving).toHaveBeenCalledTimes(1);
    expect(afterSelf).toHaveBeenCalledTimes(1);
    expect(onceCb).toHaveBeenCalledTimes(1);

    pressFind();
    expect(shared).toHaveBeenCalledTimes(2);
    expect(selfRemoving).toHaveBeenCalledTimes(1);
    expect(afterSelf).toHaveBeenCalledTimes(2);
    expect(onceCb).toHaveBeenCalledTimes(1);

    d2();
    pressFind();
    expect(shared).toHaveBeenCalledTimes(2);

    // 缺少 core 时 invoke 返回 rejected promise 而非同步抛错
    win.__TAURI__ = {};
    await expect(ipc.invoke('getFullscreen')).rejects.toThrow(
      /unavailable/i
    );

    // log_error 返回 rejected promise 时不触发未处理拒绝
    const unhandled: unknown[] = [];
    const onUnhandled = (err: unknown) => unhandled.push(err);
    process.on('unhandledRejection', onUnhandled);
    win.__TAURI__ = {
      core: { invoke: vi.fn().mockRejectedValue(new Error('disk full')) },
    };
    win.dispatchEvent(
      Object.assign(new Event('unhandledrejection'), {
        reason: new Error('boot boom'),
      })
    );
    await flushMicrotasks();
    process.off('unhandledRejection', onUnhandled);
    expect(unhandled).toEqual([]);

    mod.disposeTauriBridge(win);
  });

  it('跨模块重载（resetModules）安装到同一 window 时先清理旧实例', async () => {
    vi.stubEnv('IS_TAURI', 'true');
    const originalOpen = vi.fn();
    const { win, addSpy, removeSpy } = createFakeWindow({
      open: originalOpen,
      __TAURI__: {
        core: { invoke: vi.fn().mockResolvedValue(null) },
        event: { listen: vi.fn().mockResolvedValue(vi.fn()) },
      },
    });
    vi.stubGlobal('window', win);

    await import('@/utils/tauriBridge');
    expect(addSpy).toHaveBeenCalledTimes(3);

    vi.resetModules();
    const mod2 = await import('@/utils/tauriBridge');
    expect(removeSpy).toHaveBeenCalledTimes(3);
    expect(addSpy).toHaveBeenCalledTimes(6);

    mod2.disposeTauriBridge(win);
    expect(removeSpy).toHaveBeenCalledTimes(6);
    expect(win.open).toBe(originalOpen);
  });
});

describe('ipcRenderer 注册与泄漏防护', () => {
  it('Tauri 环境下注册全部监听、重复调用自动替换旧绑定并在卸载时恢复 DOM 属性', async () => {
    vi.stubEnv('IS_TAURI', 'true');
    const body = createFakeElement();
    vi.stubGlobal('document', { body });
    const listeners = new Map<string, Set<(e: { payload: unknown }) => void>>();
    const unlistenSpy = vi.fn();
    const listen = vi.fn(
      (ch: string, fn: (e: { payload: unknown }) => void) => {
        const set = listeners.get(ch) || new Set();
        set.add(fn);
        listeners.set(ch, set);
        return () => {
          unlistenSpy(ch);
          set.delete(fn);
        };
      }
    );
    const { win } = createFakeWindow({
      __TAURI__: {
        core: { invoke: vi.fn().mockResolvedValue(undefined) },
        event: { listen },
      },
    });
    vi.stubGlobal('window', win);

    const { ipcRenderer, disposeIpcRenderer } =
      await import('@/utils/ipcRenderer');
    const vm1 = { $router: { push: vi.fn() }, $refs: {} };
    const vm2 = { $router: { push: vi.fn() }, $refs: {} };

    const stop1 = ipcRenderer(vm1);
    expect(body.getAttribute('data-electron')).toBe('yes');
    expect(body.getAttribute('data-electron-os')).toBe('win32');
    expect(listeners.get('changeRouteTo')?.size).toBe(1);

    // 重复挂载 vm2 自动移除 vm1 的全部 8 个监听
    const stop2 = ipcRenderer(vm2);
    expect(unlistenSpy).toHaveBeenCalledTimes(8);
    expect(listeners.get('changeRouteTo')?.size).toBe(1);

    // 旧 disposer 再次调用不得误伤 vm2
    stop1();
    expect(listeners.get('changeRouteTo')?.size).toBe(1);

    for (const fn of listeners.get('changeRouteTo')!)
      fn({ payload: ['/library'] });
    expect(vm1.$router.push).not.toHaveBeenCalled();
    expect(vm2.$router.push).toHaveBeenCalledWith('/library');

    stop2();
    disposeIpcRenderer(); // 幂等
    expect(unlistenSpy).toHaveBeenCalledTimes(16);
    expect(body.hasAttribute('data-electron')).toBe(false);
    expect(body.hasAttribute('data-electron-os')).toBe(false);
  });

  it('释放后忽略迟到的 osdGetConfig 与 lastfm-callback 异步结果，无 IPC 时安全降级', async () => {
    const body = createFakeElement();
    const storage = new Map<string, string>();
    vi.stubGlobal('document', { body });
    vi.stubGlobal('localStorage', {
      setItem: vi.fn((k: string, v: string) => storage.set(k, v)),
    });

    // 无 IPC 时不抛错也不写 DOM 属性
    vi.stubGlobal('window', createFakeWindow().win);
    const { ipcRenderer } = await import('@/utils/ipcRenderer');
    const noop = ipcRenderer({});
    expect(() => noop()).not.toThrow();
    expect(body.setAttribute).not.toHaveBeenCalled();

    const osdDeferred = createDeferred<{ locked: boolean }>();
    const lastfmDeferred = createDeferred<any>();
    ipcMocks.authGetSession.mockReturnValue(lastfmDeferred.promise);
    const handlers = new Map<string, Function>();
    const rawIpc = {
      send: vi.fn(),
      invoke: vi.fn(() => osdDeferred.promise),
      on: vi.fn((ch: string, fn: Function) => {
        handlers.set(ch, fn);
        return () => handlers.delete(ch);
      }),
    };
    vi.stubGlobal(
      'window',
      createFakeWindow({
        require: (mod: string) =>
          mod === 'os' ? { platform: () => 'win32' } : { ipcRenderer: rawIpc },
      }).win
    );

    const stop = ipcRenderer({});
    handlers.get('toggleOsdLock')?.({});
    handlers.get('lastfm-callback')?.({}, 'tok-123');
    stop();

    osdDeferred.resolve({ locked: false });
    lastfmDeferred.resolve({ data: { session: { key: 'k', name: 'u' } } });
    await flushMicrotasks();

    expect(rawIpc.send).not.toHaveBeenCalled();
    expect(storage.size).toBe(0);
    expect(ipcMocks.store.commit).not.toHaveBeenCalled();
    expect(ipcMocks.store.dispatch).not.toHaveBeenCalled();
  });
});

describe('mobile bridge 环境统一与生命周期释放', () => {
  it('桌面端 Tauri 在 IS_TAURI="true" 且窄屏下仍保持非移动态；卸载释放监听、路由钩子与全局回调', async () => {
    vi.stubEnv('IS_TAURI', 'true');
    vi.stubEnv('IS_ANDROID', 'false');
    const root = createFakeElement();
    vi.stubGlobal('document', {
      documentElement: root,
      createElement: () => ({}),
    });
    const { win, addSpy, removeSpy } = createFakeWindow({ innerWidth: 400 });
    vi.stubGlobal('window', win);

    const removeAfterEach1 = vi.fn();
    const removeAfterEach2 = vi.fn();
    const router1 = {
      currentRoute: { value: { fullPath: '/', name: 'home' } },
      push: vi.fn(),
      back: vi.fn(),
      afterEach: vi.fn(() => removeAfterEach1),
    };
    const router2 = {
      currentRoute: { value: { fullPath: '/playlist/1', name: 'playlist' } },
      push: vi.fn(),
      back: vi.fn(),
      afterEach: vi.fn(() => removeAfterEach2),
    };
    const store1 = { state: { showLyrics: true }, commit: vi.fn() };
    const store2 = { state: { showLyrics: false }, commit: vi.fn() };

    const mobile = await import('@/utils/mobile');
    const stop1 = mobile.initMobileBridge(store1, router1);
    expect(mobile.mobileState.isAndroid).toBe(false);
    expect(mobile.mobileState.isMobile).toBe(false);
    expect(root.getAttribute('data-mobile')).toBe('false');
    expect(addSpy).toHaveBeenCalledTimes(2); // resize, orientationchange
    expect(router1.afterEach).toHaveBeenCalledTimes(1);
    expect(typeof win.__YPM_APPLY_INSETS__).toBe('function');
    expect(typeof win.__YPM_ANDROID_BACK__).toBe('function');

    // 同参数重复调用保持幂等
    expect(mobile.initMobileBridge(store1, router1)).toBe(stop1);
    expect(addSpy).toHaveBeenCalledTimes(2);

    // 传入新 store/router 时自动释放旧绑定并更新返回键闭包
    const stop2 = mobile.initMobileBridge(store2, router2);
    expect(stop2).not.toBe(stop1);
    expect(removeSpy).toHaveBeenCalledTimes(2);
    expect(removeAfterEach1).toHaveBeenCalledTimes(1);
    expect(router2.afterEach).toHaveBeenCalledTimes(1);

    // 旧 disposer 不影响新绑定
    stop1();
    expect(removeAfterEach2).not.toHaveBeenCalled();

    win.__YPM_ANDROID_BACK__();
    expect(store1.commit).not.toHaveBeenCalled();
    expect(router2.push).toHaveBeenCalledWith('/');

    // 卸载后彻底恢复 window 全局与监听器，并重置 Android 同步节流缓存
    const updatePlayback = vi.fn();
    win.__YPM_ANDROID__ = { updatePlayback };
    const track = { id: 1, name: 'Song', dt: 10000, ar: [{ name: 'A' }] };
    expect(mobile.syncAndroidPlayback(track, 1, true)).toBe(true);
    expect(mobile.syncAndroidPlayback(track, 1, true)).toBe(true);
    expect(updatePlayback).toHaveBeenCalledTimes(1);

    stop2();
    mobile.disposeMobileBridge(); // 幂等
    expect(removeSpy).toHaveBeenCalledTimes(4);
    expect(removeAfterEach2).toHaveBeenCalledTimes(1);
    expect(win.__YPM_APPLY_INSETS__).toBeUndefined();
    expect(win.__YPM_ANDROID_BACK__).toBeUndefined();

    // 销毁后重新同步不再命中旧去重缓存
    expect(mobile.syncAndroidPlayback(track, 1, true)).toBe(true);
    expect(updatePlayback).toHaveBeenCalledTimes(2);
  });

  it('IS_ANDROID="true" 正确识别 Android 且不触发动态 SCSS 懒加载', async () => {
    vi.stubEnv('IS_TAURI', 'true');
    vi.stubEnv('IS_ANDROID', 'true');
    const root = createFakeElement();
    vi.stubGlobal('document', {
      documentElement: root,
      createElement: () => ({}),
    });
    const { win } = createFakeWindow({ innerWidth: 390 });
    vi.stubGlobal('window', win);

    const mobile = await import('@/utils/mobile');
    const stop = mobile.initMobileBridge(null, null);
    expect(mobile.isAndroidEnv()).toBe(true);
    expect(mobile.mobileState.isAndroid).toBe(true);
    expect(mobile.mobileState.isMobile).toBe(true);
    expect(root.getAttribute('data-android')).toBe('true');
    expect(root.getAttribute('data-mobile')).toBe('true');
    stop();
  });

  it('跨模块重载到同一 window 时清理旧 mobile 监听，且卸载后重置返回锚点与 Android 判定', async () => {
    vi.stubEnv('IS_TAURI', 'true');
    vi.stubEnv('IS_ANDROID', 'false');
    const root = createFakeElement();
    vi.stubGlobal('document', {
      documentElement: root,
      createElement: () => ({}),
    });
    const { win, addSpy, removeSpy } = createFakeWindow({
      innerWidth: 390,
      navigator: {
        userAgent:
          'Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36',
      },
    });
    vi.stubGlobal('window', win);

    const store = { state: { showLyrics: true }, commit: vi.fn() };
    const router = {
      currentRoute: { value: { fullPath: '/', name: 'home' } },
      push: vi.fn(),
      back: vi.fn(),
      afterEach: vi.fn(() => vi.fn()),
    };

    const mobile1 = await import('@/utils/mobile');
    expect(mobile1.isAndroidEnv()).toBe(true);
    mobile1.initMobileBridge(store, router);
    mobile1.openSubPageFromPlayer(router, store, '/');
    expect(addSpy).toHaveBeenCalledTimes(2);

    vi.resetModules();
    const mobile2 = await import('@/utils/mobile');
    const stop2 = mobile2.initMobileBridge(store, router);
    expect(removeSpy).toHaveBeenCalledTimes(2);
    expect(addSpy).toHaveBeenCalledTimes(4);

    // 新模块实例不受旧锚点影响，首页返回 false 且不再次触发 toggleLyrics
    store.state.showLyrics = false;
    store.commit.mockClear();
    expect(win.__YPM_ANDROID_BACK__()).toBe(false);
    expect(store.commit).not.toHaveBeenCalledWith('toggleLyrics');
    stop2();
    expect(removeSpy).toHaveBeenCalledTimes(4);

    // 同模块内卸载也重置 player return anchor
    const stop3 = mobile2.initMobileBridge(store, router);
    mobile2.openSubPageFromPlayer(router, store, '/');
    stop3();
    const stop4 = mobile2.initMobileBridge(store, router);
    expect(win.__YPM_ANDROID_BACK__()).toBe(false);
    stop4();
  });

  it('tauriBridge 与 ipcRenderer 联合工作：快捷键分发到 search，且 off/removeAllListeners 与 Android os 正常', async () => {
    vi.stubEnv('IS_TAURI', 'true');
    vi.stubEnv('IS_ANDROID', 'true');
    const body = createFakeElement();
    vi.stubGlobal('document', { body, createElement: () => ({}) });
    const unlisten = vi.fn();
    const { win } = createFakeWindow({
      __TAURI__: {
        core: { invoke: vi.fn().mockResolvedValue(undefined) },
        event: { listen: vi.fn().mockResolvedValue(unlisten) },
      },
    });
    vi.stubGlobal('window', win);

    const bridge = await import('@/utils/tauriBridge');
    const { ipcRenderer } = await import('@/utils/ipcRenderer');
    const focus = vi.fn();
    const navbar = { $refs: { searchInput: { focus } }, inputFocus: false };
    const stopIpc = ipcRenderer({ $refs: { navbar } });

    expect(body.getAttribute('data-electron-os')).toBe('android');
    win.dispatchEvent(
      Object.assign(new Event('keydown'), { ctrlKey: true, key: 'f' })
    );
    expect(focus).toHaveBeenCalledTimes(1);
    expect(navbar.inputFocus).toBe(true);

    stopIpc();
    win.dispatchEvent(
      Object.assign(new Event('keydown'), { ctrlKey: true, key: 'f' })
    );
    expect(focus).toHaveBeenCalledTimes(1);

    const { getPlatformAdapter } = await import('@/utils/platformAdapter');
    const { ipc } = getPlatformAdapter();
    const fn = vi.fn();
    const stopRepeat = ipc.on('repeat', fn);
    stopRepeat();
    win.dispatchEvent(
      Object.assign(new Event('keydown'), { altKey: true, key: 'r' })
    );
    expect(fn).not.toHaveBeenCalled();

    const stopShuffle = ipc.on('shuffle', fn);
    stopShuffle();
    win.dispatchEvent(
      Object.assign(new Event('keydown'), { altKey: true, key: 's' })
    );
    expect(fn).not.toHaveBeenCalled();

    bridge.disposeTauriBridge(win);
  });

  it('createPlatformAdapter 在无 window.require 时直连 Tauri 并正确汇报 web/tauri 能力', async () => {
    const { createPlatformAdapter } = await import('@/utils/platformAdapter');

    vi.stubEnv('IS_TAURI', 'false');
    vi.stubEnv('IS_ELECTRON', 'false');
    const webAdapter = createPlatformAdapter(createFakeWindow().win);
    expect(webAdapter.capabilities).toMatchObject({
      runtime: 'web',
      isWeb: true,
      hasIpc: false,
    });
    expect(webAdapter.openExternal('https://example.com')).toBe(false);
    await expect(webAdapter.ipc.invoke('getFullscreen')).rejects.toThrow(
      /unavailable/i
    );
    await expect(webAdapter.events.emitTo('lyrics', 'ping')).rejects.toThrow(
      /unavailable/i
    );

    vi.stubEnv('IS_TAURI', 'true');
    const invoke = vi.fn().mockResolvedValue(['dir1']);
    const emitTo = vi.fn().mockResolvedValue(undefined);
    let eventCb: ((e: { payload: unknown }) => void) | undefined;
    const unlisten = vi.fn();
    const listen = vi.fn(
      (_name: string, cb: (e: { payload: unknown }) => void) => {
        eventCb = cb;
        return Promise.resolve(unlisten);
      }
    );
    const tauriAdapter = createPlatformAdapter(
      createFakeWindow({
        __TAURI__: { core: { invoke }, event: { listen, emitTo } },
      }).win
    );
    expect(tauriAdapter.capabilities).toMatchObject({
      runtime: 'tauri',
      os: 'win32',
      hasTauriCore: true,
      hasTauriEvent: true,
      hasIpc: true,
    });
    expect(await tauriAdapter.ipc.invoke('get_local_music')).toEqual(['dir1']);
    expect(invoke).toHaveBeenLastCalledWith('get_local_music');
    expect(tauriAdapter.openExternal('https://example.com')).toBe(true);
    expect(invoke).toHaveBeenLastCalledWith('ipc_send', {
      channel: 'openExternal',
      args: ['https://example.com'],
    });
    await tauriAdapter.events.emitTo('lyrics', 'osd-lyrics-document', {
      id: 1,
    });
    expect(emitTo).toHaveBeenCalledWith('lyrics', 'osd-lyrics-document', {
      id: 1,
    });

    const received = vi.fn();
    const stopOnce = tauriAdapter.ipc.once('openLyrics', received);
    eventCb?.({ payload: [42, 'extra'] });
    eventCb?.({ payload: [99] });
    expect(received).toHaveBeenCalledTimes(1);
    expect(received).toHaveBeenCalledWith({}, 42, 'extra');
    stopOnce();
    await flushMicrotasks();
    expect(unlisten).toHaveBeenCalledTimes(1);
  });
});
