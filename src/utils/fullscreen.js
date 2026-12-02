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
let pendingTimer = null;

function clearPendingTimer() {
  if (pendingTimer) {
    clearTimeout(pendingTimer);
    pendingTimer = null;
  }
}

export function initFullscreenSync() {
  if (initialized || typeof document === 'undefined') return;
  initialized = true;

  document.addEventListener('fullscreenchange', () => {
    const domFs = Boolean(document.fullscreenElement);
    const wasActive = fullscreenState.active;
    fullscreenState.active = domFs;
    // 用户按 Esc 退出 DOM 全屏时，同步退出 Tauri 原生窗口全屏，避免卡在无边框全屏态
    if (!domFs && wasActive && process.env.IS_TAURI && ipcRenderer) {
      clearPendingTimer();
      ipcRenderer.send('exitFullscreen');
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
    }
  });
}

export function toggleFullscreen() {
  initFullscreenSync();
  clearPendingTimer();
  const isFs = Boolean(document.fullscreenElement || fullscreenState.active);

  if (process.env.IS_TAURI) {
    if (isFs) {
      fullscreenState.active = false;
      if (document.fullscreenElement) {
        document.exitFullscreen?.().catch(() => {});
        pendingTimer = setTimeout(() => {
          pendingTimer = null;
          ipcRenderer?.send('exitFullscreen');
        }, 80);
      } else {
        ipcRenderer?.send('exitFullscreen');
      }
    } else {
      fullscreenState.active = true;
      ipcRenderer?.send('enterFullscreen');
      pendingTimer = setTimeout(() => {
        pendingTimer = null;
        document.documentElement.requestFullscreen?.().catch(() => {});
      }, 120);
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
