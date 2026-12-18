// 尽早注册宿主错误监听，以便记录应用初始化失败。
import {
  disposeTauriBridge,
  installTauriBridge,
  reportStartupFailure,
} from '@/utils/tauriBridge';
import { createApp } from 'vue';
import App from './App.vue';
import router from './router';
import store, { ensurePlayer } from './store';
import i18n from '@/locale';
import { registerSvgIcons } from '@/assets/icons';
import filters from '@/utils/filters';
import { changeAppearance, dailyTask } from '@/utils/common';
import { disposeIpcRenderer } from '@/utils/ipcRenderer';
import { initMobileBridge } from '@/utils/mobile';
import {
  addEventListenerDisposable,
  createDisposableScope,
  createIdempotentDisposer,
  getPlatformAdapter,
  isTauriEnv,
} from '@/utils/platformAdapter';
import { startOsdLyrics } from '@/playback/client/lyrics';
import { startMediaControls } from '@/playback/client/media';
import { startPlatformProjection } from '@/playback/client/platform';
import { startPlayback } from '@/playback/client/host';
import { extensionManager, startExtensions } from '@/extensions/manager';
import { exportPlaybackBackup } from '@/playback/html/storage';
import { clearDB } from '@/utils/db';
import '@/assets/css/global.scss';
import NProgress from 'nprogress';
import '@/assets/css/nprogress.css';

window.resetApp = async () => {
  stop({ unmount: true, disposeBridge: true });
  const adapter = getPlatformAdapter();
  const caps = adapter.getCapabilities();
  if (caps.isTauri && caps.hasTauriCore) {
    await adapter.invokeTauri('playback_reset');
  }
  await clearDB();
  localStorage.clear();
  indexedDB.deleteDatabase('yesplaymusic');
  document.cookie.split(';').forEach(function (c) {
    document.cookie = c
      .replace(/^ +/, '')
      .replace(/=.*/, '=;expires=' + new Date().toUTCString() + ';path=/');
  });
  return '已重置应用，请刷新页面（按Ctrl/Command + R）';
};
console.log(
  '如出现问题，可尝试在本页输入 %cresetApp()%c 然后按回车重置应用。',
  'background: #eaeffd;color:#335eea;padding: 4px 6px;border-radius:3px;',
  'background:unset;color:unset;'
);

NProgress.configure({ showSpinner: false, trickleSpeed: 100 });

// 暴露 store 供桌面端桥接与快捷键层读取
window.__YPM_STORE__ = store;
window.__YPM_EXTENSIONS__ = extensionManager;
window.exportPlaybackBackup = () => exportPlaybackBackup(store.state.player);

async function copyText(text) {
  const str = String(text ?? '');
  if (navigator.clipboard && navigator.clipboard.writeText) {
    await navigator.clipboard.writeText(str);
    return str;
  }
  const textarea = document.createElement('textarea');
  textarea.value = str;
  textarea.style.cssText = 'position:fixed;opacity:0;pointer-events:none;';
  document.body.appendChild(textarea);
  textarea.select();
  try {
    document.execCommand('copy');
  } finally {
    document.body.removeChild(textarea);
  }
  return str;
}

let activeScope;
let mountedApp;

export function stop({ unmount = true, disposeBridge = true } = {}) {
  const scope = activeScope;
  activeScope = null;
  disposeIpcRenderer();
  scope?.dispose();
  if (unmount && mountedApp) {
    const app = mountedApp;
    mountedApp = null;
    app.unmount();
  }
  if (disposeBridge) disposeTauriBridge();
}

function mountApp(scope) {
  // Vue 应用卸载后不能复用，重启时为本轮注册独立的卸载钩子。
  const app = createApp(App);
  registerSvgIcons(app);
  app.config.globalProperties.$filters = filters;
  app.config.globalProperties.$copyText = copyText;
  app.use(store);
  app.use(router);
  app.use(i18n);
  app.onUnmount(() => {
    if (activeScope !== scope) return;
    mountedApp = null;
    stop({ unmount: false });
  });
  mountedApp = app;
  app.mount('#app');
}

export async function start() {
  stop({ unmount: true, disposeBridge: false });
  if (isTauriEnv()) {
    installTauriBridge();
  }

  const scope = createDisposableScope();
  activeScope = scope;
  const stopThisRun = createIdempotentDisposer(() => {
    if (activeScope === scope) stop();
    else scope.dispose();
  });

  try {
    const player = ensurePlayer();
    scope.add(() => player?.dispose?.());

    const colorScheme = window.matchMedia?.('(prefers-color-scheme: dark)');
    const applyAppearance = () => {
      const { appearance, windowBackdrop } = store.state.settings;
      changeAppearance(appearance, windowBackdrop);
    };
    const onSchemeChange = () => {
      if (store.state.settings.appearance === 'auto') applyAppearance();
    };
    applyAppearance();
    if (colorScheme) {
      scope.add(
        addEventListenerDisposable(colorScheme, 'change', onSchemeChange)
      );
    }

    const startup = new AbortController();
    scope.add(() => startup.abort());
    scope.add(await startPlayback(store, startup.signal));
    if (activeScope !== scope) return stopThisRun;

    scope.add(await startExtensions(store));
    if (activeScope !== scope) return stopThisRun;

    scope.add(initMobileBridge(store, router));
    scope.add(startMediaControls(store));
    scope.add(startOsdLyrics(player));
    scope.add(startPlatformProjection(player));

    if (activeScope !== scope) return stopThisRun;
    mountApp(scope);
    if (activeScope !== scope) return stopThisRun;
    dailyTask();
    return stopThisRun;
  } catch (err) {
    if (activeScope !== scope) return stopThisRun;
    stop({ disposeBridge: false });
    throw err;
  }
}
start().catch(reportStartupFailure);
