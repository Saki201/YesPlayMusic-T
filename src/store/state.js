import { markRaw } from 'vue';
import initLocalStorage from './initLocalStorage';
import pkg from '../../package.json';
import updateApp from '@/utils/updateApp';

function safeParseStorage(key, fallback) {
  try {
    const raw = localStorage.getItem(key);
    if (!raw) return fallback;
    const parsed = JSON.parse(raw);
    return parsed ?? fallback;
  } catch {
    return fallback;
  }
}

if (localStorage.getItem('appVersion') === null) {
  localStorage.setItem('settings', JSON.stringify(initLocalStorage.settings));
  localStorage.setItem('data', JSON.stringify(initLocalStorage.data));
  localStorage.setItem('appVersion', JSON.stringify(pkg.version));
}

updateApp();

export function createLikedState() {
  return {
    songs: [],
    songsSet: markRaw(new Set()),
    songsRev: 0,
    songsWithDetails: [], // 只有前12首
    playlists: [],
    albums: [],
    artists: [],
    mvs: [],
    playHistory: {
      weekData: [],
      allData: [],
    },
  };
}

export default {
  showLyrics: false,
  lyricsOverlayActive: false,
  showQueueDrawer: false,
  showDownloadDrawer: false,
  enableScrolling: true,
  title: 'YesPlayMusic-T',
  downloadState: {
    config: {
      dir: '',
      quality: 'lossless',
      concurrency: 3,
      folderMode: 'list',
      fileNameFormat: 'artist-title',
      embedCover: true,
      embedLyric: true,
      saveLrcFile: false,
      mergeTransLyric: true,
      autoScanLocal: false,
    },
    effectiveDir: '',
    tasks: [],
    summary: {
      active: 0,
      completed: 0,
      failed: 0,
      total: 0,
      totalSpeed: 0,
    },
  },
  lxSourceState: {
    config: {
      enabled: true,
      activeScriptId: '',
      scripts: [],
    },
    runtime: {
      status: 'idle',
      scriptId: '',
      scriptName: '',
      scriptVersion: '',
      error: '',
      sources: {},
      updateAlert: null,
      generation: 0,
    },
    logs: [],
  },
  batchDownloadModal: {
    show: false,
    listName: '',
    tracks: [],
  },
  sleepTimer: {
    mode: 'off', // off | countdown | afterTrack
    action: 'pause', // pause | exit
    endAt: 0,
    remainingSec: 0,
  },
  localMusic: {
    dirs: [],
    tracks: [],
    loading: false,
  },
  liked: createLikedState(),
  toast: {
    show: false,
    text: '',
    timer: null,
  },
  modals: {
    addTrackToPlaylistModal: {
      show: false,
      selectedTrackID: 0,
      selectedTrackIDs: [],
    },
    newPlaylistModal: {
      show: false,
      afterCreateAddTrackID: 0,
    },
  },
  dailyTracks: [],
  lastfm: safeParseStorage('lastfm', {}),
  player: null,
  settings: safeParseStorage('settings', initLocalStorage.settings),
  data: safeParseStorage('data', initLocalStorage.data),
};
