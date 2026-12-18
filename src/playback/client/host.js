import { watch } from 'vue';
import {
  authRevision,
  buildSessionCookie,
  doLogout,
  isLoggedIn,
} from '@/utils/auth';
import { setPlaybackCacheScope, updateCachePolicy } from '@/utils/db';
import {
  revokeAndroidAuthProfile,
  syncAndroidAuthProfile,
} from '@/playback/native/androidAudioSlot';
import { startPlaybackStorage } from '../html/storage';

let activeToken;

export function resolveOfficialTrack(params) {
  if (!activeToken) return;
  const token = activeToken;
  const revision = authRevision.value;
  return window.__TAURI__.core
    .invoke('playback_resolve', { ...params, token })
    .catch(error => {
      if (
        error === 'AUTH_REQUIRED' &&
        token === activeToken &&
        revision === authRevision.value
      )
        doLogout();
      throw error;
    });
}

function storedScope(data) {
  const id = data.user?.userId;
  if (id && data.loginMode === 'account') return 'account-' + id;
  if (id && data.loginMode === 'username') return 'username-' + id;
  return 'guest';
}

function reportAndroidProfileFailure(operation) {
  if (typeof window !== 'undefined') {
    window.dispatchEvent(
      new CustomEvent('ypm:android-profile-status', {
        detail: { code: 'PROFILE_PERSIST_FAILED', operation },
      })
    );
  }
  console.error(
    operation === 'revoke'
      ? '[播放] Android 账号档案未能安全撤权，原生播放已停用'
      : '[播放] Android 账号档案未能安全保存，原生播放已停用'
  );
}

// 登录态、缓存与存档共享同一档案。切换期间立即撤销旧播放器的写入和媒体任务。
export async function startPlayback(store, signal) {
  const player = store.state.player;
  const legacyScope = storedScope(store.state.data);
  const scope = () => {
    const profile = storedScope(store.state.data);
    return profile.startsWith('account-') && !isLoggedIn() ? 'guest' : profile;
  };
  const core =
    (process.env.IS_TAURI === true || process.env.IS_TAURI === 'true') &&
    window.__TAURI__?.core;
  const stopPolicy = watch(
    [
      () => store.state.settings.cacheLimit,
      () => store.state.settings.automaticallyCacheSongs,
    ],
    updateCachePolicy,
    { immediate: true }
  );
  let stopStorage;
  let closing = null;
  let closingGeneration = null;
  let generation = 0;
  let disposed = false;
  let hostToken = null;
  let refreshInFlight = null;
  let refreshPending = null;

  function clearHostToken(force = false) {
    if (force || (hostToken !== null && activeToken === hostToken)) {
      activeToken = null;
    }
    hostToken = null;
  }

  function requestRefresh(token, profile, current) {
    if (!core || !token || disposed || current !== generation) return;
    refreshPending = { token, profile, current };
    if (refreshInFlight) return refreshInFlight;
    const run = (async () => {
      while (refreshPending && !disposed) {
        const next = refreshPending;
        refreshPending = null;
        if (
          next.current !== generation ||
          next.token !== hostToken ||
          next.token !== activeToken
        )
          continue;
        await refresh(next.token, next.profile, next.current);
      }
    })().finally(() => {
      if (refreshInFlight === run) refreshInFlight = null;
    });
    refreshInFlight = run;
    return run;
  }

  async function refresh(token, profile, current) {
    try {
      const revision = authRevision.value;
      const cookie = buildSessionCookie();
      await core.invoke('playback_refresh', {
        token,
        cookie,
      });
      if (
        !disposed &&
        current === generation &&
        token === hostToken &&
        token === activeToken &&
        scope() === profile &&
        profile?.startsWith('account-') &&
        cookie &&
        revision === authRevision.value
      ) {
        if (!syncAndroidAuthProfile(profile, cookie)) {
          clearHostToken();
          reportAndroidProfileFailure('save');
        }
      }
    } catch (error) {
      if (
        !disposed &&
        current === generation &&
        token === hostToken &&
        token === activeToken
      )
        console.warn('[播放] 同步登录状态失败', error);
    }
  }
  async function open(profile, current = ++generation) {
    if (disposed || current !== generation) return;
    const load = player.loadGeneration;
    const sessionId = player.session?.sessionId;
    const playId = player.playId;
    clearHostToken(true);
    refreshPending = null;
    setPlaybackCacheScope(profile);
    const invoke = async (command, payload) => {
      if (command !== 'playback_open') {
        const drainingClose =
          !disposed &&
          command === 'playback_save' &&
          current === closingGeneration;
        if (disposed || (current !== generation && !drainingClose))
          throw 'STALE_SESSION';
        return core.invoke(command, payload);
      }
      if (closing) await closing;
      if (disposed || current !== generation || scope() !== profile) return;
      const account = profile.startsWith('account-');
      let revision = authRevision.value;
      let cookie = account ? buildSessionCookie() : '';
      const result = await core.invoke(command, { ...payload, cookie });
      if (disposed || current !== generation || scope() !== profile) return;
      player.session?.bindHost?.(invoke, result?.token);
      if (account) {
        // 打开档案时令牌尚未激活，此时发生的同账号凭据刷新由本轮接管。
        while (result?.token && revision !== authRevision.value) {
          revision = authRevision.value;
          cookie = buildSessionCookie();
          try {
            await core.invoke('playback_refresh', {
              token: result.token,
              cookie,
            });
          } catch (error) {
            if (!disposed && current === generation)
              console.warn('[播放] 同步登录状态失败', error);
            return result;
          }
          if (disposed || current !== generation || scope() !== profile) return;
        }
        if (syncAndroidAuthProfile(profile, cookie)) {
          hostToken = result?.token ?? null;
          activeToken = hostToken;
        } else {
          clearHostToken();
          reportAndroidProfileFailure('save');
        }
      } else if (!revokeAndroidAuthProfile()) {
        reportAndroidProfileFailure('revoke');
      }
      return result;
    };
    const stop = await startPlaybackStorage(
      player,
      profile,
      core ? invoke : null,
      legacyScope,
      () => !disposed && current === generation && scope() === profile
    );
    if (disposed || current !== generation || scope() !== profile) {
      stop?.();
      return;
    }
    stopStorage = stop;
    if (
      load === player.loadGeneration &&
      sessionId === player.session?.sessionId &&
      (playId == null || playId === player.playId)
    )
      player.init(null, profile);
  }

  const unwatch = watch([scope, authRevision], ([profile], [previous]) => {
    if (disposed) return;
    if (profile === previous) {
      if (hostToken) void requestRefresh(hostToken, profile, generation);
      return;
    }
    const prevGen = generation;
    const current = ++generation;
    clearHostToken();
    refreshPending = null;
    const prevStop = stopStorage;
    stopStorage = null;
    if (prevStop) closingGeneration = prevGen;
    const nextClose = prevStop?.();
    if (nextClose) {
      const tracked = Promise.resolve(nextClose)
        .catch(() => {})
        .finally(() => {
          if (closing === tracked) {
            closing = null;
            closingGeneration = null;
          }
        });
      closing = tracked;
    } else if (!closing) {
      closingGeneration = null;
    }
    player.session?.bindHost?.(null, null);
    player.resetAccount();
    if (!revokeAndroidAuthProfile()) {
      reportAndroidProfileFailure('revoke');
    }
    return open(profile, current);
  });
  function stop() {
    if (disposed) return;
    signal?.removeEventListener('abort', stop);
    const prevStop = stopStorage;
    stopStorage = null;
    prevStop?.();
    disposed = true;
    generation++;
    refreshPending = null;
    closing = null;
    closingGeneration = null;
    clearHostToken();
    unwatch();
    stopPolicy();
  }
  if (signal?.aborted) stop();
  else signal?.addEventListener('abort', stop, { once: true });
  try {
    await open(scope());
    return stop;
  } catch (error) {
    stop();
    throw error;
  }
}
