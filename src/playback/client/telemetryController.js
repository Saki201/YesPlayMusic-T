import { trackScrobble, trackUpdateNowPlaying } from '@/api/lastfm';
import { scrobble, scrobbleBeacon } from '@/api/track';
import store from '@/store';
import { isAccountLoggedIn } from '@/utils/auth';
import { isAndroidEnv } from '@/utils/mobile';
import {
  createDisposableScope,
  getPlatformAdapter,
} from '@/utils/platformAdapter';
import {
  formatTrackArtists,
  getPrimaryArtistName,
  getTrackAlbumName,
  getTrackCoverUrl,
  isLocalTrack,
} from '@/playback/trackId';
import { registerInterval } from './timers';

const isDesktopTray = () => process.env.IS_TAURI === true && !isAndroidEnv();

function getElectronIpc() {
  const platform = getPlatformAdapter();
  return platform.capabilities.hasIpc ? platform.ipc : null;
}

/**
 * 播放时钟与遥测控制器：
 * 负责播放有效计时、1 秒调度 tick、5 秒低频进度落盘、网易云/Last.fm 上报、
 * 页面标题/托盘提示、桌面通知与 Discord Rich Presence。
 */
export class PlaybackTelemetryController {
  constructor(parentScope) {
    this._scope = createDisposableScope();
    parentScope?.add(() => this.dispose());

    this._playedSeconds = 0;
    this._listeningSince = null;
    this._tickCancel = null;
    this._lastProgressSave = performance.now();
    this._lastScrobbledKey = '';
    this._startedPlayKey = '';
  }

  get playedSeconds() {
    return this._playedSeconds;
  }

  set playedSeconds(value) {
    this._playedSeconds = Number(value) || 0;
  }

  get lastScrobbledKey() {
    return this._lastScrobbledKey;
  }

  set lastScrobbledKey(value) {
    this._lastScrobbledKey = value || '';
  }

  get startedPlayKey() {
    return this._startedPlayKey;
  }

  set startedPlayKey(value) {
    this._startedPlayKey = value || '';
  }

  resetPlayedSeconds() {
    this._playedSeconds = 0;
  }

  listenedSeconds() {
    return (
      this._playedSeconds +
      (this._listeningSince === null
        ? 0
        : (performance.now() - this._listeningSince) / 1000)
    );
  }

  updateClock({ active, keepTicking, onTick }) {
    const now = performance.now();
    if (this._listeningSince !== null) {
      this._playedSeconds += (now - this._listeningSince) / 1000;
    }
    this._listeningSince = active ? now : null;
    if (active || keepTicking) {
      this._tickCancel ??= registerInterval(this._scope, onTick, 1000);
    } else if (this._tickCancel) {
      this._tickCancel();
      this._tickCancel = null;
    }
  }

  maybeSaveProgress(progress, saveProgressFn) {
    const now = performance.now();
    if (now - this._lastProgressSave >= 5000) {
      this._lastProgressSave = now;
      saveProgressFn?.(progress);
    }
  }

  setTitle(track) {
    const artistName = getPrimaryArtistName(track);
    document.title = track?.name
      ? artistName
        ? `${track.name} · ${artistName} - YesPlayMusic-T`
        : `${track.name} - YesPlayMusic-T`
      : 'YesPlayMusic-T';
    if (isDesktopTray()) {
      getElectronIpc()?.send('updateTrayTooltip', document.title);
    }
    store.commit('updateTitle', document.title);
  }

  notifyTrackChange(track) {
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

    const artists = formatTrackArtists(track, ' / ');
    const album = getTrackAlbumName(track);
    const body = album && artists ? `${artists} · ${album}` : artists || album;
    const pic = getTrackCoverUrl(track);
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
          getElectronIpc()?.send('restoreWindow');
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

  _getScrobbleSource({ isPersonalFM, playlistSource }) {
    if (isPersonalFM) return 'fm';
    const type = playlistSource?.type;
    if (type === 'album') return 'album';
    if (type === 'artist') return 'artist';
    return 'list';
  }

  _buildScrobblePayload(
    track,
    {
      action,
      time = 0,
      completed = false,
      isPersonalFM,
      playlistSource,
      audioSourceMeta,
      currentPlayContext,
    }
  ) {
    const totalSec = Math.max(0, Math.round((track?.dt || 0) / 1000));
    const sourceId = String(
      playlistSource?.id || track?.al?.id || track?.id || ''
    );
    const bitrateKbps = Math.max(
      0,
      Math.round((Number(audioSourceMeta?.bitRate) || 0) / 1000)
    );
    const level =
      audioSourceMeta?.level || currentPlayContext?.source?.actualLevel || '';
    return {
      id: Number(track.id) || 0,
      sourceid: sourceId,
      source: this._getScrobbleSource({ isPersonalFM, playlistSource }),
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

  reportStartPlay(
    track,
    {
      playId,
      isPersonalFM,
      playlistSource,
      audioSourceMeta,
      currentPlayContext,
    }
  ) {
    if (this._startedPlayKey === playId) return;
    this._startedPlayKey = playId;
    this.notifyTrackChange(track);
    if (store.state.lastfm.key !== undefined && track?.name) {
      trackUpdateNowPlaying({
        artist: getPrimaryArtistName(track),
        track: track.name,
        album: getTrackAlbumName(track),
        trackNumber: track.no,
        duration: ~~((track.dt || 0) / 1000),
      });
    }
    if (!track?.id || isLocalTrack(track)) return;
    if (!isAccountLoggedIn()) return;
    scrobble(
      this._buildScrobblePayload(track, {
        action: 'startplay',
        time: 0,
        completed: false,
        isPersonalFM,
        playlistSource,
        audioSourceMeta,
        currentPlayContext,
      })
    ).catch(() => {});
  }

  scrobbleTrack(
    track,
    {
      playId,
      completed = false,
      exiting = false,
      isPersonalFM,
      playlistSource,
      audioSourceMeta,
      currentPlayContext,
    }
  ) {
    if (
      !track?.id ||
      isLocalTrack(track) ||
      this._startedPlayKey !== playId ||
      this._lastScrobbledKey === playId
    )
      return;
    this._lastScrobbledKey = playId;
    const playedSec = Math.floor(this.listenedSeconds());
    const trackDuration = Math.round((track.dt || 0) / 1000);
    if (isAccountLoggedIn() && (completed || playedSec >= 5)) {
      const payload = this._buildScrobblePayload(track, {
        action: 'play',
        time: playedSec,
        completed,
        isPersonalFM,
        playlistSource,
        audioSourceMeta,
        currentPlayContext,
      });
      if (exiting) scrobbleBeacon(payload);
      else scrobble(payload).catch(() => {});
    }
    if (
      !exiting &&
      store.state.lastfm.key !== undefined &&
      ((trackDuration > 0 && playedSec >= trackDuration / 2) ||
        playedSec >= 240)
    ) {
      const timestamp = Math.floor(Date.now() / 1000) - playedSec;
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

  playDiscordPresence(track, seekTime = 0) {
    if (
      process.env.IS_ELECTRON !== true ||
      store.state.settings.enableDiscordRichPresence === false
    ) {
      return null;
    }
    const copyTrack = { ...track };
    copyTrack.dt -= seekTime * 1000;
    getElectronIpc()?.send('playDiscordPresence', copyTrack);
  }

  pauseDiscordPresence(track) {
    if (
      process.env.IS_ELECTRON !== true ||
      store.state.settings.enableDiscordRichPresence === false
    ) {
      return null;
    }
    getElectronIpc()?.send('pauseDiscordPresence', track);
  }

  resetAccount() {
    this._startedPlayKey = '';
    this._lastScrobbledKey = '';
  }

  dispose() {
    this._tickCancel?.();
    this._tickCancel = null;
    this._listeningSince = null;
    this._scope.dispose();
  }
}
