import store from '@/store';
import { isAndroidEnv } from '@/utils/mobile';
import { createAudioSlot } from '@/utils/htmlAudioSlot';
import {
  createNativeAudioSlot,
  disposeAllNativeAudio,
  preopenNativeOutput,
} from '../native/nativeAudioSlot';
import {
  createAndroidNativeAudioSlot,
  disposeAllAndroidNativeAudio,
  isAndroidNativeBridgeAvailable,
} from '../native/androidAudioSlot';

export const androidReady = () =>
  isAndroidEnv() && isAndroidNativeBridgeAvailable();
export const nativeSupported = () =>
  isAndroidEnv() ? androidReady() : process.env.IS_TAURI === true;

export function preopenPlaybackOutput() {
  if (isAndroidEnv()) return null;
  return preopenNativeOutput(store.state.settings.outputDevice);
}

export async function releaseNativeOutput() {
  if (!androidReady()) return disposeAllNativeAudio();
  if (!disposeAllAndroidNativeAudio()) throw new Error('RELEASE_FAILED');
}

function htmlUrl(source, eqEnabled) {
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

export function createPlaybackSlot(player, job, backend, position, volume) {
  const { source, track, entry } = job;
  if (backend === 'html') {
    return createAudioSlot(
      { src: htmlUrl(source.sourceUrl, job.webAudio), volume },
      job.webAudio
    );
  }
  const isLocal = Boolean(track._local);
  const common = {
    src: source.sourceUrl,
    localTrackId: isLocal ? track.id : null,
    quality: source.audioSourceMeta?.level ?? null,
    initialPositionSec: position,
    volume,
    muted: player.volume === 0,
  };
  const settings = store.state.settings;
  if (androidReady()) {
    const artists = (track?.ar || track?.artists || [])
      .map(a => a?.name)
      .filter(Boolean)
      .join(' / ');
    const rawPic = track?.al?.picUrl || track?.album?.picUrl || '';
    const coverUrl =
      rawPic && rawPic.startsWith('/') && typeof window !== 'undefined'
        ? `${window.location.origin}${rawPic}`
        : rawPic;
    return createAndroidNativeAudioSlot({
      ...common,
      entryId: entry.entryId,
      trackId: entry.trackId,
      title: track.name,
      artist: artists,
      album: track.al?.name || track.album?.name,
      coverUrl,
      durationMs: track.dt || track.duration,
      isLocal,
      quality: common.quality || settings.musicQuality,
    });
  }
  return createNativeAudioSlot({
    ...common,
    sessionId: player.session.sessionId,
    loadGeneration: player.loadGeneration,
    nativeCacheGrant: source.cacheGrant,
    extHint: source.audioSourceMeta?.ext,
    deviceId: settings.outputDevice,
    outputLease: job.outputLease,
    eqEnabled: settings.eqEnabled === true,
    eqGains: settings.eqGains,
    normalizationDb: player._computeNormGainDb(track),
  });
}

export function supportsNativeSource({ source, track }) {
  if (!nativeSupported()) return false;
  if (track._local || source.cacheGrant) return true;
  const url = source.sourceUrl || '';
  return url.startsWith('/') || /^https?:\/\//i.test(url);
}
