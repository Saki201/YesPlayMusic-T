import { reactive } from 'vue';

export function isAndroidEnv() {
  if (process.env.IS_ANDROID === true) return true;
  if (typeof window === 'undefined') return false;
  if (window.__YPM_ANDROID__) return true;
  return /Android/i.test(navigator.userAgent || '');
}

export const mobileState = reactive({
  isAndroid: isAndroidEnv(),
  isMobile: false,
  searchOpen: false,
  safeTop: 0,
  safeBottom: 0,
  closeTopOverlay: null,
  header: {
    immersive: false,
    scrolled: false,
    title: '',
    lightOnHero: false,
  },
});

export function setMobileHeader(patch = {}) {
  Object.assign(mobileState.header, patch);
  if (typeof document !== 'undefined' && document.documentElement) {
    document.documentElement.setAttribute(
      'data-immersive',
      mobileState.header.immersive ? 'true' : 'false'
    );
  }
}

let bridgeInitialized = false;
let mobileStylesLoaded = false;
let duckRestoreVolume = null;
let lastAndroidSync;

function ensureMobileStyles() {
  if (mobileStylesLoaded) return;
  mobileStylesLoaded = true;
  import('@/assets/css/mobile.scss').catch(() => {
    mobileStylesLoaded = false;
  });
}

if (process.env.IS_ANDROID === true) {
  ensureMobileStyles();
}

// 从全屏播放页进入艺人/专辑等详情子页时的返回锚点：
// 逐层返回出子页链后自动回到播放页；手动切底栏 Tab 或再次展开播放页时自动清空
let playerNavArmed = false;
let playerNavSameRoute = false;
let playerNavDepth = 0;
let suppressNextRouterTrack = false;

export function clearPlayerReturnAnchor() {
  playerNavArmed = false;
  playerNavSameRoute = false;
  playerNavDepth = 0;
  suppressNextRouterTrack = false;
}

export function openSubPageFromPlayer(router, store, targetPath) {
  if (!router || !targetPath) return;
  const currentPath = router.currentRoute?.value?.fullPath || '';
  if (store?.state?.showLyrics) {
    store.commit('toggleLyrics');
  }
  if (currentPath === targetPath) {
    playerNavArmed = true;
    playerNavSameRoute = true;
    playerNavDepth = 0;
    suppressNextRouterTrack = false;
    return;
  }
  playerNavArmed = true;
  playerNavSameRoute = false;
  playerNavDepth = 1;
  suppressNextRouterTrack = true;
  router.push(targetPath);
}

export function goBackMobile(store, router) {
  if (!router) return false;
  if (playerNavArmed) {
    if (playerNavSameRoute && playerNavDepth === 0) {
      clearPlayerReturnAnchor();
      if (store && !store.state.showLyrics) {
        store.commit('toggleLyrics');
      }
      return true;
    }
    if (playerNavDepth <= 1) {
      clearPlayerReturnAnchor();
      suppressNextRouterTrack = true;
      if (window.history.length > 1) {
        router.back();
      } else {
        router.push('/');
      }
      if (store && !store.state.showLyrics) {
        store.commit('toggleLyrics');
      }
      return true;
    }
    playerNavDepth -= 1;
    suppressNextRouterTrack = true;
    if (window.history.length > 1) {
      router.back();
    } else {
      router.push('/');
    }
    return true;
  }
  if (window.history.length > 1) {
    router.back();
  } else {
    router.push('/');
  }
  return true;
}

export function applySafeInsets(topDp, bottomDp) {
  if (typeof document === 'undefined') return;
  const top = Math.max(0, Math.min(96, Math.round(Number(topDp) || 0)));
  const bottom = Math.max(0, Math.min(96, Math.round(Number(bottomDp) || 0)));
  mobileState.safeTop = top;
  mobileState.safeBottom = bottom;
  const root = document.documentElement;
  if (!root) return;
  if (top > 0) {
    root.style.setProperty('--safe-top', `${top}px`);
  }
  if (bottom > 0) {
    root.style.setProperty('--safe-bottom', `${bottom}px`);
  }
}

function hydrateAndroidSafeInsets() {
  try {
    const raw = window.__YPM_ANDROID__?.getSafeInsets?.();
    if (!raw) return;
    const parsed = JSON.parse(raw);
    if (parsed && typeof parsed === 'object') {
      applySafeInsets(parsed.top, parsed.bottom);
    }
  } catch (_) {
    /* ignore */
  }
}

export function triggerHaptic(kind = 'light') {
  try {
    if (window.__YPM_ANDROID__?.haptic) {
      window.__YPM_ANDROID__.haptic(kind);
    }
  } catch (_) {
    /* ignore */
  }
}

export function openMobileSearch() {
  mobileState.searchOpen = true;
}

export function closeMobileSearch() {
  mobileState.searchOpen = false;
}

function updateViewportMode() {
  if (typeof window === 'undefined') return;
  // 窗口最小化时视口会暂时变为 0×0，跳过避免无意义的模式判定与根节点属性重算
  if (
    bridgeInitialized &&
    (window.innerWidth <= 0 || window.innerHeight <= 0)
  ) {
    return;
  }
  const android = isAndroidEnv();
  const isDesktopTauri = process.env.IS_TAURI === true && !android;
  const narrow = window.innerWidth <= 767;
  const isMobile = android || (!isDesktopTauri && narrow);
  if (mobileState.isAndroid !== android) mobileState.isAndroid = android;
  if (mobileState.isMobile !== isMobile) mobileState.isMobile = isMobile;
  if (isMobile) {
    ensureMobileStyles();
  }
  const root = document.documentElement;
  if (root) {
    const nextMobile = isMobile ? 'true' : 'false';
    const nextAndroid = android ? 'true' : 'false';
    if (root.getAttribute('data-mobile') !== nextMobile) {
      root.setAttribute('data-mobile', nextMobile);
    }
    if (root.getAttribute('data-android') !== nextAndroid) {
      root.setAttribute('data-android', nextAndroid);
    }
  }
  if (android) {
    hydrateAndroidSafeInsets();
  }
}

function resolveAndroidCoverUrl(track) {
  const raw =
    track?.al?.picUrl || track?.album?.picUrl || track?.al?.pic_str || '';
  if (!raw) return '';
  const str = String(raw);
  if (str.startsWith('/')) {
    return `${window.location.origin}${str}`;
  }
  const base = str.split('?')[0].replace(/^http:/, 'https:');
  return `${base}?param=512y512`;
}

export function syncAndroidStatusBar(isDark) {
  try {
    window.__YPM_ANDROID__?.setStatusBarStyle?.(Boolean(isDark));
  } catch (_) {
    /* ignore */
  }
}

export function requestAndroidAudioPermission() {
  try {
    window.__YPM_ANDROID__?.requestAudioPermission?.();
  } catch (_) {
    /* ignore */
  }
}

export function syncAndroidPlayback(
  track,
  progressSec,
  playing,
  forceSync = false
) {
  const bridge = typeof window !== 'undefined' ? window.__YPM_ANDROID__ : null;
  if (!bridge?.updatePlayback || !track?.name) return false;

  const isPlaying = playing === true;
  const now = performance.now();
  const posMs = Math.max(0, Math.round((Number(progressSec) || 0) * 1000));
  const durMs = Math.max(
    0,
    Math.round(Number(track.dt || track.duration || 0))
  );
  const coverUrl = resolveAndroidCoverUrl(track);
  const title = String(track.name || 'YesPlayMusic-T');
  const artist = (track.ar || track.artists || [])
    .map(a => a?.name)
    .filter(Boolean)
    .join(' / ');
  const album = String(track.al?.name || track.album?.name || '');
  const key = JSON.stringify([track.id, title, artist, album, coverUrl, durMs]);
  if (
    !forceSync &&
    lastAndroidSync?.key === key &&
    lastAndroidSync.isPlaying === isPlaying
  ) {
    const elapsed = now - lastAndroidSync.time;
    const interpolated = lastAndroidSync.position + (isPlaying ? elapsed : 0);
    const expected = durMs ? Math.min(durMs, interpolated) : interpolated;
    if (elapsed < 15000 && Math.abs(posMs - expected) <= 1500) return true;
  }

  try {
    const args = [title, artist, album, coverUrl, isPlaying, posMs, durMs];
    if (forceSync) {
      try {
        // Android WebView 的桥接函数 length 不代表原生重载的参数个数。
        bridge.updatePlayback(...args, true);
      } catch (_) {
        bridge.updatePlayback(...args);
      }
    } else {
      bridge.updatePlayback(...args);
    }
    lastAndroidSync = { key, isPlaying, time: now, position: posMs };
    return true;
  } catch (_) {
    return false;
  }
}

export function initMobileBridge(store, router) {
  if (typeof window === 'undefined') return;
  window.__YPM_APPLY_INSETS__ = (topDp, bottomDp) => {
    applySafeInsets(topDp, bottomDp);
  };
  updateViewportMode();
  if (bridgeInitialized) return;
  bridgeInitialized = true;

  window.addEventListener('resize', updateViewportMode, { passive: true });
  window.addEventListener('orientationchange', updateViewportMode, {
    passive: true,
  });

  if (router?.afterEach) {
    router.afterEach(to => {
      if (!playerNavArmed) return;
      if (suppressNextRouterTrack) {
        suppressNextRouterTrack = false;
        return;
      }
      if (['home', 'explore', 'library'].includes(to?.name)) {
        clearPlayerReturnAnchor();
        return;
      }
      playerNavDepth += 1;
    });
  }

  // 接收 Android MediaSession / 通知栏按钮 / 蓝牙耳机 / AudioFocus / 拔耳机指令
  window.__YPM_ANDROID_CMD__ = (cmd, arg) => {
    const player = store?.state?.player;
    if (!player) return;
    switch (cmd) {
      case 'play':
        if (!player.playing) player.play();
        break;
      case 'pause':
        if (player.playing) player.pause();
        break;
      case 'toggle':
        player.playOrPause();
        break;
      case 'next':
        if (player.isPersonalFM) player.playNextFMTrack();
        else player.playNextTrack();
        break;
      case 'prev':
        player.playPrevTrack();
        break;
      case 'seek': {
        const sec = Number(arg);
        if (Number.isFinite(sec) && sec >= 0) {
          player.seek(sec);
        }
        break;
      }
      case 'duck':
        if (duckRestoreVolume === null) {
          duckRestoreVolume = player.volume;
          player.volume = Math.max(
            0.08,
            Number((player.volume * 0.28).toFixed(2))
          );
        }
        break;
      case 'unduck':
        if (duckRestoreVolume !== null) {
          player.volume = duckRestoreVolume;
          duckRestoreVolume = null;
        }
        break;
      default:
        break;
    }
  };

  // Android 返回手势/物理返回键：按视觉层级关闭搜索/弹窗/队列/全屏播放页 -> 返回上一页 -> 首页退后台保活
  window.__YPM_ANDROID_BACK__ = () => {
    if (typeof mobileState.closeTopOverlay === 'function') {
      if (mobileState.closeTopOverlay() === true) return true;
    }
    if (mobileState.searchOpen) {
      mobileState.searchOpen = false;
      return true;
    }
    const modals = store?.state?.modals;
    if (modals?.addTrackToPlaylistModal?.show) {
      store.commit('updateModal', {
        modalName: 'addTrackToPlaylistModal',
        key: 'show',
        value: false,
      });
      return true;
    }
    if (modals?.newPlaylistModal?.show) {
      store.commit('updateModal', {
        modalName: 'newPlaylistModal',
        key: 'show',
        value: false,
      });
      return true;
    }
    if (store?.state?.batchDownloadModal?.show) {
      store.commit('closeBatchDownloadModal');
      return true;
    }
    if (store?.state?.showDownloadDrawer) {
      store.commit('setShowDownloadDrawer', false);
      return true;
    }
    if (store?.state?.showQueueDrawer) {
      store.commit('setShowQueueDrawer', false);
      return true;
    }
    if (store?.state?.showLyrics) {
      store.commit('toggleLyrics');
      return true;
    }
    if (playerNavArmed) {
      return goBackMobile(store, router);
    }
    const routeName = router?.currentRoute?.value?.name;
    if (routeName && !['home', 'explore', 'library'].includes(routeName)) {
      return goBackMobile(store, router);
    }
    if (routeName && routeName !== 'home') {
      router.push('/');
      return true;
    }
    return false;
  };
}
