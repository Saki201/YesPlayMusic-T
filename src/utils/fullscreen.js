import { reactive } from 'vue';

const electron =
  process.env.IS_ELECTRON === true ? window.require('electron') : null;
const ipcRenderer =
  process.env.IS_ELECTRON === true ? electron.ipcRenderer : null;

export const fullscreenState = reactive({
  active:
    typeof document !== 'undefined' && Boolean(document.fullscreenElement),
});

let initialized = false;

export function initFullscreenSync() {
  if (initialized || typeof document === 'undefined') return;
  initialized = true;

  document.addEventListener('fullscreenchange', () => {
    if (!process.env.IS_TAURI) {
      fullscreenState.active = Boolean(document.fullscreenElement);
    }
  });

  if (process.env.IS_TAURI && ipcRenderer) {
    ipcRenderer.on('isFullscreen', (_, value) => {
      fullscreenState.active = Boolean(value);
    });
  }

  document.addEventListener('keydown', e => {
    if (e.key === 'F11') {
      e.preventDefault();
      toggleFullscreen();
    } else if (
      e.key === 'Escape' &&
      process.env.IS_TAURI &&
      fullscreenState.active
    ) {
      e.preventDefault();
      toggleFullscreen();
    }
  });
}

export function toggleFullscreen() {
  initFullscreenSync();
  const isFs = Boolean(
    process.env.IS_TAURI
      ? fullscreenState.active
      : document.fullscreenElement || fullscreenState.active
  );

  // Tauri 桌面端直接使用单次原生窗口全屏，不再叠加延迟 120ms 的 DOM requestFullscreen()，
  // 彻底消除二次整窗重排、WebView2 交换链重建与退出卡顿。
  if (process.env.IS_TAURI) {
    if (isFs) {
      fullscreenState.active = false;
      ipcRenderer?.send('exitFullscreen');
    } else {
      fullscreenState.active = true;
      ipcRenderer?.send('enterFullscreen');
    }
    return;
  }

  if (isFs) {
    fullscreenState.active = false;
    if (document.fullscreenElement) {
      document.exitFullscreen?.().catch(() => {});
    }
  } else {
    const req = document.documentElement.requestFullscreen?.();
    if (req && typeof req.then === 'function') {
      req
        .then(() => {
          fullscreenState.active = true;
        })
        .catch(() => {
          fullscreenState.active = Boolean(document.fullscreenElement);
        });
    }
  }
}
