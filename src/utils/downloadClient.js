/**
 * LX 自定义音源（QuickJS 沙箱）与多线程批量下载队列的前端统一桥接客户端
 */
import store from '@/store';
import { getCookie } from '@/utils/auth';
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

/** 构造当前有效网易云登录 Cookie（仅内存透传给 Rust 官方下载解析，不落盘） */
export function buildSessionCookie() {
  const pairs = [];
  for (const key of ['MUSIC_U', '__csrf', 'NMTID', 'JSESSIONID-WYYY']) {
    const val = getCookie(key);
    if (val) pairs.push(`${key}=${val}`);
  }
  return pairs.join('; ');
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

/** 将当前会话 Cookie 同步到 Rust 下载引擎（登出时传入空串立即清除内存残留凭据） */
export async function syncDownloadSessionCookie(cookie = null) {
  const val = cookie === null ? buildSessionCookie() : String(cookie || '');
  return invokeCmd('download_set_session_cookie', { cookie: val }).catch(
    () => null
  );
}

const inFlightAndroidPublishes = new Set();

async function executeAndroidPublish(payload) {
  if (!payload?.taskId || !payload?.publishToken || !isAndroidEnv()) return;
  const runGen = Number(payload.runGen || 0);
  const publishToken = String(payload.publishToken || '');
  const dedupKey = `${payload.taskId}:${runGen}:${publishToken}`;
  if (inFlightAndroidPublishes.has(dedupKey)) return;
  const bridge = window.__YPM_ANDROID__;
  if (typeof bridge?.publishAudioToMediaStore !== 'function') {
    await invokeCmd('download_confirm_android_publish', {
      taskId: payload.taskId,
      runGen,
      publishToken,
      ok: false,
      uri: null,
      displayPath: null,
      error: 'Android 媒体库桥接未就绪',
    }).catch(() => {});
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
      await invokeCmd('download_confirm_android_publish', {
        taskId: payload.taskId,
        runGen,
        publishToken,
        ok: true,
        uri: String(parsed.uri),
        displayPath: parsed.displayPath || null,
        error: null,
      }).catch(() => {});
    } else {
      await invokeCmd('download_confirm_android_publish', {
        taskId: payload.taskId,
        runGen,
        publishToken,
        ok: false,
        uri: null,
        displayPath: null,
        error: String(parsed?.error || '发布到系统音乐库失败'),
      }).catch(() => {});
    }
  } catch (err) {
    console.warn('[downloadClient] Android MediaStore 发布失败', err);
    await invokeCmd('download_confirm_android_publish', {
      taskId: payload.taskId,
      runGen,
      publishToken,
      ok: false,
      uri: null,
      displayPath: null,
      error: String(err?.message || err || '发布到系统音乐库异常'),
    }).catch(() => {});
  } finally {
    inFlightAndroidPublishes.delete(dedupKey);
  }
}

let listenersRegistered = false;

export async function initLxAndDownloadBridge() {
  if (!isTauri()) return;
  if (!listenersRegistered) {
    listenersRegistered = true;
    const listen = window.__TAURI__?.event?.listen;
    if (typeof listen === 'function') {
      listen('download-state', event => {
        if (event?.payload) {
          store.commit('updateDownloadState', event.payload);
        }
      }).catch(() => {});

      listen('lx-source-status', event => {
        if (event?.payload) {
          store.commit('updateLxRuntimeStatus', event.payload);
        }
      }).catch(() => {});

      // Android 10+ MediaStore IS_PENDING 事务发布闭环（成功/失败均回传后端落盘）
      listen('download-android-publish', event => {
        if (event?.payload) {
          executeAndroidPublish(event.payload);
        }
      }).catch(() => {});
    }
  }

  await syncDownloadSessionCookie();
  const [, dlState] = await Promise.all([
    refreshLxState(),
    refreshDownloadState(),
  ]);

  // Android 启动恢复：自动续发上次退出前尚未完成 MediaStore 提交的 pending 任务（携带幂等令牌）
  if (isAndroidEnv() && Array.isArray(dlState?.tasks)) {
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
  if (res) store.commit('updateDownloadState', res);
  return res;
}

export async function updateDownloadConfig(config) {
  const res = await invokeCmd('download_update_config', { config });
  if (res) store.commit('updateDownloadState', res);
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
    store.commit('updateDownloadState', res.state);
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
  if (res) store.commit('updateDownloadState', res);
  return res;
}

export async function downloadResumeTask(taskId) {
  const res = await invokeCmd('download_resume_task', {
    taskId,
  });
  if (res) store.commit('updateDownloadState', res);
  return res;
}

export async function downloadCancelTask(taskId) {
  const res = await invokeCmd('download_cancel_task', { taskId });
  if (res) store.commit('updateDownloadState', res);
  return res;
}

export async function downloadRemoveTask(taskId) {
  const res = await invokeCmd('download_remove_task', { taskId });
  if (res) store.commit('updateDownloadState', res);
  return res;
}

export async function downloadPauseAll() {
  const res = await invokeCmd('download_pause_all');
  if (res) store.commit('updateDownloadState', res);
  return res;
}

export async function downloadResumeAll() {
  const res = await invokeCmd('download_resume_all');
  if (res) store.commit('updateDownloadState', res);
  return res;
}

export async function downloadRetryFailed() {
  const res = await invokeCmd('download_retry_failed');
  if (res) store.commit('updateDownloadState', res);
  return res;
}

export async function downloadClearCompleted() {
  const res = await invokeCmd('download_clear_completed');
  if (res) store.commit('updateDownloadState', res);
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
