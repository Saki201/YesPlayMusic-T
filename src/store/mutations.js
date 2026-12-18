import { markRaw } from 'vue';
import { createLikedState } from './state';
import shortcuts from '@/utils/shortcuts';

export default {
  updateLikedXXX(state, { name, data }) {
    state.liked[name] = data;
    if (name === 'songs') {
      state.liked.songsSet = markRaw(new Set(Array.isArray(data) ? data : []));
      state.liked.songsRev += 1;
    }
  },
  setLikedSong(state, { id, like }) {
    if (id == null) return;
    if (!state.liked.songsSet) {
      state.liked.songsSet = markRaw(new Set(state.liked.songs || []));
    }
    const has = state.liked.songsSet.has(id);
    if (like) {
      if (has) return;
      state.liked.songsSet.add(id);
      state.liked.songs = [...state.liked.songs, id];
    } else {
      if (!has) return;
      state.liked.songsSet.delete(id);
      state.liked.songs = state.liked.songs.filter(d => d !== id);
    }
    state.liked.songsRev += 1;
  },
  changeLang(state, lang) {
    state.settings.lang = lang;
  },
  changeMusicQuality(state, value) {
    state.settings.musicQuality = value;
  },
  changeLyricFontSize(state, value) {
    state.settings.lyricFontSize = value;
  },
  changeOutputDevice(state, deviceId) {
    state.settings.outputDevice = deviceId;
  },
  updateSettings(state, { key, value }) {
    state.settings[key] = value;
  },
  updateData(state, { key, value }) {
    if (
      (key === 'user' && state.data.user?.userId !== value?.userId) ||
      (key === 'loginMode' && state.data.loginMode !== value)
    ) {
      state.liked = createLikedState();
      state.data.likedSongPlaylistID = undefined;
    }
    state.data[key] = value;
  },
  togglePlaylistCategory(state, name) {
    const index = state.settings.enabledPlaylistCategories.findIndex(
      c => c === name
    );
    if (index !== -1) {
      state.settings.enabledPlaylistCategories =
        state.settings.enabledPlaylistCategories.filter(c => c !== name);
    } else {
      state.settings.enabledPlaylistCategories.push(name);
    }
  },
  updateToast(state, toast) {
    state.toast = toast;
  },
  updateModal(state, { modalName, key, value }) {
    state.modals[modalName][key] = value;
    if (key === 'show') {
      // 100ms的延迟是为等待右键菜单blur之后再disableScrolling
      value === true
        ? setTimeout(() => (state.enableScrolling = false), 100)
        : (state.enableScrolling = true);
    }
  },
  toggleLyrics(state) {
    state.showLyrics = !state.showLyrics;
    if (state.showLyrics) state.lyricsOverlayActive = true;
  },
  setShowLyrics(state, show) {
    state.showLyrics = !!show;
    if (state.showLyrics) state.lyricsOverlayActive = true;
  },
  setLyricsOverlayActive(state, active) {
    state.lyricsOverlayActive = !!active;
  },
  toggleQueueDrawer(state) {
    state.showQueueDrawer = !state.showQueueDrawer;
  },
  setShowQueueDrawer(state, show) {
    state.showQueueDrawer = !!show;
  },
  toggleDownloadDrawer(state) {
    state.showDownloadDrawer = !state.showDownloadDrawer;
  },
  setShowDownloadDrawer(state, show) {
    state.showDownloadDrawer = !!show;
  },
  updateDownloadState(state, payload) {
    if (!payload || typeof payload !== 'object') return;
    state.downloadState = {
      ...state.downloadState,
      ...payload,
    };
  },
  patchDownloadProgress(state, { summary, patches }) {
    if (summary) state.downloadState.summary = summary;
    for (const [task, update] of patches) {
      Object.assign(task, update);
    }
  },
  updateLxSourceState(state, payload) {
    if (!payload || typeof payload !== 'object') return;
    state.lxSourceState = {
      ...state.lxSourceState,
      ...payload,
    };
  },
  updateLxRuntimeStatus(state, runtime) {
    if (!runtime || typeof runtime !== 'object') return;
    state.lxSourceState = {
      ...state.lxSourceState,
      runtime,
    };
  },
  openBatchDownloadModal(state, { tracks = [], listName = '' } = {}) {
    state.batchDownloadModal = {
      show: true,
      tracks,
      listName,
    };
  },
  closeBatchDownloadModal(state) {
    state.batchDownloadModal = {
      ...state.batchDownloadModal,
      show: false,
    };
  },
  updateSleepTimer(state, timer) {
    state.sleepTimer = { ...state.sleepTimer, ...timer };
  },
  updateLocalMusic(state, payload) {
    state.localMusic = { ...state.localMusic, ...payload };
  },
  updateDailyTracks(state, dailyTracks) {
    state.dailyTracks = dailyTracks;
  },
  updateLastfm(state, session) {
    state.lastfm = session;
  },
  updateShortcut(state, { id, type, shortcut }) {
    let newShortcut = state.settings.shortcuts.find(s => s.id === id);
    if (!newShortcut) return;
    newShortcut[type] = shortcut;
    state.settings.shortcuts = state.settings.shortcuts.map(s => {
      if (s.id !== id) return s;
      return newShortcut;
    });
  },
  restoreDefaultShortcuts(state) {
    state.settings.shortcuts = shortcuts.map(s => ({ ...s }));
  },
  enableScrolling(state, status = null) {
    state.enableScrolling =
      status === null || status === undefined
        ? !state.enableScrolling
        : Boolean(status);
  },
  updateTitle(state, title) {
    state.title = title;
  },
};
