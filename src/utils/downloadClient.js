/**
 * LX 自定义音源（QuickJS 沙箱）与多线程批量下载队列的前端统一桥接客户端
 */
import store from '@/store';
import { isAndroidEnv } from '@/utils/mobile';

const isTauri = () =>
  process.env.IS_TAURI === true &&
  typeof window !== 'undefined' &&
  Boolean(window.__TAURI__?.core?.invoke);

function invokeCmd(cmd, payload = {}) {
  if (!isTauri()) {
    return Promise.resolve(null);
  }
  return window.__TAURI__.core.invoke(cmd, payload);
}

/** 标准化任意歌单/专辑/推荐曲目对象为 Rust 批量下载入参 */
export function normalizeTrackForDownload(track, index = null) {
  if (!track || !track.id) return null;
  const artists = track.ar || track.artists || [];
  const artistName = artists
    .map(a => a?.name)
    .filter(Boolean)
    .join(' / ');
  const albumObj = track.al || track.album || {};
  let year = null;
  const pubTime = Number(track.publishTime || albumObj.publishTime || 0);
  if (pubTime > 0) {
    const y = new Date(pubTime).getFullYear();
    if (y >= 1900 && y <= 2100) year = y;
  }
  return {
    id: track.id,
    name: String(track.name || '未知歌曲'),
    artist: artistName || '未知歌手',
    album: String(albumObj.name || ''),
    trackNumber: Number(track.no) > 0 ? Number(track.no) : null,
    year,
    durationMs: Number(track.dt || track.duration || 0) || 0,
    coverUrl: String(albumObj.picUrl || track.picUrl || ''),
    listIndex: index != null ? index + 1 : null,
    rawTrack: {
      id: track.id,
      name: track.name || '',
      dt: track.dt || track.duration || 0,
      ar: artists.map(a => ({ id: a?.id || 0, name: a?.name || '' })),
      al: {
        id: albumObj.id || 0,
        name: albumObj.name || '',
        picUrl: albumObj.picUrl || '',
      },
    },
  };
}

const inFlightAndroidPublishes = new Set();
const pendingAndroidConfirmations = new Map();
const androidConfirmRetryDelays = [1000, 2000, 4000, 8000, 15000];

async function sendAndroidPublishConfirmation(dedupKey, args, attempt = 0) {
  const existing = pendingAndroidConfirmations.get(dedupKey);
  if (existing?.timer) {
    clearTimeout(existing.timer);
    existing.timer = undefined;
  }
  try {
    await invokeCmd('download_confirm_android_publish', args);
    pendingAndroidConfirmations.delete(dedupKey);
    return true;
  } catch (err) {
    if (attempt === 0) {
      console.warn('[downloadClient] Android 发布确认回传失败，将重试', err);
    }
    const nextAttempt = attempt + 1;
    const delay = androidConfirmRetryDelays[attempt];
    const entry = { args, attempt: nextAttempt, timer: undefined };
    pendingAndroidConfirmations.set(dedupKey, entry);
    if (delay !== undefined) {
      entry.timer = setTimeout(() => {
        if (pendingAndroidConfirmations.get(dedupKey) !== entry) return;
        entry.timer = undefined;
        sendAndroidPublishConfirmation(dedupKey, args, nextAttempt);
      }, delay);
    }
    return false;
  }
}

function flushPendingAndroidConfirmations() {
  for (const [dedupKey, entry] of pendingAndroidConfirmations.entries()) {
    if (entry.timer) {
      clearTimeout(entry.timer);
      entry.timer = undefined;
    }
    sendAndroidPublishConfirmation(dedupKey, entry.args, 0);
  }
}

async function executeAndroidPublish(payload) {
  if (!payload?.taskId || !payload?.publishToken || !isAndroidEnv()) return;
  const runGen = Number(payload.runGen || 0);
  const publishToken = String(payload.publishToken || '');
  const dedupKey = `${payload.taskId}:${runGen}:${publishToken}`;
  const pendingConfirm = pendingAndroidConfirmations.get(dedupKey);
  if (pendingConfirm) {
    await sendAndroidPublishConfirmation(dedupKey, pendingConfirm.args, 0);
    return;
  }
  if (inFlightAndroidPublishes.has(dedupKey)) return;
  const bridge = window.__YPM_ANDROID__;
  if (typeof bridge?.publishAudioToMediaStore !== 'function') {
    await sendAndroidPublishConfirmation(dedupKey, {
      taskId: payload.taskId,
      runGen,
      publishToken,
      ok: false,
      uri: null,
      displayPath: null,
      error: 'Android 媒体库桥接未就绪',
    });
    return;
  }
  inFlightAndroidPublishes.add(dedupKey);
  try {
    const raw = bridge.publishAudioToMediaStore(
      String(payload.sourcePath || ''),
      String(payload.relativeSubDir || ''),
      String(payload.displayName || ''),
      String(payload.mimeType || 'audio/mpeg'),
      publishToken
    );
    const parsed = JSON.parse(raw || '{}');
    if (parsed?.ok && parsed.uri) {
      await sendAndroidPublishConfirmation(dedupKey, {
        taskId: payload.taskId,
        runGen,
        publishToken,
        ok: true,
        uri: String(parsed.uri),
        displayPath: parsed.displayPath || null,
        error: null,
      });
    } else {
      await sendAndroidPublishConfirmation(dedupKey, {
        taskId: payload.taskId,
        runGen,
        publishToken,
        ok: false,
        uri: null,
        displayPath: null,
        error: String(parsed?.error || '发布到系统音乐库失败'),
      });
    }
  } catch (err) {
    console.warn('[downloadClient] Android MediaStore 发布失败', err);
    await sendAndroidPublishConfirmation(dedupKey, {
      taskId: payload.taskId,
      runGen,
      publishToken,
      ok: false,
      uri: null,
      displayPath: null,
      error: String(err?.message || err || '发布到系统音乐库异常'),
    });
  } finally {
    inFlightAndroidPublishes.delete(dedupKey);
  }
}

const registeredListeners = new Map();
const pendingListenerRegistrations = new Map();
const pendingRetryTimers = new Map();
const listenerRetryCounts = new Map();
const listenerRetryDelays = [1000, 2000, 4000, 8000, 15000];
let lastStateRev = -1;
let lastProgressRev = -1;
let taskIndex = new Map();
let pendingProgress;
let progressRefreshTimer;

function scheduleProgressRefresh() {
  if (progressRefreshTimer !== undefined) return;
  progressRefreshTimer = setTimeout(() => {
    progressRefreshTimer = undefined;
    refreshDownloadState().catch(() => {});
  }, 400);
}

function normalizeTaskView(task) {
  if (!task || typeof task !== 'object') return task;
  return {
    artist: '',
    album: '',
    trackNumber: null,
    year: null,
    durationMs: 0,
    coverUrl: '',
    listName: '',
    listIndex: null,
    folderMode: '',
    requestedQuality: '',
    actualQuality: '',
    sourceLabel: '',
    downloadedBytes: 0,
    totalBytes: 0,
    speedBytesPerSec: 0,
    percent: 0,
    savedPath: '',
    relativeDir: '',
    ext: '',
    error: '',
    wroteCover: false,
    wroteLyric: false,
    wroteLrcFile: false,
    androidUri: '',
    androidPublishState: '',
    androidPublishMime: '',
    androidPublishName: '',
    androidPublishToken: '',
    createdAt: 0,
    finishedAt: 0,
    runGen: 0,
    ...task,
  };
}

function applyDownloadSnapshot(state) {
  if (!Number.isFinite(state?.rev) || state.rev < lastStateRev) return;
  const progressRev = Number.isFinite(state.progressRev)
    ? state.progressRev
    : -1;
  if (state.rev === lastStateRev && progressRev <= lastProgressRev) return;
  lastStateRev = state.rev;
  lastProgressRev = progressRev;
  clearTimeout(progressRefreshTimer);
  progressRefreshTimer = undefined;
  const normalizedState = Array.isArray(state.tasks)
    ? { ...state, tasks: state.tasks.map(normalizeTaskView) }
    : state;
  store.commit('updateDownloadState', normalizedState);
  taskIndex = new Map(
    store.state.downloadState.tasks.map(task => [task.id, task])
  );
  const pending = pendingProgress;
  if (pending?.baseStateRev > lastStateRev) {
    scheduleProgressRefresh();
  } else {
    pendingProgress = undefined;
    if (pending?.baseStateRev === lastStateRev) applyDownloadProgress(pending);
  }
}

function applyDownloadProgress(delta) {
  if (
    !Number.isFinite(delta?.rev) ||
    !Number.isFinite(delta.baseStateRev) ||
    delta.baseStateRev < lastStateRev
  ) {
    return;
  }
  if (delta.baseStateRev > lastStateRev) {
    // 结构快照尚未到达，保留最新一帧并限频补拉。
    if (
      !pendingProgress ||
      delta.baseStateRev > pendingProgress.baseStateRev ||
      (delta.baseStateRev === pendingProgress.baseStateRev &&
        delta.rev > pendingProgress.rev)
    ) {
      pendingProgress = delta;
    }
    scheduleProgressRefresh();
    return;
  }
  if (delta.rev <= lastProgressRev) return;
  lastProgressRev = delta.rev;
  store.commit('patchDownloadProgress', {
    summary: delta.summary,
    patches: (delta.updates || [])
      .filter(update => taskIndex.has(update.id))
      .map(update => [taskIndex.get(update.id), update]),
  });
}

const downloadListeners = {
  'download-state': event => applyDownloadSnapshot(event.payload),
  'download-progress': event => applyDownloadProgress(event.payload),
  'lx-source-status': event => {
    if (event?.payload) store.commit('updateLxRuntimeStatus', event.payload);
  },
  'download-android-publish': event => executeAndroidPublish(event?.payload),
};

async function replayAndroidPublishes() {
  try {
    await invokeCmd('download_replay_android_publishes');
  } catch (_) {
    // 兼容尚未提供重放命令的后端，复用待发布任务的幂等令牌。
    const dlState = await refreshDownloadState();
    if (!Array.isArray(dlState?.tasks)) return;
    for (const t of dlState.tasks) {
      if (
        t.status === 'publishing' &&
        t.androidPublishState === 'pending' &&
        t.savedPath &&
        t.androidPublishToken
      ) {
        executeAndroidPublish({
          taskId: t.id,
          runGen: t.runGen,
          publishToken: t.androidPublishToken,
          sourcePath: t.savedPath,
          relativeSubDir: t.relativeDir || '',
          displayName:
            t.androidPublishName ||
            t.savedPath.split(/[\\/]/).pop() ||
            'track.mp3',
          mimeType: t.androidPublishMime || 'audio/mpeg',
        });
      }
    }
  }
}

function registerDownloadListener(name) {
  if (registeredListeners.has(name)) return;
  const pending = pendingListenerRegistrations.get(name);
  if (pending) return pending;

  const registration = Promise.resolve()
    .then(() => window.__TAURI__.event.listen(name, downloadListeners[name]))
    .then(unlisten => {
      registeredListeners.set(name, unlisten);
      const recovered = listenerRetryCounts.has(name);
      listenerRetryCounts.delete(name);
      if (
        recovered &&
        (name === 'download-state' || name === 'download-progress')
      ) {
        refreshDownloadState().catch(() => {});
      }
      if (recovered && name === 'lx-source-status') {
        refreshLxState().catch(() => {});
      }
      if (name === 'download-android-publish' && isAndroidEnv()) {
        flushPendingAndroidConfirmations();
        replayAndroidPublishes().catch(() => {});
      }
    })
    .catch(error => {
      const attempt = listenerRetryCounts.get(name) || 0;
      if (attempt === 0) {
        console.warn(`[downloadClient] 事件监听注册失败 (${name})`, error);
      }
      listenerRetryCounts.set(name, attempt + 1);
      const delay = listenerRetryDelays[attempt];
      if (delay === undefined) return;
      pendingRetryTimers.set(
        name,
        setTimeout(() => {
          pendingRetryTimers.delete(name);
          registerDownloadListener(name);
        }, delay)
      );
    })
    .finally(() => pendingListenerRegistrations.delete(name));
  pendingListenerRegistrations.set(name, registration);
  return registration;
}

let lastFocusAndroidReplayAt = 0;

function recoverDownloadListeners() {
  const ready = Promise.all(
    Object.keys(downloadListeners).map(name => {
      if (pendingRetryTimers.has(name)) {
        clearTimeout(pendingRetryTimers.get(name));
        pendingRetryTimers.delete(name);
      }
      if (listenerRetryCounts.get(name) > listenerRetryDelays.length) {
        listenerRetryCounts.set(name, 0);
      }
      return registerDownloadListener(name);
    })
  );
  if (isAndroidEnv()) {
    flushPendingAndroidConfirmations();
    const now = Date.now();
    if (
      registeredListeners.has('download-android-publish') &&
      now - lastFocusAndroidReplayAt >= 1500
    ) {
      lastFocusAndroidReplayAt = now;
      replayAndroidPublishes().catch(() => {});
    }
  }
  return ready;
}

export async function initLxAndDownloadBridge() {
  if (!isTauri()) return;
  window.addEventListener('focus', recoverDownloadListeners);
  await recoverDownloadListeners();
  await Promise.all([refreshLxState(), refreshDownloadState()]);
}

// =========================================================================
// LX 自定义音源 API
// =========================================================================

export async function refreshLxState() {
  const res = await invokeCmd('lx_get_state');
  if (res) {
    store.commit('updateLxSourceState', res);
  }
  return res;
}

export async function lxImportFile() {
  const res = await invokeCmd('lx_import_file');
  if (res?.state) store.commit('updateLxSourceState', res.state);
  return res;
}

export async function lxImportUrl(url) {
  const res = await invokeCmd('lx_import_url', { url });
  if (res?.state) store.commit('updateLxSourceState', res.state);
  return res;
}

export async function lxImportText(content, fileName = null) {
  const res = await invokeCmd('lx_import_text', { content, fileName });
  if (res?.state) store.commit('updateLxSourceState', res.state);
  return res;
}

export async function lxSelectScript(scriptId) {
  const res = await invokeCmd('lx_select_script', { scriptId });
  if (res) store.commit('updateLxSourceState', res);
  return res;
}

export async function lxSetEnabled(enabled) {
  const res = await invokeCmd('lx_set_enabled', { enabled: Boolean(enabled) });
  if (res) store.commit('updateLxSourceState', res);
  return res;
}

export async function lxReloadActive() {
  const res = await invokeCmd('lx_reload_active');
  if (res) store.commit('updateLxSourceState', res);
  return res;
}

export async function lxDeleteScript(scriptId) {
  const res = await invokeCmd('lx_delete_script', { scriptId });
  if (res) store.commit('updateLxSourceState', res);
  return res;
}

export async function lxClearLogs() {
  const res = await invokeCmd('lx_clear_logs');
  if (res) store.commit('updateLxSourceState', res);
  return res;
}

export async function lxTestResolve(songId, quality = 'exhigh') {
  return invokeCmd('lx_test_resolve', { songId: String(songId), quality });
}

export async function lxResolveMusicUrl(
  track,
  targetLevel = 'auto',
  prefetch = false
) {
  return invokeCmd('lx_resolve_music_url', {
    track,
    targetLevel,
    prefetch: Boolean(prefetch),
  });
}

// =========================================================================
// 多线程批量下载队列 API
// =========================================================================

export async function refreshDownloadState() {
  const res = await invokeCmd('download_get_state');
  if (res) applyDownloadSnapshot(res);
  return res;
}

export async function updateDownloadConfig(config) {
  const res = await invokeCmd('download_update_config', { config });
  if (res) applyDownloadSnapshot(res);
  return res;
}

export async function pickDownloadDir() {
  return invokeCmd('download_pick_dir');
}

export async function enqueueDownloadBatch({
  tracks = [],
  listName = '',
  quality = null,
  folderMode = null,
}) {
  const normalized = tracks
    .map((t, i) => normalizeTrackForDownload(t, i))
    .filter(Boolean);
  if (!normalized.length) {
    store.dispatch('showToast', '没有可加入下载队列的在线歌曲');
    return null;
  }
  const res = await invokeCmd('download_enqueue', {
    req: {
      tracks: normalized,
      listName: String(listName || ''),
      quality: quality || null,
      folderMode: folderMode || null,
    },
  });
  if (res?.state) {
    applyDownloadSnapshot(res.state);
  }
  return res;
}

let batchModalSuccessCb = null;
let addToPlaylistSuccessCb = null;

export function isDownloadableTrack(track) {
  return Boolean(
    track && track.id && !track._local && !String(track.id).startsWith('local:')
  );
}

export function notifyBatchDownloadSubmitted() {
  const cb = batchModalSuccessCb;
  batchModalSuccessCb = null;
  if (typeof cb === 'function') {
    try {
      cb();
    } catch {
      // ignore callback error
    }
  }
}

export function clearBatchDownloadCallback() {
  batchModalSuccessCb = null;
}

export function openAddTracksToPlaylistModal(trackIds = [], options = {}) {
  const cleanIds = Array.from(
    new Set(
      (trackIds || [])
        .map(id => String(id ?? '').trim())
        .filter(id => id && !id.startsWith('local:'))
    )
  );
  if (!cleanIds.length) {
    store.dispatch('showToast', '请先勾选至少一首在线歌曲');
    return;
  }
  addToPlaylistSuccessCb =
    typeof options?.onSuccess === 'function' ? options.onSuccess : null;
  store.dispatch('fetchLikedPlaylist');
  store.commit('updateModal', {
    modalName: 'addTrackToPlaylistModal',
    key: 'selectedTrackIDs',
    value: cleanIds,
  });
  store.commit('updateModal', {
    modalName: 'addTrackToPlaylistModal',
    key: 'selectedTrackID',
    value: cleanIds.length === 1 ? Number(cleanIds[0]) || cleanIds[0] : 0,
  });
  store.commit('updateModal', {
    modalName: 'addTrackToPlaylistModal',
    key: 'show',
    value: true,
  });
}

export function notifyAddToPlaylistSubmitted() {
  const cb = addToPlaylistSuccessCb;
  addToPlaylistSuccessCb = null;
  if (typeof cb === 'function') {
    try {
      cb();
    } catch {
      // ignore callback error
    }
  }
}

export function clearAddToPlaylistCallback() {
  addToPlaylistSuccessCb = null;
}

export function openBatchDownloadModal(tracks, listName = '', options = {}) {
  const seen = new Set();
  const onlineTracks = [];
  for (const t of tracks || []) {
    if (!isDownloadableTrack(t)) continue;
    const key = String(t.id);
    if (seen.has(key)) continue;
    seen.add(key);
    onlineTracks.push(t);
  }
  if (!onlineTracks.length) {
    store.dispatch('showToast', '当前列表没有可下载的在线歌曲');
    return;
  }
  batchModalSuccessCb =
    typeof options?.onSuccess === 'function' ? options.onSuccess : null;
  store.commit('openBatchDownloadModal', {
    tracks: onlineTracks,
    listName: String(listName || '').trim(),
  });
}

export async function downloadPauseTask(taskId) {
  const res = await invokeCmd('download_pause_task', { taskId });
  if (res) applyDownloadSnapshot(res);
  return res;
}

export async function downloadResumeTask(taskId) {
  const res = await invokeCmd('download_resume_task', {
    taskId,
  });
  if (res) applyDownloadSnapshot(res);
  return res;
}

export async function downloadCancelTask(taskId) {
  const res = await invokeCmd('download_cancel_task', { taskId });
  if (res) applyDownloadSnapshot(res);
  return res;
}

export async function downloadRemoveTask(taskId) {
  const res = await invokeCmd('download_remove_task', { taskId });
  if (res) applyDownloadSnapshot(res);
  return res;
}

export async function downloadPauseAll() {
  const res = await invokeCmd('download_pause_all');
  if (res) applyDownloadSnapshot(res);
  return res;
}

export async function downloadResumeAll() {
  const res = await invokeCmd('download_resume_all');
  if (res) applyDownloadSnapshot(res);
  return res;
}

export async function downloadRetryFailed() {
  const res = await invokeCmd('download_retry_failed');
  if (res) applyDownloadSnapshot(res);
  return res;
}

export async function downloadClearCompleted() {
  const res = await invokeCmd('download_clear_completed');
  if (res) applyDownloadSnapshot(res);
  return res;
}

export async function downloadOpenFolder(path = null) {
  return invokeCmd('download_open_folder', { path: path || null });
}

export function formatSpeed(bytesPerSec) {
  const n = Number(bytesPerSec) || 0;
  if (n <= 0) return '';
  if (n >= 1024 * 1024) return `${(n / (1024 * 1024)).toFixed(2)} MB/s`;
  if (n >= 1024) return `${(n / 1024).toFixed(0)} KB/s`;
  return `${n} B/s`;
}

export function formatBytes(bytes) {
  const n = Number(bytes) || 0;
  if (n <= 0) return '0 B';
  if (n >= 1024 * 1024 * 1024)
    return `${(n / (1024 * 1024 * 1024)).toFixed(2)} GB`;
  if (n >= 1024 * 1024) return `${(n / (1024 * 1024)).toFixed(1)} MB`;
  if (n >= 1024) return `${(n / 1024).toFixed(0)} KB`;
  return `${n} B`;
}
