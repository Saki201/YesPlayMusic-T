import { parsePlaySeq, rememberRetired } from '../identity';
import { getPlatformAdapter } from '@/utils/platformAdapter';
import { computed, shallowRef, watch } from 'vue';
import { isAndroidEnv, mobileState, syncAndroidPlayback } from '@/utils/mobile';

const retryDelays = [500, 1500, 5000];
const coverRetryDelays = [2000, 5000, 15000];
const MAX_RETIRED_SESSIONS = 32;

function isNonNegativeSafeInt(value) {
  return Number.isSafeInteger(value) && value >= 0;
}

function readSessionId(value) {
  return typeof value === 'string' && value.length > 0 && value.trim() === value
    ? value
    : undefined;
}

function trackSummary(track) {
  if (!track?.name) return null;
  const artists = track.ar || track.artists || [];
  const picUrl = [
    track.al?.picUrl,
    track.album?.picUrl,
    track.al?.pic_str,
  ].find(url => typeof url === 'string' && /^(https?:\/\/|\/)/.test(url));
  return {
    id: track.id,
    name: track.name,
    dt: track.dt ?? track.duration ?? 0,
    ar: artists.slice(0, 6).map(a => ({ id: a?.id, name: a?.name || '' })),
    al: {
      id: track.al?.id ?? track.album?.id,
      name: track.al?.name || track.album?.name || '',
      picUrl: picUrl || '',
    },
  };
}

// 与任务栏缓存使用相同的封面键，专辑内切歌复用已提交的位图。
function coverUrl(pic) {
  if (!pic || pic.startsWith('/')) return pic || '';
  return pic.split('?')[0].replace(/^http:/, 'https:') + '?param=256y256';
}

function encodeCover(img) {
  const size = 256;
  const canvas = document.createElement('canvas');
  canvas.width = canvas.height = size;
  const width = img.naturalWidth || img.width;
  const height = img.naturalHeight || img.height;
  const side = Math.min(width, height);
  canvas
    .getContext('2d')
    .drawImage(
      img,
      (width - side) / 2,
      (height - side) / 2,
      side,
      side,
      0,
      0,
      size,
      size
    );
  return canvas.toDataURL('image/jpeg', 0.85).split(',')[1];
}

function taskbarCover(api) {
  let currentUrl = '';
  let image;
  let timer;
  let attempt = 0;

  function load() {
    timer = undefined;
    const url = currentUrl;
    if (!url) return;
    const img = new Image();
    image = img;
    img.crossOrigin = 'anonymous';
    const failed = () => {
      if (image !== img) return;
      img.onload = img.onerror = null;
      image = null;
      const delay = coverRetryDelays[attempt++];
      if (delay !== undefined) timer = setTimeout(load, delay);
    };
    img.onerror = failed;
    img.onload = async () => {
      if (image !== img) return;
      img.onload = img.onerror = null;
      try {
        const accepted = await api.invoke('set_taskbar_cover', {
          url,
          dataBase64: encodeCover(img),
        });
        if (!accepted) return failed();
        if (image === img) {
          image = null;
          attempt = 0;
        }
      } catch {
        failed();
      }
    };
    img.src = url;
  }

  return (url, online = false) => {
    if (url === currentUrl && !(online && attempt && !image)) return;
    clearTimeout(timer);
    timer = undefined;
    if (image) {
      image.onload = image.onerror = null;
      image.removeAttribute('src');
      image = null;
    }
    currentUrl = url;
    attempt = 0;
    if (url) load();
  };
}

export function startPlatformProjection(player) {
  const api = window.__TAURI__?.core;
  if (!api) return () => {};

  const android = isAndroidEnv() && mobileState.isMobile;
  const cover = android ? null : taskbarCover(api);
  const summary = computed(() => trackSummary(player.currentTrack));
  const acceptedEvent = shallowRef(null);

  // 只读读取会话元数据与状态：严禁调用 session.sync() 或 session.getSnapshot() 触发写入。
  function readSessionMeta() {
    const session = player.session;
    const raw = session?.state?.value ?? null;
    const sessionId =
      readSessionId(session?.sessionId) ?? readSessionId(raw?.sessionId);
    const revision = isNonNegativeSafeInt(session?.revision)
      ? session.revision
      : isNonNegativeSafeInt(raw?.revision)
        ? raw.revision
        : undefined;
    return { session, raw, sessionId, revision };
  }

  function readEffectiveSession() {
    const { raw, sessionId, revision } = readSessionMeta();
    const accepted = acceptedEvent.value;
    if (
      accepted &&
      accepted.sessionId === sessionId &&
      (!isNonNegativeSafeInt(revision) ||
        !isNonNegativeSafeInt(accepted.revision) ||
        accepted.revision >= revision)
    ) {
      return {
        sessionId,
        revision: accepted.revision,
        state: accepted.payload ?? raw,
        raw,
      };
    }
    return { sessionId, revision, state: raw, raw };
  }

  function readSnapshot() {
    const { sessionId, revision, state, raw } = readEffectiveSession();
    const status = state?.status ?? raw?.status ?? player.status;
    const rawPlaying = state?.playing ?? raw?.playing ?? player.playing;
    const rawLoading = state?.loading ?? raw?.loading ?? player.loading;
    const playId =
      state && 'playId' in state
        ? state.playId
        : raw && 'playId' in raw
          ? raw.playId
          : player.playId;
    const seekSeq =
      state && 'seekSeq' in state
        ? state.seekSeq
        : raw && 'seekSeq' in raw
          ? raw.seekSeq
          : player.seekSeq;
    const loadGeneration =
      state && 'loadGeneration' in state
        ? state.loadGeneration
        : raw && 'loadGeneration' in raw
          ? raw.loadGeneration
          : player.loadGeneration;
    const sessionPhase = state?.sessionPhase ?? raw?.sessionPhase;
    const activeBackend =
      state?.activeBackend ??
      raw?.activeBackend ??
      player.activeBackend ??
      'html';
    const playing = Boolean(rawPlaying) && status !== 'buffering';
    const loading =
      Boolean(rawLoading) || status === 'preparing' || status === 'buffering';
    const backgroundSlotId =
      android ||
      !playing ||
      loading ||
      (sessionPhase !== undefined && sessionPhase !== 'active')
        ? null
        : (player.backgroundSlotId ?? null);
    return {
      writer: player.session?.writer?.value,
      sessionId,
      revision,
      loadGeneration: isNonNegativeSafeInt(loadGeneration)
        ? loadGeneration
        : undefined,
      playId,
      seekSeq,
      track: summary.value,
      playing,
      loading,
      backend: android ? activeBackend : null,
      activeBackend,
      backgroundSlotId,
      versioned: sessionId !== undefined || isNonNegativeSafeInt(revision),
    };
  }

  const advancing = computed(() => {
    const { state, raw } = readEffectiveSession();
    const status = state?.status ?? raw?.status ?? player.status;
    const playing = state?.playing ?? raw?.playing ?? player.playing;
    return Boolean(playing) && status !== 'buffering';
  });
  const currentBackend = computed(() => {
    const { state, raw } = readEffectiveSession();
    return (
      state?.activeBackend ??
      raw?.activeBackend ??
      player.activeBackend ??
      'html'
    );
  });

  const retiredSessions = new Set();
  const retiredPlayIds = new Set();
  const cursor = {
    initialized: false,
    sessionId: undefined,
    revision: undefined,
    loadGeneration: undefined,
    playId: undefined,
    maxPlaySeq: null,
  };

  let disposed = false;
  let sampleTimer;
  let sampleInterval = 0;
  let retryTimer;
  let retries = 0;
  let osdOpen;
  let inFlight = false;
  let pending = false;
  let acknowledged;
  let lastObserved = null;
  let lastSession;
  let lastSeek;
  let lastPlay;
  let lastSentAt = performance.now();
  let androidSyncedAt;
  let androidSeek = false;
  let androidTimer;
  let androidRetries = 0;
  let subscribedSession = null;
  let unsubSession = null;

  const samplePeriod = () => (osdOpen ? 500 : 1500);
  const canSamplePublish = () =>
    player.session?.writer?.value !== null &&
    !inFlight &&
    retryTimer === undefined &&
    retries <= retryDelays.length;
  const canSyncAndroid = () =>
    android &&
    currentBackend.value !== 'native' &&
    Boolean(summary.value) &&
    androidTimer === undefined &&
    androidRetries <= retryDelays.length;

  function clearRetry() {
    if (retryTimer === undefined) return;
    clearTimeout(retryTimer);
    retryTimer = undefined;
  }

  function clearSamples() {
    if (sampleTimer !== undefined) {
      clearTimeout(sampleTimer);
      sampleTimer = undefined;
    }
    sampleInterval = 0;
  }

  function isStalePlayId(playId) {
    if (playId === undefined || playId === null) return false;
    if (retiredPlayIds.has(playId)) return true;
    if (cursor.maxPlaySeq === null) return false;
    const seq = parsePlaySeq(playId);
    return seq !== null && seq < cursor.maxPlaySeq;
  }

  function recordCursor(
    { sessionId, revision, loadGeneration, playId },
    resetSession = false
  ) {
    if (resetSession) {
      if (cursor.sessionId !== undefined && cursor.sessionId !== sessionId) {
        rememberRetired(
          retiredSessions,
          cursor.sessionId,
          MAX_RETIRED_SESSIONS
        );
      }
      retiredPlayIds.clear();
      cursor.sessionId = sessionId;
      cursor.revision = isNonNegativeSafeInt(revision) ? revision : undefined;
      cursor.loadGeneration = isNonNegativeSafeInt(loadGeneration)
        ? loadGeneration
        : undefined;
      cursor.playId = playId;
      cursor.maxPlaySeq = parsePlaySeq(playId);
      cursor.initialized = true;
      return;
    }
    cursor.initialized = true;
    if (sessionId !== undefined) cursor.sessionId = sessionId;
    if (isNonNegativeSafeInt(revision)) {
      cursor.revision = isNonNegativeSafeInt(cursor.revision)
        ? Math.max(cursor.revision, revision)
        : revision;
    }
    if (isNonNegativeSafeInt(loadGeneration)) {
      cursor.loadGeneration = isNonNegativeSafeInt(cursor.loadGeneration)
        ? Math.max(cursor.loadGeneration, loadGeneration)
        : loadGeneration;
    }
    if (playId !== cursor.playId) {
      if (cursor.playId !== undefined && cursor.playId !== null) {
        rememberRetired(retiredPlayIds, cursor.playId);
      }
      cursor.playId = playId;
      const seq = parsePlaySeq(playId);
      if (seq !== null) {
        cursor.maxPlaySeq =
          cursor.maxPlaySeq === null ? seq : Math.max(cursor.maxPlaySeq, seq);
      }
    }
  }

  function handleSessionBoundary(snap) {
    if (!cursor.initialized) {
      recordCursor(snap, true);
      lastSession = snap.sessionId;
      lastPlay = snap.playId;
      lastSeek = snap.seekSeq;
      return true;
    }
    if (snap.sessionId === cursor.sessionId) return false;
    // 仅允许切换到当前活跃且未退役的新会话，拒绝回退到旧 sessionId。
    if (snap.sessionId !== undefined && retiredSessions.has(snap.sessionId))
      return false;
    const prevCover = coverUrl(acknowledged?.currentTrack?.al.picUrl);
    recordCursor(snap, true);
    acceptedEvent.value =
      acceptedEvent.value?.sessionId === snap.sessionId
        ? acceptedEvent.value
        : null;
    acknowledged = null;
    lastSession = snap.sessionId;
    lastPlay = snap.playId;
    lastSeek = snap.seekSeq;
    retries = 0;
    clearRetry();
    if (android) {
      androidRetries = 0;
      clearTimeout(androidTimer);
      androidTimer = undefined;
    }
    if (cover) {
      const nextCover = coverUrl(snap.track?.al.picUrl);
      if (!nextCover || nextCover !== prevCover) cover('');
    }
    return true;
  }

  function isRegressedSnapshot(snap) {
    if (!cursor.initialized) return false;
    if (snap.sessionId !== cursor.sessionId) return true;
    if (
      isNonNegativeSafeInt(snap.revision) &&
      isNonNegativeSafeInt(cursor.revision) &&
      snap.revision < cursor.revision
    )
      return true;
    if (
      isNonNegativeSafeInt(snap.loadGeneration) &&
      isNonNegativeSafeInt(cursor.loadGeneration) &&
      snap.loadGeneration < cursor.loadGeneration
    )
      return true;
    if (isStalePlayId(snap.playId)) return true;
    return false;
  }

  function sameObserved(left, right) {
    return (
      Boolean(left) &&
      left.writer === right.writer &&
      left.sessionId === right.sessionId &&
      left.revision === right.revision &&
      left.loadGeneration === right.loadGeneration &&
      left.playId === right.playId &&
      left.seekSeq === right.seekSeq &&
      left.track === right.track &&
      left.playing === right.playing &&
      left.loading === right.loading &&
      left.backend === right.backend &&
      left.backgroundSlotId === right.backgroundSlotId
    );
  }

  function onSessionEvent(event) {
    if (disposed || !event || typeof event !== 'object') return;
    if (event.type && event.type !== 'stateChanged') return;
    const payload =
      event.payload && typeof event.payload === 'object' ? event.payload : null;
    const {
      session,
      raw,
      sessionId: activeSessionId,
      revision: activeRevision,
    } = readSessionMeta();
    if (
      event.protocolVersion !== undefined &&
      session?.protocolVersion !== undefined &&
      event.protocolVersion !== session.protocolVersion
    )
      return;
    const sessionId =
      readSessionId(event.sessionId) ?? readSessionId(payload?.sessionId);
    if (activeSessionId !== undefined && sessionId !== activeSessionId) return;
    if (sessionId !== undefined && retiredSessions.has(sessionId)) return;
    const revision = isNonNegativeSafeInt(event.revision)
      ? event.revision
      : isNonNegativeSafeInt(payload?.revision)
        ? payload.revision
        : undefined;
    const loadGeneration =
      payload && isNonNegativeSafeInt(payload.loadGeneration)
        ? payload.loadGeneration
        : undefined;
    const playId = payload && 'playId' in payload ? payload.playId : undefined;
    const sameSession = cursor.initialized && sessionId === cursor.sessionId;
    if (sameSession) {
      const floorRevision =
        isNonNegativeSafeInt(cursor.revision) &&
        isNonNegativeSafeInt(activeRevision)
          ? Math.max(cursor.revision, activeRevision)
          : isNonNegativeSafeInt(cursor.revision)
            ? cursor.revision
            : activeRevision;
      if (isNonNegativeSafeInt(revision)) {
        if (
          isNonNegativeSafeInt(cursor.revision) &&
          revision <= cursor.revision
        )
          return;
        if (isNonNegativeSafeInt(floorRevision) && revision < floorRevision)
          return;
      }
      const rawLoadGen = isNonNegativeSafeInt(raw?.loadGeneration)
        ? raw.loadGeneration
        : undefined;
      if (
        isNonNegativeSafeInt(loadGeneration) &&
        ((isNonNegativeSafeInt(cursor.loadGeneration) &&
          loadGeneration < cursor.loadGeneration) ||
          (isNonNegativeSafeInt(rawLoadGen) && loadGeneration < rawLoadGen))
      )
        return;
      if (playId !== undefined && isStalePlayId(playId)) return;
    }
    acceptedEvent.value = { sessionId, revision, payload };
    syncProjection(false);
  }

  function ensureSessionSubscription(session) {
    const next = session ?? null;
    if (next === subscribedSession) return;
    if (typeof unsubSession === 'function') {
      try {
        unsubSession();
      } catch {
        /* ignore */
      }
    }
    unsubSession = null;
    subscribedSession = next;
    if (!disposed && typeof subscribedSession?.subscribe === 'function') {
      unsubSession = subscribedSession.subscribe(onSessionEvent);
    }
  }

  // 在途消息只保留一个。等待期间的变化合并到下一次发送，避免旧快照晚于新快照到达。
  async function publish(force = false) {
    if (disposed || player.session?.writer?.value === null) return;
    if (inFlight) {
      pending = true;
      return;
    }
    clearRetry();
    const snap = readSnapshot();
    const switchedSession = handleSessionBoundary(snap);
    if (!switchedSession && isRegressedSnapshot(snap)) {
      lastSentAt = performance.now();
      return;
    }
    if (!switchedSession) recordCursor(snap);

    const {
      sessionId,
      revision,
      loadGeneration,
      playId,
      seekSeq,
      track: currentTrack,
      playing,
      loading,
      backgroundSlotId,
      versioned,
    } = snap;
    const progress = player.seek();
    const state = { progress };
    if (sessionId !== undefined) state.sessionId = sessionId;
    if (isNonNegativeSafeInt(revision)) state.revision = revision;
    let changed = !acknowledged || acknowledged.sessionId !== sessionId;
    if (
      versioned &&
      isNonNegativeSafeInt(loadGeneration) &&
      loadGeneration !== acknowledged?.loadGeneration
    ) {
      state.loadGeneration = loadGeneration;
      changed = true;
    }
    if (versioned && playId !== acknowledged?.playId) {
      state.playId = playId ?? null;
      changed = true;
    }
    if (currentTrack !== acknowledged?.currentTrack) {
      state.currentTrack = currentTrack;
      changed = true;
    }
    if (playing !== acknowledged?.playing) {
      state.playing = playing;
      changed = true;
    }
    if (loading !== acknowledged?.loading) {
      state.loading = loading;
      changed = true;
    }
    if (backgroundSlotId !== (acknowledged?.backgroundSlotId ?? null)) {
      state.backgroundSlotId = backgroundSlotId;
      changed = true;
    }
    if (
      sessionId === lastSession &&
      playId !== null &&
      playId === lastPlay &&
      seekSeq !== lastSeek
    ) {
      state.seeked = true;
      changed = true;
    }
    if (!changed && !force && progress === acknowledged.progress) {
      lastSession = sessionId;
      lastSeek = seekSeq;
      lastPlay = playId;
      return;
    }

    lastSentAt = performance.now();
    inFlight = true;
    let ok = false;
    scheduleSamples();
    try {
      const projection = player.session?.nextProjectionStamp?.();
      await api.invoke(
        'update_player_state',
        projection ? { state, projection } : { state }
      );
      if (disposed) return;
      const active = readSessionMeta();
      if (
        snap.writer !== player.session?.writer?.value ||
        (sessionId !== undefined && sessionId !== active.sessionId)
      ) {
        // 旧会话确认迟到时不能写入新会话基线或提交旧封面，立即刷新新会话全量快照。
        acknowledged = null;
        ok = true;
        pending = true;
        retries = 0;
        return;
      }
      ok = true;
      const isMonotonic =
        !acknowledged ||
        acknowledged.sessionId !== sessionId ||
        ((!isNonNegativeSafeInt(revision) ||
          !isNonNegativeSafeInt(acknowledged.revision) ||
          revision >= acknowledged.revision) &&
          (!isNonNegativeSafeInt(loadGeneration) ||
            !isNonNegativeSafeInt(acknowledged.loadGeneration) ||
            loadGeneration >= acknowledged.loadGeneration));
      if (isMonotonic) {
        acknowledged = {
          sessionId,
          revision,
          loadGeneration,
          playId,
          currentTrack,
          playing,
          loading,
          backgroundSlotId,
          progress,
        };
        lastSession = sessionId;
        lastSeek = seekSeq;
        lastPlay = playId;
        retries = 0;
      }
      if (cover && 'currentTrack' in state) {
        const nextCover = coverUrl(currentTrack?.al.picUrl);
        cover(
          nextCover === coverUrl(summary.value?.al.picUrl) ? nextCover : ''
        );
      }
    } catch {
      // 确认丢失时无法推断接收端状态，下一次重传完整基线。
      acknowledged = null;
      if (disposed) return;
      if (
        snap.writer !== player.session?.writer?.value ||
        (sessionId !== undefined && sessionId !== readSessionMeta().sessionId)
      ) {
        ok = true;
        pending = true;
        retries = 0;
        return;
      }
      const delay = retryDelays[retries++];
      if (delay !== undefined) {
        retryTimer = setTimeout(() => {
          retryTimer = undefined;
          publish();
        }, delay);
      }
    } finally {
      inFlight = false;
      const shouldFlush = pending;
      pending = false;
      if (!disposed) {
        const stale =
          advancing.value && performance.now() - lastSentAt >= samplePeriod();
        if (ok && (shouldFlush || stale)) publish(stale);
        scheduleSamples();
      }
    }
  }

  function syncAndroid(force = false) {
    clearTimeout(androidTimer);
    androidTimer = undefined;
    if (disposed) return;
    // Android Media3 原生模式由 NativePlaybackService 独占 MediaSession 与通知栏，绝不启第二套保活服务
    if (currentBackend.value === 'native') {
      androidSyncedAt = undefined;
      androidSeek = false;
      return;
    }
    if (!player.currentTrack?.name) {
      if (androidSyncedAt !== undefined) {
        window.__YPM_ANDROID__?.stopService?.();
      }
      androidSyncedAt = undefined;
      androidSeek = false;
      return;
    }
    androidSeek ||= force;
    if (
      syncAndroidPlayback(
        player.currentTrack,
        player.seek(),
        advancing.value,
        androidSeek
      )
    ) {
      androidSyncedAt = performance.now();
      androidRetries = 0;
      androidSeek = false;
    } else {
      const delay = retryDelays[androidRetries++];
      if (delay !== undefined) {
        androidTimer = setTimeout(() => {
          androidTimer = undefined;
          syncAndroid();
          scheduleSamples();
        }, delay);
      }
    }
  }

  function sample() {
    sampleTimer = undefined;
    sampleInterval = 0;
    if (disposed) return;
    syncProjection(false);
    if (!advancing.value) return;
    if (
      canSyncAndroid() &&
      (androidSyncedAt === undefined ||
        performance.now() - androidSyncedAt >= 15000)
    ) {
      syncAndroid(false);
    }
    if (canSamplePublish()) publish(true);
    scheduleSamples();
  }

  function scheduleSamples() {
    if (disposed || !advancing.value) {
      clearSamples();
      return;
    }
    const now = performance.now();
    let nextInterval = 0;
    let delay = 0;
    if (canSamplePublish()) {
      nextInterval = samplePeriod();
      delay = Math.max(0, nextInterval - (now - lastSentAt));
    } else if (canSyncAndroid()) {
      nextInterval = 15000;
      delay =
        androidSyncedAt === undefined
          ? 0
          : Math.max(0, 15000 - (now - androidSyncedAt));
    }
    if (!nextInterval) {
      clearSamples();
      return;
    }
    if (sampleTimer !== undefined && nextInterval === sampleInterval) return;
    clearSamples();
    sampleInterval = nextInterval;
    sampleTimer = setTimeout(sample, delay);
  }

  let initialized = false;
  function syncProjection(forceFirst = false) {
    if (disposed) return;
    ensureSessionSubscription(player.session);
    const next = readSnapshot();
    const first = forceFirst || !initialized;
    const prev = lastObserved;
    if (!first && sameObserved(prev, next)) return;
    const writerChanged = next.writer !== prev?.writer;
    if (writerChanged) acknowledged = null;
    const switchedSession = handleSessionBoundary(next);
    if (!first && !switchedSession && isRegressedSnapshot(next)) return;
    if (!switchedSession) recordCursor(next);
    initialized = true;
    lastObserved = next;
    if (android) {
      const androidChanged =
        first ||
        switchedSession ||
        next.track !== prev?.track ||
        next.playId !== prev?.playId ||
        next.seekSeq !== prev?.seekSeq ||
        next.loadGeneration !== prev?.loadGeneration ||
        next.playing !== prev?.playing ||
        next.loading !== prev?.loading ||
        next.backend !== prev?.backend;
      if (androidChanged) {
        androidRetries = 0;
        syncAndroid(
          first ||
            switchedSession ||
            next.playId !== prev?.playId ||
            next.seekSeq !== prev?.seekSeq ||
            next.loadGeneration !== prev?.loadGeneration ||
            next.backend !== prev?.backend
        );
      }
    }
    if (
      first ||
      writerChanged ||
      switchedSession ||
      next.track !== prev?.track ||
      next.playId !== prev?.playId ||
      next.seekSeq !== prev?.seekSeq ||
      next.loadGeneration !== prev?.loadGeneration ||
      next.playing !== prev?.playing ||
      next.loading !== prev?.loading ||
      next.backgroundSlotId !== prev?.backgroundSlotId
    ) {
      retries = 0;
      publish();
    }
    scheduleSamples();
  }

  const stop = watch(
    () => {
      ensureSessionSubscription(player.session);
      return readSnapshot();
    },
    () => syncProjection(false),
    { immediate: true }
  );

  function onOsd(open, immediate = true) {
    // 只有有效通知才能取代仍在途的初始窗口查询。
    if (disposed || typeof open !== 'boolean' || open === osdOpen) return;
    osdOpen = open;
    if (
      open &&
      advancing.value &&
      !inFlight &&
      (immediate ||
        (canSamplePublish() && performance.now() - lastSentAt >= 500))
    ) {
      if (immediate) retries = 0;
      publish(true);
    } else {
      scheduleSamples();
    }
  }

  let unsubscribe;
  if (!android) {
    const { ipc: ipcRenderer } = getPlatformAdapter();
    unsubscribe = ipcRenderer.on('osdStateChanged', (_, state) => {
      onOsd(typeof state === 'boolean' ? state : state?.open);
    });
    ipcRenderer
      .invoke('osdIsOpen')
      .then(open => {
        if (osdOpen === undefined) onOsd(open, false);
      })
      .catch(() => {});
  }

  function onOnline() {
    if (disposed) return;
    syncProjection(false);
    if (cover && acknowledged?.currentTrack === summary.value) {
      cover(coverUrl(summary.value?.al.picUrl), true);
    }
    if (!acknowledged) {
      retries = 0;
      if (!inFlight) publish();
    }
  }
  window.addEventListener('online', onOnline);
  return () => {
    if (disposed) return;
    disposed = true;
    pending = false;
    stop();
    if (typeof unsubSession === 'function') {
      try {
        unsubSession();
      } catch {
        /* ignore */
      }
      unsubSession = null;
    }
    subscribedSession = null;
    acceptedEvent.value = null;
    retiredSessions.clear();
    retiredPlayIds.clear();
    if (typeof unsubscribe === 'function') unsubscribe();
    clearSamples();
    clearRetry();
    clearTimeout(androidTimer);
    androidTimer = undefined;
    window.removeEventListener('online', onOnline);
    cover?.('');
  };
}
