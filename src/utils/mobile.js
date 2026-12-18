import { reactive } from 'vue';
import {
  addEventListenerDisposable,
  assignPropertyDisposable,
  createDisposableScope,
  createIdempotentDisposer,
  getAndroidBridge,
  isAndroidBuildEnv,
  isAndroidEnv,
  isDesktopTauriEnv,
  noopDisposer,
} from '@/utils/platformAdapter';

export { isAndroidEnv };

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

const MOBILE_BRIDGE_KEY = Symbol.for('ypm.mobileBridge.active');
const MODULE_OWNER = Symbol('ypm.mobileBridge.owner');

let bridgeInitialized = false;
let mobileStylesLoaded = false;
let lastAndroidSync;
let activeBridge = null;

function ensureMobileStyles() {
  if (
    process.env.IS_ANDROID === true ||
    isAndroidBuildEnv() ||
    mobileStylesLoaded
  ) {
    return;
  }
  mobileStylesLoaded = true;
  import('@/assets/css/mobile.scss').catch(() => {
    mobileStylesLoaded = false;
  });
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
    const raw = getAndroidBridge()?.getSafeInsets?.();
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
    const bridge = getAndroidBridge();
    if (bridge?.haptic) {
      bridge.haptic(kind);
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
  const isDesktopTauri = isDesktopTauriEnv();
  const narrow = window.innerWidth <= 767;
  const isMobile = android || (!isDesktopTauri && narrow);
  if (mobileState.isAndroid !== android) mobileState.isAndroid = android;
  if (mobileState.isMobile !== isMobile) mobileState.isMobile = isMobile;
  if (isMobile) {
    ensureMobileStyles();
  }
  const root =
    typeof document !== 'undefined' ? document.documentElement : null;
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
    return `${window.location?.origin ?? ''}${str}`;
  }
  const base = str.split('?')[0].replace(/^http:/, 'https:');
  return `${base}?param=512y512`;
}

export function syncAndroidStatusBar(isDark) {
  try {
    getAndroidBridge()?.setStatusBarStyle?.(Boolean(isDark));
  } catch (_) {
    /* ignore */
  }
}

export function requestAndroidAudioPermission() {
  try {
    getAndroidBridge()?.requestAudioPermission?.();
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
  const bridge = getAndroidBridge();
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

/**
 * 幂等卸载当前已注册的移动端视口与 Android 返回桥接。
 * @returns {void}
 */
export function disposeMobileBridge() {
  if (activeBridge) {
    activeBridge.dispose();
  } else if (typeof window !== 'undefined') {
    const existing = window[MOBILE_BRIDGE_KEY];
    if (
      existing &&
      !existing.disposed &&
      typeof existing.dispose === 'function'
    ) {
      existing.dispose();
    }
  }
}

/**
 * 初始化移动端视口同步、返回锚点与 Android 宿主回调，返回幂等 disposer。
 * 相同 (window, store, router) 重复调用时仅刷新视口并复用既有 disposer；
 * 参数变化或跨模块重载时会先清理旧绑定，避免监听泄漏与闭包陈旧。
 *
 * @param {any} store
 * @param {any} router
 * @returns {import('@/utils/platformAdapter').Disposer}
 */
export function initMobileBridge(store, router) {
  if (typeof window === 'undefined') return noopDisposer;
  const win = window;

  const existing = win[MOBILE_BRIDGE_KEY];
  if (existing && !existing.disposed) {
    if (
      existing.owner === MODULE_OWNER &&
      existing.win === win &&
      existing.store === store &&
      existing.router === router
    ) {
      updateViewportMode();
      return existing.dispose;
    }
    if (typeof existing.dispose === 'function') {
      existing.dispose();
    }
  }
  if (activeBridge && !activeBridge.disposed) {
    activeBridge.dispose();
  }

  const scope = createDisposableScope();
  const applyInsetsHandler = (topDp, bottomDp) => {
    if (scope.disposed) return;
    applySafeInsets(topDp, bottomDp);
  };
  scope.add(
    assignPropertyDisposable(win, '__YPM_APPLY_INSETS__', applyInsetsHandler)
  );
  updateViewportMode();
  bridgeInitialized = true;
  scope.add(() => {
    bridgeInitialized = false;
    lastAndroidSync = undefined;
    clearPlayerReturnAnchor();
  });

  scope.add(
    addEventListenerDisposable(win, 'resize', updateViewportMode, {
      passive: true,
    })
  );
  scope.add(
    addEventListenerDisposable(win, 'orientationchange', updateViewportMode, {
      passive: true,
    })
  );

  if (typeof router?.afterEach === 'function') {
    const removeAfterEach = router.afterEach(to => {
      if (scope.disposed || !playerNavArmed) return;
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
    scope.add(removeAfterEach);
  }

  // Android 返回手势/物理返回键：按视觉层级关闭搜索/弹窗/队列/全屏播放页 -> 返回上一页 -> 首页退后台保活
  const androidBackHandler = () => {
    if (scope.disposed) return false;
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
  scope.add(
    assignPropertyDisposable(win, '__YPM_ANDROID_BACK__', androidBackHandler)
  );

  const record = {
    owner: MODULE_OWNER,
    win,
    store,
    router,
    disposed: false,
    dispose: noopDisposer,
  };
  const dispose = createIdempotentDisposer(() => {
    record.disposed = true;
    if (activeBridge === record) activeBridge = null;
    if (win[MOBILE_BRIDGE_KEY] === record) delete win[MOBILE_BRIDGE_KEY];
    scope.dispose();
  });
  record.dispose = dispose;
  activeBridge = record;
  Object.defineProperty(win, MOBILE_BRIDGE_KEY, {
    value: record,
    configurable: true,
    writable: true,
    enumerable: false,
  });

  return dispose;
}
