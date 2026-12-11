function getIpc() {
  try {
    return window.require && window.require('electron')?.ipcRenderer;
  } catch {
    return null;
  }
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
