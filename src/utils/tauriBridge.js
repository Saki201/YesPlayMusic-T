/**
 * Tauri 桥接层（仅 Windows 桌面版）
 *
 * 在 Tauri 环境下模拟 Electron 渲染进程的 `window.require('electron')` 接口，
 * 将散落在前端的 ipcRenderer 调用全部转发到 Tauri IPC，
 * 使现有 Electron 耦合代码（Player.js / settings.vue / Win32Titlebar.vue 等）零改动运行。
 *
 * 同时承担 Electron 应用菜单 accelerator 的职责（menu.js 在 Tauri 下不存在），
 * 通过 keydown 监听实现应用内快捷键。
 *
 * 必须作为 main.js 的第一个 import（早于 store / App.vue 等模块级
 * window.require 调用执行）。
 */

import { toRaw } from 'vue';
import defaultShortcuts from '@/utils/shortcuts';
import { isAndroidEnv, mobileState, syncAndroidPlayback } from '@/utils/mobile';

if (process.env.IS_TAURI) {
  const tauri = () => window.__TAURI__;

  // channel -> [callback]，应用内快捷键直接走本地分发
  const localListeners = {};

  const dispatchLocal = channel => {
    (localListeners[channel] || []).forEach(cb => cb({}));
  };

  const ipcRenderer = {
    /** 渲染进程 → 主进程，单向消息（对应 Electron ipcRenderer.send） */
    send(channel, ...args) {
      tauri()
        ?.core.invoke('ipc_send', { channel, args })
        .catch(err => console.error(`[tauriBridge] send(${channel})`, err));
    },

    /** 渲染进程 → 主进程，带返回值（对应 Electron ipcRenderer.invoke） */
    invoke(channel, ...args) {
      if (channel === 'unblock-music') {
        return tauri().core.invoke('unblock_music', {
          sourceListString: args[0] ?? null,
          ncmTrack: args[1],
          context: args[2] ?? {},
        });
      }
      if (channel === 'pick_local_music_dir' || channel === 'get_local_music') {
        return tauri().core.invoke(channel);
      }
      if (channel === 'scan_local_music') {
        return tauri().core.invoke('scan_local_music', {
          dirs: args[0] || [],
        });
      }
      if (channel.startsWith('lx_') || channel.startsWith('download_')) {
        return tauri().core.invoke(channel, args[0] || {});
      }
      return tauri().core.invoke('ipc_send', { channel, args });
    },

    /** 主进程 → 渲染进程事件监听（对应 Electron ipcRenderer.on）
     *  约定：Rust 侧统一以 JSON 数组作为 payload，这里展开为多参数回调；返回 unlisten 防止泄漏 */
    on(channel, callback) {
      const list = (localListeners[channel] = localListeners[channel] || []);
      list.push(callback);
      let disposed = false;
      let tauriUnlisten = null;
      const promise = tauri()?.event.listen(channel, event => {
        if (disposed) return;
        const args = Array.isArray(event.payload)
          ? event.payload
          : event.payload === null || event.payload === undefined
            ? []
            : [event.payload];
        callback({}, ...args);
      });
      if (promise && typeof promise.then === 'function') {
        promise
          .then(fn => {
            if (disposed) {
              try {
                fn();
              } catch (_) {
                /* ignore */
              }
            } else {
              tauriUnlisten = fn;
            }
          })
          .catch(() => {});
      }
      return () => {
        disposed = true;
        const idx = list.indexOf(callback);
        if (idx >= 0) list.splice(idx, 1);
        if (typeof tauriUnlisten === 'function') {
          try {
            tauriUnlisten();
          } catch (_) {
            /* ignore */
          }
          tauriUnlisten = null;
        }
      };
    },
  };

  window.require = mod => {
    if (mod === 'electron') return { ipcRenderer };
    if (mod === 'os') {
      return { platform: () => (isAndroidEnv() ? 'android' : 'win32') };
    }
    console.warn(`[tauriBridge] window.require('${mod}') 未实现，返回空对象`);
    return {};
  };

  // ---- 启动期错误捕获：release 为 windows_subsystem 无控制台，
  // 把首个未捕获错误渲染到 #app（白屏 → 可见报错）并透传 Rust 落盘 error.log ----
  const showFatal = msg => {
    try {
      const el = document.getElementById('app');
      if (el && !el.childElementCount) {
        const pre = document.createElement('pre');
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
    showFatal(msg);
    try {
      tauri()?.core.invoke('log_error', { message: String(msg) });
    } catch (_) {
      /* Tauri 未就绪时静默忽略，至少保证 UI 报错可见 */
    }
  };
  window.addEventListener('error', e => {
    const detail = e.error
      ? e.error.stack || e.error.message
      : e.message || String(e);
    reportFatal(detail);
  });
  window.addEventListener('unhandledrejection', e => {
    const reason = e.reason;
    const detail =
      reason && (reason.stack || reason.message)
        ? reason.stack || reason.message
        : String(reason);
    reportFatal(detail);
  });

  // 外部链接交给系统浏览器打开（对照 Electron new-window → shell.openExternal）
  const originalOpen = window.open.bind(window);
  window.open = (url, ...rest) => {
    if (
      typeof url === 'string' &&
      /^https?:\/\//i.test(url) &&
      !url.startsWith(window.location.origin)
    ) {
      ipcRenderer.send('openExternal', url);
      return null;
    }
    return originalOpen(url, ...rest);
  };

  // ---- 应用内快捷键（对照 src/electron/menu.js 的 accelerator）----

  /** 判断 keydown 事件是否命中 Electron accelerator（如 'CommandOrControl+P'） */
  const matchAccelerator = (e, accel) => {
    if (!accel) return false;
    const parts = accel.split('+');
    const key = parts.pop();
    const mods = parts.map(p => p.toLowerCase());
    const wantCtrl =
      mods.includes('commandorcontrol') ||
      mods.includes('cmdorctrl') ||
      mods.includes('control') ||
      mods.includes('ctrl');
    const wantAlt = mods.includes('alt') || mods.includes('option');
    const wantShift = mods.includes('shift');
    if (
      e.ctrlKey !== wantCtrl ||
      e.altKey !== wantAlt ||
      e.shiftKey !== wantShift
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
  };

  let cachedSettingsRaw = null;
  let cachedShortcuts = defaultShortcuts;
  const getShortcuts = () => {
    const storeShortcuts =
      window.__YPM_STORE__?.state?.settings?.shortcuts ||
      window.yesplaymusic?.store?.state?.settings?.shortcuts;
    if (Array.isArray(storeShortcuts) && storeShortcuts.length) {
      return storeShortcuts;
    }
    try {
      const raw = localStorage.getItem('settings');
      if (raw === cachedSettingsRaw) return cachedShortcuts;
      cachedSettingsRaw = raw;
      const settings = JSON.parse(raw) || {};
      cachedShortcuts =
        Array.isArray(settings.shortcuts) && settings.shortcuts.length
          ? settings.shortcuts
          : defaultShortcuts;
      return cachedShortcuts;
    } catch (e) {
      return defaultShortcuts;
    }
  };

  window.addEventListener('keydown', e => {
    // 固定快捷键（menu.js 中硬编码的 accelerator）
    if (matchAccelerator(e, 'CmdOrCtrl+F')) {
      e.preventDefault();
      return dispatchLocal('search');
    }
    if (matchAccelerator(e, 'Alt+R')) {
      e.preventDefault();
      return dispatchLocal('repeat');
    }
    if (matchAccelerator(e, 'Alt+S')) {
      e.preventDefault();
      return dispatchLocal('shuffle');
    }

    // 可配置快捷键（settings.shortcuts 的 shortcut 字段，对应 Controls 菜单）
    for (const s of getShortcuts()) {
      if (s.id === 'minimize') continue; // Electron 应用内未注册该项
      if (matchAccelerator(e, s.shortcut)) {
        e.preventDefault();
        return dispatchLocal(s.id);
      }
    }
  });

  // 向 Rust 端推送播放状态（精简 TrackSummary 消除整包 4KB JSON 三重编解码；
  // 桌面歌词关闭时自动降频至 1.5s，开启时 500ms 保活逐字插值，暂停且未变时零 IPC）
  let osdWindowOpen = false;
  ipcRenderer.on('osdStateChanged', (_e, payload) => {
    if (typeof payload === 'boolean') {
      osdWindowOpen = payload;
    } else if (payload && typeof payload.open === 'boolean') {
      osdWindowOpen = payload.open;
    }
  });
  let lastPushKey = '';
  let lastPushAt = 0;
  let lastSentTrackKey = '';
  let lastSeenSeekGraceUntil = 0;
  let statePushInFlight = false;
  const getCurrentTrack = player =>
    player?._isPersonalFM ? player._personalFMTrack : player?._currentTrack;
  const buildTrackSummary = track => {
    if (!track || !track.name) return null;
    const rawArtists = Array.isArray(track.ar)
      ? track.ar
      : Array.isArray(track.artists)
        ? track.artists
        : [];
    const ar = rawArtists
      .slice(0, 6)
      .map(a => ({ id: a?.id, name: a?.name || '' }));
    const picUrl = trackCoverUrl(track);
    const alName = track.al?.name || track.album?.name || '';
    const alId = track.al?.id ?? track.album?.id;
    return {
      id: track.id,
      name: track.name,
      dt: track.dt ?? track.duration ?? 0,
      ar,
      al: { id: alId, name: alName, picUrl },
    };
  };
  const getTrackFastKey = track => {
    if (!track) return '';
    const arName = Array.isArray(track.ar)
      ? track.ar[0]?.name || ''
      : Array.isArray(track.artists)
        ? track.artists[0]?.name || ''
        : '';
    return `${track.id ?? ''}|${track.name ?? ''}|${trackCoverUrl(track)}|${track.dt ?? 0}|${arName}`;
  };
  setInterval(async () => {
    const player = window.yesplaymusic?.player;
    if (!player) return;
    try {
      const seek = player._howler ? player.seek(null, false) : player._progress;
      const currentTrack = getCurrentTrack(player);
      const progress = typeof seek === 'number' ? seek : player._progress;
      const playing = player._playing === true;
      const loading = player._loading === true;
      const android = isAndroidEnv();
      if (android && mobileState.isMobile) {
        const seekGraceUntil = player._seekGraceUntil || 0;
        const inSeekGrace = Date.now() < seekGraceUntil;
        const forceSync =
          inSeekGrace &&
          seekGraceUntil !== player._lastAndroidForcedSeekGrace &&
          seekGraceUntil !== lastSeenSeekGraceUntil;
        const synced = syncAndroidPlayback(
          currentTrack,
          inSeekGrace ? player._progress : progress,
          playing,
          forceSync
        );
        if (synced) lastSeenSeekGraceUntil = seekGraceUntil;
      }

      const api = tauri()?.core;
      const track = currentTrack?.name ? toRaw(currentTrack) : null;
      const cover = android ? null : updateTaskbarCoverTarget(track);
      if (statePushInFlight || !api) return;
      const trackKey = getTrackFastKey(track);
      const trackChanged = trackKey !== lastSentTrackKey;
      const pushKey = `${playing ? 1 : 0}|${loading ? 1 : 0}|${Math.round((progress || 0) * 10)}`;
      const statusChanged =
        trackChanged || pushKey.slice(0, 4) !== lastPushKey.slice(0, 4);
      const minIntervalMs = osdWindowOpen ? 450 : 1450;
      const nowMs = Date.now();
      const shouldPush =
        statusChanged ||
        ((playing || pushKey !== lastPushKey) &&
          nowMs - lastPushAt >= minIntervalMs);
      if (shouldPush) {
        const state = { progress, playing, loading };
        if (trackChanged) {
          state.currentTrack = buildTrackSummary(track);
        }
        statePushInFlight = true;
        try {
          await api.invoke('update_player_state', { state });
          lastPushKey = pushKey;
          lastPushAt = nowMs;
          lastSentTrackKey = trackKey;
        } finally {
          statePushInFlight = false;
        }
      }
      if (cover?.url) pushTaskbarCover(cover);
    } catch (e) {
      /* 播放器未就绪时静默忽略 */
    }
  }, 500);

  // ---- 任务栏缩略图封面：前端取图 → base64 → Rust DWM ----
  const trackCoverUrl = track => {
    const pic = [track?.al?.picUrl, track?.album?.picUrl].find(
      url => typeof url === 'string' && url.length > 0
    );
    if (pic) return pic;
    const fallback = track?.al?.pic_str;
    return typeof fallback === 'string' && /^(https?:\/\/|\/)/.test(fallback)
      ? fallback
      : '';
  };
  const normalizeCoverUrl = pic => {
    if (!pic) return '';
    const str = String(pic);
    if (str.startsWith('/')) return str;
    let base = str.split('?')[0];
    if (base.startsWith('http://')) base = 'https://' + base.slice(7);
    return base + '?param=256y256';
  };
  const coverRetryDelays = [2000, 5000, 15000];
  let taskbarCoverTarget;
  let committedCoverUrl = '';
  let inFlightCoverUrl = '';
  let coverImage;
  let coverRetryTimer;
  let coverAttempts = 0;

  const resetCoverRetries = () => {
    clearTimeout(coverRetryTimer);
    coverRetryTimer = undefined;
    coverAttempts = 0;
  };

  const updateTaskbarCoverTarget = track => {
    const url = normalizeCoverUrl(trackCoverUrl(track));
    const trackId = track?.id;
    if (
      taskbarCoverTarget?.trackId === trackId &&
      taskbarCoverTarget?.url === url
    ) {
      return taskbarCoverTarget;
    }
    resetCoverRetries();
    if (coverImage) {
      coverImage.onload = coverImage.onerror = null;
      coverImage.removeAttribute('src');
      coverImage = undefined;
    }
    inFlightCoverUrl = '';
    if (taskbarCoverTarget?.url !== url) committedCoverUrl = '';
    taskbarCoverTarget = { trackId, url };
    return taskbarCoverTarget;
  };

  const isCurrentCover = target => {
    const track = getCurrentTrack(window.yesplaymusic?.player);
    return (
      target === taskbarCoverTarget &&
      track?.id === target.trackId &&
      normalizeCoverUrl(trackCoverUrl(track)) === target.url
    );
  };

  const pushTaskbarCover = target => {
    const { url } = target;
    if (
      !isCurrentCover(target) ||
      url === committedCoverUrl ||
      inFlightCoverUrl ||
      coverRetryTimer !== undefined ||
      coverAttempts > coverRetryDelays.length
    )
      return;

    inFlightCoverUrl = url;
    coverAttempts++;
    const img = new Image();
    coverImage = img;
    img.crossOrigin = 'anonymous';
    const finish = accepted => {
      if (target !== taskbarCoverTarget) return;
      coverImage = undefined;
      inFlightCoverUrl = '';
      if (!isCurrentCover(target)) return;
      if (accepted === true) {
        committedCoverUrl = url;
        return;
      }
      const delay = coverRetryDelays[Math.max(0, coverAttempts - 1)];
      if (delay === undefined) return;
      coverRetryTimer = setTimeout(() => {
        coverRetryTimer = undefined;
        pushTaskbarCover(target);
      }, delay);
    };
    img.onerror = () => finish(false);
    img.onload = async () => {
      if (!isCurrentCover(target)) return finish(false);
      coverImage = undefined;
      try {
        const size = 256;
        const canvas = document.createElement('canvas');
        canvas.width = size;
        canvas.height = size;
        const ctx = canvas.getContext('2d');
        // 居中裁成方图
        const sw = img.naturalWidth || img.width;
        const sh = img.naturalHeight || img.height;
        const side = Math.min(sw, sh);
        const sx = (sw - side) / 2;
        const sy = (sh - side) / 2;
        ctx.drawImage(img, sx, sy, side, side, 0, 0, size, size);
        const b64 = canvas.toDataURL('image/jpeg', 0.85).split(',')[1] || '';
        const accepted = await tauri()?.core.invoke('set_taskbar_cover', {
          url,
          dataBase64: b64,
        });
        finish(accepted);
      } catch (_) {
        finish(false);
      }
    };
    img.src = url;
  };

  window.addEventListener('online', resetCoverRetries);
}
