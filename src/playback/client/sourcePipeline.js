import { markRaw, shallowRef } from 'vue';
import store from '@/store';
import { resolveQualityLevel } from '@/utils/audioFormat';
import { isLocalTrack } from '@/playback/trackId';
import {
  cacheAudio,
  loadTrack,
  releaseSource,
  sourceErrorCode,
  sourceExpired,
  sourceIsCurrent,
  TrackSources,
  warmCover,
} from '@/playback/html/sources';

const EMPTY_BADGE = Object.freeze({
  label: '',
  source: '',
  bitRate: 0,
  format: '',
  level: '',
  detail: '',
});

const FAILURE_REASONS = Object.freeze({
  LOAD_TIMEOUT: '缓冲超时',
  AUTH_REQUIRED: '登录已失效，请重新登录',
  STALE_SESSION: '播放会话已失效',
  NETWORK: '网络连接失败',
  NETWORK_TIMEOUT: '音源请求超时',
  CACHE_CORRUPT: '音频缓存损坏',
  SOURCE_EXPIRED: '音源地址已过期',
  DECODE_FAILED: '解码失败',
  UNSUPPORTED: '不支持该音频格式',
});

export function describeSourceFailure(code) {
  return FAILURE_REASONS[code] || '音源不可用';
}

export function classifyRecoveryFailure(source, code) {
  if (source?.sourceType === 'cache') return 'CACHE_CORRUPT';
  if (sourceExpired(source)) return 'SOURCE_EXPIRED';
  if (code === 3) return 'DECODE_FAILED';
  if (code === 4) return 'UNSUPPORTED';
  if (code === 'timeout') return 'LOAD_TIMEOUT';
  return 'SOURCE_UNAVAILABLE';
}

/**
 * 音源解析领域管道：
 * 管理曲目元数据拉取、多源解析、预载后台缓存、音质覆盖、任务有效性与异常回退。
 */
export class SourceResolutionPipeline {
  constructor(sources = new TrackSources()) {
    this.sources = markRaw(sources);
    this._audioSourceMetaRef = shallowRef(null);
    this._trackQualityOverrideRef = shallowRef(null);
  }

  get audioSourceMeta() {
    return this._audioSourceMetaRef.value;
  }

  set audioSourceMeta(meta) {
    this._audioSourceMetaRef.value = meta ?? null;
  }

  get audioSourceBadge() {
    return this._audioSourceMetaRef.value || EMPTY_BADGE;
  }

  get trackQualityOverride() {
    return this._trackQualityOverrideRef.value;
  }

  set trackQualityOverride(value) {
    this._trackQualityOverrideRef.value = value ?? null;
  }

  getAudioSourceDescription(currentPlayContext) {
    return currentPlayContext?.source?.sourceUrl?.includes('kuwo.cn')
      ? '音源来自酷我音乐'
      : this.audioSourceBadge.detail;
  }

  createJob(plan, { queueRevision, webAudioNeeded }) {
    return markRaw({
      plan,
      entry: plan.entry,
      track: plan.track,
      revision: queueRevision,
      webAudio: webAudioNeeded,
      quality: store.state.settings.musicQuality,
      levelOverride: plan.resume ? this.trackQualityOverride?.level : null,
      preferredSource: store.state.settings.preferredAudioSource,
      userId: store.state.data?.user?.userId,
      attempted: new Set(),
      failedLevels: new Set(),
    });
  }

  isJobUsable(job, { queueRevision, webAudioNeeded }) {
    return (
      !job.failed &&
      !job.cancelled &&
      job.revision === queueRevision &&
      job.webAudio === webAudioNeeded &&
      job.quality === store.state.settings.musicQuality &&
      job.preferredSource === store.state.settings.preferredAudioSource &&
      job.userId === store.state.data?.user?.userId &&
      (!job.source ||
        (!sourceExpired(job.source) && sourceIsCurrent(job.source)))
    );
  }

  isExpired(source) {
    return sourceExpired(source);
  }

  release(source) {
    releaseSource(source);
  }

  errorCode(error) {
    return sourceErrorCode(error);
  }

  async loadTrackDetail(trackId, savedTrack) {
    return loadTrack(trackId, savedTrack);
  }

  warmTrackCover(track) {
    warmCover(track);
  }

  async resolveForJob(job, { isPreload, onStage, onClearDeadline }) {
    const cancelled = () => job.cancelled;
    const resolved = await this.sources.resolve(job.track, {
      prefetch: isPreload(),
      attempted: job.attempted,
      cancelled,
      levelOverride: job.levelOverride,
      onStage,
    });
    if (job.cancelled) {
      releaseSource(resolved);
      return { status: 'cancelled', source: null };
    }
    if (!resolved) {
      return { status: 'unavailable', source: null };
    }
    // 后台写缓存时可直接提升为前台播放，避免等待整首无损下载。
    if (isPreload() && resolved.cacheSpec && !resolved.blobUrl) {
      job.source = resolved;
      onClearDeadline?.();
      const result = await cacheAudio(resolved);
      if (!isPreload()) {
        return { status: 'promoted', source: resolved };
      }
      resolved.cacheSpec = null;
      if (result?.blob) {
        resolved.blobUrl = URL.createObjectURL(result.blob);
        resolved.sourceUrl = resolved.blobUrl;
        resolved.cachedProvider = resolved.sourceType;
        resolved.cacheKey = result.cacheKey;
        resolved.sourceType = 'cache';
        resolved.expiresAt = null;
        job.attempted.clear();
      }
    }
    return { status: 'resolved', source: resolved };
  }

  async recoverForJob(job, code, { onStage }) {
    const resolved = await this.sources.recover(
      job,
      code,
      () => job.cancelled,
      onStage
    );
    if (job.cancelled) {
      releaseSource(resolved);
      return { status: 'cancelled', source: null };
    }
    if (resolved) {
      return { status: 'resolved', source: resolved };
    }
    return {
      status: 'failed',
      code: classifyRecoveryFailure(job.source, code),
    };
  }

  maybeCachePlayedTrack(ctx, listenedSec) {
    if (ctx?.source?.cacheSpec && listenedSec >= 12) {
      if (store.state.settings.automaticallyCacheSongs) {
        void cacheAudio(ctx.source);
      }
      ctx.source.cacheSpec = null;
    }
  }

  setQualityOverride(track, overrideQuality) {
    if (isLocalTrack(track)) return false;
    this._trackQualityOverrideRef.value = overrideQuality
      ? Object.freeze({
          trackId: track.id,
          level: resolveQualityLevel(overrideQuality),
        })
      : null;
    return true;
  }

  clearForCommit() {
    this._trackQualityOverrideRef.value = null;
  }

  clearForStop() {
    this._trackQualityOverrideRef.value = null;
    this._audioSourceMetaRef.value = null;
  }
}
