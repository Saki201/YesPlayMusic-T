import { getAlbum } from '@/api/album';
import { getArtist } from '@/api/artist';
import { trackScrobble, trackUpdateNowPlaying } from '@/api/lastfm';
import { fmTrash, personalFM } from '@/api/others';
import { getPlaylistDetail, intelligencePlaylist } from '@/api/playlist';
import {
  getLyric,
  getMP3,
  getTrackDetail,
  scrobble,
  scrobbleBeacon,
} from '@/api/track';
import store from '@/store';
import { isAccountLoggedIn } from '@/utils/auth';
import {
  cacheTrackSource,
  getSourceCacheVersion,
  getTrackSource,
  deleteTrackSource,
  migrateTrackSourceToBlob,
} from '@/utils/db';
import { isCreateMpris, isCreateTray } from '@/utils/platform';
import { isAndroidEnv, mobileState, syncAndroidPlayback } from '@/utils/mobile';
import { lxResolveMusicUrl } from '@/utils/downloadClient';
import { Howl, Howler } from 'howler';
import { markRaw } from 'vue';
import shuffle from 'lodash/shuffle';
import { decode as base642Buffer } from '@/utils/base64';
import audioEngine, { computeTrackNormalizationDb } from '@/utils/audioEngine';
import {
  LEVEL_DISPLAY_LABELS,
  LEVEL_TO_BR,
  detectAudioMagic,
  extToAudioMime,
  extractExtFromUrl,
  formatQualityBadge,
  getNextDowngradeLevel,
  mimeToAudioExt,
  normalizeExt,
  resolveQualityLevel,
  resolveTrackQualityLevel,
} from '@/utils/audioFormat';

const PLAY_PAUSE_FADE_DURATION = 200;
const PRELOAD_TRIGGER_ELAPSED_SEC = 8;
const PRELOAD_TRIGGER_REMAINING_SEC = 30;
const PRELOAD_URL_TTL_MS = 12 * 60 * 1000;
const LOAD_WATCHDOG_ONLINE_MS = 15000;
const LOAD_WATCHDOG_LOCAL_MS = 8000;
const MAX_CONSECUTIVE_FAILURES = 5;

// 桌面端隔离 HTML5 <audio> 实例，根除 Howler LIFO 音频池复用引发的连锁卡死：
// 1) _canPlayEvent 使用 'canplay'，避免 Chromium 在 206 Range/慢流下迟迟不发 canplaythrough；
// 2) 禁用 _html5AudioPool 回收：每首曲目独占全新 Audio 元素，防止失败流、残留 crossOrigin
//    或已绑定 Web Audio MediaElementSource 的旧节点污染后续本地/在线曲目；
// 3) 需要 Web Audio（EQ / 响度均衡）时在 Howler 写入 src/load() 前预设 crossOrigin='anonymous'。
let _nextAudioNeedsCors = false;
if (typeof window !== 'undefined' && typeof Audio !== 'undefined') {
  Howler._canPlayEvent = 'canplay';
  Howler.html5PoolSize = 0;
  Howler._html5AudioPool = [];
  Howler._obtainHtml5Audio = function () {
    const node = new Audio();
    if (_nextAudioNeedsCors) {
      node.crossOrigin = 'anonymous';
    }
    return node;
  };
  Howler._releaseHtml5Audio = function () {
    return this;
  };
}

function createIsolatedHowl(options, needsWebAudio = false) {
  _nextAudioNeedsCors = Boolean(needsWebAudio);
  try {
    return markRaw(new Howl(options));
  } finally {
    _nextAudioNeedsCors = false;
  }
}

const HOWLER_SAFE_FORMATS = new Set([
  'mp3',
  'flac',
  'm4a',
  'mp4',
  'aac',
  'wav',
  'ogg',
  'opus',
  'webm',
]);

export function isLocalTrackId(id) {
  return typeof id === 'string' && id.startsWith('local:');
}

const INDEX_IN_PLAY_NEXT = -1;

/** ytdl 可执行文件仅允许 PATH 中的 basename，拒绝路径/参数注入 */
function sanitizeYtDlExe(raw) {
  if (!raw || typeof raw !== 'string') return null;
  const s = raw.trim();
  if (!s) return null;
  if (/[\\/]|\.\.|\s|["'|&;]/.test(s) || /^[a-zA-Z]:/.test(s)) return null;
  const base = s.replace(/\.exe$/i, '').toLowerCase();
  const allowed = ['yt-dlp', 'youtube-dl', 'yt-dlp_x86', 'yt-dlp_min'];
  return allowed.includes(base) ? s : null;
}

/**
 * @readonly
 * @enum {string}
 */
const UNPLAYABLE_CONDITION = {
  PLAY_NEXT_TRACK: 'playNextTrack',
  PLAY_PREV_TRACK: 'playPrevTrack',
};

const electron =
  process.env.IS_ELECTRON === true ? window.require('electron') : null;
const ipcRenderer =
  process.env.IS_ELECTRON === true ? electron.ipcRenderer : null;
const pendingMprisMetadata = new Map();
let mprisListenerRegistered = false;

function resolveAudioProxyUrl(url) {
  return url.startsWith('/audio-proxy?')
    ? new URL(url, window.location.origin).href
    : url;
}

function resolveBilibiliSource(track, url, from, cacheVersion) {
  const streaming =
    typeof url === 'string' &&
    (url.startsWith('/audio-proxy?') || /^https?:\/\//i.test(url));
  let sourceUrl = null;
  let buffer = null;
  let mime = 'audio/mp4';
  let ext = 'm4a';
  if (streaming) {
    sourceUrl = resolveAudioProxyUrl(url);
    ext = extractExtFromUrl(sourceUrl) || ext;
    mime = extToAudioMime(ext) || mime;
  } else {
    buffer = base642Buffer(url);
    const magic = detectAudioMagic(buffer);
    if (!magic.valid) return null;
    mime = magic.mime || mime;
    ext = magic.ext || ext;
  }
  if (store.state.settings.automaticallyCacheSongs) {
    cacheTrackSource(
      track,
      sourceUrl || `data:${mime};base64,${url}`,
      128000,
      from,
      {
        mime,
        ext,
        cacheVersion,
      }
    ).catch(() => {});
  }
  return { sourceUrl, buffer, mime, ext };
}

function unmSourcesWithoutBilibili() {
  const sources = String(store.state.settings.unmSource || '')
    .split(',')
    .map(source => source.trim().toLowerCase())
    .filter(source => source && source !== 'bilibili');
  if (isAndroidEnv()) return 'kugou';
  return sources.join(',') || 'pyncm,kugou,ytdl';
}

const delay = ms =>
  new Promise(resolve => {
    setTimeout(() => {
      resolve('');
    }, ms);
  });
const excludeSaveKeys = [
  '_playing',
  '_loadedTrack',
  'createdBlobRecords',
  '_loading',
  '_pendingTrackId',
  '_loadingStage',
  '_switchSeq',
  '_consecutiveFailures',
  '_loadWatchdog',
  '_pendingHowler',
  '_pendingBlobUrl',
  '_pendingContext',
  '_personalFMLoading',
  '_personalFMNextLoading',
  '_audioSourceMeta',
  '_trackQualityOverride',
  '_currentPlayContext',
  '_playRequestSeq',
  '_preloadedTrack',
  '_preloadSeq',
  '_preloadAttemptedKey',
  '_metaPrewarmKey',
  '_seekGraceUntil',
  '_lastExplicitSeekGrace',
  '_lastAndroidForcedSeekGrace',
  '_lastScrobbledKey',
  '_startedPlayKey',
  '_lastNotifiedTrackKey',
  '_crossfadeTriggeredId',
  '_outgoingHowler',
  '_gaplessTimer',
  '_gaplessTriggeredKey',
  '_sleepFadeOrigVolume',
  '_sleepTimer',
  '_lastIpcPlaying',
  '_lastIpcLiked',
];

function setTitle(track) {
  document.title = track
    ? `${track.name} · ${track.ar[0].name} - YesPlayMusic-T`
    : 'YesPlayMusic-T';
  if (isCreateTray) {
    ipcRenderer?.send('updateTrayTooltip', document.title);
  }
  store.commit('updateTitle', document.title);
}

function setTrayLikeState(isLiked) {
  if (isCreateTray) {
    ipcRenderer?.send('updateTrayLikeState', isLiked);
  }
}

export default class {
  constructor() {
    // 播放器状态
    this._playing = false; // 是否正在播放中
    this._progress = 0; // 当前播放歌曲的进度
    this._enabled = false; // 是否启用Player
    this._repeatMode = 'off'; // off | on | one
    this._shuffle = false; // true | false
    this._reversed = false;
    this._volume = 1; // 0 to 1
    this._volumeBeforeMuted = 1; // 用于保存静音前的音量
    this._personalFMLoading = false; // 是否正在私人FM中加载新的track
    this._personalFMNextLoading = false; // 是否正在缓存私人FM的下一首歌曲

    // 播放信息
    this._list = []; // 播放列表
    this._current = 0; // 当前播放歌曲在播放列表里的index
    this._shuffledList = []; // 被随机打乱的播放列表，随机播放模式下会使用此播放列表
    this._shuffledCurrent = 0; // 当前播放歌曲在随机列表里面的index
    this._playlistSource = { type: 'album', id: 123 }; // 当前播放列表的信息
    this._currentTrack = { id: 86827685 }; // 当前播放歌曲的详细信息
    this._playNextList = []; // 当这个list不为空时，会优先播放这个list的歌
    this._isPersonalFM = false; // 是否是私人FM模式
    this._personalFMTrack = { id: 0 }; // 私人FM当前歌曲
    this._personalFMNextTrack = {
      id: 0,
    }; // 私人FM下一首歌曲信息（为了快速加载下一首）

    /**
     * The blob records for cleanup.
     *
     * @private
     * @type {string[]}
     */
    this.createdBlobRecords = [];

    // howler (https://github.com/goldfire/howler.js)
    this._howler = null;
    Object.defineProperty(this, '_howler', {
      enumerable: false,
    });
    this._outgoingHowler = null;
    Object.defineProperty(this, '_outgoingHowler', {
      enumerable: false,
    });
    this._pendingHowler = null;
    Object.defineProperty(this, '_pendingHowler', {
      enumerable: false,
    });
    this._pendingBlobUrl = null;
    Object.defineProperty(this, '_pendingBlobUrl', {
      enumerable: false,
    });
    this._pendingContext = null;
    Object.defineProperty(this, '_pendingContext', {
      enumerable: false,
    });
    this._loading = false;
    this._pendingTrackId = null;
    this._loadingStage = '';
    this._switchSeq = 0;
    this._consecutiveFailures = 0;
    this._loadWatchdog = null;
    this._audioSourceMeta = {
      label: '',
      source: '',
      bitRate: 0,
      format: '',
      level: '',
      detail: '',
    };
    this._trackQualityOverride = null;
    this._currentPlayContext = null;
    this._playRequestSeq = 0;
    this._preloadedTrack = null;
    Object.defineProperty(this, '_preloadedTrack', {
      enumerable: false,
    });
    this._preloadSeq = 0;
    this._preloadAttemptedKey = '';
    this._metaPrewarmKey = '';
    this._seekGraceUntil = 0;
    this._lastExplicitSeekGrace = 0;
    this._lastAndroidForcedSeekGrace = 0;
    this._lastScrobbledKey = '';
    this._startedPlayKey = '';
    this._lastNotifiedTrackKey = '';
    this._crossfadeTriggeredId = null;
    this._gaplessTimer = null;
    this._gaplessTriggeredKey = '';
    this._sleepFadeOrigVolume = null;
    this._sleepTimer = {
      mode: 'off',
      action: 'pause',
      endAt: 0,
      remainingSec: 0,
    };
  }

  /** 由 store/index.js 在挂入 Vuex 响应式代理后调用，确保所有回调内 this 均为响应式代理 */
  init() {
    this._init();
  }

  get repeatMode() {
    return this._repeatMode;
  }
  set repeatMode(mode) {
    if (this._isPersonalFM) return;
    if (!['off', 'on', 'one'].includes(mode)) {
      console.warn("repeatMode: invalid args, must be 'on' | 'off' | 'one'");
      return;
    }
    this._repeatMode = mode;
  }
  get shuffle() {
    return this._shuffle;
  }
  set shuffle(shuffle) {
    if (this._isPersonalFM) return;
    if (shuffle !== true && shuffle !== false) {
      console.warn('shuffle: invalid args, must be Boolean');
      return;
    }
    this._shuffle = shuffle;
    if (shuffle) {
      this._shuffleTheList();
    }
    // 同步当前歌曲在列表中的下标
    this.current = this.list.indexOf(this.currentTrackID);
  }
  get reversed() {
    return this._reversed;
  }
  set reversed(reversed) {
    if (this._isPersonalFM) return;
    if (reversed !== true && reversed !== false) {
      console.warn('reversed: invalid args, must be Boolean');
      return;
    }
    console.log('changing reversed to:', reversed);
    this._reversed = reversed;
  }
  get volume() {
    return this._volume;
  }
  set volume(volume) {
    this._volume = volume;
    this._howler?.volume(volume);
  }
  get list() {
    return this.shuffle ? this._shuffledList : this._list;
  }
  set list(list) {
    this._list = list;
  }
  get current() {
    return this.shuffle ? this._shuffledCurrent : this._current;
  }
  set current(current) {
    if (this.shuffle) {
      this._shuffledCurrent = current;
    } else {
      this._current = current;
    }
  }
  get enabled() {
    return this._enabled;
  }
  get playing() {
    return this._playing;
  }
  get loading() {
    return this._loading;
  }
  get pendingTrackId() {
    return this._pendingTrackId;
  }
  get loadingStage() {
    return this._loadingStage;
  }
  get currentTrack() {
    return this._currentTrack;
  }
  get currentTrackID() {
    return this._currentTrack?.id ?? 0;
  }
  get playlistSource() {
    return this._playlistSource;
  }
  get playNextList() {
    return this._playNextList;
  }
  get isPersonalFM() {
    return this._isPersonalFM;
  }
  get personalFMTrack() {
    return this._personalFMTrack;
  }
  get currentTrackDuration() {
    const trackDuration = this._currentTrack.dt || 1000;
    let duration = ~~(trackDuration / 1000);
    return duration > 1 ? duration - 1 : duration;
  }
  _seekHowler(targetTime, { explicit = true } = {}) {
    const currentTrack = this._isPersonalFM
      ? this._personalFMTrack
      : this._currentTrack;
    const howlerDur = this._howler?.duration();
    const fallbackDur = (currentTrack?.dt || 0) / 1000;
    const maxDur =
      typeof howlerDur === 'number' && howlerDur > 0 ? howlerDur : fallbackDur;
    const num = Number(targetTime);
    const clamped = Number.isFinite(num)
      ? Math.max(0, maxDur > 0 ? Math.min(maxDur, num) : num)
      : 0;
    // 立即同步响应式 _progress，避免松手瞬间 VueSlider 回弹到旧位置（暂停态同理）
    this._progress = clamped;
    this._seekGraceUntil = Math.max(
      Date.now() + 1200,
      this._seekGraceUntil + 1
    );
    if (explicit) this._lastExplicitSeekGrace = this._seekGraceUntil;
    if (this._howler) {
      const soundId = this._howler._sounds?.[0]?._id;
      if (soundId !== undefined) {
        this._howler.seek(clamped, soundId);
      } else {
        this._howler.seek(clamped);
      }
    }
    if (explicit && isAndroidEnv() && mobileState.isMobile) {
      if (
        syncAndroidPlayback(currentTrack, clamped, this._playing === true, true)
      ) {
        this._lastAndroidForcedSeekGrace = this._seekGraceUntil;
      }
    }
    return clamped;
  }
  get progress() {
    return this._progress;
  }
  set progress(value) {
    const clamped = this._seekHowler(value);
    // Tauri 桌面歌词依赖 seeked 即时校准进度（Linux mpris 同理）
    if (isCreateMpris || process.env.IS_TAURI) {
      ipcRenderer?.send('seeked', clamped);
    }
    if (this._playing) {
      this._playDiscordPresence(this._currentTrack, clamped);
    }
  }
  get isCurrentTrackLiked() {
    return store.state.liked.songs.includes(this.currentTrack.id);
  }
  get audioSourceBadge() {
    return (
      this._audioSourceMeta || {
        label: '',
        source: '',
        bitRate: 0,
        format: '',
        level: '',
        detail: '',
      }
    );
  }
  get trackQualityOverride() {
    return this._trackQualityOverride;
  }
  get sleepTimer() {
    return this._sleepTimer;
  }

  _findLocalTrack(id) {
    if (!isLocalTrackId(id)) return null;
    const list = store.state.localMusic?.tracks || [];
    return list.find(t => t.id === id) || null;
  }

  _init() {
    this._loadSelfFromLocalStorage();
    this._howler?.volume(this.volume);

    if (this._enabled) {
      // 恢复当前播放歌曲
      this._replaceCurrentTrack(this.currentTrackID, false).then(() => {
        this._howler?.seek(localStorage.getItem('playerCurrentTrackTime') ?? 0);
      }); // update audio source and init howler
      this._initMediaSession();
    }

    this._setIntervals();

    // 初始化私人FM
    if (
      this._personalFMTrack.id === 0 ||
      this._personalFMNextTrack.id === 0 ||
      this._personalFMTrack.id === this._personalFMNextTrack.id
    ) {
      personalFM().then(result => {
        this._personalFMTrack = result.data[0];
        this._personalFMNextTrack = result.data[1];
        return this._personalFMTrack;
      });
    }
  }
  _setPlaying(isPlaying) {
    this._playing = isPlaying;
    if (!isPlaying) {
      if (this._currentPlayContext) this._currentPlayContext.autoplay = false;
      audioEngine.suspend();
    }
    if (isCreateTray) {
      ipcRenderer?.send('updateTrayPlayState', this._playing);
    }
  }
  _setIntervals() {
    // 同步播放进度 + 睡眠定时倒计时 + 交叉淡入淡出检测
    let tickCount = 0;
    setInterval(() => {
      this._tickSleepTimer();
      if (this._howler === null || !this._playing) return;
      const audioNode = this._howler?._sounds?.[0]?._node;
      if (!audioNode?.seeking) {
        const seek = this._howler.seek();
        if (typeof seek === 'number') {
          const inSeekGrace = Date.now() < this._seekGraceUntil;
          // HTML5 <audio> 异步 Range seek 未完成前忽略旧位置，防止定时器把进度拉回弹
          if (inSeekGrace) {
            if (Math.abs(seek - this._progress) <= 3) {
              if (!isAndroidEnv()) this._seekGraceUntil = 0;
              if (Math.abs(seek - this._progress) >= 0.2) {
                this._progress = seek;
              }
            }
          } else if (Math.abs(seek - this._progress) >= 0.2) {
            this._progress = seek;
          }
        }
      }
      tickCount += 1;
      // 每 5 秒落盘一次当前进度（退出时由 beforeunload 兜底刷盘），避免每秒同步写盘卡顿
      if (tickCount % 5 === 0) {
        localStorage.setItem('playerCurrentTrackTime', this._progress);
      }
      if (isCreateMpris) {
        ipcRenderer?.send('playerCurrentTrackTime', this._progress);
      }
      this._checkCrossfade();
      this._checkGapless();
      this._maybePreloadNextTrack();
    }, 1000);
  }
  _clearGaplessTimer() {
    if (this._gaplessTimer) {
      clearTimeout(this._gaplessTimer);
      this._gaplessTimer = null;
    }
  }
  _applySleepFade(remainingSec) {
    if (!this._playing || !this._howler) return;
    const FADE_WINDOW = 20;
    if (remainingSec > 0 && remainingSec <= FADE_WINDOW) {
      if (this._sleepFadeOrigVolume === null) {
        this._sleepFadeOrigVolume = this._volume;
      }
      const ratio = Math.max(0.03, remainingSec / FADE_WINDOW);
      const targetVol = this._sleepFadeOrigVolume * ratio;
      try {
        const curVol = this._howler.volume();
        if (typeof curVol === 'number' && Number.isFinite(curVol)) {
          this._howler.fade(curVol, targetVol, 900);
        } else {
          this._howler.volume(targetVol);
        }
      } catch (_) {
        /* ignore */
      }
    }
  }
  _restoreSleepFadeVolume() {
    if (this._sleepFadeOrigVolume !== null) {
      const orig = this._sleepFadeOrigVolume;
      this._sleepFadeOrigVolume = null;
      try {
        this._howler?.volume(orig);
      } catch (_) {
        /* ignore */
      }
    }
  }
  _tickSleepTimer() {
    const st = this._sleepTimer;
    if (!st || st.mode === 'off') return;
    if (st.mode === 'afterTrack') {
      const dur =
        this._howler?.duration() || (this._currentTrack?.dt || 0) / 1000;
      const pos = typeof this._progress === 'number' ? this._progress : 0;
      if (dur > 25 && dur - pos > 0 && dur - pos <= 20) {
        this._applySleepFade(dur - pos);
      }
      return;
    }
    if (st.mode !== 'countdown') return;
    const left = Math.max(0, Math.ceil((st.endAt - Date.now()) / 1000));
    st.remainingSec = left;
    store.commit('updateSleepTimer', { ...st });
    if (left > 0 && left <= 20) {
      this._applySleepFade(left);
    }
    if (left <= 0) {
      const action = st.action;
      this.clearSleepTimer();
      this._triggerSleepAction(action);
    }
  }
  _triggerSleepAction(action) {
    if (this._sleepFadeOrigVolume !== null) {
      const orig = this._sleepFadeOrigVolume;
      this._sleepFadeOrigVolume = null;
      try {
        this._howler?.pause();
        this._howler?.volume(orig);
        this._setPlaying(false);
        setTitle(null);
        this._pauseDiscordPresence(this._currentTrack);
      } catch (_) {
        this.pause();
      }
    } else {
      this.pause();
    }
    if (action === 'exit' && process.env.IS_ELECTRON) {
      store.dispatch('showToast', '睡眠定时到达，即将退出应用');
      setTimeout(() => ipcRenderer?.send('exitApp'), 600);
    } else {
      store.dispatch('showToast', '睡眠定时到达，已暂停播放');
    }
  }
  setSleepTimer(minutes, action = 'pause') {
    this._restoreSleepFadeVolume();
    const mins = Math.max(1, Number(minutes) || 0);
    const endAt = Date.now() + mins * 60 * 1000;
    this._sleepTimer = {
      mode: 'countdown',
      action,
      endAt,
      remainingSec: mins * 60,
    };
    store.commit('updateSleepTimer', { ...this._sleepTimer });
  }
  setSleepTimerAfterTrack(action = 'pause') {
    this._restoreSleepFadeVolume();
    this._sleepTimer = {
      mode: 'afterTrack',
      action,
      endAt: 0,
      remainingSec: 0,
    };
    store.commit('updateSleepTimer', { ...this._sleepTimer });
  }
  clearSleepTimer() {
    this._restoreSleepFadeVolume();
    this._sleepTimer = {
      mode: 'off',
      action: 'pause',
      endAt: 0,
      remainingSec: 0,
    };
    store.commit('updateSleepTimer', { ...this._sleepTimer });
  }
  _checkCrossfade() {
    if (store.state.settings?.enableGaplessPlayback === true) return;
    const cf = Number(store.state.settings?.crossfadeSeconds) || 0;
    if (
      cf <= 0 ||
      !this._playing ||
      this._isPersonalFM ||
      this._repeatMode === 'one' ||
      this._sleepTimer?.mode === 'afterTrack'
    ) {
      return;
    }
    const dur =
      this._howler?.duration() || (this._currentTrack?.dt || 0) / 1000;
    const pos = typeof this._progress === 'number' ? this._progress : 0;
    if (!dur || dur < cf + 5) return;
    const remaining = dur - pos;
    const trackKey = `${this.currentTrackID}:${this.current}`;
    if (
      remaining > 0.3 &&
      remaining <= cf &&
      this._crossfadeTriggeredId !== trackKey
    ) {
      const [nextId] = this._getNextTrack();
      if (nextId === undefined) return;
      this._crossfadeTriggeredId = trackKey;
      this._crossfadeToNext(cf * 1000);
    }
  }
  _checkGapless() {
    if (
      store.state.settings?.enableGaplessPlayback !== true ||
      !this._playing ||
      !this._howler ||
      this._isPersonalFM ||
      this._repeatMode === 'one' ||
      this._sleepTimer?.mode === 'afterTrack'
    ) {
      this._clearGaplessTimer();
      return;
    }
    const dur = this._howler.duration() || 0;
    const pos = this._howler.seek();
    if (!dur || typeof pos !== 'number' || !Number.isFinite(pos)) return;
    const remaining = dur - pos;
    const trackKey = `${this.currentTrackID}:${this.current}`;
    if (
      remaining <= 0.04 ||
      remaining > 1.6 ||
      this._gaplessTriggeredKey === trackKey ||
      this._gaplessTimer
    ) {
      return;
    }
    const [nextId] = this._getNextTrack();
    if (nextId === undefined) return;
    if (
      !this._isPreloadedEntryValid(this._preloadedTrack, nextId) ||
      this._preloadedTrack.howler.state() !== 'loaded'
    ) {
      return;
    }
    // 提前 45ms 触发零淡入切换，桥接 Chromium HTML5 Audio 起播缓冲，实现无缝衔接
    const delayMs = Math.max(10, Math.round((remaining - 0.045) * 1000));
    const curHowler = this._howler;
    this._gaplessTimer = setTimeout(() => {
      this._gaplessTimer = null;
      if (
        !this._playing ||
        this._howler !== curHowler ||
        `${this.currentTrackID}:${this.current}` !== trackKey
      ) {
        return;
      }
      this._gaplessTriggeredKey = trackKey;
      if (!this._currentTrack?._local) {
        this._scrobble(this._currentTrack, 0, true);
      }
      // 让旧实例自然走完最后 ~50ms 再卸载，消除截断爆音
      this._outgoingHowler = curHowler;
      setTimeout(() => {
        this._destroyHowler(curHowler);
        if (this._outgoingHowler === curHowler) {
          this._outgoingHowler = null;
        }
      }, 120);
      this._playNextTrack(false, -1);
    }, delayMs);
  }
  _isWebAudioNeeded() {
    return (
      store.state.settings?.eqEnabled === true ||
      (store.state.settings?.loudnessNormalization || 'off') !== 'off'
    );
  }
  _computeNormGainDb(track) {
    const mode = store.state.settings?.loudnessNormalization || 'off';
    if (mode === 'off') return 0;
    const isAlbumContext =
      this._playlistSource?.type === 'album' && !this._shuffle;
    const activeLevel =
      this._audioSourceMeta?.level ||
      this._currentPlayContext?.actualLevel ||
      '';
    return computeTrackNormalizationDb(track, mode, {
      isAlbumContext,
      activeLevel,
    });
  }
  _ensureWebAudioAttachedForCurrent() {
    if (!this._howler) return;
    const eqEnabled = store.state.settings?.eqEnabled === true;
    const eqGains = store.state.settings?.eqGains;
    const normMode = store.state.settings?.loudnessNormalization || 'off';
    const normGainDb = this._computeNormGainDb(this._currentTrack);
    const node = this._howler?._sounds?.[0]?._node;
    const src = node?.src || '';
    const isSameOrigin =
      src.startsWith('blob:') ||
      src.startsWith(window.location.origin) ||
      src.startsWith('/');
    if (node && isSameOrigin) {
      audioEngine.attachAudioElement(
        node,
        eqEnabled,
        eqGains,
        normMode,
        normGainDb
      );
      if (this._playing) audioEngine.resume(node);
      else audioEngine.suspend();
    } else if (this.currentTrack?.id) {
      const pos = this.seek(null, false) || 0;
      const wasPlaying = this.playing;
      this._replaceCurrentTrackAudio(
        this.currentTrack,
        wasPlaying,
        false,
        UNPLAYABLE_CONDITION.PLAY_NEXT_TRACK,
        0,
        { resumeProgress: pos, stage: '正在启用音效处理…' }
      );
    }
  }
  updateLoudnessNormalization(mode) {
    const wasActive = audioEngine.isActive;
    const normGainDb = this._computeNormGainDb(this._currentTrack);
    audioEngine.updateNormalization(mode, normGainDb);
    const nowActive = audioEngine.isActive;
    if (nowActive !== wasActive) {
      this.clearPreloadedTrack();
    }
    if (nowActive && !wasActive && this._howler) {
      this._ensureWebAudioAttachedForCurrent();
    }
  }
  _notifyTrackChange(track) {
    if (typeof Notification === 'undefined' || !track?.id || !track?.name) {
      return;
    }
    const mode = store.state.settings?.trackChangeNotify || 'off';
    if (mode === 'off') return;
    if (
      mode === 'background' &&
      !document.hidden &&
      typeof document.hasFocus === 'function' &&
      document.hasFocus()
    ) {
      return;
    }
    const key = this._getScrobbleSessionKey(track.id);
    if (this._lastNotifiedTrackKey === key) return;
    this._lastNotifiedTrackKey = key;

    const artists = (track.ar || [])
      .map(a => a.name)
      .filter(Boolean)
      .join(' / ');
    const album = track.al?.name || '';
    const body = album && artists ? `${artists} · ${album}` : artists || album;
    const pic = track.al?.picUrl || '';
    const icon = pic
      ? pic.startsWith('/')
        ? `${window.location.origin}${pic}`
        : `${pic.replace(/^http:/, 'https:')}?param=128y128`
      : undefined;

    const showNotice = () => {
      try {
        const n = new Notification(track.name, {
          body,
          icon,
          silent: true,
          tag: 'yesplaymusic-now-playing',
        });
        n.onclick = () => {
          ipcRenderer?.send('restoreWindow');
          window.focus?.();
          n.close();
        };
      } catch (_) {
        /* ignore */
      }
    };

    if (Notification.permission === 'granted') {
      showNotice();
    } else if (Notification.permission === 'default') {
      Notification.requestPermission()
        .then(perm => {
          if (perm === 'granted') showNotice();
        })
        .catch(() => {});
    }
  }
  _crossfadeToNext(fadeMs) {
    const outgoing = this._howler;
    if (outgoing) {
      this._outgoingHowler = outgoing;
      try {
        outgoing.fade(this.volume, 0, fadeMs);
      } catch (_) {
        /* ignore */
      }
      setTimeout(() => {
        this._destroyHowler(outgoing);
        if (this._outgoingHowler === outgoing) {
          this._outgoingHowler = null;
        }
      }, fadeMs + 250);
    }
    this._playNextTrack(false, fadeMs);
  }
  updateEqualizer(enabled, gains) {
    const wasActive = audioEngine.isActive;
    audioEngine.update(enabled, gains);
    const nowActive = audioEngine.isActive;
    if (nowActive !== wasActive) {
      this.clearPreloadedTrack();
    }
    if (nowActive && !wasActive && this._howler) {
      this._ensureWebAudioAttachedForCurrent();
    }
  }
  _getNextTrack() {
    const next = this._reversed ? this.current - 1 : this.current + 1;

    if (this._playNextList.length > 0) {
      let trackID = this._playNextList[0];
      return [trackID, INDEX_IN_PLAY_NEXT];
    }

    // 循环模式开启，则重新播放当前模式下的相对的下一首
    if (this.repeatMode === 'on') {
      if (this._reversed && this.current === 0) {
        // 倒序模式，当前歌曲是第一首，则重新播放列表最后一首
        return [this.list[this.list.length - 1], this.list.length - 1];
      } else if (this.list.length === this.current + 1) {
        // 正序模式，当前歌曲是最后一首，则重新播放第一首
        return [this.list[0], 0];
      }
    }

    // 返回 [trackID, index]
    return [this.list[next], next];
  }
  _getPrevTrack() {
    const next = this._reversed ? this.current + 1 : this.current - 1;

    // 循环模式开启，则重新播放当前模式下的相对的下一首
    if (this.repeatMode === 'on') {
      if (this._reversed && this.current === 0) {
        // 倒序模式，当前歌曲是最后一首，则重新播放列表第一首
        return [this.list[0], 0];
      } else if (this.list.length === this.current + 1) {
        // 正序模式，当前歌曲是第一首，则重新播放列表最后一首
        return [this.list[this.list.length - 1], this.list.length - 1];
      }
    }

    // 返回 [trackID, index]
    return [this.list[next], next];
  }
  async _shuffleTheList(firstTrackID = this.currentTrackID) {
    let list = this._list.filter(tid => tid !== firstTrackID);
    if (firstTrackID === 'first') list = this._list;
    this._shuffledList = shuffle(list);
    if (firstTrackID !== 'first') this._shuffledList.unshift(firstTrackID);
  }
  _getScrobbleSource() {
    if (this._isPersonalFM) return 'fm';
    const type = this._playlistSource?.type;
    if (type === 'album') return 'album';
    if (type === 'artist') return 'artist';
    return 'list';
  }
  _getScrobbleSessionKey(trackId) {
    const seq =
      this._currentPlayContext &&
      String(this._currentPlayContext.trackId) === String(trackId)
        ? this._currentPlayContext.seq
        : 0;
    return `${trackId}:${seq}`;
  }
  _buildScrobblePayload(track, { action, time = 0, completed = false }) {
    const totalSec = Math.max(0, Math.round((track?.dt || 0) / 1000));
    const sourceId = String(
      this.playlistSource?.id || track?.al?.id || track?.id || ''
    );
    const bitrateKbps = Math.max(
      0,
      Math.round((Number(this._audioSourceMeta?.bitRate) || 0) / 1000)
    );
    const level =
      this._audioSourceMeta?.level ||
      this._currentPlayContext?.actualLevel ||
      '';
    return {
      id: Number(track.id) || 0,
      sourceid: sourceId,
      source: this._getScrobbleSource(),
      action,
      time: Math.max(0, Math.round(Number(time) || 0)),
      total: totalSec,
      end: completed ? 'playend' : 'interrupt',
      bitrate: bitrateKbps,
      level,
      fee: Number(track?.fee) || 0,
      vipType: String(store.state.data?.user?.vipType ?? ''),
    };
  }
  _reportStartPlay(track) {
    if (!track?.id || track._local || isLocalTrackId(track.id)) return;
    if (!isAccountLoggedIn()) return;
    const key = this._getScrobbleSessionKey(track.id);
    if (this._startedPlayKey === key) return;
    this._startedPlayKey = key;
    scrobble(
      this._buildScrobblePayload(track, {
        action: 'startplay',
        time: 0,
        completed: false,
      })
    ).catch(() => {});
  }
  flushScrobbleBeforeUnload() {
    const track = this._loadedTrack ?? this._currentTrack;
    if (!track?.id || track._local || isLocalTrackId(track.id)) return;
    if (!isAccountLoggedIn()) return;
    const sessionKey = this._getScrobbleSessionKey(track.id);
    if (this._lastScrobbledKey === sessionKey) return;
    const rawSeek = this._howler?.seek();
    const elapsed =
      typeof rawSeek === 'number' && Number.isFinite(rawSeek) && rawSeek > 0
        ? rawSeek
        : this._progress;
    const playedSec = Math.max(0, ~~(Number(elapsed) || 0));
    if (playedSec < 5) return;
    this._lastScrobbledKey = sessionKey;
    scrobbleBeacon(
      this._buildScrobblePayload(track, {
        action: 'play',
        time: playedSec,
        completed: false,
      })
    );
  }
  async _scrobble(track, time, completed = false) {
    if (!track?.id || track._local || isLocalTrackId(track.id)) return;
    const sessionKey = this._getScrobbleSessionKey(track.id);
    // 防止自然播完时 _nextTrackCallback 与紧随其后的 _replaceCurrentTrack 连续双发（第二次 time=0）
    if (this._lastScrobbledKey === sessionKey) {
      return;
    }
    const trackDuration = Math.max(0, Math.round((track.dt || 0) / 1000));
    const playedSec = completed
      ? trackDuration
      : Math.max(0, ~~(Number(time) || 0));
    // 未登录或播放不足 5 秒的快速切歌不上报网易云，减少无效打卡记录
    const shouldReportNetease =
      isAccountLoggedIn() && (completed || playedSec >= 5);
    const shouldReportLastfm =
      store.state.lastfm.key !== undefined &&
      (playedSec >= trackDuration / 2 || playedSec >= 240);

    if (!shouldReportNetease && !shouldReportLastfm) {
      return;
    }
    this._lastScrobbledKey = sessionKey;

    console.debug(
      `[debug][Player.js] scrobble track 👉 ${track.name} by ${track.ar?.[0]?.name || ''} 👉 time:${playedSec} completed: ${completed}`
    );
    if (shouldReportNetease) {
      scrobble(
        this._buildScrobblePayload(track, {
          action: 'play',
          time: playedSec,
          completed,
        })
      ).catch(() => {});
    }
    if (shouldReportLastfm) {
      const timestamp = ~~(new Date().getTime() / 1000) - playedSec;
      trackScrobble({
        artist: track.ar?.[0]?.name || '',
        track: track.name,
        timestamp,
        album: track.al?.name || '',
        trackNumber: track.no,
        duration: trackDuration,
      });
    }
  }
  _createPlayContext(trackId, track = null) {
    // 使用 markRaw + 递增原始序号 seq，避免 Vue 3 响应式 Proxy 包装导致引用比较失配
    return markRaw({
      seq: ++this._playRequestSeq,
      switchSeq: this._switchSeq,
      trackId,
      track,
      sourceType: '', // 'cache' | 'netease' | 'netease-outer' | 'lx' | 'unm' | 'local'
      requestedLevel: resolveTrackQualityLevel(
        store.state.settings?.musicQuality,
        track || this._currentTrack
      ),
      actualLevel: '',
      ext: '',
      autoplay: true,
      ifUnplayableThen: UNPLAYABLE_CONDITION.PLAY_NEXT_TRACK,
      crossfadeMs: 0,
      resumeProgress: 0,
      failedLevels: new Set(),
      cacheDeleted: false,
      lxTried: false,
      lxRefreshed: false,
      lxScriptId: '',
      lxGeneration: 0,
      unmTried: false,
      unmSource: '',
      bilibiliRefreshed: false,
      bilibiliFallbackTried: false,
      networkRetries: 0,
      playRetries: 0,
      recovering: false,
    });
  }
  _destroyHowler(howler) {
    if (!howler) return;
    try {
      const sounds = Array.isArray(howler._sounds)
        ? howler._sounds.slice()
        : [];
      for (const s of sounds) {
        const node = s?._node;
        if (node) {
          try {
            audioEngine.detachAudioElement(node);
            node._unlocked = false;
            node.pause?.();
            node.removeAttribute?.('src');
            node.load?.();
          } catch (_) {
            /* ignore */
          }
        }
      }
      howler.off();
      howler.unload();
    } catch (_) {
      /* ignore */
    }
  }
  _clearLoadWatchdog() {
    if (this._loadWatchdog) {
      clearTimeout(this._loadWatchdog);
      this._loadWatchdog = null;
    }
  }
  _cancelPendingSwitch(clearUi = false) {
    this._clearLoadWatchdog();
    if (this._pendingHowler) {
      const h = this._pendingHowler;
      this._pendingHowler = null;
      this._destroyHowler(h);
    }
    if (this._pendingBlobUrl) {
      try {
        URL.revokeObjectURL(this._pendingBlobUrl);
      } catch (_) {
        /* ignore */
      }
      this._pendingBlobUrl = null;
    }
    this._pendingContext = null;
    if (clearUi) {
      this._loading = false;
      this._pendingTrackId = null;
      this._loadingStage = '';
    }
  }
  _beginPendingTrack(id, stage = '正在加载歌曲…') {
    if (id === undefined || id === null) return;
    this._cancelPendingSwitch(false);
    this._loading = true;
    this._pendingTrackId = id;
    this._loadingStage = stage;
  }
  _handleUnplayableTrack(
    track,
    ifUnplayableThen = UNPLAYABLE_CONDITION.PLAY_NEXT_TRACK,
    switchSeq = this._switchSeq,
    toastMsg = ''
  ) {
    if (switchSeq !== this._switchSeq) return false;
    this._cancelPendingSwitch(true);
    const msg = toastMsg || `无法播放 ${track?.name || ''}`.trim();
    if (msg) store.dispatch('showToast', msg);
    this._consecutiveFailures += 1;
    if (this._consecutiveFailures >= MAX_CONSECUTIVE_FAILURES) {
      this._consecutiveFailures = 0;
      store.dispatch('showToast', '连续多首曲目无法播放，已停止自动切歌');
      return false;
    }
    switch (ifUnplayableThen) {
      case UNPLAYABLE_CONDITION.PLAY_NEXT_TRACK:
        this._playNextTrack(this.isPersonalFM, 0, true);
        break;
      case UNPLAYABLE_CONDITION.PLAY_PREV_TRACK:
        this.playPrevTrack(true);
        break;
      default:
        break;
    }
    return false;
  }
  async _recoverBilibiliSource(track, ctx, isStale, onStage) {
    const attempts = [
      ['bilibiliRefreshed', 'bilibili', 'Bilibili 音源链接失效，正在刷新…'],
      [
        'bilibiliFallbackTried',
        unmSourcesWithoutBilibili(),
        '正在匹配其他解灰音源…',
      ],
    ];
    for (const [flag, unmSources, stage] of attempts) {
      if (ctx[flag] || isStale()) continue;
      ctx[flag] = true;
      onStage?.(stage);
      const resolved = await this._resolveUnmSource(track, unmSources).catch(
        () => null
      );
      if (isStale()) {
        if (resolved?.blobUrl) URL.revokeObjectURL(resolved.blobUrl);
        return null;
      }
      if (resolved?.sourceUrl) return resolved;
    }
    return null;
  }
  async _handlePendingLoadError(errCode, howler, ctx) {
    if (
      this._pendingHowler !== howler ||
      !ctx ||
      ctx.switchSeq !== this._switchSeq
    ) {
      return;
    }
    if (ctx.recovering) return;
    ctx.recovering = true;
    this._clearLoadWatchdog();
    this._pendingHowler = null;
    this._destroyHowler(howler);
    if (this._pendingBlobUrl) {
      try {
        URL.revokeObjectURL(this._pendingBlobUrl);
      } catch (_) {
        /* ignore */
      }
      this._pendingBlobUrl = null;
    }

    const track = ctx.track;
    const switchSeq = ctx.switchSeq;
    const isStale = () => switchSeq !== this._switchSeq;

    try {
      if (!track?.id) {
        this._cancelPendingSwitch(true);
        return;
      }

      // 本地文件无云端降级源，直接给出原因并跳过
      if (track._local || isLocalTrackId(track.id)) {
        const msg =
          errCode === 3
            ? `无法播放本地文件 ${track.name || ''}: 音频解码失败`
            : `无法播放本地文件 ${track.name || ''}: 格式不受支持或文件不可读`;
        this._handleUnplayableTrack(
          track,
          ctx.ifUnplayableThen,
          switchSeq,
          msg.trim()
        );
        return;
      }

      if (ctx.sourceType === 'unm' && ctx.unmSource === 'bilibili') {
        const recovered = await this._recoverBilibiliSource(
          track,
          ctx,
          isStale,
          stage => (this._loadingStage = stage)
        );
        if (isStale()) return;
        if (recovered) {
          ctx.recovering = false;
          this._bufferPendingHowler(ctx, recovered);
          return;
        }
      }

      // 0. 偶发网络断流（code 1/2）：允许同源重试一次，避免无限循环
      if (
        !ctx.bilibiliFallbackTried &&
        (errCode === 1 || errCode === 2) &&
        ctx.networkRetries < 1
      ) {
        ctx.networkRetries += 1;
        this._loadingStage = '网络波动，正在重新连接…';
        const retried = await this._resolveTrackSource(track, {
          skipCache: ctx.cacheDeleted,
          levelOverride: ctx.actualLevel || null,
          skipLx: ctx.lxTried,
          skipUnm: ctx.unmTried,
        }).catch(() => null);
        if (isStale()) {
          if (retried?.blobUrl) URL.revokeObjectURL(retried.blobUrl);
          return;
        }
        if (retried?.sourceUrl) {
          ctx.recovering = false;
          this._bufferPendingHowler(ctx, retried);
          return;
        }
      }

      // 1. 缓存音源失败：清损坏缓存并重新在线拉取
      if (ctx.sourceType === 'cache' && !ctx.cacheDeleted) {
        ctx.cacheDeleted = true;
        this._loadingStage = '缓存损坏，正在重新拉取音源…';
        await deleteTrackSource(track.id).catch(() => {});
        const fresh = await this._resolveTrackSource(track, {
          skipCache: true,
          skipLx: true,
          skipUnm: true,
        }).catch(() => null);
        if (isStale()) {
          if (fresh?.blobUrl) URL.revokeObjectURL(fresh.blobUrl);
          return;
        }
        if (fresh?.sourceUrl) {
          ctx.recovering = false;
          this._bufferPendingHowler(ctx, fresh);
          return;
        }
      }

      // 2. 网易云高音质播放失败：逐档降级 hires -> lossless -> exhigh(320K)
      if (
        (ctx.sourceType === 'netease' || ctx.sourceType === 'cache') &&
        isAccountLoggedIn()
      ) {
        if (ctx.requestedLevel) ctx.failedLevels.add(ctx.requestedLevel);
        if (ctx.actualLevel) ctx.failedLevels.add(ctx.actualLevel);
        let nextLevel = getNextDowngradeLevel(
          ctx.failedLevels,
          ctx.actualLevel || ctx.requestedLevel
        );
        while (nextLevel) {
          ctx.failedLevels.add(nextLevel);
          const nextLabel = LEVEL_DISPLAY_LABELS[nextLevel] || nextLevel;
          this._loadingStage = `当前音质不可用，降级尝试 ${nextLabel}…`;
          const downgraded = await this._resolveTrackSource(track, {
            skipCache: true,
            skipLx: true,
            skipUnm: true,
            levelOverride: nextLevel,
          }).catch(() => null);
          if (isStale()) {
            if (downgraded?.blobUrl) URL.revokeObjectURL(downgraded.blobUrl);
            return;
          }
          if (downgraded?.sourceUrl) {
            store.dispatch(
              'showToast',
              `当前音质播放失败，已自动降级为 ${downgraded.audioSourceMeta?.label || nextLabel}`
            );
            ctx.recovering = false;
            this._bufferPendingHowler(ctx, downgraded);
            return;
          }
          nextLevel = getNextDowngradeLevel(ctx.failedLevels, nextLevel);
        }
      }

      // 3a. LX 代理短期 token / 链失效：允许同源刷新一次重新签发 /audio-proxy?token=...，再回退 UNM
      if (ctx.sourceType === 'lx' && !ctx.lxRefreshed) {
        ctx.lxRefreshed = true;
        ctx.lxTried = true;
        this._loadingStage = 'LX 音源链接失效，正在刷新…';
        const lxRefreshed = await this._resolveTrackSource(track, {
          skipCache: true,
          skipNetease: true,
          skipLx: false,
          skipUnm: true,
        }).catch(() => null);
        if (isStale()) {
          if (lxRefreshed?.blobUrl) URL.revokeObjectURL(lxRefreshed.blobUrl);
          return;
        }
        if (lxRefreshed?.sourceUrl) {
          ctx.recovering = false;
          this._bufferPendingHowler(ctx, lxRefreshed);
          return;
        }
      }

      // 3b. 官方音源耗尽：优先尝试 LX 自定义源（QuickJS 兜底）
      if (!ctx.lxTried) {
        ctx.lxTried = true;
        this._loadingStage = '正在通过 LX 自定义源解析…';
        const lxResolved = await this._resolveTrackSource(track, {
          skipCache: true,
          skipNetease: true,
          skipUnm: true,
        }).catch(() => null);
        if (isStale()) {
          if (lxResolved?.blobUrl) URL.revokeObjectURL(lxResolved.blobUrl);
          return;
        }
        if (lxResolved?.sourceUrl) {
          store.dispatch('showToast', '官方音源不可用，已通过 LX 自定义源播放');
          ctx.recovering = false;
          this._bufferPendingHowler(ctx, lxResolved);
          return;
        }
      }

      // 3b. LX 不可用时再回退 UNM 解灰源
      if (!ctx.unmTried) {
        ctx.unmTried = true;
        this._loadingStage = '正在解灰匹配音源…';
        const unmResolved = await this._resolveTrackSource(track, {
          skipCache: true,
          skipNetease: true,
          skipLx: true,
        }).catch(() => null);
        if (isStale()) {
          if (unmResolved?.blobUrl) URL.revokeObjectURL(unmResolved.blobUrl);
          return;
        }
        if (unmResolved?.sourceUrl) {
          store.dispatch('showToast', '官方音源不可用，已自动切换解灰源');
          ctx.recovering = false;
          this._bufferPendingHowler(ctx, unmResolved);
          return;
        }
      }

      // 4. 所有可用源耗尽
      const reason =
        errCode === 3
          ? '音频解码失败（已尝试降级与解灰）'
          : errCode === 'timeout'
            ? '音频缓冲超时（已尝试降级与解灰）'
            : '音源链接失效或格式不受支持（已尝试降级与解灰）';
      this._handleUnplayableTrack(
        track,
        ctx.ifUnplayableThen,
        switchSeq,
        `无法播放 ${track.name || ''}: ${reason}`.trim()
      );
    } finally {
      if (this._pendingContext?.seq === ctx.seq) {
        ctx.recovering = false;
      }
    }
  }
  async _handleMediaLoadError(errCode, howler) {
    if (this._howler !== howler) return;
    const track = this.currentTrack;
    if (!track?.id) return;

    if (
      !this._currentPlayContext ||
      this._currentPlayContext.trackId !== track.id
    ) {
      this._currentPlayContext = this._createPlayContext(track.id, track);
    }
    const ctx = this._currentPlayContext;
    const ctxSeq = ctx.seq;
    if (ctx.recovering) return;
    ctx.recovering = true;

    const resumeProgress = this.progress || 0;
    const shouldAutoplay = ctx.autoplay !== false;
    const switchSeq = this._switchSeq;
    const isStale = () =>
      this._switchSeq !== switchSeq ||
      this._howler !== howler ||
      this.currentTrackID !== track.id ||
      this._currentPlayContext?.seq !== ctxSeq;

    try {
      // 本地文件无云端降级源，直接给出准确原因并切歌
      if (track._local || isLocalTrackId(track.id)) {
        const msg =
          errCode === 3
            ? '无法播放本地文件: 音频解码失败'
            : '无法播放本地文件: 格式不受支持或文件已损坏';
        this._handleUnplayableTrack(
          track,
          UNPLAYABLE_CONDITION.PLAY_NEXT_TRACK,
          this._switchSeq,
          msg
        );
        return;
      }

      if (ctx.sourceType === 'unm' && ctx.unmSource === 'bilibili') {
        const recovered = await this._recoverBilibiliSource(
          track,
          ctx,
          isStale
        );
        if (isStale()) return;
        if (recovered) {
          ctx.unmSource = recovered.unmSource || '';
          ctx.ext = recovered.ext || '';
          ctx.recovering = false;
          this._audioSourceMeta = recovered.audioSourceMeta;
          this._replaceBlobRecords(recovered.blobUrl);
          this._playAudioSource(recovered.sourceUrl, ctx.autoplay !== false);
          this._seekHowler(resumeProgress, { explicit: false });
          return;
        }
      }

      // 1. 若当前播放来自 IndexedDB 缓存，先删除可能损坏/失效的缓存并重新在线拉取
      if (ctx.sourceType === 'cache' && !ctx.cacheDeleted) {
        ctx.cacheDeleted = true;
        console.warn(
          `[Player] 缓存音源播放失败(code ${errCode})，清理缓存并重新获取 id=${track.id}`
        );
        await deleteTrackSource(track.id).catch(() => {});
        const freshNetease = await this._getAudioSourceFromNetease(track).catch(
          () => null
        );
        if (
          track.id !== this.currentTrackID ||
          this._currentPlayContext?.seq !== ctxSeq
        ) {
          return;
        }
        if (freshNetease) {
          ctx.recovering = false;
          this._playAudioSource(freshNetease, shouldAutoplay);
          if (resumeProgress > 1) this._howler?.seek(resumeProgress);
          return;
        }
      }

      // 2. 网易云高音质（Hi-Res / FLAC）播放失败：自动逐档降级 hires -> lossless -> exhigh(320K)
      if (
        (ctx.sourceType === 'netease' || ctx.sourceType === 'cache') &&
        isAccountLoggedIn()
      ) {
        if (ctx.requestedLevel) ctx.failedLevels.add(ctx.requestedLevel);
        if (ctx.actualLevel) ctx.failedLevels.add(ctx.actualLevel);

        let nextLevel = getNextDowngradeLevel(
          ctx.failedLevels,
          ctx.actualLevel || ctx.requestedLevel
        );
        while (nextLevel) {
          ctx.failedLevels.add(nextLevel);
          console.warn(
            `[Player] 音源播放失败(code ${errCode})，自动降级尝试 level=${nextLevel} id=${track.id}`
          );
          const downgraded = await this._getAudioSourceFromNetease(track, {
            levelOverride: nextLevel,
          }).catch(() => null);
          if (
            track.id !== this.currentTrackID ||
            this._currentPlayContext?.seq !== ctxSeq
          ) {
            return;
          }
          if (downgraded) {
            const downgradedLabel =
              this._audioSourceMeta?.label ||
              LEVEL_DISPLAY_LABELS[nextLevel] ||
              nextLevel;
            store.dispatch(
              'showToast',
              `当前音质播放失败，已自动降级为 ${downgradedLabel}`
            );
            ctx.recovering = false;
            this._playAudioSource(downgraded, shouldAutoplay);
            if (resumeProgress > 1) this._howler?.seek(resumeProgress);
            return;
          }
          nextLevel = getNextDowngradeLevel(ctx.failedLevels, nextLevel);
        }
      }

      // 3a. LX 播放中途链接或短期代理 token 失效：允许同源刷新一次重新签发代理令牌，再回退 UNM
      if (ctx.sourceType === 'lx' && !ctx.lxRefreshed) {
        ctx.lxRefreshed = true;
        ctx.lxTried = true;
        console.warn(
          `[Player] LX 音源播放失败(code ${errCode})，刷新 LX 代理链接重试 id=${track.id}`
        );
        const lxSource = await this._getAudioSourceFromLxSource(track).catch(
          () => null
        );
        if (
          track.id !== this.currentTrackID ||
          this._currentPlayContext?.seq !== ctxSeq
        ) {
          return;
        }
        if (lxSource) {
          ctx.recovering = false;
          this._playAudioSource(lxSource, shouldAutoplay);
          if (resumeProgress > 1) this._howler?.seek(resumeProgress);
          return;
        }
      }

      // 3b. 降级无可用源或未登录外链失效：先尝试 LX 自定义源（QuickJS 兜底）
      if (!ctx.lxTried) {
        ctx.lxTried = true;
        console.warn(
          `[Player] 官方音源不可用(code ${errCode})，尝试 LX 自定义源 id=${track.id}`
        );
        const lxSource = await this._getAudioSourceFromLxSource(track).catch(
          () => null
        );
        if (
          track.id !== this.currentTrackID ||
          this._currentPlayContext?.seq !== ctxSeq
        ) {
          return;
        }
        if (lxSource) {
          store.dispatch('showToast', '官方音源播放失败，已切换 LX 自定义源');
          ctx.recovering = false;
          this._playAudioSource(lxSource, shouldAutoplay);
          if (resumeProgress > 1) this._howler?.seek(resumeProgress);
          return;
        }
      }

      // 3b. LX 不可用时回退 UNM 解灰源
      if (!ctx.unmTried) {
        ctx.unmTried = true;
        console.warn(
          `[Player] 官方音源不可用(code ${errCode})，尝试回退解灰源 id=${track.id}`
        );
        const unmSource = await this._getAudioSourceFromUnblockMusic(
          track
        ).catch(() => null);
        if (
          track.id !== this.currentTrackID ||
          this._currentPlayContext?.seq !== ctxSeq
        ) {
          return;
        }
        if (unmSource) {
          store.dispatch('showToast', '官方音源播放失败，已自动切换解灰源');
          ctx.recovering = false;
          this._playAudioSource(unmSource, shouldAutoplay);
          if (resumeProgress > 1) this._howler?.seek(resumeProgress);
          return;
        }
      }

      // 4. 所有可用源均已耗尽，提示准确原因并切下一首
      const reason =
        errCode === 3
          ? '音频解码失败（已尝试降级与解灰）'
          : '音源链接失效或格式不受支持（已尝试降级与解灰）';
      this._handleUnplayableTrack(
        track,
        UNPLAYABLE_CONDITION.PLAY_NEXT_TRACK,
        this._switchSeq,
        `无法播放 ${track.name || ''}: ${reason}`.trim()
      );
    } finally {
      if (this._currentPlayContext?.seq === ctxSeq) {
        ctx.recovering = false;
      }
    }
  }
  _unloadActiveHowlers(crossfadeMs = 0) {
    this._clearGaplessTimer();
    if (crossfadeMs > 0 || crossfadeMs < 0) return;
    if (this._outgoingHowler) {
      const out = this._outgoingHowler;
      this._outgoingHowler = null;
      this._destroyHowler(out);
    }
    if (this._howler) {
      const cur = this._howler;
      this._howler = null;
      this._destroyHowler(cur);
    }
  }
  _getPlayUrl(source, eqEnabled) {
    if (
      eqEnabled &&
      process.env.IS_TAURI &&
      typeof source === 'string' &&
      /^https?:\/\//i.test(source) &&
      !source.startsWith(window.location.origin)
    ) {
      return `/audio-proxy?url=${encodeURIComponent(source)}`;
    }
    return source;
  }
  _getHowlerFormat(ext) {
    return ext && HOWLER_SAFE_FORMATS.has(ext) && Howler.codecs(ext)
      ? [ext]
      : ['mp3'];
  }
  _replaceBlobRecords(newBlobUrl = null, deferMs = 0) {
    const staleUrls = this.createdBlobRecords.filter(
      url => url && url !== newBlobUrl
    );
    this.createdBlobRecords = newBlobUrl ? [newBlobUrl] : [];
    if (!staleUrls.length) return;
    const revokeAll = () => {
      for (const url of staleUrls) {
        try {
          URL.revokeObjectURL(url);
        } catch (_) {
          /* ignore */
        }
      }
    };
    if (deferMs > 0) {
      setTimeout(revokeAll, deferMs + 500);
    } else {
      revokeAll();
    }
  }
  _activateHowler(
    howler,
    { autoplay = true, crossfadeMs = 0, eqEnabled = false } = {}
  ) {
    // 清除预加载待命阶段挂载的静默回调，避免重复绑定
    howler.off('end');
    howler.off('loaderror');
    howler.off('playerror');
    howler.volume(crossfadeMs > 0 ? 0 : this.volume);

    howler.on('end', () => {
      // 仅当前活跃实例才响应 end（切歌后旧实例可能仍异步触发）
      if (this._howler !== howler) return;
      // 若用户正在等待另一首新歌缓冲，旧歌自然播完时仅停止旧歌，不劫持用户目标切歌
      if (this._loading) {
        this._setPlaying(false);
        return;
      }
      // 试听片段 / 损坏文件常在几秒内触发 end；过短则先尝试重载音源
      const played = howler.seek() || 0;
      const duration = howler.duration() || 0;
      const expected = (this.currentTrack?.dt || 0) / 1000;
      const tooShort =
        !this.currentTrack?._local &&
        ((duration > 0 && duration < 45 && expected > 90) ||
          (played > 0 && played < 20 && expected > 60));
      if (tooShort) {
        console.warn('[Player] 音频过早结束，尝试重载音源', {
          played,
          duration,
          expected,
          id: this.currentTrackID,
        });
        this._replaceCurrentTrackAudio(this.currentTrack, true, false).then(
          replaced => {
            if (!replaced) this._nextTrackCallback();
          }
        );
        return;
      }
      this._nextTrackCallback();
    });

    this._howler = howler;

    // Android 端由 Chromium WebView 独占管理 AudioFocus；若外部应用/来电抢占焦点触发原生 pause，同步回播放状态
    if (mobileState.isMobile && isAndroidEnv()) {
      const audioNode = howler._sounds?.[0]?._node;
      if (audioNode && !audioNode.__ypmAndroidPauseBound) {
        audioNode.__ypmAndroidPauseBound = true;
        audioNode.addEventListener('pause', () => {
          if (this._howler !== howler || this._loading) return;
          if (Date.now() < (this._seekGraceUntil || 0)) return;
          if (audioNode.paused && !audioNode.ended && this._playing) {
            this._setPlaying(false);
          }
        });
      }
      if (audioNode && !audioNode.__ypmAudioEnginePlayBound) {
        audioNode.__ypmAudioEnginePlayBound = true;
        const resume = () => {
          if (this._howler === howler && !audioNode.paused) {
            audioEngine.resume(audioNode);
          }
        };
        audioNode.addEventListener('play', resume);
        audioNode.addEventListener('playing', resume);
      }
    }

    // 挂载 10 段 Web Audio EQ + 响度归一化（两者皆关闭时直通零开销）
    const normMode = store.state.settings?.loudnessNormalization || 'off';
    const needsWebAudio = eqEnabled || normMode !== 'off';
    if (needsWebAudio) {
      const node = howler._sounds?.[0]?._node;
      if (node) {
        audioEngine.attachAudioElement(
          node,
          store.state.settings?.eqEnabled === true,
          store.state.settings?.eqGains,
          normMode,
          this._computeNormGainDb(this._currentTrack)
        );
        if (!autoplay && !this._playing) audioEngine.suspend();
      }
    }

    howler.on('loaderror', (_, errCode) => {
      if (this._howler !== howler) return;
      // https://developer.mozilla.org/en-US/docs/Web/API/MediaError/code
      // code 3: MEDIA_ERR_DECODE, code 4: MEDIA_ERR_SRC_NOT_SUPPORTED
      const ctx = this._currentPlayContext;
      const retries = ctx?.networkRetries || 0;
      if (
        ctx?.unmSource === 'bilibili' ||
        ctx?.bilibiliFallbackTried ||
        errCode === 3 ||
        errCode === 4 ||
        typeof errCode === 'string' ||
        retries >= 1
      ) {
        this._handleMediaLoadError(errCode, howler);
      } else {
        if (ctx) ctx.networkRetries = retries + 1;
        const t = this.progress;
        this._replaceCurrentTrackAudio(
          this.currentTrack,
          true,
          false,
          UNPLAYABLE_CONDITION.PLAY_NEXT_TRACK,
          0,
          { resumeProgress: t, stage: '网络波动，正在重新连接…' }
        );
      }
    });
    howler.on('playerror', () => {
      if (this._howler !== howler) return;
      const ctx = this._currentPlayContext;
      const retries = ctx?.playRetries || 0;
      if (
        ctx?.unmSource === 'bilibili' ||
        ctx?.bilibiliFallbackTried ||
        retries >= 1
      ) {
        this._handleMediaLoadError(4, howler);
        return;
      }
      if (ctx) ctx.playRetries = retries + 1;
      const t = this.progress;
      this._replaceCurrentTrackAudio(
        this.currentTrack,
        true,
        false,
        UNPLAYABLE_CONDITION.PLAY_NEXT_TRACK,
        0,
        { resumeProgress: t, stage: '播放中断，正在重试…' }
      );
    });
    if (autoplay) {
      this.play(crossfadeMs);
      if (this._currentTrack.name) {
        setTitle(this._currentTrack);
      }
      setTrayLikeState(store.state.liked.songs.includes(this.currentTrack.id));
    }
    this.setOutputDevice();
  }
  _playAudioSource(source, autoplay = true, crossfadeMs = 0) {
    // 仅释放当前/淡出实例，避免全局 Howler.unload() 误杀后台预加载的待命实例
    this._unloadActiveHowlers(crossfadeMs);
    this._crossfadeTriggeredId = null;
    if (this._currentPlayContext) {
      this._currentPlayContext.autoplay = autoplay;
    }

    // 开启 10 段均衡器或音量均衡时，外部 HTTP(S) 音源走同源 /audio-proxy 避免 Web Audio CORS 限制
    const eqEnabled = this._isWebAudioNeeded();
    const playUrl = this._getPlayUrl(source, eqEnabled);
    const howlerFormat = this._getHowlerFormat(this._currentPlayContext?.ext);

    // 隔离全新 Audio 实例（禁用 Howler LIFO 池回收），防止失败/CORS 污染后续本地或在线曲目
    const howler = createIsolatedHowl(
      {
        src: [playUrl],
        html5: true,
        preload: true,
        volume: crossfadeMs > 0 ? 0 : this.volume,
        format: howlerFormat,
      },
      eqEnabled
    );
    this._activateHowler(howler, { autoplay, crossfadeMs, eqEnabled });
  }
  async _readAudioSourceHeader(source) {
    if (!source) return null;
    if (typeof Blob !== 'undefined' && source instanceof Blob) {
      return source.slice(0, Math.min(source.size, 65536)).arrayBuffer();
    }
    return source;
  }
  _createTypedAudioBlobURL(data, mime = '') {
    // 磁盘托管 Blob 直接零拷贝挂接 ObjectURL，兼容历史 ArrayBuffer 缓存
    if (typeof Blob !== 'undefined' && data instanceof Blob) {
      const typed =
        mime && data.type !== mime ? data.slice(0, data.size, mime) : data;
      return URL.createObjectURL(typed);
    }
    const blobOptions = mime ? { type: mime } : undefined;
    return URL.createObjectURL(new Blob([data], blobOptions));
  }
  _getAudioSourceBlobURL(data, mime = '') {
    // 构造 Blob 时显式携带真实 MIME，避免 WebView2 / Chromium 对无类型 Blob 触发 MEDIA_ERR_SRC_NOT_SUPPORTED
    const source = this._createTypedAudioBlobURL(data, mime);
    this._replaceBlobRecords(source, 0);
    return source;
  }
  _sourceQualityRequest(
    track,
    { levelOverride = null, prefetch = false } = {}
  ) {
    const activeOverride =
      !prefetch &&
      String(this._trackQualityOverride?.trackId) === String(track.id)
        ? this._trackQualityOverride?.level
        : null;
    const override = levelOverride || activeOverride;
    return {
      requestedLevel: override
        ? resolveQualityLevel(override)
        : resolveTrackQualityLevel(store.state.settings?.musicQuality, track),
      override,
    };
  }
  _isSourceCacheQualityCompatible(record, { requestedLevel, override }) {
    if (record.from?.startsWith('unm:')) return !override;
    const level = String(record.level || '')
      .trim()
      .toLowerCase();
    if (level) return level === requestedLevel;
    if (override) return false;
    const targetBitRate = Number(LEVEL_TO_BR[requestedLevel]);
    const cachedBitRate = Number(record.bitRate);
    // 旧记录没有档位，只有两边的码率都已知时才做粗略比对。
    return (
      !targetBitRate ||
      !cachedBitRate ||
      Math.abs(cachedBitRate - targetBitRate) <= targetBitRate * 0.1
    );
  }
  async _getAudioSourceFromCache(track, options = {}) {
    const { prefetch = false } = options;
    const { id } = track;
    const t = await getTrackSource(id);
    if (
      !t?.source ||
      this._isLxCacheStale(t) ||
      !this._isSourceCacheQualityCompatible(
        t,
        this._sourceQualityRequest(track, options)
      )
    )
      return null;
    // 过小的缓存几乎一定是试听片段/失败半包，黑胶 VIP 也该丢弃重拉
    // 完整 320k 约 2.4MB/分钟；小于 200KB 直接视为无效
    const size = t.source.size ?? t.source.byteLength ?? (t.source.length || 0);
    if (size > 0 && size < 200 * 1024) {
      console.warn(`[Player] 丢弃过短音源缓存 id=${id} size=${size}`);
      deleteTrackSource(id).catch(() => {});
      return null;
    }

    // 仅读头部 64KB 校验魔数，拦截历史写入的 HTML/JSON 坏包，不把整首 FLAC 拉进 JS 堆
    const headerBuf = await this._readAudioSourceHeader(t.source);
    const magic = detectAudioMagic(headerBuf);
    if (!magic.valid) {
      console.warn(
        `[Player] 丢弃损坏/非音频缓存 id=${id} reason=${magic.reason}`
      );
      deleteTrackSource(id).catch(() => {});
      return null;
    }

    // 预缓存下一首若已命中有效缓存，直接结束，不创建/吊销当前曲目的 Blob URL，也不污染当前音质标记
    if (prefetch) {
      return 'cached';
    }

    const mime = t.mime || magic.mime || extToAudioMime(t.ext) || '';
    const ext = t.ext || magic.ext || mimeToAudioExt(mime) || '';
    this._audioSourceMeta = formatQualityBadge(
      t.from || 'netease',
      t.bitRate,
      ext,
      t.level || ''
    );
    if (
      this._currentPlayContext &&
      String(this._currentPlayContext.trackId) === String(id)
    ) {
      this._currentPlayContext.sourceType = 'cache';
      this._currentPlayContext.actualLevel = t.level || '';
      this._currentPlayContext.ext = ext;
    }
    // 命中旧版 ArrayBuffer 缓存时懒迁移回磁盘 Blob，后续播放不再占用渲染进程 JS 堆
    if (typeof Blob !== 'undefined' && !(t.source instanceof Blob)) {
      const migratedBlob = new Blob(
        [t.source],
        mime ? { type: mime } : undefined
      );
      migrateTrackSourceToBlob(t, migratedBlob, mime, ext);
      return this._getAudioSourceBlobURL(migratedBlob, mime);
    }
    return this._getAudioSourceBlobURL(t.source, mime);
  }
  _isTrialSongUrl(info) {
    if (!info) return true;
    // 明确试听片段
    if (info.freeTrialInfo != null) return true;
    // 部分接口用 privilege 标记试听消耗
    const ftp = info.freeTrialPrivilege;
    if (ftp && (ftp.resConsumable === true || ftp.userConsumable === true)) {
      // 黑胶 VIP 正常全曲时这两项多为 false；true 表示仍是试听策略
      return true;
    }
    // type === 1 在部分版本表示试听；仅当同时没有正常 br 时才判试听
    // 不单靠 type，避免 VIP 正常返回被误杀
    return false;
  }
  _getAudioSourceFromNetease(track, options = {}) {
    const { levelOverride = null, prefetch = false } = options;
    if (isAccountLoggedIn()) {
      const { requestedLevel } = this._sourceQualityRequest(track, options);
      const cacheVersion = getSourceCacheVersion(track.id);
      return getMP3(track.id, requestedLevel).then(result => {
        // API 失败时 result 可能为 undefined（修复 reject 后更常见）
        const info = result?.data?.[0];
        if (!info?.url) return null;
        if (this._isTrialSongUrl(info)) {
          console.warn(
            `[Player] 跳过试听片段 id=${track.id}`,
            info.freeTrialInfo || info.freeTrialPrivilege
          );
          return null;
        }
        const source = String(info.url).replace(/^http:/, 'https:');
        const actualExt = normalizeExt(info.type) || extractExtFromUrl(source);
        const actualLevel = String(info.level || '')
          .trim()
          .toLowerCase();

        if (!prefetch) {
          this._audioSourceMeta = formatQualityBadge(
            'netease',
            info.br,
            actualExt,
            actualLevel
          );
          if (
            this._currentPlayContext &&
            this._currentPlayContext.trackId === track.id
          ) {
            this._currentPlayContext.sourceType = 'netease';
            this._currentPlayContext.requestedLevel = requestedLevel;
            this._currentPlayContext.actualLevel =
              actualLevel || requestedLevel;
            this._currentPlayContext.ext = actualExt;
          }
        }
        // 仅缓存确认非试听的完整音源，附带真实格式与档位
        if (store.state.settings.automaticallyCacheSongs) {
          cacheTrackSource(track, source, info.br, 'netease', {
            ext: actualExt,
            level: actualLevel,
            cacheVersion,
          }).catch(() => {});
        }
        return source;
      });
    } else {
      if (levelOverride) {
        return Promise.resolve(null);
      }
      return new Promise(resolve => {
        if (!prefetch) {
          this._audioSourceMeta = formatQualityBadge(
            'netease',
            128000,
            'mp3',
            'standard'
          );
          if (
            this._currentPlayContext &&
            this._currentPlayContext.trackId === track.id
          ) {
            this._currentPlayContext.sourceType = 'netease-outer';
            this._currentPlayContext.requestedLevel = 'standard';
            this._currentPlayContext.actualLevel = 'standard';
            this._currentPlayContext.ext = 'mp3';
          }
        }
        resolve(`https://music.163.com/song/media/outer/url?id=${track.id}`);
      });
    }
  }
  _isLxCacheStale(cached) {
    if (!cached || !String(cached.from || '').startsWith('lx:')) return false;
    const lxCfg = store.state.lxSourceState?.config;
    const lxRt = store.state.lxSourceState?.runtime;
    if (!lxCfg?.enabled || !lxCfg?.activeScriptId) return true;
    if (cached.lxScriptId && cached.lxScriptId !== lxCfg.activeScriptId) {
      return true;
    }
    if (
      cached.lxScriptVersion &&
      lxRt?.scriptId === cached.lxScriptId &&
      lxRt?.scriptVersion &&
      cached.lxScriptVersion !== lxRt.scriptVersion
    ) {
      return true;
    }
    return false;
  }
  async _getAudioSourceFromLxSource(track, options = {}) {
    const { prefetch = false } = options;
    if (process.env.IS_TAURI !== true) return null;
    const lxCfg = store.state.lxSourceState?.config;
    if (!lxCfg || lxCfg.enabled === false || !lxCfg.activeScriptId) {
      return null;
    }
    const { requestedLevel } = this._sourceQualityRequest(track, options);
    const cacheVersion = getSourceCacheVersion(track.id);

    const res = await lxResolveMusicUrl(track, requestedLevel, prefetch).catch(
      () => null
    );
    if (!res?.url) return null;

    // 优先走受控短期 token 同源代理，兼顾 SSRF 校验、nosniff 与 Web Audio EQ 零 CORS 障碍
    const playUrl = resolveAudioProxyUrl(res.proxyUrl || res.url);
    const lxFrom = `lx:${res.scriptName || 'LX'}`;
    const ext = normalizeExt(res.ext) || extractExtFromUrl(res.url) || 'mp3';
    const bitRate = Number(res.bitRate) || 320000;
    const actualLevel = String(res.level || '').toLowerCase();

    if (store.state.settings.automaticallyCacheSongs) {
      cacheTrackSource(track, playUrl, bitRate, lxFrom, {
        ext,
        level: actualLevel,
        lxScriptId: res.scriptId || '',
        lxScriptVersion: res.scriptVersion || '',
        cacheVersion,
      }).catch(() => {});
    }

    if (!prefetch) {
      this._audioSourceMeta = formatQualityBadge(
        lxFrom,
        bitRate,
        ext,
        actualLevel
      );
      if (
        this._currentPlayContext &&
        this._currentPlayContext.trackId === track.id
      ) {
        this._currentPlayContext.sourceType = 'lx';
        this._currentPlayContext.requestedLevel = requestedLevel;
        this._currentPlayContext.actualLevel = actualLevel || requestedLevel;
        this._currentPlayContext.ext = ext;
        this._currentPlayContext.lxTried = true;
        this._currentPlayContext.lxScriptId = res.scriptId || '';
        this._currentPlayContext.lxGeneration =
          Number(res.generation) ||
          Number(store.state.lxSourceState?.runtime?.generation) ||
          0;
      }
    }
    return playUrl;
  }
  async _getAudioSourceFromUnblockMusic(track, options = {}) {
    const { prefetch = false } = options;
    console.debug(`[debug][Player.js] _getAudioSourceFromUnblockMusic`);

    if (
      (process.env.IS_ELECTRON !== true && process.env.IS_TAURI !== true) ||
      store.state.settings.enableUnblockNeteaseMusic === false
    ) {
      return null;
    }

    /**
     *
     * @param {string=} searchMode
     * @returns {import("@unblockneteasemusic/rust-napi").SearchMode}
     */
    const determineSearchMode = searchMode => {
      /**
       * FastFirst = 0
       * OrderFirst = 1
       */
      switch (searchMode) {
        case 'fast-first':
          return 0;
        case 'order-first':
          return 1;
        default:
          return 0;
      }
    };

    const cacheVersion = getSourceCacheVersion(track.id);
    const retrieveSongInfo = await ipcRenderer.invoke(
      'unblock-music',
      store.state.settings.unmSource,
      track,
      {
        enableFlac: store.state.settings.unmEnableFlac || null,
        proxyUri: store.state.settings.unmProxyUri || null,
        searchMode: determineSearchMode(store.state.settings.unmSearchMode),
        config: {
          'joox:cookie': store.state.settings.unmJooxCookie || null,
          'qq:cookie': store.state.settings.unmQQCookie || null,
          // 仅 basename 白名单；完整校验在 Rust unm::sanitize_ytdl_exe
          'ytdl:exe': sanitizeYtDlExe(store.state.settings.unmYtDlExe) || null,
        },
      }
    );

    if (!retrieveSongInfo?.url) {
      return null;
    }

    const unmFrom = `unm:${retrieveSongInfo.source || 'unm'}`;

    if (retrieveSongInfo.source === 'bilibili') {
      const source = resolveBilibiliSource(
        track,
        retrieveSongInfo.url,
        unmFrom,
        cacheVersion
      );
      if (!source) {
        console.warn('[Player] Bilibili 解灰返回非音频内容，跳过');
        return null;
      }
      const { sourceUrl, buffer, mime, ext } = source;
      if (prefetch) return sourceUrl || 'cached';

      this._audioSourceMeta = formatQualityBadge(unmFrom, 128000, ext);
      if (
        this._currentPlayContext &&
        this._currentPlayContext.trackId === track.id
      ) {
        this._currentPlayContext.sourceType = 'unm';
        this._currentPlayContext.unmSource = sourceUrl ? 'bilibili' : '';
        this._currentPlayContext.ext = ext;
        this._currentPlayContext.unmTried = true;
      }
      return sourceUrl || this._getAudioSourceBlobURL(buffer, mime);
    }

    const ext = extractExtFromUrl(retrieveSongInfo.url);
    if (store.state.settings.automaticallyCacheSongs) {
      cacheTrackSource(track, retrieveSongInfo.url, 128000, unmFrom, {
        ext,
        cacheVersion,
      }).catch(() => {});
    }

    if (prefetch) {
      return retrieveSongInfo.url;
    }

    this._audioSourceMeta = formatQualityBadge(unmFrom, 128000, ext);
    if (
      this._currentPlayContext &&
      this._currentPlayContext.trackId === track.id
    ) {
      this._currentPlayContext.sourceType = 'unm';
      this._currentPlayContext.unmSource = '';
      this._currentPlayContext.ext = ext;
      this._currentPlayContext.unmTried = true;
    }
    return retrieveSongInfo.url;
  }
  _getAudioSource(track, options = {}) {
    const { prefetch = false } = options;
    if (track?._local || isLocalTrackId(track?.id)) {
      if (!prefetch) {
        this._audioSourceMeta = formatQualityBadge(
          'local',
          (track._bitrate || 0) * 1000,
          track._ext
        );
        if (
          this._currentPlayContext &&
          this._currentPlayContext.trackId === track.id
        ) {
          this._currentPlayContext.sourceType = 'local';
          this._currentPlayContext.ext = normalizeExt(track._ext);
        }
      }
      return Promise.resolve(`/local/audio?id=${encodeURIComponent(track.id)}`);
    }
    return this._getAudioSourceFromCache(track, { prefetch })
      .then(source => {
        return source ?? this._getAudioSourceFromNetease(track, { prefetch });
      })
      .catch(err => {
        console.warn('[Player] 获取网易云音源失败，尝试自定义源与解灰', err);
        return null;
      })
      .then(source => {
        return source ?? this._getAudioSourceFromLxSource(track, { prefetch });
      })
      .catch(() => null)
      .then(source => {
        return (
          source ?? this._getAudioSourceFromUnblockMusic(track, { prefetch })
        );
      })
      .catch(err => {
        console.warn('[Player] 获取音源失败', err);
        return null;
      });
  }
  _getUpcomingTrackID() {
    if (this._isPersonalFM) {
      const fmNextId = this._personalFMNextTrack?.id;
      if (!fmNextId || fmNextId == this._personalFMTrack?.id) {
        return undefined;
      }
      return fmNextId;
    }
    if (this._repeatMode === 'one') return undefined;
    const [nextId] = this._getNextTrack();
    return nextId;
  }
  _disposePreloadedEntry(entry) {
    if (!entry) return;
    if (entry.howler) {
      this._destroyHowler(entry.howler);
    }
    if (entry.blobUrl) {
      try {
        URL.revokeObjectURL(entry.blobUrl);
      } catch (_) {
        /* ignore */
      }
    }
  }
  clearPreloadedTrack(bumpSeq = true) {
    if (bumpSeq) {
      this._preloadSeq += 1;
    }
    this._preloadAttemptedKey = '';
    if (this._preloadedTrack) {
      const stale = this._preloadedTrack;
      this._preloadedTrack = null;
      this._disposePreloadedEntry(stale);
    }
  }
  _invalidatePreloadIfNeeded() {
    const nextId = this._getUpcomingTrackID();
    if (this._preloadedTrack && this._preloadedTrack.trackId !== nextId) {
      this.clearPreloadedTrack();
    } else {
      this._preloadAttemptedKey = '';
    }
  }
  _isPreloadedEntryValid(entry, targetId) {
    if (!entry || entry.trackId !== targetId || entry.failed) return false;
    if (!entry.howler || entry.howler.state() === 'unloaded') return false;
    const eqEnabled = this._isWebAudioNeeded();
    if (entry.eqEnabled !== eqEnabled) return false;
    const isLocal = entry.contextSnapshot?.sourceType === 'local';
    if (!isLocal) {
      const qualityKey = String(store.state.settings?.musicQuality ?? 'auto');
      if (entry.qualityKey !== qualityKey) return false;
      if (
        !entry.blobUrl &&
        Date.now() - entry.createdAt >= PRELOAD_URL_TTL_MS
      ) {
        return false;
      }
      // LX 预加载条目需与当前启用状态、运行态就绪、脚本 ID 与运行时世代全部严格一致
      if (
        entry.contextSnapshot?.sourceType === 'lx' ||
        entry.contextSnapshot?.lxScriptId
      ) {
        const lxCfg = store.state.lxSourceState?.config;
        const lxRt = store.state.lxSourceState?.runtime;
        if (!lxCfg?.enabled || !lxCfg?.activeScriptId) return false;
        if (lxRt?.status !== 'ready' || lxRt?.scriptId !== lxCfg.activeScriptId)
          return false;
        if (entry.contextSnapshot.lxScriptId !== lxCfg.activeScriptId) {
          return false;
        }
        const entryGen = Number(entry.contextSnapshot.lxGeneration) || 0;
        const runtimeGen = Number(lxRt?.generation) || 0;
        if (entryGen <= 0 || runtimeGen <= 0 || entryGen !== runtimeGen) {
          return false;
        }
      }
    }
    return true;
  }
  _takePreloadedTrack(targetId) {
    if (this._isPreloadedEntryValid(this._preloadedTrack, targetId)) {
      const entry = this._preloadedTrack;
      this._preloadedTrack = null;
      this._preloadSeq += 1;
      this._preloadAttemptedKey = '';
      return entry;
    }
    if (this._preloadedTrack) {
      this.clearPreloadedTrack();
    }
    return null;
  }
  _promotePreloadedTrack(entry, autoplay = true, crossfadeMs = 0) {
    this._unloadActiveHowlers(crossfadeMs);
    this._crossfadeTriggeredId = null;
    this._progress = 0;
    this._audioSourceMeta = entry.audioSourceMeta;

    const ctx = this._createPlayContext(entry.trackId);
    ctx.autoplay = autoplay;
    ctx.sourceType = entry.contextSnapshot?.sourceType || '';
    ctx.requestedLevel =
      entry.contextSnapshot?.requestedLevel || ctx.requestedLevel;
    ctx.actualLevel = entry.contextSnapshot?.actualLevel || '';
    ctx.ext = entry.contextSnapshot?.ext || '';
    ctx.lxTried = Boolean(entry.contextSnapshot?.lxTried);
    ctx.lxScriptId = entry.contextSnapshot?.lxScriptId || '';
    ctx.lxGeneration = Number(entry.contextSnapshot?.lxGeneration) || 0;
    ctx.unmTried = Boolean(entry.contextSnapshot?.unmTried);
    ctx.unmSource = entry.contextSnapshot?.unmSource || '';
    this._currentPlayContext = ctx;

    this._replaceBlobRecords(entry.blobUrl || null, crossfadeMs);
    this._activateHowler(entry.howler, {
      autoplay,
      crossfadeMs,
      eqEnabled: entry.eqEnabled,
    });
    console.debug(
      `[debug][Player.js] promoted preloaded track 👉 ${entry.track?.name} (${entry.audioSourceMeta?.label || ''})`
    );
  }
  _prewarmTrackCover(track, includeHiRes = false) {
    if (typeof Image === 'undefined') return;
    const pic = track?.al?.picUrl || '';
    if (!pic) return;
    if (pic.startsWith('/')) {
      const localImg = new Image();
      localImg.src = pic;
      return;
    }
    const httpsPic = pic.replace(/^http:/, 'https:');
    const img224 = new Image();
    img224.src = `${httpsPic}?param=224y224`;
    if (includeHiRes || store.state.showLyrics) {
      const img512 = new Image();
      img512.src = `${httpsPic}?param=512y512`;
    }
  }
  async _resolveTrackSource(track, options = {}) {
    const {
      levelOverride = null,
      skipCache = false,
      skipNetease = false,
      skipLx = false,
      skipUnm = false,
      prefetch = false,
      onStage = null,
    } = options;
    if (!track?.id) return null;
    if (track._local || isLocalTrackId(track.id)) {
      const ext = normalizeExt(track._ext);
      return {
        sourceUrl: `/local/audio?id=${encodeURIComponent(track.id)}`,
        blobUrl: null,
        audioSourceMeta: formatQualityBadge(
          'local',
          (track._bitrate || 0) * 1000,
          track._ext
        ),
        sourceType: 'local',
        requestedLevel: '',
        actualLevel: '',
        ext,
        lxTried: false,
        unmTried: false,
      };
    }

    // 1. 优先查 IndexedDB 缓存（若来自已停用/切换的 LX 脚本则跳过陈旧缓存）
    if (!skipCache) {
      const cached = await getTrackSource(String(track.id)).catch(() => null);
      const quality = this._sourceQualityRequest(track, options);
      if (
        cached?.source &&
        !this._isLxCacheStale(cached) &&
        this._isSourceCacheQualityCompatible(cached, quality)
      ) {
        const size =
          cached.source.size ??
          cached.source.byteLength ??
          (cached.source.length || 0);
        const headerBuf = await this._readAudioSourceHeader(cached.source);
        const magic = detectAudioMagic(headerBuf);
        if ((size > 0 && size < 200 * 1024) || !magic.valid) {
          deleteTrackSource(track.id).catch(() => {});
        } else {
          const mime =
            cached.mime || magic.mime || extToAudioMime(cached.ext) || '';
          const ext = cached.ext || magic.ext || mimeToAudioExt(mime) || '';
          let blobSrc = cached.source;
          if (typeof Blob !== 'undefined' && !(blobSrc instanceof Blob)) {
            blobSrc = new Blob([blobSrc], mime ? { type: mime } : undefined);
            migrateTrackSourceToBlob(cached, blobSrc, mime, ext);
          }
          const blobUrl = this._createTypedAudioBlobURL(blobSrc, mime);
          return {
            sourceUrl: blobUrl,
            blobUrl,
            audioSourceMeta: formatQualityBadge(
              cached.from || 'netease',
              cached.bitRate,
              ext,
              cached.level || ''
            ),
            sourceType: 'cache',
            requestedLevel: quality.requestedLevel,
            actualLevel: cached.level || '',
            ext,
            lxScriptId: String(cached.from || '').startsWith('lx:')
              ? cached.lxScriptId || ''
              : '',
            lxGeneration: String(cached.from || '').startsWith('lx:')
              ? Number(store.state.lxSourceState?.runtime?.generation) || 0
              : 0,
            unmTried: false,
          };
        }
      }
    }

    // 2. 网易云官方音源（/api/song/url/v1 + 旧接口回退）
    if (!skipNetease) {
      onStage?.('正在获取音源…');
      if (isAccountLoggedIn()) {
        const { requestedLevel } = this._sourceQualityRequest(track, options);
        const cacheVersion = getSourceCacheVersion(track.id);
        const result = await getMP3(track.id, requestedLevel).catch(() => null);
        const info = result?.data?.[0];
        if (info?.url && !this._isTrialSongUrl(info)) {
          const sourceUrl = String(info.url).replace(/^http:/, 'https:');
          const actualExt =
            normalizeExt(info.type) || extractExtFromUrl(sourceUrl);
          const actualLevel = String(info.level || '')
            .trim()
            .toLowerCase();
          if (store.state.settings.automaticallyCacheSongs) {
            cacheTrackSource(track, sourceUrl, info.br, 'netease', {
              ext: actualExt,
              level: actualLevel,
              cacheVersion,
            }).catch(() => {});
          }
          return {
            sourceUrl,
            blobUrl: null,
            audioSourceMeta: formatQualityBadge(
              'netease',
              info.br,
              actualExt,
              actualLevel
            ),
            sourceType: 'netease',
            requestedLevel,
            actualLevel: actualLevel || requestedLevel,
            ext: actualExt,
            unmTried: false,
          };
        }
      } else if (!levelOverride) {
        return {
          sourceUrl: `https://music.163.com/song/media/outer/url?id=${track.id}`,
          blobUrl: null,
          audioSourceMeta: formatQualityBadge(
            'netease',
            128000,
            'mp3',
            'standard'
          ),
          sourceType: 'netease-outer',
          requestedLevel: 'standard',
          actualLevel: 'standard',
          ext: 'mp3',
          unmTried: false,
        };
      }
    }

    // 2.5 官方无可用源时优先尝试 LX 自定义音源（QuickJS 沙箱 wy 兜底）
    const lxCfg = store.state.lxSourceState?.config;
    if (
      !skipLx &&
      process.env.IS_TAURI === true &&
      lxCfg?.enabled !== false &&
      lxCfg?.activeScriptId
    ) {
      onStage?.('正在通过 LX 自定义源解析…');
      const { requestedLevel } = this._sourceQualityRequest(track, options);
      const cacheVersion = getSourceCacheVersion(track.id);
      const lxRes = await lxResolveMusicUrl(
        track,
        requestedLevel,
        prefetch
      ).catch(() => null);
      if (lxRes?.url) {
        const sourceUrl = resolveAudioProxyUrl(lxRes.proxyUrl || lxRes.url);
        const lxFrom = `lx:${lxRes.scriptName || 'LX'}`;
        const ext =
          normalizeExt(lxRes.ext) || extractExtFromUrl(lxRes.url) || 'mp3';
        const bitRate = Number(lxRes.bitRate) || 320000;
        const actualLevel = String(lxRes.level || '').toLowerCase();
        if (store.state.settings.automaticallyCacheSongs) {
          cacheTrackSource(track, sourceUrl, bitRate, lxFrom, {
            ext,
            level: actualLevel,
            lxScriptId: lxRes.scriptId || '',
            lxScriptVersion: lxRes.scriptVersion || '',
            cacheVersion,
          }).catch(() => {});
        }
        return {
          sourceUrl,
          blobUrl: null,
          audioSourceMeta: formatQualityBadge(
            lxFrom,
            bitRate,
            ext,
            actualLevel
          ),
          sourceType: 'lx',
          requestedLevel,
          actualLevel: actualLevel || requestedLevel,
          ext,
          lxTried: true,
          lxScriptId: lxRes.scriptId || '',
          lxGeneration:
            Number(lxRes.generation) ||
            Number(store.state.lxSourceState?.runtime?.generation) ||
            0,
          unmTried: false,
        };
      }
    }

    // 3. 官方与 LX 均无可用源时解析 UNM 解灰源
    if (skipUnm) return null;
    onStage?.('正在解灰匹配音源…');
    return this._resolveUnmSource(track);
  }
  async _resolveUnmSource(track, unmSources = store.state.settings.unmSource) {
    if (
      !ipcRenderer ||
      store.state.settings.enableUnblockNeteaseMusic === false
    ) {
      return null;
    }
    const searchMode =
      store.state.settings.unmSearchMode === 'order-first' ? 1 : 0;
    const cacheVersion = getSourceCacheVersion(track.id);
    const retrieveSongInfo = await ipcRenderer
      .invoke('unblock-music', unmSources, track, {
        enableFlac: store.state.settings.unmEnableFlac || null,
        proxyUri: store.state.settings.unmProxyUri || null,
        searchMode,
        config: {
          'joox:cookie': store.state.settings.unmJooxCookie || null,
          'qq:cookie': store.state.settings.unmQQCookie || null,
          'ytdl:exe': sanitizeYtDlExe(store.state.settings.unmYtDlExe) || null,
        },
      })
      .catch(() => null);
    if (!retrieveSongInfo?.url) return null;

    const unmFrom = `unm:${retrieveSongInfo.source || 'unm'}`;
    if (retrieveSongInfo.source === 'bilibili') {
      const source = resolveBilibiliSource(
        track,
        retrieveSongInfo.url,
        unmFrom,
        cacheVersion
      );
      if (!source) return null;
      const { sourceUrl, buffer, mime, ext } = source;
      const blobUrl = sourceUrl
        ? null
        : this._createTypedAudioBlobURL(buffer, mime);
      return {
        sourceUrl: sourceUrl || blobUrl,
        blobUrl,
        audioSourceMeta: formatQualityBadge(unmFrom, 128000, ext),
        sourceType: 'unm',
        unmSource: sourceUrl ? 'bilibili' : '',
        requestedLevel: '',
        actualLevel: '',
        ext,
        unmTried: true,
      };
    }

    const ext = extractExtFromUrl(retrieveSongInfo.url);
    if (store.state.settings.automaticallyCacheSongs) {
      cacheTrackSource(track, retrieveSongInfo.url, 128000, unmFrom, {
        ext,
        cacheVersion,
      }).catch(() => {});
    }
    return {
      sourceUrl: retrieveSongInfo.url,
      blobUrl: null,
      audioSourceMeta: formatQualityBadge(unmFrom, 128000, ext),
      sourceType: 'unm',
      requestedLevel: '',
      actualLevel: '',
      ext,
      unmTried: true,
    };
  }
  async _resolvePreloadAudioSource(track) {
    return this._resolveTrackSource(track, { prefetch: true });
  }
  _getUpcomingTrackIDs(maxCount = 4) {
    if (this._isPersonalFM || this._repeatMode === 'one') return [];
    const ids = [];
    const seen = new Set([this.currentTrackID]);
    const pushId = id => {
      if (id == null || seen.has(id) || ids.length >= maxCount) return;
      seen.add(id);
      ids.push(id);
    };
    for (const id of this._playNextList) {
      pushId(id);
    }
    const list = this.list;
    const total = list.length;
    if (total > 1) {
      let idx = this.current;
      for (let step = 0; step < Math.min(total, maxCount + 2); step++) {
        idx = this._reversed ? idx - 1 : idx + 1;
        if (idx < 0 || idx >= total) {
          if (this.repeatMode === 'on') {
            idx = this._reversed ? total - 1 : 0;
          } else {
            break;
          }
        }
        pushId(list[idx]);
      }
    }
    return ids;
  }
  _prewarmUpcomingTracks() {
    const ids = this._getUpcomingTrackIDs(4).filter(id => !isLocalTrackId(id));
    if (!ids.length) return;
    const key = `${this.currentTrackID}|${ids.join(',')}`;
    if (this._metaPrewarmKey === key) return;
    this._metaPrewarmKey = key;

    // 批量预热队列后续 3–4 首的详情、封面与歌词（纯元信息，极低内存开销，连续切歌几乎零等待）
    getTrackDetail(ids.join(','))
      .then(data => {
        const songs = data?.songs || [];
        for (const t of songs) {
          this._prewarmTrackCover(t);
          if (t?.id) {
            getLyric(t.id).catch(() => {});
          }
        }
      })
      .catch(() => {});
  }
  _maybePreloadNextTrack(force = false) {
    if (store.state.settings?.preloadNextTrack === false) return;
    if (!force) {
      if (!this._playing || !this._howler) return;
      const pos = typeof this._progress === 'number' ? this._progress : 0;
      const dur =
        this._howler.duration() || (this._currentTrack?.dt || 0) / 1000;
      const reachedElapsed = pos >= PRELOAD_TRIGGER_ELAPSED_SEC;
      const nearEnd = dur > 0 && dur - pos <= PRELOAD_TRIGGER_REMAINING_SEC;
      if (!reachedElapsed && !nearEnd) return;
    }

    this._prewarmUpcomingTracks();

    const nextTrackID = this._getUpcomingTrackID();
    if (!nextTrackID || nextTrackID === this.currentTrackID) return;
    if (this._isPreloadedEntryValid(this._preloadedTrack, nextTrackID)) return;

    const qualityKey = String(store.state.settings?.musicQuality ?? 'auto');
    const eqEnabled = this._isWebAudioNeeded();
    const attemptKey = `${this.currentTrackID}->${nextTrackID}|q:${qualityKey}|eq:${eqEnabled}`;
    if (!force && this._preloadAttemptedKey === attemptKey) return;
    this._preloadAttemptedKey = attemptKey;

    this._preloadNextTrack(nextTrackID);
  }
  async _preloadNextTrack(nextTrackID) {
    if (
      store.state.settings?.preloadNextTrack === false ||
      !nextTrackID ||
      nextTrackID === this.currentTrackID
    ) {
      return false;
    }

    const seq = ++this._preloadSeq;
    const qualityKey = String(store.state.settings?.musicQuality ?? 'auto');
    const eqEnabled = this._isWebAudioNeeded();

    let track = null;
    if (isLocalTrackId(nextTrackID)) {
      track = this._findLocalTrack(nextTrackID);
    } else {
      const data = await getTrackDetail(nextTrackID).catch(() => null);
      track = data?.songs?.[0] || null;
    }
    if (seq !== this._preloadSeq || !track) {
      return false;
    }

    // 预热封面（224 + 512）与歌词（写入缓存，切歌瞬间即出）
    this._prewarmTrackCover(track, true);
    if (!track._local) {
      getLyric(track.id).catch(() => {});
    }

    const resolved = await this._resolvePreloadAudioSource(track).catch(
      () => null
    );
    if (seq !== this._preloadSeq || !resolved?.sourceUrl) {
      if (resolved?.blobUrl) {
        try {
          URL.revokeObjectURL(resolved.blobUrl);
        } catch (_) {
          /* ignore */
        }
      }
      return false;
    }

    const playUrl = this._getPlayUrl(resolved.sourceUrl, eqEnabled);
    const howlerFormat = this._getHowlerFormat(resolved.ext);
    const howler = createIsolatedHowl(
      {
        src: [playUrl],
        html5: true,
        preload: true,
        volume: 0,
        format: howlerFormat,
      },
      eqEnabled
    );

    const entry = markRaw({
      trackId: track.id,
      track,
      sourceUrl: resolved.sourceUrl,
      playUrl,
      blobUrl: resolved.blobUrl || null,
      howler,
      audioSourceMeta: resolved.audioSourceMeta,
      contextSnapshot: {
        sourceType: resolved.sourceType,
        requestedLevel: resolved.requestedLevel,
        actualLevel: resolved.actualLevel,
        ext: resolved.ext,
        lxTried: Boolean(resolved.lxTried),
        lxScriptId: resolved.lxScriptId || '',
        lxGeneration: Number(resolved.lxGeneration) || 0,
        unmTried: resolved.unmTried,
        unmSource: resolved.unmSource,
      },
      qualityKey,
      eqEnabled,
      createdAt: Date.now(),
      failed: false,
    });

    // 后台预加载若发生错误，静默标记失效并释放，不打断当前曲目也不误弹提示
    howler.on('loaderror', () => {
      if (this._preloadedTrack?.howler === howler) {
        entry.failed = true;
        this._destroyHowler(howler);
      }
    });

    const prev = this._preloadedTrack;
    this._preloadedTrack = entry;
    if (prev) {
      this._disposePreloadedEntry(prev);
    }
    console.debug(
      `[debug][Player.js] preloaded next track 👉 ${track.name} (${resolved.audioSourceMeta?.label || ''})`
    );
    return true;
  }
  _bufferPendingHowler(ctx, resolved) {
    this._clearLoadWatchdog();
    if (this._pendingHowler) {
      const oldPending = this._pendingHowler;
      this._pendingHowler = null;
      this._destroyHowler(oldPending);
    }
    if (this._pendingBlobUrl && this._pendingBlobUrl !== resolved.blobUrl) {
      try {
        URL.revokeObjectURL(this._pendingBlobUrl);
      } catch (_) {
        /* ignore */
      }
    }

    ctx.sourceType = resolved.sourceType || ctx.sourceType;
    ctx.requestedLevel = resolved.requestedLevel || ctx.requestedLevel;
    ctx.actualLevel = resolved.actualLevel || '';
    ctx.ext = resolved.ext || '';
    ctx.lxTried = Boolean(ctx.lxTried || resolved.lxTried);
    if (resolved.lxScriptId) ctx.lxScriptId = resolved.lxScriptId;
    if (resolved.lxGeneration) ctx.lxGeneration = resolved.lxGeneration;
    ctx.unmTried = Boolean(ctx.unmTried || resolved.unmTried);
    ctx.unmSource = resolved.unmSource || '';

    const track = ctx.track;
    const eqEnabled = this._isWebAudioNeeded();
    const playUrl = this._getPlayUrl(resolved.sourceUrl, eqEnabled);
    const howlerFormat = this._getHowlerFormat(resolved.ext);

    this._loading = true;
    this._pendingTrackId = track.id;
    this._loadingStage = '正在缓冲音频…';
    this._pendingBlobUrl = resolved.blobUrl || null;
    this._pendingContext = ctx;

    const pendingHowler = createIsolatedHowl(
      {
        src: [playUrl],
        html5: true,
        preload: true,
        volume: ctx.crossfadeMs > 0 ? 0 : this.volume,
        format: howlerFormat,
      },
      eqEnabled
    );
    this._pendingHowler = pendingHowler;

    const watchdogMs =
      track._local || isLocalTrackId(track.id)
        ? LOAD_WATCHDOG_LOCAL_MS
        : LOAD_WATCHDOG_ONLINE_MS;
    this._loadWatchdog = setTimeout(() => {
      if (
        this._pendingHowler === pendingHowler &&
        ctx.switchSeq === this._switchSeq
      ) {
        console.warn(
          '[Player] 音频缓冲超时，尝试恢复或跳过',
          track.id,
          track.name
        );
        this._handlePendingLoadError('timeout', pendingHowler, ctx);
      }
    }, watchdogMs);

    let committed = false;
    const commitReady = () => {
      if (committed) return;
      if (
        this._pendingHowler !== pendingHowler ||
        ctx.switchSeq !== this._switchSeq
      ) {
        return;
      }
      committed = true;
      this._clearLoadWatchdog();
      this._pendingHowler = null;
      const blobUrl = this._pendingBlobUrl;
      this._pendingBlobUrl = null;
      this._pendingContext = null;

      // 1. 先为旧歌上报实际已播时长（此时旧 _howler 仍保持完整进度）
      const outgoingTrack = this._loadedTrack ?? this._currentTrack;
      if (
        ctx.autoplay !== false &&
        outgoingTrack?.name &&
        !outgoingTrack._local &&
        String(outgoingTrack.id) !== String(track.id)
      ) {
        const rawSeek = this._howler?.seek();
        const elapsed =
          typeof rawSeek === 'number' && Number.isFinite(rawSeek) && rawSeek > 0
            ? rawSeek
            : this._progress;
        this._scrobble(outgoingTrack, elapsed);
      }

      // 2. 卸载旧音频实例（crossfade / gapless 交由各自的淡出定时器处理）
      this._unloadActiveHowlers(ctx.crossfadeMs);
      this._crossfadeTriggeredId = null;

      // 3. 原子同步提交曲目元数据、音质标记、进度与上下文：封面/歌名/进度与新音频严格同步
      this._loadedTrack = track;
      this._currentTrack = track;
      this._audioSourceMeta = resolved.audioSourceMeta;
      this._currentPlayContext = ctx;
      this._progress = ctx.resumeProgress > 1 ? ctx.resumeProgress : 0;
      this._loading = false;
      this._pendingTrackId = null;
      this._loadingStage = '';
      this._replaceBlobRecords(blobUrl || null, ctx.crossfadeMs);
      this._updateMediaSessionMetaData(track);
      // 静默预热当前曲目歌词写入内存缓存，确保首次打开全屏歌词第 0 帧即确定布局不跳动
      if (track?.id) getLyric(track.id).catch(() => {});

      // 4. 激活并立即起播（此时已处于 canplay/loaded 状态，几乎零延迟发声）
      this._activateHowler(pendingHowler, {
        autoplay: ctx.autoplay !== false,
        crossfadeMs: ctx.crossfadeMs,
        eqEnabled,
      });
      if (ctx.resumeProgress > 1) {
        this._howler?.seek(ctx.resumeProgress);
      }
    };

    pendingHowler.once('load', commitReady);
    pendingHowler.on('loaderror', (_, errCode) => {
      if (
        this._pendingHowler !== pendingHowler ||
        ctx.switchSeq !== this._switchSeq
      ) {
        return;
      }
      this._handlePendingLoadError(errCode, pendingHowler, ctx);
    });

    if (pendingHowler.state() === 'loaded') {
      commitReady();
    }
  }
  async _replaceCurrentTrack(
    id,
    autoplay = true,
    ifUnplayableThen = UNPLAYABLE_CONDITION.PLAY_NEXT_TRACK,
    crossfadeMs = 0,
    options = {}
  ) {
    const { isAutoAdvance = false } = options;
    if (!isAutoAdvance) {
      this._consecutiveFailures = 0;
    }

    const switchSeq = ++this._switchSeq;
    this._cancelPendingSwitch(false);
    if (
      this._trackQualityOverride &&
      String(this._trackQualityOverride.trackId) !== String(id)
    ) {
      this._trackQualityOverride = null;
    }
    this._clearGaplessTimer();
    this._gaplessTriggeredKey = '';
    this._preloadAttemptedKey = '';

    // 命中已预热的下一首待命实例：零等待直接同步切换元数据与音频
    const preloaded = this._takePreloadedTrack(id);
    if (preloaded) {
      const outgoingTrack = this._loadedTrack ?? this._currentTrack;
      if (autoplay && outgoingTrack?.name && !outgoingTrack._local) {
        const rawSeek = this._howler?.seek();
        const elapsed =
          typeof rawSeek === 'number' && Number.isFinite(rawSeek) && rawSeek > 0
            ? rawSeek
            : this._progress;
        this._scrobble(outgoingTrack, elapsed);
      }
      const track = preloaded.track;
      this._loading = false;
      this._pendingTrackId = null;
      this._loadingStage = '';
      this._loadedTrack = track;
      this._currentTrack = track;
      this._updateMediaSessionMetaData(track);
      if (track?.id) getLyric(track.id).catch(() => {});
      this._promotePreloadedTrack(preloaded, autoplay, crossfadeMs);
      return true;
    }

    // 切歌加载中：保持当前正在播的音频和底栏封面/歌名不变，仅在底栏封面与目标行显示转圈提示
    this._loading = true;
    this._pendingTrackId = id;
    this._loadingStage = isLocalTrackId(id)
      ? '正在加载本地音频…'
      : '正在加载歌曲信息…';

    let track = null;
    if (isLocalTrackId(id)) {
      track = this._findLocalTrack(id);
    } else {
      const data = await getTrackDetail(id).catch(() => null);
      track = data?.songs?.[0] || null;
    }

    if (switchSeq !== this._switchSeq) return false;
    if (!track) {
      this._cancelPendingSwitch(true);
      return false;
    }

    // 拿到目标曲目元数据后立即并行预热封面（224 + 512），与音源解析/缓冲并发，
    // 确保音频就绪切换瞬间新封面已命中缓存，杜绝歌已换而旧封面滞留
    this._prewarmTrackCover(track, true);

    // 启动恢复（autoplay === false）：立即恢复元数据与音频实例，无需等待缓冲即可展示上次曲目
    if (!autoplay) {
      this._loadedTrack = track;
      this._currentTrack = track;
      this._updateMediaSessionMetaData(track);
      if (track?.id) getLyric(track.id).catch(() => {});
      const resolved = await this._resolveTrackSource(track).catch(() => null);
      if (switchSeq !== this._switchSeq) {
        if (resolved?.blobUrl) URL.revokeObjectURL(resolved.blobUrl);
        return false;
      }
      this._loading = false;
      this._pendingTrackId = null;
      this._loadingStage = '';
      if (!resolved?.sourceUrl) return false;
      const ctx = this._createPlayContext(track.id, track);
      ctx.autoplay = false;
      ctx.sourceType = resolved.sourceType || '';
      ctx.requestedLevel = resolved.requestedLevel || ctx.requestedLevel;
      ctx.actualLevel = resolved.actualLevel || '';
      ctx.ext = resolved.ext || '';
      ctx.unmTried = Boolean(resolved.unmTried);
      ctx.unmSource = resolved.unmSource || '';
      this._currentPlayContext = ctx;
      this._audioSourceMeta = resolved.audioSourceMeta;
      this._replaceBlobRecords(resolved.blobUrl || null, 0);
      this._playAudioSource(resolved.sourceUrl, false, 0);
      return true;
    }

    const resolved = await this._resolveTrackSource(track, {
      onStage: stage => {
        if (switchSeq === this._switchSeq) {
          this._loadingStage = stage;
        }
      },
    }).catch(() => null);

    if (switchSeq !== this._switchSeq) {
      if (resolved?.blobUrl) {
        try {
          URL.revokeObjectURL(resolved.blobUrl);
        } catch (_) {
          /* ignore */
        }
      }
      return false;
    }

    if (!resolved?.sourceUrl) {
      return this._handleUnplayableTrack(track, ifUnplayableThen, switchSeq);
    }

    const ctx = this._createPlayContext(track.id, track);
    ctx.switchSeq = switchSeq;
    ctx.autoplay = true;
    ctx.ifUnplayableThen = ifUnplayableThen;
    ctx.crossfadeMs = crossfadeMs;
    this._bufferPendingHowler(ctx, resolved);
    return true;
  }
  /**
   * 重载当前曲目音源（用于切换音质、切换 Web Audio/EQ、播放中断恢复）
   * @returns 是否成功触发音频替换
   */
  _replaceCurrentTrackAudio(
    track,
    autoplay,
    isCacheNextTrack,
    ifUnplayableThen = UNPLAYABLE_CONDITION.PLAY_NEXT_TRACK,
    crossfadeMs = 0,
    options = {}
  ) {
    const { resumeProgress = 0, stage = '正在重新加载音源…' } = options;
    const switchSeq = ++this._switchSeq;
    this._cancelPendingSwitch(false);
    this._loading = true;
    this._pendingTrackId = track.id;
    this._loadingStage = stage;

    return this._resolveTrackSource(track, {
      onStage: s => {
        if (switchSeq === this._switchSeq) {
          this._loadingStage = s;
        }
      },
    })
      .catch(() => null)
      .then(resolved => {
        if (
          switchSeq !== this._switchSeq ||
          String(track.id) !== String(this.currentTrackID)
        ) {
          if (resolved?.blobUrl) {
            try {
              URL.revokeObjectURL(resolved.blobUrl);
            } catch (_) {
              /* ignore */
            }
          }
          return false;
        }
        if (!resolved?.sourceUrl) {
          return this._handleUnplayableTrack(
            track,
            ifUnplayableThen,
            switchSeq
          );
        }
        if (autoplay) {
          const ctx = this._createPlayContext(track.id, track);
          ctx.switchSeq = switchSeq;
          ctx.autoplay = true;
          ctx.ifUnplayableThen = ifUnplayableThen;
          ctx.crossfadeMs = crossfadeMs;
          ctx.resumeProgress = resumeProgress;
          this._bufferPendingHowler(ctx, resolved);
          return true;
        }
        this._loading = false;
        this._pendingTrackId = null;
        this._loadingStage = '';
        const ctx = this._createPlayContext(track.id, track);
        ctx.switchSeq = switchSeq;
        ctx.autoplay = false;
        ctx.sourceType = resolved.sourceType || '';
        ctx.requestedLevel = resolved.requestedLevel || ctx.requestedLevel;
        ctx.actualLevel = resolved.actualLevel || '';
        ctx.ext = resolved.ext || '';
        ctx.lxTried = Boolean(resolved.lxTried);
        ctx.unmTried = Boolean(resolved.unmTried);
        ctx.unmSource = resolved.unmSource || '';
        this._currentPlayContext = ctx;
        this._audioSourceMeta = resolved.audioSourceMeta;
        this._replaceBlobRecords(resolved.blobUrl || null, crossfadeMs);
        this._playAudioSource(resolved.sourceUrl, false, crossfadeMs);
        if (resumeProgress > 1) {
          this._howler?.seek(resumeProgress);
        }
        return true;
      });
  }
  _cacheNextTrack() {
    this._maybePreloadNextTrack(true);
  }
  _loadSelfFromLocalStorage() {
    const player = JSON.parse(localStorage.getItem('player'));
    if (!player) return;
    for (const [key, value] of Object.entries(player)) {
      if (key === '_loadedTrack' || key === 'createdBlobRecords') continue;
      this[key] = value;
    }
  }
  _initMediaSession() {
    // Android 端由原生 MediaPlaybackService 的 MediaSessionCompat 统一接管，避免与 Chromium 内置 MediaSession 双会话互抢导致 ColorOS 16 秒暂停
    if (isAndroidEnv()) return;
    if ('mediaSession' in navigator) {
      navigator.mediaSession.setActionHandler('play', () => {
        this.play();
      });
      navigator.mediaSession.setActionHandler('pause', () => {
        this.pause();
      });
      navigator.mediaSession.setActionHandler('previoustrack', () => {
        this.playPrevTrack();
      });
      navigator.mediaSession.setActionHandler('nexttrack', () => {
        this._playNextTrack(this.isPersonalFM);
      });
      navigator.mediaSession.setActionHandler('stop', () => {
        this.pause();
      });
      navigator.mediaSession.setActionHandler('seekto', event => {
        this.seek(event.seekTime);
        this._updateMediaSessionPositionState();
      });
      navigator.mediaSession.setActionHandler('seekbackward', event => {
        this.seek(this.seek() - (event.seekOffset || 10));
        this._updateMediaSessionPositionState();
      });
      navigator.mediaSession.setActionHandler('seekforward', event => {
        this.seek(this.seek() + (event.seekOffset || 10));
        this._updateMediaSessionPositionState();
      });
    }
  }
  _updateMediaSessionMetaData(track) {
    if (isAndroidEnv() || 'mediaSession' in navigator === false) {
      return;
    }
    let artists = (track.ar || []).map(a => a.name);
    const rawPic = track.al?.picUrl || '';
    const isLocalPic = rawPic.startsWith('/');
    const artwork = rawPic
      ? isLocalPic
        ? [
            {
              src: `${window.location.origin}${rawPic}`,
              type: 'image/jpeg',
              sizes: '256x256',
            },
          ]
        : [
            {
              src: rawPic + '?param=224y224',
              type: 'image/jpg',
              sizes: '224x224',
            },
            {
              src: rawPic + '?param=512y512',
              type: 'image/jpg',
              sizes: '512x512',
            },
          ]
      : [];
    const metadata = {
      title: track.name,
      artist: artists.join(','),
      album: track.al?.name || '',
      artwork,
      length: this.currentTrackDuration,
      trackId: this.current,
      url: '/trackid/' + track.id,
    };

    navigator.mediaSession.metadata = new window.MediaMetadata(metadata);
    if (isCreateMpris) {
      this._updateMprisState(track, metadata);
    }
  }
  // OSDLyrics 会检测 Mpris 状态并寻找对应歌词文件，所以要在更新 Mpris 状态之前保证歌词下载完成
  async _updateMprisState(track, metadata) {
    if (!store.state.settings.enableOsdlyricsSupport) {
      return ipcRenderer?.send('metadata', metadata);
    }

    const lyricContent = await getLyric(track.id).catch(() => null);
    if (this.currentTrackID !== track.id) return;

    if (!lyricContent?.lrc?.lyric) {
      return ipcRenderer?.send('metadata', metadata);
    }

    if (!mprisListenerRegistered) {
      mprisListenerRegistered = true;
      ipcRenderer.on('saveLyricFinished', (_event, trackId) => {
        const pending = pendingMprisMetadata.get(trackId);
        pendingMprisMetadata.delete(trackId);
        if (pending && trackId === this.currentTrackID) {
          ipcRenderer.send('metadata', pending);
        }
      });
    }
    pendingMprisMetadata.clear();
    pendingMprisMetadata.set(track.id, metadata);
    ipcRenderer.send('sendLyrics', { track, lyrics: lyricContent.lrc.lyric });
  }
  _updateMediaSessionPositionState() {
    if (isAndroidEnv() || 'mediaSession' in navigator === false) {
      return;
    }
    if ('setPositionState' in navigator.mediaSession) {
      navigator.mediaSession.setPositionState({
        duration: ~~(this.currentTrack.dt / 1000),
        playbackRate: 1.0,
        position: this.seek(),
      });
    }
  }
  _nextTrackCallback() {
    if (!this._currentTrack?._local) {
      this._scrobble(this._currentTrack, 0, true);
    }
    if (this._sleepTimer?.mode === 'afterTrack') {
      const action = this._sleepTimer.action;
      this.clearSleepTimer();
      this._triggerSleepAction(action);
      return;
    }
    if (!this.isPersonalFM && this.repeatMode === 'one') {
      this._replaceCurrentTrack(this.currentTrackID);
    } else {
      this._playNextTrack(this.isPersonalFM);
    }
  }
  _loadPersonalFMNextTrack() {
    if (this._personalFMNextLoading) {
      return [false, undefined];
    }
    this._personalFMNextLoading = true;
    return personalFM()
      .then(result => {
        if (!result || !result.data) {
          this._personalFMNextTrack = undefined;
        } else {
          this._personalFMNextTrack = result.data[0];
          this._invalidatePreloadIfNeeded();
        }
        this._personalFMNextLoading = false;
        return [true, this._personalFMNextTrack];
      })
      .catch(() => {
        this._personalFMNextTrack = undefined;
        this._personalFMNextLoading = false;
        return [false, this._personalFMNextTrack];
      });
  }
  _playDiscordPresence(track, seekTime = 0) {
    if (
      process.env.IS_ELECTRON !== true ||
      store.state.settings.enableDiscordRichPresence === false
    ) {
      return null;
    }
    let copyTrack = { ...track };
    copyTrack.dt -= seekTime * 1000;
    ipcRenderer?.send('playDiscordPresence', copyTrack);
  }
  _pauseDiscordPresence(track) {
    if (
      process.env.IS_ELECTRON !== true ||
      store.state.settings.enableDiscordRichPresence === false
    ) {
      return null;
    }
    ipcRenderer?.send('pauseDiscordPresence', track);
  }
  _playNextTrack(isPersonal, crossfadeMs = 0, isAutoAdvance = false) {
    if (isPersonal) {
      this.playNextFMTrack();
    } else {
      this.playNextTrack(crossfadeMs, isAutoAdvance);
    }
  }

  appendTrack(trackID) {
    this.list.push(trackID);
  }
  playNextTrack(crossfadeMs = 0, isAutoAdvance = false) {
    const [trackID, index] = this._getNextTrack();
    if (trackID === undefined) {
      this._cancelPendingSwitch(true);
      this._howler?.stop();
      this._setPlaying(false);
      return false;
    }
    let next = index;
    if (index === INDEX_IN_PLAY_NEXT) {
      this._playNextList.shift();
      next = this.current;
    }
    this.current = next;
    this._replaceCurrentTrack(
      trackID,
      true,
      UNPLAYABLE_CONDITION.PLAY_NEXT_TRACK,
      crossfadeMs,
      { isAutoAdvance }
    );
    return true;
  }
  async playNextFMTrack() {
    if (this._personalFMLoading) {
      return false;
    }

    this._isPersonalFM = true;
    if (!this._personalFMNextTrack) {
      this._personalFMLoading = true;
      let result = null;
      let retryCount = 5;
      for (; retryCount >= 0; retryCount--) {
        result = await personalFM().catch(() => null);
        if (!result) {
          this._personalFMLoading = false;
          store.dispatch('showToast', 'personal fm timeout');
          return false;
        }
        if (result.data?.length > 0) {
          break;
        } else if (retryCount > 0) {
          await delay(1000);
        }
      }
      this._personalFMLoading = false;

      if (retryCount < 0) {
        let content = '获取私人FM数据时重试次数过多，请手动切换下一首';
        store.dispatch('showToast', content);
        console.log(content);
        return false;
      }
      // 这里只能拿到一条数据
      this._personalFMTrack = result.data[0];
    } else {
      if (this._personalFMNextTrack.id === this._personalFMTrack.id) {
        return false;
      }
      this._personalFMTrack = this._personalFMNextTrack;
    }
    if (this._isPersonalFM) {
      this._replaceCurrentTrack(this._personalFMTrack.id);
    }
    this._loadPersonalFMNextTrack();
    return true;
  }
  playPrevTrack(isAutoAdvance = false) {
    const [trackID, index] = this._getPrevTrack();
    if (trackID === undefined) return false;
    this.current = index;
    this._replaceCurrentTrack(
      trackID,
      true,
      UNPLAYABLE_CONDITION.PLAY_PREV_TRACK,
      0,
      { isAutoAdvance }
    );
    return true;
  }
  saveSelfToLocalStorage() {
    let player = {};
    for (let [key, value] of Object.entries(this)) {
      if (excludeSaveKeys.includes(key)) continue;
      player[key] = value;
    }

    localStorage.setItem('player', JSON.stringify(player));
  }

  pause() {
    this._clearGaplessTimer();
    if (this._currentPlayContext) this._currentPlayContext.autoplay = false;
    const targetHowler = this._howler;
    if (!targetHowler) {
      this._setPlaying(false);
      return;
    }
    if (targetHowler.state() !== 'loaded') {
      targetHowler.pause();
      this._setPlaying(false);
      setTitle(null);
      this._pauseDiscordPresence(this._currentTrack);
      return;
    }
    targetHowler.fade(this.volume, 0, PLAY_PAUSE_FADE_DURATION);

    targetHowler.once('fade', () => {
      // 防止切歌时旧实例卸载触发 _stopFade 误暂停新歌
      if (this._howler !== targetHowler) return;
      targetHowler.pause();
      this._setPlaying(false);
      setTitle(null);
      this._pauseDiscordPresence(this._currentTrack);
    });
  }
  play(fadeInMs = 0) {
    const targetHowler = this._howler;
    if (!targetHowler) return;
    if (this._currentPlayContext) this._currentPlayContext.autoplay = true;
    if (targetHowler.playing() && this._playing) return;

    const isGapless = fadeInMs < 0;
    const fadeDuration = fadeInMs > 0 ? fadeInMs : PLAY_PAUSE_FADE_DURATION;
    targetHowler.once('play', () => {
      if (this._howler !== targetHowler) return;
      this._consecutiveFailures = 0;
      if (isGapless) {
        targetHowler.volume(this.volume);
      } else {
        targetHowler.fade(0, this.volume, fadeDuration);
      }

      // 播放时确保开启player.
      // 避免因"忘记设置"导致在播放时播放器不显示的Bug
      this._enabled = true;
      this._setPlaying(true);
      this._reportStartPlay(this._currentTrack);
      this._notifyTrackChange(this._currentTrack);
      if (this._currentTrack.name) {
        setTitle(this._currentTrack);
      }
      this._playDiscordPresence(this._currentTrack, this.seek());
      if (store.state.lastfm.key !== undefined) {
        trackUpdateNowPlaying({
          artist: this.currentTrack.ar[0].name,
          track: this.currentTrack.name,
          album: this.currentTrack.al.name,
          trackNumber: this.currentTrack.no,
          duration: ~~(this.currentTrack.dt / 1000),
        });
      }
    });
    audioEngine.resume(targetHowler._sounds?.[0]?._node);
    targetHowler.play();
  }
  playOrPause() {
    if (this._howler?.playing() && this._playing) {
      this.pause();
      return;
    }
    // 若音频实例为空、已卸载，或处于异常卡锁状态（Howler 认为在播但实际未发声），自动重载恢复
    const state = this._howler?.state?.();
    if (
      !this._howler ||
      state === 'unloaded' ||
      (this._howler.playing() && !this._playing)
    ) {
      if (this.currentTrackID) {
        this._replaceCurrentTrack(this.currentTrackID, true);
      }
      return;
    }
    this.play();
  }
  seek(time = null, sendMpris = true) {
    // Tauri 桌面歌词依赖 seeked 即时校准进度（Linux mpris 同理）；
    // 判 null 而非 truthy：seek(0) 也应发送，seek(null) 为读取用法不发
    if (time !== null) {
      this._clearGaplessTimer();
      this._gaplessTriggeredKey = '';
      const clamped = this._seekHowler(time);
      if ((isCreateMpris || process.env.IS_TAURI) && sendMpris) {
        ipcRenderer?.send('seeked', clamped);
      }
      if (this._playing) {
        this._playDiscordPresence(this._currentTrack, clamped);
      }
      return clamped;
    }
    if (this._howler === null) return 0;
    const pos = this._howler.seek();
    if (typeof pos !== 'number') return this._progress;
    const audioNode = this._howler?._sounds?.[0]?._node;
    if (
      audioNode?.seeking ||
      (Date.now() < this._seekGraceUntil && Math.abs(pos - this._progress) > 3)
    ) {
      return this._progress;
    }
    return pos;
  }
  mute() {
    if (this.volume === 0) {
      this.volume = this._volumeBeforeMuted;
    } else {
      this._volumeBeforeMuted = this.volume;
      this.volume = 0;
    }
  }
  setOutputDevice() {
    const node = this._howler?._sounds?.[0]?._node;
    if (!node || typeof node.setSinkId !== 'function') {
      return;
    }
    const deviceId = store.state.settings.outputDevice;
    if (!deviceId || (deviceId === 'default' && !node.sinkId)) {
      return;
    }
    try {
      const p = node.setSinkId(deviceId);
      if (p && typeof p.catch === 'function') {
        p.catch(() => {});
      }
    } catch (_) {
      /* ignore */
    }
  }

  replacePlaylist(
    trackIDs,
    playlistSourceID,
    playlistSourceType,
    autoPlayTrackID = 'first'
  ) {
    this._isPersonalFM = false;
    this.clearPreloadedTrack();
    this.list = trackIDs;
    this.current = 0;
    this._playlistSource = {
      type: playlistSourceType,
      id: playlistSourceID,
    };
    if (this.shuffle) this._shuffleTheList(autoPlayTrackID);
    if (autoPlayTrackID === 'first') {
      this._replaceCurrentTrack(this.list[0]);
    } else {
      this.current = this.list.indexOf(autoPlayTrackID);
      this._replaceCurrentTrack(autoPlayTrackID);
    }
  }
  playAlbumByID(id, trackID = 'first') {
    const seq = ++this._switchSeq;
    if (trackID !== 'first') {
      this._beginPendingTrack(trackID, '正在加载专辑…');
    }
    getAlbum(id)
      .then(data => {
        if (seq !== this._switchSeq) return;
        let trackIDs = (data?.songs || []).map(t => t.id);
        if (!trackIDs.length) {
          this._cancelPendingSwitch(true);
          return;
        }
        this.replacePlaylist(trackIDs, id, 'album', trackID);
      })
      .catch(() => {
        if (seq === this._switchSeq) {
          this._cancelPendingSwitch(true);
          store.dispatch('showToast', '获取专辑信息失败');
        }
      });
  }
  playPlaylistByID(id, trackID = 'first', noCache = false) {
    console.debug(
      `[debug][Player.js] playPlaylistByID 👉 id:${id} trackID:${trackID} noCache:${noCache}`
    );
    const seq = ++this._switchSeq;
    if (trackID !== 'first') {
      this._beginPendingTrack(trackID, '正在加载歌单…');
    }
    getPlaylistDetail(id, noCache)
      .then(data => {
        if (seq !== this._switchSeq) return;
        let trackIDs = (data?.playlist?.trackIds || []).map(t => t.id);
        if (!trackIDs.length) {
          this._cancelPendingSwitch(true);
          return;
        }
        this.replacePlaylist(trackIDs, id, 'playlist', trackID);
      })
      .catch(() => {
        if (seq === this._switchSeq) {
          this._cancelPendingSwitch(true);
          store.dispatch('showToast', '获取歌单信息失败');
        }
      });
  }
  playArtistByID(id, trackID = 'first') {
    const seq = ++this._switchSeq;
    if (trackID !== 'first') {
      this._beginPendingTrack(trackID, '正在加载艺人歌曲…');
    }
    getArtist(id)
      .then(data => {
        if (seq !== this._switchSeq) return;
        let trackIDs = (data?.hotSongs || []).map(t => t.id);
        if (!trackIDs.length) {
          this._cancelPendingSwitch(true);
          return;
        }
        this.replacePlaylist(trackIDs, id, 'artist', trackID);
      })
      .catch(() => {
        if (seq === this._switchSeq) {
          this._cancelPendingSwitch(true);
          store.dispatch('showToast', '获取艺人歌曲失败');
        }
      });
  }
  playTrackOnListByID(id, listName = 'default') {
    if (listName === 'default') {
      this._current = this._list.findIndex(t => t === id);
    }
    this._replaceCurrentTrack(id);
  }
  playIntelligenceListById(id, trackID = 'first', noCache = false) {
    getPlaylistDetail(id, noCache).then(data => {
      const randomId = Math.floor(
        Math.random() * (data.playlist.trackIds.length + 1)
      );
      const songId = data.playlist.trackIds[randomId].id;
      intelligencePlaylist({ id: songId, pid: id }).then(result => {
        let trackIDs = result.data.map(t => t.id);
        this.replacePlaylist(trackIDs, id, 'playlist', trackID);
      });
    });
  }
  addTrackToPlayNext(trackID, playNow = false) {
    if (playNow) {
      this._playNextList.unshift(trackID);
      this.playNextTrack();
    } else {
      this._playNextList.push(trackID);
      this._invalidatePreloadIfNeeded();
    }
  }
  playPersonalFM() {
    this._isPersonalFM = true;
    if (this.currentTrackID !== this._personalFMTrack.id) {
      this._replaceCurrentTrack(this._personalFMTrack.id, true);
    } else {
      this.playOrPause();
    }
  }
  async moveToFMTrash() {
    this._isPersonalFM = true;
    let id = this._personalFMTrack.id;
    if (await this.playNextFMTrack()) {
      fmTrash(id);
    }
  }

  sendSelfToIpcMain() {
    if (process.env.IS_ELECTRON !== true) return false;
    const playing = this.playing === true;
    const liked = store.state.liked.songs.includes(this.currentTrack?.id);
    if (this._lastIpcPlaying === playing && this._lastIpcLiked === liked) {
      return false;
    }
    this._lastIpcPlaying = playing;
    this._lastIpcLiked = liked;
    ipcRenderer?.send('player', {
      playing,
      likedCurrentTrack: liked,
    });
    setTrayLikeState(liked);
  }

  switchRepeatMode() {
    if (this._repeatMode === 'on') {
      this.repeatMode = 'one';
    } else if (this._repeatMode === 'one') {
      this.repeatMode = 'off';
    } else {
      this.repeatMode = 'on';
    }
    this._invalidatePreloadIfNeeded();
    if (isCreateMpris) {
      ipcRenderer?.send('switchRepeatMode', this.repeatMode);
    }
  }
  switchShuffle() {
    this.shuffle = !this.shuffle;
    this._invalidatePreloadIfNeeded();
    if (isCreateMpris) {
      ipcRenderer?.send('switchShuffle', this.shuffle);
    }
  }
  switchReversed() {
    this.reversed = !this.reversed;
    this._invalidatePreloadIfNeeded();
  }
  /**
   * 切换音质后重载当前曲目音源：
   * - 传入 overrideQuality 时仅对当前曲目临时生效（不破坏全局「最高音质优先」策略）；
   * - 不传或传 null 时清除单曲覆盖并按当前全局策略重载；
   * 先清除该曲音源缓存（避免命中旧音质），再重新获取音源，保持进度与播放状态
   */
  switchQuality(overrideQuality = null) {
    this.clearPreloadedTrack();
    if (
      !this.currentTrack?.id ||
      this.currentTrack._local ||
      isLocalTrackId(this.currentTrack.id)
    ) {
      this._trackQualityOverride = null;
      return;
    }
    if (overrideQuality) {
      this._trackQualityOverride = markRaw({
        trackId: this.currentTrack.id,
        level: resolveQualityLevel(overrideQuality),
      });
    } else {
      this._trackQualityOverride = null;
    }
    const progress = this.progress;
    const autoplay = this.playing;
    const switchSeq = ++this._switchSeq;
    this._cancelPendingSwitch(false);
    this._currentPlayContext = null;
    deleteTrackSource(this.currentTrack.id)
      .catch(() => {})
      .then(() => {
        if (switchSeq !== this._switchSeq) return;
        return this._replaceCurrentTrackAudio(
          this.currentTrack,
          autoplay,
          false,
          UNPLAYABLE_CONDITION.PLAY_NEXT_TRACK,
          0,
          { resumeProgress: progress, stage: '正在切换音质…' }
        );
      });
  }

  clearPlayNextList() {
    this._playNextList = [];
    this._invalidatePreloadIfNeeded();
  }
  removeTrackFromQueue(index) {
    this._playNextList.splice(index, 1);
    this._invalidatePreloadIfNeeded();
  }
  movePlayNextTrack(fromIndex, toIndex) {
    if (
      fromIndex === toIndex ||
      fromIndex < 0 ||
      toIndex < 0 ||
      fromIndex >= this._playNextList.length ||
      toIndex >= this._playNextList.length
    ) {
      return;
    }
    const copy = this._playNextList.slice();
    const [item] = copy.splice(fromIndex, 1);
    copy.splice(toIndex, 0, item);
    this._playNextList = copy;
    this._invalidatePreloadIfNeeded();
  }
  moveTrackInList(fromIndex, toIndex) {
    const arr = this.list.slice();
    if (
      fromIndex === toIndex ||
      fromIndex < 0 ||
      toIndex < 0 ||
      fromIndex >= arr.length ||
      toIndex >= arr.length
    ) {
      return;
    }
    const curId = this.currentTrackID;
    const [item] = arr.splice(fromIndex, 1);
    arr.splice(toIndex, 0, item);
    if (this.shuffle) {
      this._shuffledList = arr;
    } else {
      this._list = arr;
    }
    const newCur = arr.indexOf(curId);
    if (newCur !== -1) this.current = newCur;
    this._invalidatePreloadIfNeeded();
  }
  removeTrackFromList(index) {
    const arr = this.list.slice();
    if (index < 0 || index >= arr.length) return;
    const curIdx = this.current;
    arr.splice(index, 1);
    if (this.shuffle) {
      this._shuffledList = arr;
    } else {
      this._list = arr;
    }
    if (index < curIdx) {
      this.current = Math.max(0, curIdx - 1);
      this._invalidatePreloadIfNeeded();
    } else if (index === curIdx && arr.length > 0) {
      const nextIdx = Math.min(curIdx, arr.length - 1);
      this.current = nextIdx;
      this._replaceCurrentTrack(arr[nextIdx]);
    } else if (arr.length === 0) {
      this.current = 0;
      this.clearPreloadedTrack();
    } else {
      this._invalidatePreloadIfNeeded();
    }
  }
  clearPlaylist() {
    this._playNextList = [];
    this._list = [];
    this._shuffledList = [];
    this.current = 0;
    this.clearPreloadedTrack();
  }
}
