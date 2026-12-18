/**
 * 统一管理 Tauri 窗口的错误上报、外链打开和应用快捷键。
 * IPC 与本地快捷键分发共用 platformAdapter。
 */

import defaultShortcuts from '@/utils/shortcuts';
import {
  addEventListenerDisposable,
  assignPropertyDisposable,
  createDisposableScope,
  createIdempotentDisposer,
  createPlatformAdapter,
  dispatchLocalIpc,
  getTauriApi,
  isTauriEnv,
  noopDisposer,
  resolveWindow,
} from '@/utils/platformAdapter';

const BRIDGE_STATE_KEY = Symbol.for('ypm.tauriBridge.active');
const MODULE_OWNER = Symbol('ypm.tauriBridge.owner');

/**
 * @typedef {import('@/utils/platformAdapter').Disposer} Disposer
 */

/**
 * 读取指定 window 上当前活跃的桥接状态。
 * @param {any} win
 * @returns {any}
 */
function getActiveBridgeState(win) {
  if (!win) return null;
  const state = win[BRIDGE_STATE_KEY];
  return state && !state.disposed ? state : null;
}

/**
 * 写入不可枚举的桥接状态标记，避免污染 window 枚举键。
 * @param {any} win
 * @param {any} state
 */
function setActiveBridgeState(win, state) {
  Object.defineProperty(win, BRIDGE_STATE_KEY, {
    value: state,
    configurable: true,
    writable: true,
    enumerable: false,
  });
}

/**
 * 判断 keydown 事件是否命中 Electron accelerator（如 'CommandOrControl+P'）。
 * @param {KeyboardEvent | Record<string, any> | null | undefined} e
 * @param {string | null | undefined} accel
 * @returns {boolean}
 */
function matchAccelerator(e, accel) {
  if (!e || typeof e.key !== 'string' || !accel) return false;
  const parts = String(accel).split('+');
  const key = parts.pop();
  if (!key) return false;
  const mods = parts.map(p => p.toLowerCase());
  const wantCtrl =
    mods.includes('commandorcontrol') ||
    mods.includes('cmdorctrl') ||
    mods.includes('control') ||
    mods.includes('ctrl');
  const wantAlt = mods.includes('alt') || mods.includes('option');
  const wantShift = mods.includes('shift');
  if (
    Boolean(e.ctrlKey) !== wantCtrl ||
    Boolean(e.altKey) !== wantAlt ||
    Boolean(e.shiftKey) !== wantShift
  ) {
    return false;
  }
  const arrowMap = {
    up: 'arrowup',
    down: 'arrowdown',
    left: 'arrowleft',
    right: 'arrowright',
  };
  const k = key.toLowerCase();
  return e.key.toLowerCase() === (arrowMap[k] || k);
}

/**
 * 判断是否为跨域 HTTP(S) 外链。
 * @param {unknown} url
 * @param {string | null | undefined} origin
 * @returns {boolean}
 */
function isExternalHttpUrl(url, origin) {
  if (typeof url !== 'string' || !/^https?:\/\//i.test(url)) return false;
  if (!origin || origin === 'null') return true;
  try {
    return new URL(url).origin !== origin;
  } catch {
    return !url.startsWith(origin);
  }
}

/**
 * 在指定 window 上安装 Tauri 兼容桥接层，返回幂等 disposer。
 * 重复调用同一 window 且当前实例属于同模块时直接复用并保持幂等；
 * 若存在旧模块实例（如 HMR / resetModules），会先清理旧实例再安装。
 *
 * @param {any} [targetWindow]
 * @param {{ force?: boolean }} [options]
 * @returns {Disposer}
 */
export function installTauriBridge(targetWindow, options = {}) {
  const { force = false } = options;
  if (!force && !isTauriEnv()) return noopDisposer;
  const win = resolveWindow(targetWindow);
  if (!win) return noopDisposer;

  const existing = getActiveBridgeState(win);
  if (existing) {
    if (existing.owner === MODULE_OWNER) {
      return existing.dispose;
    }
    existing.dispose();
  }

  const scope = createDisposableScope();
  const adapter = createPlatformAdapter(win);

  const state = {
    owner: MODULE_OWNER,
    disposed: false,
    reportFatal: () => {},
    dispose: noopDisposer,
  };

  const dispatchLocal = channel => {
    if (state.disposed) return;
    dispatchLocalIpc(channel, win);
  };

  // ---- 启动期错误捕获：release 为 windows_subsystem 无控制台，
  // 把首个未捕获错误渲染到 #app（白屏 → 可见报错）并透传 Rust 落盘 error.log ----
  const showFatal = msg => {
    try {
      const doc =
        win.document ?? (typeof document !== 'undefined' ? document : null);
      const el = doc?.getElementById?.('app');
      if (el && !el.childElementCount) {
        const pre = doc.createElement('pre');
        pre.style.cssText =
          'margin:0;padding:24px;min-height:100vh;box-sizing:border-box;' +
          'font:13px/1.6 Consolas,monospace;color:#ffd0d0;background:#1e1e1e;' +
          'white-space:pre-wrap;word-break:break-word';
        pre.textContent =
          '应用启动失败：\n\n' +
          String(msg).slice(0, 2000) +
          '\n\n（详情见 %APPDATA%/com.qier222.yesplaymusic-t/error.log）';
        el.appendChild(pre);
      }
    } catch (_) {
      /* #app 可能尚未就绪，静默忽略 */
    }
  };
  const reportFatal = msg => {
    if (state.disposed) return;
    showFatal(msg);
    try {
      const result = getTauriApi(win)?.core?.invoke?.('log_error', {
        message: String(msg),
      });
      if (result && typeof result.catch === 'function') {
        result.catch(() => {});
      }
    } catch (_) {
      /* Tauri 未就绪时静默忽略，至少保证 UI 报错可见 */
    }
  };
  state.reportFatal = reportFatal;
  scope.add(
    addEventListenerDisposable(win, 'error', e => {
      const detail = e?.error
        ? e.error.stack || e.error.message
        : e?.message || String(e);
      reportFatal(detail);
    })
  );
  scope.add(
    addEventListenerDisposable(win, 'unhandledrejection', e => {
      const reason = e?.reason;
      const detail =
        reason && (reason.stack || reason.message)
          ? reason.stack || reason.message
          : String(reason);
      reportFatal(detail);
    })
  );

  // 外部链接交给系统浏览器打开（对照 Electron new-window → shell.openExternal）
  const originalOpen =
    typeof win.open === 'function' ? win.open.bind(win) : null;
  const bridgedOpen = (url, ...rest) => {
    if (isExternalHttpUrl(url, win.location?.origin)) {
      adapter.ipc.send('openExternal', url);
      return null;
    }
    return originalOpen ? originalOpen(url, ...rest) : null;
  };
  scope.add(assignPropertyDisposable(win, 'open', bridgedOpen));

  // ---- 应用内快捷键（对照 src/electron/menu.js 的 accelerator）----
  let cachedSettingsRaw = null;
  let cachedShortcuts = defaultShortcuts;
  const getShortcuts = () => {
    const storeShortcuts =
      win.__YPM_STORE__?.state?.settings?.shortcuts ||
      win.yesplaymusic?.store?.state?.settings?.shortcuts;
    if (Array.isArray(storeShortcuts) && storeShortcuts.length) {
      return storeShortcuts;
    }
    try {
      const storage =
        win.localStorage ??
        (typeof localStorage !== 'undefined' ? localStorage : null);
      const raw = storage?.getItem?.('settings') ?? null;
      if (raw === cachedSettingsRaw) return cachedShortcuts;
      cachedSettingsRaw = raw;
      const settings = JSON.parse(raw) || {};
      cachedShortcuts =
        Array.isArray(settings.shortcuts) && settings.shortcuts.length
          ? settings.shortcuts
          : defaultShortcuts;
      return cachedShortcuts;
    } catch (_) {
      return defaultShortcuts;
    }
  };

  scope.add(
    addEventListenerDisposable(win, 'keydown', e => {
      // 固定快捷键（menu.js 中硬编码的 accelerator）
      if (matchAccelerator(e, 'CmdOrCtrl+F')) {
        e.preventDefault();
        dispatchLocal('search');
        return;
      }
      if (matchAccelerator(e, 'Alt+R')) {
        e.preventDefault();
        dispatchLocal('repeat');
        return;
      }
      if (matchAccelerator(e, 'Alt+S')) {
        e.preventDefault();
        dispatchLocal('shuffle');
        return;
      }

      // 可配置快捷键（settings.shortcuts 的 shortcut 字段，对应 Controls 菜单）
      for (const s of getShortcuts()) {
        if (s.id === 'minimize') continue; // Electron 应用内未注册该项
        if (matchAccelerator(e, s.shortcut)) {
          e.preventDefault();
          dispatchLocal(s.id);
          return;
        }
      }
    })
  );

  const dispose = createIdempotentDisposer(() => {
    state.disposed = true;
    if (win[BRIDGE_STATE_KEY] === state) {
      delete win[BRIDGE_STATE_KEY];
    }
    scope.dispose();
  });
  state.dispose = dispose;
  setActiveBridgeState(win, state);

  return dispose;
}

/**
 * 幂等卸载指定 window 上当前活跃的 Tauri 桥接层。
 * @param {any} [targetWindow]
 * @returns {void}
 */
export function disposeTauriBridge(targetWindow) {
  const win = resolveWindow(targetWindow);
  const existing = getActiveBridgeState(win);
  if (existing) existing.dispose();
}

/**
 * 判断指定 window 上是否已安装活跃的 Tauri 桥接层。
 * @param {any} [targetWindow]
 * @returns {boolean}
 */
export function isTauriBridgeInstalled(targetWindow) {
  return Boolean(getActiveBridgeState(resolveWindow(targetWindow)));
}

export function reportStartupFailure(error) {
  const bridge = getActiveBridgeState(resolveWindow());
  if (bridge) bridge.reportFatal(error?.stack || String(error));
  else console.error('[启动失败]', error);
}

if (isTauriEnv() && typeof window !== 'undefined') {
  installTauriBridge(window);
}
