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
let fsInFlight = false;
let pendingToggle = false;
let pendingExit = false;

async function drainTauriFullscreen(initialChannel) {
  if (!ipcRenderer?.invoke) return;
  fsInFlight = true;
  let channel = initialChannel;
  try {
    while (channel) {
      try {
        const actual = await ipcRenderer.invoke(channel);
        if (typeof actual === 'boolean') {
          fullscreenState.active = actual;
        }
      } catch (err) {
        console.error(`[fullscreen] ${channel} failed:`, err);
        try {
          const synced = await ipcRenderer.invoke('getFullscreen');
          if (typeof synced === 'boolean') {
            fullscreenState.active = synced;
          }
        } catch (_) {
          /* ignore */
        }
      }

      if (pendingExit) {
        pendingExit = false;
        pendingToggle = false;
        channel = fullscreenState.active ? 'exitFullscreen' : null;
      } else if (pendingToggle) {
        pendingToggle = false;
        channel = 'toggleFullscreen';
      } else {
        channel = null;
      }
    }
  } finally {
    fsInFlight = false;
    pendingToggle = false;
    pendingExit = false;
  }
}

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
      // 在途切换期间忽略中途异步广播，防止旧事件回写把前端状态反转
      if (fsInFlight) return;
      fullscreenState.active = Boolean(value);
    });
    ipcRenderer
      .invoke?.('getFullscreen')
      .then(actual => {
        if (!fsInFlight && typeof actual === 'boolean') {
          fullscreenState.active = actual;
        }
      })
      .catch(() => {});
  }

  document.addEventListener('keydown', e => {
    if (e.repeat) return;
    if (e.key === 'F11') {
      e.preventDefault();
      toggleFullscreen();
    } else if (
      e.key === 'Escape' &&
      process.env.IS_TAURI &&
      (fullscreenState.active || fsInFlight)
    ) {
      e.preventDefault();
      exitFullscreen();
    }
  });
}

export function exitFullscreen() {
  initFullscreenSync();
  if (process.env.IS_TAURI) {
    if (!ipcRenderer?.invoke) {
      fullscreenState.active = false;
      ipcRenderer?.send('exitFullscreen');
      return;
    }
    if (fsInFlight) {
      pendingExit = true;
      pendingToggle = false;
      return;
    }
    if (!fullscreenState.active) return;
    drainTauriFullscreen('exitFullscreen');
    return;
  }

  fullscreenState.active = false;
  if (document.fullscreenElement) {
    document.exitFullscreen?.().catch(() => {});
  }
}

export function toggleFullscreen() {
  initFullscreenSync();

  // Tauri 桌面端走主线程串行权威 toggleFullscreen RPC：
  // 后端直接读取真实 window.is_fullscreen() 取反并返回最终状态，
  // 连续点击期间通过奇偶合并排队顺序执行，杜绝状态反转、漏点与并发竞态。
  if (process.env.IS_TAURI) {
    if (!ipcRenderer?.invoke) {
      const next = !fullscreenState.active;
      fullscreenState.active = next;
      ipcRenderer?.send(next ? 'enterFullscreen' : 'exitFullscreen');
      return;
    }
    if (fsInFlight) {
      pendingExit = false;
      pendingToggle = !pendingToggle;
      return;
    }
    drainTauriFullscreen('toggleFullscreen');
    return;
  }

  const isFs = Boolean(document.fullscreenElement || fullscreenState.active);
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
