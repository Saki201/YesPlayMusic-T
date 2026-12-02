/**
 * 音频音质档位映射、格式 / MIME / 魔数校验与真实音质胶囊文案格式化。
 * 纯函数实现，无浏览器全局强依赖，便于单元测试与缓存层/播放器共用。
 */

export const QUALITY_TO_LEVEL = {
  128000: 'standard',
  192000: 'higher',
  320000: 'exhigh',
  flac: 'lossless',
  lossless: 'lossless',
  999000: 'hires',
  hires: 'hires',
  standard: 'standard',
  higher: 'higher',
  exhigh: 'exhigh',
  jymaster: 'jymaster',
  jyeffect: 'jyeffect',
  sky: 'sky',
};

export const LEVEL_TO_BR = {
  standard: '128000',
  higher: '192000',
  exhigh: '320000',
  lossless: '999000',
  hires: '999000',
  jymaster: '999000',
  jyeffect: '999000',
  sky: '999000',
};

export const LEVEL_DISPLAY_LABELS = {
  jymaster: 'Hi-Res',
  sky: 'Hi-Res',
  jyeffect: 'Hi-Res',
  hires: 'Hi-Res',
  lossless: 'FLAC',
  exhigh: '320K',
  higher: '192K',
  standard: '128K',
};

export const DOWNGRADE_LEVEL_CHAIN = ['hires', 'lossless', 'exhigh'];

const HIRES_LEVELS = new Set(['hires', 'jymaster', 'sky', 'jyeffect']);

const KNOWN_AUDIO_EXTS = new Set([
  'flac',
  'mp3',
  'm4a',
  'mp4',
  'aac',
  'ogg',
  'opus',
  'wav',
  'webm',
  'alac',
  'ape',
  'wma',
]);

const EXT_TO_MIME = {
  flac: 'audio/flac',
  mp3: 'audio/mpeg',
  m4a: 'audio/mp4',
  mp4: 'audio/mp4',
  aac: 'audio/aac',
  ogg: 'audio/ogg',
  opus: 'audio/opus',
  wav: 'audio/wav',
  webm: 'audio/webm',
};

const MIME_TO_EXT = {
  'audio/flac': 'flac',
  'audio/x-flac': 'flac',
  'audio/mpeg': 'mp3',
  'audio/mp3': 'mp3',
  'audio/mp4': 'm4a',
  'audio/x-m4a': 'm4a',
  'audio/m4a': 'm4a',
  'audio/aac': 'aac',
  'audio/aacp': 'aac',
  'audio/ogg': 'ogg',
  'application/ogg': 'ogg',
  'audio/opus': 'opus',
  'audio/wav': 'wav',
  'audio/x-wav': 'wav',
  'audio/wave': 'wav',
  'audio/webm': 'webm',
};

const CANONICAL_AUDIO_MIME = {
  'audio/x-flac': 'audio/flac',
  'audio/mp3': 'audio/mpeg',
  'audio/x-m4a': 'audio/mp4',
  'audio/m4a': 'audio/mp4',
  'audio/x-wav': 'audio/wav',
  'audio/wave': 'audio/wav',
  'application/ogg': 'audio/ogg',
};

/**
 * 将设置项中的 musicQuality（如 128000 / 320000 / 'flac' / '999000'）映射到 /song/url/v1 标准 level
 */
export function resolveQualityLevel(quality) {
  if (quality === undefined || quality === null || quality === '') {
    return 'exhigh';
  }
  const key = String(quality).trim().toLowerCase();
  return QUALITY_TO_LEVEL[key] || 'exhigh';
}

/**
 * 依据已失败的 level 集合与当前 level，返回下一个更低档位的 level（仅向下不向上）。
 * 例如：hires -> lossless -> exhigh -> null
 */
export function getNextDowngradeLevel(failedLevels, currentLevel) {
  const failed =
    failedLevels instanceof Set ? failedLevels : new Set(failedLevels || []);
  const norm = String(currentLevel || '')
    .trim()
    .toLowerCase();

  let startIndex = -1;
  if (HIRES_LEVELS.has(norm)) {
    startIndex = 1; // 从 lossless 开始降级
  } else {
    const idx = DOWNGRADE_LEVEL_CHAIN.indexOf(norm);
    if (idx >= 0) {
      startIndex = idx + 1;
    } else {
      return null;
    }
  }

  for (let i = startIndex; i < DOWNGRADE_LEVEL_CHAIN.length; i++) {
    const candidate = DOWNGRADE_LEVEL_CHAIN[i];
    if (!failed.has(candidate)) {
      return candidate;
    }
  }
  return null;
}

export function normalizeExt(raw) {
  if (!raw || typeof raw !== 'string') return '';
  const cleaned = raw.trim().toLowerCase().replace(/^\./, '').split(/[?#]/)[0];
  if (cleaned === 'mpeg') return 'mp3';
  return KNOWN_AUDIO_EXTS.has(cleaned) ? cleaned : '';
}

export function extractExtFromUrl(url) {
  if (!url || typeof url !== 'string') return '';
  if (url.startsWith('data:')) {
    const m = /^data:([^;,]+)/i.exec(url);
    return m ? mimeToAudioExt(m[1]) : '';
  }
  try {
    const pathname = url.includes('://')
      ? new URL(url).pathname
      : url.split(/[?#]/)[0];
    const lastSeg = pathname.split('/').pop() || '';
    const dot = lastSeg.lastIndexOf('.');
    if (dot <= 0) return '';
    return normalizeExt(lastSeg.slice(dot + 1));
  } catch (_) {
    const path = url.split(/[?#]/)[0];
    const dot = path.lastIndexOf('.');
    return dot > 0 ? normalizeExt(path.slice(dot + 1)) : '';
  }
}

export function extToAudioMime(ext) {
  const norm = normalizeExt(ext);
  return EXT_TO_MIME[norm] || '';
}

export function mimeToAudioExt(mime) {
  if (!mime || typeof mime !== 'string') return '';
  const base = mime.split(';')[0].trim().toLowerCase();
  return MIME_TO_EXT[base] || '';
}

function toUint8Array(buffer) {
  if (!buffer) return null;
  if (buffer instanceof Uint8Array) return buffer;
  if (ArrayBuffer.isView(buffer)) {
    return new Uint8Array(buffer.buffer, buffer.byteOffset, buffer.byteLength);
  }
  if (buffer instanceof ArrayBuffer) {
    return new Uint8Array(buffer);
  }
  return null;
}

function isAsciiLetter(code) {
  return (code >= 0x41 && code <= 0x5a) || (code >= 0x61 && code <= 0x7a);
}

/**
 * 通过文件头魔数检测是否为合法音频数据，拦截 HTML/XML/JSON 错误页。
 */
export function detectAudioMagic(buffer) {
  const bytes = toUint8Array(buffer);
  if (!bytes || bytes.byteLength < 12) {
    return { valid: false, reason: 'too-small', mime: '', ext: '' };
  }

  // 跳过 UTF-8 BOM 与前导空白，拦截 HTML / XML / JSON 文本错误响应
  let offset = 0;
  if (
    bytes.byteLength >= 3 &&
    bytes[0] === 0xef &&
    bytes[1] === 0xbb &&
    bytes[2] === 0xbf
  ) {
    offset = 3;
  }
  while (
    offset < Math.min(bytes.byteLength, 32) &&
    (bytes[offset] === 0x20 ||
      bytes[offset] === 0x09 ||
      bytes[offset] === 0x0a ||
      bytes[offset] === 0x0d)
  ) {
    offset++;
  }
  if (offset < bytes.byteLength - 1) {
    const c0 = bytes[offset];
    const c1 = bytes[offset + 1];
    // HTML / XML: <!doctype, <html, <?xml, <head, <body 等
    if (c0 === 0x3c && (c1 === 0x21 || c1 === 0x3f || isAsciiLetter(c1))) {
      return { valid: false, reason: 'html-or-xml', mime: '', ext: '' };
    }
    // JSON: {"code":...} 或 [{"..."}]
    if (
      (c0 === 0x7b || c0 === 0x5b) &&
      (c1 === 0x22 || c1 === 0x7b || c1 === 0x5b || c1 === 0x7d || c1 === 0x5d)
    ) {
      return { valid: false, reason: 'json', mime: '', ext: '' };
    }
  }

  // fLaC
  if (
    bytes[0] === 0x66 &&
    bytes[1] === 0x4c &&
    bytes[2] === 0x61 &&
    bytes[3] === 0x43
  ) {
    return { valid: true, mime: 'audio/flac', ext: 'flac' };
  }

  // ID3v2 标签（通常是 MP3，少数情况下包在 FLAC 外层）
  if (bytes[0] === 0x49 && bytes[1] === 0x44 && bytes[2] === 0x33) {
    const tagSize =
      ((bytes[6] & 0x7f) << 21) |
      ((bytes[7] & 0x7f) << 14) |
      ((bytes[8] & 0x7f) << 7) |
      (bytes[9] & 0x7f);
    const payloadOffset = 10 + tagSize;
    if (
      payloadOffset + 4 <= bytes.byteLength &&
      bytes[payloadOffset] === 0x66 &&
      bytes[payloadOffset + 1] === 0x4c &&
      bytes[payloadOffset + 2] === 0x61 &&
      bytes[payloadOffset + 3] === 0x43
    ) {
      return { valid: true, mime: 'audio/flac', ext: 'flac' };
    }
    return { valid: true, mime: 'audio/mpeg', ext: 'mp3' };
  }

  // ISO BMFF / MP4 / M4A: ....ftyp
  if (
    bytes[4] === 0x66 &&
    bytes[5] === 0x74 &&
    bytes[6] === 0x79 &&
    bytes[7] === 0x70
  ) {
    return { valid: true, mime: 'audio/mp4', ext: 'm4a' };
  }

  // OggS
  if (
    bytes[0] === 0x4f &&
    bytes[1] === 0x67 &&
    bytes[2] === 0x67 &&
    bytes[3] === 0x53
  ) {
    return { valid: true, mime: 'audio/ogg', ext: 'ogg' };
  }

  // RIFF....WAVE
  if (
    bytes[0] === 0x52 &&
    bytes[1] === 0x49 &&
    bytes[2] === 0x46 &&
    bytes[3] === 0x46 &&
    bytes[8] === 0x57 &&
    bytes[9] === 0x41 &&
    bytes[10] === 0x56 &&
    bytes[11] === 0x45
  ) {
    return { valid: true, mime: 'audio/wav', ext: 'wav' };
  }

  // WebM / Matroska EBML
  if (
    bytes[0] === 0x1a &&
    bytes[1] === 0x45 &&
    bytes[2] === 0xdf &&
    bytes[3] === 0xa3
  ) {
    return { valid: true, mime: 'audio/webm', ext: 'webm' };
  }

  // MPEG Audio 帧同步或 ADTS AAC 帧同步
  if (bytes[0] === 0xff && (bytes[1] & 0xe0) === 0xe0) {
    if ((bytes[1] & 0x06) === 0x00) {
      return { valid: true, mime: 'audio/aac', ext: 'aac' };
    }
    return { valid: true, mime: 'audio/mpeg', ext: 'mp3' };
  }

  return { valid: true, mime: '', ext: '', unknown: true };
}

/**
 * 综合校验 HTTP Content-Type 与二进制魔数，解析出可安全存入 IndexedDB 的真实 MIME 与扩展名。
 * 非音频响应（如 HTML 403/404、JSON 报错页、图片等）直接返回 null，阻止写入缓存。
 */
export function validateAndResolveAudioMime(
  contentTypeHeader,
  buffer,
  fallbackExt = '',
  url = ''
) {
  const magic = detectAudioMagic(buffer);
  if (!magic.valid) {
    return null;
  }

  const rawCt = String(contentTypeHeader || '')
    .split(';')[0]
    .trim()
    .toLowerCase();

  // 显式拒绝文本 / JSON / XML / 脚本 / 图片等非音频类型
  if (
    rawCt.startsWith('text/') ||
    rawCt.startsWith('image/') ||
    rawCt === 'application/json' ||
    rawCt === 'application/xml' ||
    rawCt === 'application/xhtml+xml' ||
    rawCt === 'application/javascript' ||
    rawCt === 'application/pdf'
  ) {
    return null;
  }

  const isAudioHeader =
    rawCt.startsWith('audio/') || rawCt === 'application/ogg';
  const isGenericBinary =
    rawCt === '' ||
    rawCt === 'application/octet-stream' ||
    rawCt === 'binary/octet-stream';

  // 若 Content-Type 不是 audio/*，仅允许在通用二进制流下凭借明确的音频魔数放行
  if (!isAudioHeader) {
    if (isGenericBinary && magic.mime) {
      return {
        mime: magic.mime,
        ext: magic.ext || normalizeExt(fallbackExt) || extractExtFromUrl(url),
      };
    }
    return null;
  }

  const canonicalHeaderMime = CANONICAL_AUDIO_MIME[rawCt] || rawCt;
  const resolvedMime =
    magic.mime ||
    canonicalHeaderMime ||
    extToAudioMime(fallbackExt) ||
    extToAudioMime(extractExtFromUrl(url));

  const resolvedExt =
    magic.ext ||
    mimeToAudioExt(resolvedMime) ||
    normalizeExt(fallbackExt) ||
    extractExtFromUrl(url);

  return {
    mime: resolvedMime,
    ext: resolvedExt,
  };
}

/**
 * 严格依据服务端返回的 level + type（ext）及真实码率构造音质胶囊与悬浮详情。
 * - label: 胶囊短文本（Hi-Res / FLAC / 320K / 192K / 128K / 本地·FLAC / UNM·Bili）
 * - detail: 悬浮完整信息（如 "网易云 · FLAC · 968 kbps"）
 */
export function formatQualityBadge(source, bitRate, ext = '', level = '') {
  const br = Number(bitRate) || 0;
  const kbps = br > 0 ? Math.round(br / 1000) : 0;
  const normExt = normalizeExt(ext);
  const normLevel = String(level || '')
    .trim()
    .toLowerCase();
  const formatUpper = normExt ? normExt.toUpperCase() : '';

  if (source === 'local') {
    const fmt = formatUpper || 'LOCAL';
    const detailParts = ['本地文件', fmt];
    if (kbps > 0) detailParts.push(`${kbps} kbps`);
    return {
      label: `本地·${fmt}`,
      source: 'local',
      bitRate: br,
      format: fmt,
      level: '',
      detail: detailParts.join(' · '),
    };
  }

  if (source && source.startsWith('unm:')) {
    const provider = source.slice(4);
    const shortMap = {
      bilibili: 'Bili',
      kugou: '酷狗',
      pyncm: 'PyNCM',
      ytdl: 'YT',
    };
    const shortName = shortMap[provider] || provider || 'UNM';
    const detailParts = [`解灰(${shortName})`];
    if (formatUpper) detailParts.push(formatUpper);
    if (kbps > 0) detailParts.push(`${kbps} kbps`);
    return {
      label: `UNM·${shortName}`,
      source,
      bitRate: br || 128000,
      format: formatUpper,
      level: '',
      detail: detailParts.join(' · '),
    };
  }

  // 网易云官方源：优先严格遵循服务端返回的 level + type（ext）
  let label = '';
  if (HIRES_LEVELS.has(normLevel)) {
    if (normExt === 'mp3') {
      label = br >= 300000 ? '320K' : br >= 180000 ? '192K' : '128K';
    } else {
      label = 'Hi-Res';
    }
  } else if (normLevel === 'lossless') {
    if (normExt === 'mp3') {
      label = br >= 300000 ? '320K' : br >= 180000 ? '192K' : '128K';
    } else {
      label = 'FLAC';
    }
  } else if (normLevel === 'exhigh') {
    label = normExt === 'flac' ? 'FLAC' : '320K';
  } else if (normLevel === 'higher') {
    label = normExt === 'flac' ? 'FLAC' : '192K';
  } else if (normLevel === 'standard') {
    label = normExt === 'flac' ? 'FLAC' : '128K';
  } else {
    // 兼容旧 /song/url 回退或老缓存（无 level 字段）
    // 16-bit/44.1kHz PCM 理论上限 1411.2 kbps，避免普通 1000kbps FLAC 被误标 Hi-Res
    if (normExt === 'flac') {
      label = br >= 1412000 ? 'Hi-Res' : 'FLAC';
    } else if (br >= 1412000) {
      label = 'Hi-Res';
    } else if (br >= 350000) {
      label = 'FLAC';
    } else if (br >= 300000) {
      label = '320K';
    } else if (br >= 180000) {
      label = '192K';
    } else if (br > 0) {
      label = '128K';
    } else {
      label = '标准';
    }
  }

  const inferredFormat =
    formatUpper || (label === 'Hi-Res' || label === 'FLAC' ? 'FLAC' : 'MP3');
  const formatText =
    label === 'Hi-Res' && inferredFormat === 'FLAC'
      ? 'Hi-Res FLAC'
      : inferredFormat;

  const detailParts = ['网易云', formatText];
  if (kbps > 0) detailParts.push(`${kbps} kbps`);

  return {
    label,
    source: source || 'netease',
    bitRate: br,
    format: inferredFormat,
    level: normLevel,
    detail: detailParts.join(' · '),
  };
}
