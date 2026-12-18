import store from '@/store';
import { authGetSession } from '@/api/lastfm';
import {
  createDisposableScope,
  createIdempotentDisposer,
  getPlatformAdapter,
  noopDisposer,
} from '@/utils/platformAdapter';

/** @type {import('@/utils/platformAdapter').Disposer | null} */
let activeDisposer = null;

/**
 * 临时设置 DOM 元素属性并返回幂等恢复 disposer。
 * @param {Element} element
 * @param {string} name
 * @param {string} value
 */
function setBodyAttribute(element, name, value) {
  const hadAttr =
    typeof element.hasAttribute === 'function'
      ? element.hasAttribute(name)
      : element.getAttribute?.(name) !== null;
  const previous = element.getAttribute?.(name) ?? null;
  element.setAttribute(name, value);
  return createIdempotentDisposer(() => {
    if (
      typeof element.getAttribute === 'function' &&
      element.getAttribute(name) !== value
    ) {
      return;
    }
    if (hadAttr && previous !== null) {
      element.setAttribute(name, previous);
    } else if (typeof element.removeAttribute === 'function') {
      element.removeAttribute(name);
    }
  });
}

/**
 * 幂等释放当前已注册的全局 IPC 监听绑定。
 * @returns {void}
 */
export function disposeIpcRenderer() {
  const current = activeDisposer;
  if (current) current();
}

/**
 * 为根 Vue 实例注册 Electron/Tauri 主进程 IPC 监听并返回幂等 disposer。
 * 重复调用时会先释放前一次绑定，避免重复挂载导致监听器堆积。
 *
 * @param {any} vueInstance
 * @param {{ adapter?: import('@/utils/platformAdapter').PlatformAdapter }} [options]
 * @returns {import('@/utils/platformAdapter').Disposer}
 */
export function ipcRenderer(vueInstance, options = {}) {
  disposeIpcRenderer();

  const adapter = options.adapter || getPlatformAdapter();
  const capabilities = adapter.getCapabilities();
  if (!capabilities.hasIpc) return noopDisposer;

  const self = vueInstance;
  const ipc = adapter.ipc;
  const scope = createDisposableScope();

  // 添加专有的类名属性，释放时恢复原状
  const body = typeof document !== 'undefined' ? document.body : null;
  if (body && typeof body.setAttribute === 'function') {
    scope.add(setBodyAttribute(body, 'data-electron', 'yes'));
    scope.add(setBodyAttribute(body, 'data-electron-os', capabilities.os));
  }

  // listens to the main process 'changeRouteTo' event and changes the route from
  // inside this Vue instance, according to what path the main process requires.
  // responds to Menu click() events at the main process and changes the route accordingly.
  scope.add(
    ipc.on('changeRouteTo', (_event, path) => {
      self?.$router?.push?.(path);
      if (store.state.showLyrics) {
        store.commit('toggleLyrics');
      }
    })
  );

  // 任务栏缩略图悬停/激活：主进程 show 窗口后通知打开播放/歌词页
  scope.add(
    ipc.on('openLyrics', () => {
      store.commit('setShowLyrics', true);
    })
  );

  scope.add(
    ipc.on('search', () => {
      if (self?.$refs?.navbar?.$refs?.searchInput) {
        self.$refs.navbar.$refs.searchInput.focus();
        self.$refs.navbar.inputFocus = true;
      }
    })
  );

  scope.add(
    ipc.on('routerGo', (_event, where) => {
      self?.$refs?.navbar?.go?.(where);
    })
  );

  scope.add(
    ipc.on('rememberCloseAppOption', (_event, value) => {
      store.commit('updateSettings', {
        key: 'closeAppOption',
        value,
      });
    })
  );

  // 应用内桌面歌词快捷键分发（全局快捷键由 Rust 直接处理）
  scope.add(
    ipc.on('toggleOsdLyrics', () => {
      ipc.send('osdToggle');
    })
  );

  scope.add(
    ipc.on('toggleOsdLock', () => {
      ipc
        .invoke('osdGetConfig')
        .then(cfg => {
          if (scope.disposed) return;
          ipc.send('osdLock', !(cfg && cfg.locked));
        })
        .catch(() => {});
    })
  );

  // Tauri 本地 127.0.0.1:27232/lastfm/callback 回调 token 自动完成授权
  scope.add(
    ipc.on('lastfm-callback', (_event, token) => {
      if (!token) return;
      Promise.resolve(authGetSession(token))
        .then(res => {
          if (scope.disposed) return;
          const session = res?.data?.session;
          if (session && session.key) {
            localStorage.setItem('lastfm', JSON.stringify(session));
            store.commit('updateLastfm', session);
            store.dispatch('showToast', `Last.fm 已连接：${session.name}`);
          } else {
            store.dispatch('showToast', 'Last.fm 授权失败，请重试');
          }
        })
        .catch(() => {
          if (scope.disposed) return;
          store.dispatch('showToast', 'Last.fm 授权请求失败');
        });
    })
  );

  const dispose = createIdempotentDisposer(() => {
    if (activeDisposer === dispose) {
      activeDisposer = null;
    }
    scope.dispose();
  });
  activeDisposer = dispose;
  return dispose;
}
