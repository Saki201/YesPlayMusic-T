/**
 * 统一平台环境判断、能力探测、IPC/事件适配与幂等生命周期释放工具。
 *
 * 本模块无导入期副作用，可供 tauriBridge / ipcRenderer / mobile / main 及后续调用方安全复用。
 */

/**
 * 幂等资源释放函数。
 * @typedef {() => void} Disposer
 */

/**
 * 允许省略或为空的释放函数。
 * @typedef {Disposer | null | undefined | void} MaybeDisposer
 */

/**
 * 释放作用域：按 LIFO 逆序执行已注册 disposer，并隔离单条释放异常。
 * @typedef {object} DisposableScope
 * @property {(disposer: MaybeDisposer) => Disposer} add 注册释放函数；若作用域已释放则立即执行。
 * @property {Disposer} dispose 幂等释放作用域内全部资源。
 * @property {boolean} disposed 是否已释放。
 * @property {number} size 当前尚未释放的条目数量。
 */

/**
 * @typedef {'tauri' | 'web'} PlatformRuntime
 */

/**
 * @typedef {object} PlatformCapabilities
 * @property {PlatformRuntime} runtime 当前宿主运行时。
 * @property {string} os 操作系统标识（如 'win32' | 'android' | 'darwin' | 'linux' | 'web'）。
 * @property {boolean} isTauri 环境开关 IS_TAURI 是否启用。
 * @property {boolean} isElectron 环境开关 IS_ELECTRON 是否启用。
 * @property {boolean} isAndroidBuild 构建开关 IS_ANDROID 是否启用。
 * @property {boolean} isAndroid 是否处于 Android 环境（含运行时桥接与 UA 判定）。
 * @property {boolean} isDesktopTauri 是否为桌面端 Tauri（IS_TAURI 且非 Android）。
 * @property {boolean} isWeb 是否为纯 Web 运行时。
 * @property {boolean} hasWindow 是否存在 window 对象。
 * @property {boolean} hasTauriCore 是否具备 __TAURI__.core.invoke。
 * @property {boolean} hasTauriEvent 是否具备 __TAURI__.event.listen。
 * @property {boolean} hasIpc 是否具备任一可用 IPC 通道。
 * @property {boolean} hasAndroidBridge 是否存在 window.__YPM_ANDROID__。
 */

/**
 * @typedef {Record<string, unknown>} IpcEvent
 */

/**
 * @typedef {(event: IpcEvent, ...args: unknown[]) => void} IpcListener
 */

/**
 * @typedef {object} IpcAdapter
 * @property {(channel: string, ...args: unknown[]) => void} send 单向消息发送。
 * @property {<T = unknown>(channel: string, ...args: unknown[]) => Promise<T>} invoke 请求/响应调用。
 * @property {(channel: string, listener: IpcListener) => Disposer} on 注册事件监听并返回幂等 disposer。
 * @property {(channel: string, listener: IpcListener) => Disposer} once 注册一次性监听并返回幂等 disposer。
 */

/**
 * @typedef {object} PlatformEventAdapter
 * @property {<T = unknown>(eventName: string, handler: (event: { payload: T }) => void, options?: Record<string, unknown>) => Disposer} listen 监听底层平台事件并返回幂等 disposer。
 * @property {(target: string, eventName: string, payload?: unknown) => Promise<void>} emitTo 向指定窗口目标发送事件。
 */

/**
 * @typedef {object} PlatformAdapter
 * @property {PlatformCapabilities} capabilities 当前能力快照（动态读取）。
 * @property {IpcAdapter} ipc 统一 IPC 适配器。
 * @property {PlatformEventAdapter} events 统一 Tauri 事件适配器。
 * @property {() => PlatformCapabilities} getCapabilities 获取当前能力快照。
 * @property {<T = unknown>(command: string, args?: Record<string, unknown>) => Promise<T>} invokeTauri 直接调用 Tauri core 命令。
 * @property {(url: string) => boolean} openExternal 通过 IPC 打开外部链接。
 * @property {() => Record<string, unknown> | null} getAndroidBridge 获取 Android 原生注入桥接对象。
 */

/**
 * 空释放函数（天然幂等）。
 * @returns {void}
 */
export function noopDisposer() {}

/**
 * 将释放函数包装为幂等 disposer，首次调用后即解除闭包引用。
 * @param {MaybeDisposer} fn
 * @returns {Disposer}
 */
export function createIdempotentDisposer(fn) {
  if (typeof fn !== 'function') return noopDisposer;
  /** @type {Disposer | null} */
  let target = fn;
  return function dispose() {
    if (!target) return;
    const current = target;
    target = null;
    current();
  };
}

/**
 * 安全执行同步或异步释放函数，吞掉未处理异常并可选回调 onError。
 * @param {MaybeDisposer} fn
 * @param {(error: unknown) => void} [onError]
 * @returns {void}
 */
export function safeInvokeDisposer(fn, onError) {
  if (typeof fn !== 'function') return;
  const report = err => {
    if (typeof onError === 'function') {
      try {
        onError(err);
      } catch {
        /* 避免错误回调自身中断释放链 */
      }
    }
  };
  try {
    const result = fn();
    if (result && typeof result.catch === 'function') {
      result.catch(report);
    }
  } catch (err) {
    report(err);
  }
}

/**
 * 创建按 LIFO 顺序清理的释放作用域。
 * @param {{ onError?: (error: unknown) => void }} [options]
 * @returns {DisposableScope}
 */
export function createDisposableScope(options = {}) {
  const { onError } = options;
  let disposed = false;
  /** @type {Set<Disposer>} */
  const entries = new Set();

  /** @type {DisposableScope['add']} */
  const add = fn => {
    if (typeof fn !== 'function') return noopDisposer;
    if (disposed) {
      safeInvokeDisposer(fn, onError);
      return noopDisposer;
    }
    const entry = createIdempotentDisposer(() => {
      entries.delete(entry);
      safeInvokeDisposer(fn, onError);
    });
    entries.add(entry);
    return entry;
  };

  const dispose = createIdempotentDisposer(() => {
    disposed = true;
    const snapshot = Array.from(entries);
    entries.clear();
    for (let i = snapshot.length - 1; i >= 0; i -= 1) {
      snapshot[i]();
    }
  });

  return {
    add,
    dispose,
    get disposed() {
      return disposed;
    },
    get size() {
      return entries.size;
    },
  };
}

/**
 * 绑定 DOM/EventTarget/MediaQueryList 监听器并返回幂等 disposer。
 * @param {any} target
 * @param {string} type
 * @param {(...args: any[]) => any} listener
 * @param {boolean | AddEventListenerOptions} [options]
 * @returns {Disposer}
 */
export function addEventListenerDisposable(target, type, listener, options) {
  if (!target || typeof listener !== 'function') return noopDisposer;
  let active = true;
  const wrapped = (...args) => {
    if (!active) return;
    return listener(...args);
  };
  if (typeof target.addEventListener === 'function') {
    target.addEventListener(type, wrapped, options);
    return createIdempotentDisposer(() => {
      active = false;
      if (typeof target.removeEventListener === 'function') {
        target.removeEventListener(type, wrapped, options);
      }
    });
  }
  if (typeof target.addListener === 'function') {
    target.addListener(wrapped);
    return createIdempotentDisposer(() => {
      active = false;
      if (typeof target.removeListener === 'function') {
        target.removeListener(wrapped);
      }
    });
  }
  return noopDisposer;
}

/**
 * 临时覆写对象属性并返回幂等恢复 disposer（仅在属性值仍为本次写入时恢复）。
 * @param {Record<string, any> | null | undefined} target
 * @param {string | symbol} key
 * @param {any} value
 * @returns {Disposer}
 */
export function assignPropertyDisposable(target, key, value) {
  if (!target || (typeof target !== 'object' && typeof target !== 'function')) {
    return noopDisposer;
  }
  const hadOwn = Object.prototype.hasOwnProperty.call(target, key);
  const previous = target[key];
  target[key] = value;
  return createIdempotentDisposer(() => {
    if (target[key] !== value) return;
    if (hadOwn) {
      target[key] = previous;
    } else {
      delete target[key];
    }
  });
}

/**
 * 将构建期布尔值或测试期字符串环境变量统一归一化为布尔值。
 * @param {unknown} value
 * @returns {boolean}
 */
export function readEnvFlag(value) {
  if (value === true) return true;
  if (value === false || value == null) return false;
  if (typeof value === 'string') {
    return value.trim().toLowerCase() === 'true';
  }
  return false;
}

/**
 * 是否启用了 Tauri 环境开关（兼容构建期 boolean 与测试期 string）。
 * @returns {boolean}
 */
export function isTauriEnv() {
  try {
    return readEnvFlag(process.env.IS_TAURI);
  } catch {
    return false;
  }
}

/**
 * 是否启用了 Electron 环境开关（兼容构建期 boolean 与测试期 string）。
 * @returns {boolean}
 */
export function isElectronEnv() {
  try {
    return readEnvFlag(process.env.IS_ELECTRON);
  } catch {
    return false;
  }
}

/**
 * 是否启用了 Android 构建开关（兼容构建期 boolean 与测试期 string）。
 * @returns {boolean}
 */
export function isAndroidBuildEnv() {
  try {
    return readEnvFlag(process.env.IS_ANDROID);
  } catch {
    return false;
  }
}

/**
 * 解析当前 window 引用。
 * @param {any} [targetWindow]
 * @returns {any}
 */
export function resolveWindow(targetWindow) {
  if (targetWindow !== undefined) return targetWindow;
  return typeof window !== 'undefined' ? window : null;
}

/**
 * 获取 Android 原生注入桥接对象。
 * @param {any} [targetWindow]
 * @returns {Record<string, any> | null}
 */
export function getAndroidBridge(targetWindow) {
  const win = resolveWindow(targetWindow);
  return win && win.__YPM_ANDROID__ ? win.__YPM_ANDROID__ : null;
}

/**
 * 获取 Tauri 注入命名空间。
 * @param {any} [targetWindow]
 * @returns {any}
 */
export function getTauriApi(targetWindow) {
  const win = resolveWindow(targetWindow);
  return win && win.__TAURI__ ? win.__TAURI__ : null;
}

/**
 * 判断当前是否处于 Android 环境。
 * @param {any} [targetWindow]
 * @returns {boolean}
 */
export function isAndroidEnv(targetWindow) {
  if (isAndroidBuildEnv()) return true;
  const win = resolveWindow(targetWindow);
  if (!win) return false;
  if (win.__YPM_ANDROID__) return true;
  const ua =
    win.navigator?.userAgent ??
    (typeof navigator !== 'undefined' ? navigator.userAgent : '');
  return /Android/i.test(String(ua || ''));
}

/**
 * 判断当前是否为桌面端 Tauri 环境。
 * @param {any} [targetWindow]
 * @returns {boolean}
 */
export function isDesktopTauriEnv(targetWindow) {
  return isTauriEnv() && !isAndroidEnv(targetWindow);
}

const localIpcBusByWindow = new WeakMap();

/**
 * 获取指定 window 对应的本地 IPC 事件总线。
 * @param {any} win
 * @param {boolean} [create]
 * @returns {Map<string, Set<IpcListener>> | null}
 */
function getLocalIpcBus(win, create = false) {
  if (!win || (typeof win !== 'object' && typeof win !== 'function')) {
    return null;
  }
  let bus = localIpcBusByWindow.get(win);
  if (!bus && create) {
    bus = new Map();
    localIpcBusByWindow.set(win, bus);
  }
  return bus ?? null;
}

/**
 * 向指定 window 上通过 platformAdapter.ipc.on 注册的本地监听器分发事件（如应用内快捷键）。
 * @param {string} channel
 * @param {any} [targetWindow]
 * @param {...unknown} args
 * @returns {void}
 */
export function dispatchLocalIpc(channel, targetWindow, ...args) {
  const win = resolveWindow(targetWindow);
  const bus = getLocalIpcBus(win, false);
  const listeners = bus?.get(channel);
  if (!listeners || listeners.size === 0) return;
  for (const listener of Array.from(listeners)) {
    if (!listeners.has(listener)) continue;
    try {
      listener({}, ...args);
    } catch (err) {
      console.error(`[platformAdapter] local listener(${channel})`, err);
    }
  }
}

/**
 * 将 Rust/Tauri 事件 payload 规范化为多参数数组。
 * @param {unknown} payload
 * @returns {unknown[]}
 */
export function normalizeIpcPayload(payload) {
  if (Array.isArray(payload)) return payload;
  if (payload === null || payload === undefined) return [];
  return [payload];
}

/**
 * 将 Electron IPC channel 映射为既有 Tauri 命令与参数结构。
 * @param {string} channel
 * @param {unknown[]} [args]
 * @returns {{ command: string, payload: Record<string, unknown> | undefined }}
 */
export function resolveTauriIpcCommand(channel, args = []) {
  if (channel === 'unblock-music') {
    return {
      command: 'unblock_music',
      payload: {
        sourceListString: args[0] ?? null,
        ncmTrack: args[1],
        context: args[2] ?? {},
      },
    };
  }
  if (channel === 'pick_local_music_dir' || channel === 'get_local_music') {
    return { command: channel, payload: undefined };
  }
  if (channel === 'scan_local_music') {
    return {
      command: 'scan_local_music',
      payload: { dirs: args[0] || [] },
    };
  }
  if (
    typeof channel === 'string' &&
    (channel.startsWith('lx_') || channel.startsWith('download_'))
  ) {
    return {
      command: channel,
      payload: /** @type {Record<string, unknown>} */ (args[0] || {}),
    };
  }
  return { command: 'ipc_send', payload: { channel, args } };
}

/**
 * 订阅 Tauri 事件，正确处理提前释放、异步 unlisten 与同步返回值。
 * @template [T=unknown]
 * @param {any} eventApi
 * @param {string} eventName
 * @param {(event: { payload: T }) => void} handler
 * @param {Record<string, unknown>} [options]
 * @returns {Disposer}
 */
export function listenTauriEvent(eventApi, eventName, handler, options) {
  if (
    !eventApi ||
    typeof eventApi.listen !== 'function' ||
    typeof handler !== 'function'
  ) {
    return noopDisposer;
  }
  let disposed = false;
  /** @type {Disposer | null} */
  let unlisten = null;
  const wrapped = event => {
    if (disposed) return;
    handler(event);
  };
  try {
    const registration =
      options === undefined
        ? eventApi.listen(eventName, wrapped)
        : eventApi.listen(eventName, wrapped, options);
    if (typeof registration === 'function') {
      if (disposed) safeInvokeDisposer(registration);
      else unlisten = registration;
    } else if (registration && typeof registration.then === 'function') {
      registration
        .then(fn => {
          if (typeof fn !== 'function') return;
          if (disposed) {
            safeInvokeDisposer(fn);
          } else {
            unlisten = fn;
          }
        })
        .catch(() => {});
    }
  } catch {
    return noopDisposer;
  }
  return createIdempotentDisposer(() => {
    disposed = true;
    const fn = unlisten;
    unlisten = null;
    safeInvokeDisposer(fn);
  });
}

/**
 * 探测当前平台能力快照。
 * @param {any} [targetWindow]
 * @returns {PlatformCapabilities}
 */
export function getPlatformCapabilities(targetWindow) {
  const win = resolveWindow(targetWindow);
  const hasWindow = Boolean(win);
  const isTauri = isTauriEnv();
  const isElectron = isElectronEnv();
  const isAndroidBuild = isAndroidBuildEnv();
  const isAndroid = isAndroidEnv(win);
  const isDesktopTauri = isTauri && !isAndroid;
  const tauri = getTauriApi(win);
  const hasTauriCore = typeof tauri?.core?.invoke === 'function';
  const hasTauriEvent = typeof tauri?.event?.listen === 'function';
  const hasAndroidBridge = Boolean(win && win.__YPM_ANDROID__);
  /** @type {PlatformRuntime} */
  const runtime = isTauri || hasTauriCore || hasTauriEvent ? 'tauri' : 'web';
  const hasIpc = hasTauriCore || hasTauriEvent;

  let os = 'web';
  if (isAndroid) os = 'android';
  else if (runtime === 'tauri') os = 'win32';

  return {
    runtime,
    os,
    isTauri,
    isElectron,
    isAndroidBuild,
    isAndroid,
    isDesktopTauri,
    isWeb: runtime === 'web',
    hasWindow,
    hasTauriCore,
    hasTauriEvent,
    hasIpc,
    hasAndroidBridge,
  };
}

/**
 * 创建统一平台能力 / IPC / 事件适配器。
 * @param {any} [targetWindow] 未传时在每次调用时动态解析全局 window。
 * @returns {PlatformAdapter}
 */
export function createPlatformAdapter(targetWindow) {
  const getWin = () => resolveWindow(targetWindow);

  /** @type {PlatformAdapter['invokeTauri']} */
  const invokeTauri = (command, args) => {
    const core = getTauriApi(getWin())?.core;
    if (typeof core?.invoke !== 'function') {
      return Promise.reject(
        new Error(`[platformAdapter] Tauri core unavailable for ${command}`)
      );
    }
    try {
      const result =
        args === undefined ? core.invoke(command) : core.invoke(command, args);
      return Promise.resolve(result);
    } catch (err) {
      return Promise.reject(err);
    }
  };

  /** @type {IpcAdapter} */
  const ipc = {
    send(channel, ...args) {
      const win = getWin();
      if (typeof getTauriApi(win)?.core?.invoke === 'function') {
        invokeTauri('ipc_send', { channel, args }).catch(err => {
          console.error(`[platformAdapter] send(${channel})`, err);
        });
      }
    },

    invoke(channel, ...args) {
      const win = getWin();
      if (typeof getTauriApi(win)?.core?.invoke === 'function') {
        const { command, payload } = resolveTauriIpcCommand(channel, args);
        return invokeTauri(command, payload);
      }
      return Promise.reject(
        new Error(`[platformAdapter] IPC invoke unavailable for ${channel}`)
      );
    },

    on(channel, listener) {
      if (typeof listener !== 'function') return noopDisposer;
      const win = getWin();
      let active = true;
      const wrapped = (event, ...args) => {
        if (!active) return;
        listener(event ?? {}, ...args);
      };

      const bus = getLocalIpcBus(win, true);
      let localSet = null;
      if (bus) {
        localSet = bus.get(channel);
        if (!localSet) {
          localSet = new Set();
          bus.set(channel, localSet);
        }
        localSet.add(wrapped);
      }

      const eventApi = getTauriApi(win)?.event;
      const unlistenTauri =
        typeof eventApi?.listen === 'function'
          ? listenTauriEvent(eventApi, channel, event => {
              wrapped({}, ...normalizeIpcPayload(event?.payload));
            })
          : noopDisposer;

      if (!localSet && unlistenTauri === noopDisposer) {
        return noopDisposer;
      }

      return createIdempotentDisposer(() => {
        active = false;
        if (localSet) {
          localSet.delete(wrapped);
          if (localSet.size === 0 && bus?.get(channel) === localSet) {
            bus.delete(channel);
          }
        }
        unlistenTauri();
      });
    },

    once(channel, listener) {
      if (typeof listener !== 'function') return noopDisposer;
      let dispose = noopDisposer;
      dispose = ipc.on(channel, (event, ...args) => {
        dispose();
        listener(event, ...args);
      });
      return dispose;
    },
  };

  /** @type {PlatformEventAdapter} */
  const events = {
    listen(eventName, handler, options) {
      return listenTauriEvent(
        getTauriApi(getWin())?.event,
        eventName,
        handler,
        options
      );
    },

    emitTo(target, eventName, payload) {
      const eventApi = getTauriApi(getWin())?.event;
      if (typeof eventApi?.emitTo !== 'function') {
        return Promise.reject(
          new Error(
            `[platformAdapter] Tauri emitTo unavailable for ${eventName}`
          )
        );
      }
      try {
        return Promise.resolve(eventApi.emitTo(target, eventName, payload));
      } catch (err) {
        return Promise.reject(err);
      }
    },
  };

  const getCapabilities = () => getPlatformCapabilities(getWin());

  return {
    get capabilities() {
      return getCapabilities();
    },
    ipc,
    events,
    getCapabilities,
    invokeTauri,
    openExternal(url) {
      if (typeof url !== 'string' || !getCapabilities().hasIpc) return false;
      ipc.send('openExternal', url);
      return true;
    },
    getAndroidBridge: () => getAndroidBridge(getWin()),
  };
}

const defaultPlatformAdapter = createPlatformAdapter();

/**
 * 获取全局默认平台适配器（按调用时机动态解析全局 window）。
 * @returns {PlatformAdapter}
 */
export function getPlatformAdapter() {
  return defaultPlatformAdapter;
}
