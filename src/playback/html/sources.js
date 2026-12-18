import { getMP3, getTrackDetail } from '@/api/track';
import store from '@/store';
import { localTracksById, queryLocalTracks } from '@/utils/localMusicClient';
import { isAccountLoggedIn } from '@/utils/auth';
import {
  cacheTrackSource,
  getSourceCacheVersion,
  getTrackSource,
  deleteTrackSource,
  migrateTrackSourceToBlob,
} from '@/utils/db';
import { isAndroidEnv } from '@/utils/mobile';
import { lxResolveMusicUrl } from '@/utils/downloadClient';
import { decode as base642Buffer } from '@/utils/base64';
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

import { isLocalTrackId } from '../trackId';
import { getPlatformAdapter } from '@/utils/platformAdapter';

export { isLocalTrackId };

const ONLINE_SOURCE_ORDER = {
  netease: ['netease', 'lx', 'unm'],
  lx: ['lx', 'netease', 'unm'],
  unm: ['unm', 'netease', 'lx'],
};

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

function getIpcAdapter() {
  const platform = getPlatformAdapter();
  return platform.capabilities.hasIpc ? platform.ipc : null;
}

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
  const cacheSpec = store.state.settings.automaticallyCacheSongs
    ? {
        track,
        url: sourceUrl || `data:${mime};base64,${url}`,
        bitRate: 128000,
        from,
        meta: { mime, ext, cacheVersion },
      }
    : null;
  return { sourceUrl, buffer, mime, ext, cacheSpec };
}
function unmSourcesWithoutBilibili() {
  const sources = String(store.state.settings.unmSource || '')
    .split(',')
    .map(source => source.trim().toLowerCase())
    .filter(source => source && source !== 'bilibili');
  if (isAndroidEnv()) return 'kugou';
  return sources.join(',') || 'pyncm,kugou,ytdl';
}

export async function loadTrack(id, savedTrack) {
  if (isLocalTrackId(id)) {
    const cached = localTracksById(store.state.localMusic?.tracks)?.get(id);
    if (cached) return cached;
    const tracks = await queryLocalTracks([id]);
    if (tracks === null && savedTrack?.id === id) return savedTrack;
    return tracks?.[0];
  }
  const data = await getTrackDetail(id);
  return data?.songs?.[0];
}

export function sourceErrorCode(error) {
  const code = error?.code ?? error?.message ?? error;
  if (code === 'AUTH_REQUIRED' || error?.response?.data?.code === 301)
    return 'AUTH_REQUIRED';
  if (code === 'STALE_SESSION' || code === 'NETWORK') return code;
  if (code === 'SOURCE_TIMEOUT' || error?.name === 'AbortError')
    return 'NETWORK_TIMEOUT';
  return null;
}

export function warmCover(track) {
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
  const img512 = new Image();
  img512.src = `${httpsPic}?param=512y512`;
}

export async function cacheAudio(source) {
  const { track, url, bitRate, from, meta } = source.cacheSpec;
  const controller = new AbortController();
  source.cacheController = controller;
  try {
    return await cacheTrackSource(
      track,
      url,
      bitRate,
      from,
      meta,
      controller.signal
    );
  } catch {
    return null;
  } finally {
    source.cacheController = null;
  }
}

export function releaseSource(source) {
  source?.cacheController?.abort();
  if (source?.blobUrl) URL.revokeObjectURL(source.blobUrl);
}

export function sourceExpired(source) {
  return source?.expiresAt != null && Date.now() >= source.expiresAt;
}

export function sourceIsCurrent(source) {
  if (source.sourceType === 'unm' || source.cachedProvider === 'unm')
    return store.state.settings.enableUnblockNeteaseMusic !== false;
  if (source.sourceType !== 'lx' && !source.lxScriptId) return true;
  const { config, runtime } = store.state.lxSourceState || {};
  return (
    config?.enabled &&
    config.activeScriptId === source.lxScriptId &&
    runtime?.status === 'ready' &&
    runtime.scriptId === source.lxScriptId &&
    source.lxGeneration > 0 &&
    source.lxGeneration === Number(runtime.generation)
  );
}

export class TrackSources {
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
  _sourceQualityRequest(track, { levelOverride: override } = {}) {
    return {
      requestedLevel: override
        ? resolveQualityLevel(override)
        : resolveTrackQualityLevel(store.state.settings?.musicQuality, track),
      override,
    };
  }
  _isSourceCacheQualityCompatible(record, { requestedLevel, override }) {
    if (record.from?.startsWith('unm:'))
      return (
        !override && store.state.settings.enableUnblockNeteaseMusic !== false
      );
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
    return false;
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
  async resolve(track, options = {}) {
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
      };
    }

    const cached = await this._resolveCachedSource(track, options);
    return cached || this._resolveOnlineSource(track, options);
  }
  async _resolveCachedSource(track, options) {
    const quality = this._sourceQualityRequest(track, options);
    const cached = await getTrackSource(track.id, records => {
      for (const provider of this._onlineSourceOrder()) {
        const match = records.find(
          record =>
            (record.from || 'netease').split(':', 1)[0] === provider &&
            !this._isLxCacheStale(record) &&
            this._isSourceCacheQualityCompatible(record, quality)
        );
        if (match) return match;
      }
    }).catch(() => null);
    if (!cached?.source || options.cancelled?.()) return null;
    const size =
      cached.source.size ?? cached.source.byteLength ?? cached.source.length;
    const header = await this._readAudioSourceHeader(cached.source).catch(
      () => null
    );
    if (options.cancelled?.()) return null;
    const magic = detectAudioMagic(header);
    if ((size > 0 && size < 200 * 1024) || !magic.valid) {
      deleteTrackSource(track.id, cached.id).catch(() => {});
      return null;
    }
    const mime = cached.mime || magic.mime || extToAudioMime(cached.ext) || '';
    const ext = cached.ext || magic.ext || mimeToAudioExt(mime) || '';
    let blob = cached.source;
    if (typeof Blob !== 'undefined' && !(blob instanceof Blob)) {
      blob = new Blob([blob], mime ? { type: mime } : undefined);
      migrateTrackSourceToBlob(cached, blob, mime, ext);
    }
    const blobUrl = this._createTypedAudioBlobURL(blob, mime);
    const fromLx = String(cached.from || '').startsWith('lx:');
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
      cacheKey: cached.id,
      cachedProvider: cached.from?.split(':', 1)[0],
      requestedLevel: quality.requestedLevel,
      actualLevel: cached.level || '',
      ext,
      lxScriptId: fromLx ? cached.lxScriptId || '' : '',
      lxGeneration: fromLx
        ? Number(store.state.lxSourceState?.runtime?.generation) || 0
        : 0,
    };
  }
  _onlineSourceOrder() {
    const preferred = store.state.settings.preferredAudioSource;
    return Object.hasOwn(ONLINE_SOURCE_ORDER, preferred)
      ? ONLINE_SOURCE_ORDER[preferred]
      : ONLINE_SOURCE_ORDER.netease;
  }
  async _resolveOnlineSource(track, options = {}) {
    const { attempted = new Set(), onStage } = options;
    const lxConfig = store.state.lxSourceState?.config;
    for (const name of this._onlineSourceOrder()) {
      if (options.cancelled?.()) return null;
      if (attempted.has(name)) continue;
      let source;
      if (name === 'netease') {
        onStage?.('正在获取网易云音源…');
        source = await this._resolveNeteaseSource(track, options);
      } else if (
        name === 'lx' &&
        process.env.IS_TAURI &&
        lxConfig?.enabled !== false &&
        lxConfig?.activeScriptId
      ) {
        onStage?.('正在通过 LX 自定义源解析…');
        source = await this._resolveLxSource(track, options).catch(() => null);
      } else if (
        name === 'unm' &&
        getIpcAdapter() &&
        store.state.settings.enableUnblockNeteaseMusic !== false
      ) {
        onStage?.('正在解灰匹配音源…');
        source = await this._resolveUnmSource(track).catch(() => null);
      } else {
        continue;
      }
      attempted.add(name);
      if (source?.sourceUrl) return source;
    }
    return null;
  }
  async _resolveNeteaseSource(track, options) {
    if (isAccountLoggedIn()) {
      const { requestedLevel } = this._sourceQualityRequest(track, options);
      const cacheVersion = getSourceCacheVersion();
      const result = await getMP3(track.id, requestedLevel).catch(error => {
        if (sourceErrorCode(error)) throw error;
        return null;
      });
      if (result?.code === 301) throw new Error('AUTH_REQUIRED');
      const info = result?.data?.[0];
      if (info?.url && !this._isTrialSongUrl(info)) {
        const sourceUrl = resolveAudioProxyUrl(
          String(info.url).replace(/^http:/, 'https:')
        );
        const actualExt =
          normalizeExt(info.type) || extractExtFromUrl(sourceUrl);
        const actualLevel = String(info.level || '')
          .trim()
          .toLowerCase();
        const cacheSpec =
          !info.nativeCache && store.state.settings.automaticallyCacheSongs
            ? {
                track,
                url: sourceUrl,
                bitRate: info.br,
                from: 'netease',
                meta: {
                  ext: actualExt,
                  level: actualLevel,
                  contentVersion: info.md5,
                  cacheVersion,
                },
              }
            : null;
        return {
          sourceUrl,
          cacheGrant: info.nativeCache,
          expiresAt: info.expi > 0 ? Date.now() + info.expi * 1000 : null,
          blobUrl: null,
          cacheSpec,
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
        };
      }
    } else if (!options.levelOverride) {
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
      };
    }
    return null;
  }

  async _resolveLxSource(track, options) {
    const { requestedLevel } = this._sourceQualityRequest(track, options);
    const cacheVersion = getSourceCacheVersion();
    const lxRes = await lxResolveMusicUrl(
      track,
      requestedLevel,
      options.prefetch
    ).catch(() => null);
    if (lxRes?.url) {
      const sourceUrl = resolveAudioProxyUrl(lxRes.proxyUrl || lxRes.url);
      const lxFrom = `lx:${lxRes.scriptName || 'LX'}`;
      const ext =
        normalizeExt(lxRes.ext) || extractExtFromUrl(lxRes.url) || 'mp3';
      const bitRate = Number(lxRes.bitRate) || 320000;
      const actualLevel = String(lxRes.level || '').toLowerCase();
      const cacheSpec = store.state.settings.automaticallyCacheSongs
        ? {
            track,
            url: sourceUrl,
            bitRate,
            from: lxFrom,
            meta: {
              ext,
              level: actualLevel,
              lxScriptId: lxRes.scriptId || '',
              lxScriptVersion: lxRes.scriptVersion || '',
              cacheVersion,
            },
          }
        : null;
      return {
        sourceUrl,
        blobUrl: null,
        cacheSpec,
        audioSourceMeta: formatQualityBadge(lxFrom, bitRate, ext, actualLevel),
        sourceType: 'lx',
        requestedLevel,
        actualLevel: actualLevel || requestedLevel,
        ext,
        lxScriptId: lxRes.scriptId || '',
        lxGeneration:
          Number(lxRes.generation) ||
          Number(store.state.lxSourceState?.runtime?.generation) ||
          0,
      };
    }
    return null;
  }
  async _resolveUnmSource(track, unmSources = store.state.settings.unmSource) {
    const ipc = getIpcAdapter();
    if (!ipc || store.state.settings.enableUnblockNeteaseMusic === false) {
      return null;
    }
    const searchMode =
      store.state.settings.unmSearchMode === 'order-first' ? 1 : 0;
    const cacheVersion = getSourceCacheVersion();
    const retrieveSongInfo = await ipc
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
        cacheSpec: source.cacheSpec,
        blobUrl,
        audioSourceMeta: formatQualityBadge(unmFrom, 128000, ext),
        sourceType: 'unm',
        unmSource: sourceUrl ? 'bilibili' : '',
        requestedLevel: '',
        actualLevel: '',
        ext,
      };
    }

    const ext = extractExtFromUrl(retrieveSongInfo.url);
    const cacheSpec = store.state.settings.automaticallyCacheSongs
      ? {
          track,
          url: retrieveSongInfo.url,
          bitRate: 128000,
          from: unmFrom,
          meta: { ext, cacheVersion },
        }
      : null;
    return {
      sourceUrl: retrieveSongInfo.url,
      blobUrl: null,
      cacheSpec,
      audioSourceMeta: formatQualityBadge(unmFrom, 128000, ext),
      sourceType: 'unm',
      requestedLevel: '',
      actualLevel: '',
      ext,
    };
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
        releaseSource(resolved);
        return null;
      }
      if (resolved?.sourceUrl) return resolved;
    }
    return null;
  }

  async recover(ctx, code, cancelled, stage) {
    const { track, source, attempted } = ctx;
    if (track._local || isLocalTrackId(track.id)) return null;
    if (source.unmSource === 'bilibili') {
      const resolved = await this._recoverBilibiliSource(
        track,
        ctx,
        cancelled,
        stage
      );
      if (resolved || cancelled()) return resolved;
    }
    if (source.sourceType === 'cache') {
      stage('缓存损坏，正在重新拉取音源…');
      await deleteTrackSource(track.id, source.cacheKey).catch(() => {});
      if (cancelled()) return null;
      const fresh = await this._resolveOnlineSource(track, {
        attempted,
        cancelled,
        levelOverride: ctx.levelOverride,
      });
      if (fresh || cancelled()) return fresh;
    }
    let corrupt = false;
    if (source.cacheGrant && !ctx.retried && (code === 3 || code === 4)) {
      corrupt = await window.__TAURI__.core
        .invoke('playback_cache_verify', {
          grant: source.cacheGrant,
        })
        .catch(() => false);
      if (cancelled()) return null;
    }
    if (
      source.sourceType === 'netease' &&
      !ctx.retried &&
      (corrupt ||
        sourceExpired(source) ||
        code === 1 ||
        code === 2 ||
        code === 'play')
    ) {
      ctx.retried = true;
      stage('播放中断，正在重新连接…');
      const fresh = await this._resolveNeteaseSource(track, {
        levelOverride: source.actualLevel,
      });
      if (cancelled()) return null;
      if (
        fresh &&
        (!sourceExpired(source) || fresh.sourceUrl !== source.sourceUrl)
      )
        return fresh;
    }
    if (
      ['netease', 'cache'].includes(source.sourceType) &&
      isAccountLoggedIn()
    ) {
      const failed = ctx.failedLevels;
      if (source.requestedLevel) failed.add(source.requestedLevel);
      if (source.actualLevel) failed.add(source.actualLevel);
      let level = getNextDowngradeLevel(
        failed,
        source.actualLevel || source.requestedLevel
      );
      while (level) {
        failed.add(level);
        const label = LEVEL_DISPLAY_LABELS[level] || level;
        stage(`当前音质不可用，降级尝试 ${label}…`);
        const fallback = await this._resolveNeteaseSource(track, {
          levelOverride: level,
        });
        if (cancelled()) return null;
        if (
          fallback &&
          fallback.sourceUrl !== source.sourceUrl &&
          (fallback.actualLevel === level || !failed.has(fallback.actualLevel))
        ) {
          store.dispatch(
            'showToast',
            `当前音质播放失败，已自动降级为 ${fallback.audioSourceMeta?.label || label}`
          );
          return fallback;
        }
        level = getNextDowngradeLevel(failed, level);
      }
    }
    if (source.sourceType === 'lx' && !ctx.lxRefreshed) {
      ctx.lxRefreshed = true;
      stage('LX 音源链接失效，正在刷新…');
      const refreshed = await this._resolveLxSource(track, {
        levelOverride: source.requestedLevel,
      }).catch(() => null);
      if (cancelled()) return null;
      if (refreshed && refreshed.sourceUrl !== source.sourceUrl)
        return refreshed;
    }
    const other = await this._resolveOnlineSource(track, {
      attempted,
      cancelled,
    });
    if (other && !cancelled()) {
      const name = { lx: 'LX 自定义音源', unm: 'UNM 解灰音源' }[
        other.sourceType
      ];
      store.dispatch('showToast', `播放失败，已切换至${name || '网易云音乐'}`);
    }
    return other;
  }
}
