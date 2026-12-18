import { getPlatformAdapter } from '@/utils/platformAdapter';

function getIpc() {
  const adapter = getPlatformAdapter();
  return adapter.capabilities.hasIpc ? adapter.ipc : null;
}

// 曲库以整批快照发布，播放和队列共享同一份按 ID 建立的视图。
const localIndexes = new WeakMap();
export function localTracksById(tracks) {
  if (!tracks) return;
  let index = localIndexes.get(tracks);
  if (!index) {
    index = new Map();
    for (const track of tracks) index.set(track.id, track);
    localIndexes.set(tracks, index);
  }
  return index;
}

export async function queryLocalTracks(ids) {
  const adapter = getPlatformAdapter();
  if (!adapter.capabilities.hasTauriCore) return null;
  return adapter.invokeTauri('get_local_tracks', { ids }).catch(() => []);
}

export async function loadLocalMusicState(store, { setLoading = false } = {}) {
  const ipc = getIpc();
  if (!ipc?.invoke) return null;
  if (setLoading) {
    store.commit('updateLocalMusic', { loading: true });
  }
  try {
    const res = await ipc.invoke('get_local_music');
    const payload = {
      dirs: res?.dirs || [],
      tracks: res?.tracks || [],
    };
    if (setLoading) payload.loading = false;
    store.commit('updateLocalMusic', payload);
    return payload;
  } catch {
    if (setLoading) {
      store.commit('updateLocalMusic', { loading: false });
    }
    return null;
  }
}

export async function pickLocalMusicDir() {
  const ipc = getIpc();
  if (!ipc?.invoke) return null;
  return ipc.invoke('pick_local_music_dir').catch(() => null);
}

export async function scanLocalMusicDirs(store, dirs) {
  const ipc = getIpc();
  if (!ipc?.invoke) return null;
  store.commit('updateLocalMusic', { loading: true });
  try {
    const res = await ipc.invoke('scan_local_music', dirs);
    const payload = {
      dirs: res?.dirs || [],
      tracks: res?.tracks || [],
      loading: false,
    };
    store.commit('updateLocalMusic', payload);
    return payload;
  } catch (e) {
    store.commit('updateLocalMusic', { loading: false });
    throw e;
  }
}
