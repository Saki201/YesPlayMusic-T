import COMMAND_CONTRACT_DATA from '../../contracts/playback/command.v1.json';
import md5 from '../utils/md5';

// 对外条目使用 e-N，D1 存档和原生桥只传序号。歌曲 ID 不能代替条目标识。
export const validTrackId = id =>
  Number.isSafeInteger(id) || (typeof id === 'string' && id.length > 0);

export function validEntryId(id) {
  return (
    typeof id === 'string' &&
    /^e-[1-9]\d*$/.test(id) &&
    Number(id.slice(2)) < Number.MAX_SAFE_INTEGER
  );
}

export const entryIdFromSerial = serial =>
  Number.isSafeInteger(serial) && serial > 0 && serial < Number.MAX_SAFE_INTEGER
    ? 'e-' + serial
    : null;

export const entrySerial = id => (id ? Number(id.slice(2)) : null);
export const serial = entry => entrySerial(entry?.entryId);

export function queueEntry(number, trackId) {
  return Object.freeze({ entryId: entryIdFromSerial(number), trackId });
}

export function repeatModeFromLegacy(mode) {
  if (mode === 'on') return 'all';
  if (mode === 'off' || mode === 'all' || mode === 'one') return mode;
  return null;
}

export function nextRepeatMode(mode) {
  return { off: 'all', all: 'one', one: 'off' }[mode];
}

const packEntry = entry => [serial(entry), entry.trackId];

export function queueLayout(queue) {
  return {
    entries: queue.entries.map(packEntry),
    shuffled: queue.randomOrder?.map(serial) ?? null,
  };
}

function creditRef(item) {
  return {
    id: validTrackId(item.id) ? item.id : null,
    name: String(item.name || ''),
  };
}

export function trackRef(track) {
  if (!track?.id) return null;
  const album = track.al || track.album;
  const artists = track.ar || track.artists;
  const duration = Math.round(track.dt || track.duration);
  return {
    id: track.id,
    name: String(track.name || ''),
    dt: Number.isSafeInteger(duration) && duration > 0 ? duration : 0,
    artists: Array.isArray(artists)
      ? artists.filter(Boolean).map(creditRef)
      : [],
    album:
      album?.id || album?.name || album?.picUrl
        ? {
            ...creditRef(album),
            picUrl: album.picUrl?.match?.(
              /^https?:\/\/p\d+\.music\.126\.net\/[^?#]+/
            )?.[0],
          }
        : null,
  };
}

export function queueState(player, queue) {
  return {
    queueRevision: queue.revision,
    cursor: queue.cursor,
    current: serial(player._entry),
    track: player.enabled ? trackRef(player.currentTrack) : null,
    upNext: queue.upNext.map(packEntry),
    repeatMode: queue.repeatMode,
    reversed: queue.reversed,
  };
}

export const PLAYBACK_COMMAND_CONTRACT = Object.freeze(COMMAND_CONTRACT_DATA);
export const PLAYBACK_PROTOCOL_VERSION = COMMAND_CONTRACT_DATA.protocolVersion;
export const SUPPORTED_PROTOCOL_VERSIONS = Object.freeze([
  ...COMMAND_CONTRACT_DATA.supportedProtocolVersions,
]);
export const DEFAULT_COMMAND_CLIENT_ID = COMMAND_CONTRACT_DATA.defaultClientId;
export const COMMAND_STORAGE_VERSION =
  COMMAND_CONTRACT_DATA.storageSchemaVersion;
export const COMMAND_STORAGE_KEY = COMMAND_CONTRACT_DATA.storageKey;
export const COMMAND_LIMITS = Object.freeze({
  ...COMMAND_CONTRACT_DATA.limits,
});
export const COMMAND_IPC_CHANNELS = Object.freeze({
  ...COMMAND_CONTRACT_DATA.ipcChannels,
});
export const COMMAND_STATUSES = Object.freeze(
  new Set(COMMAND_CONTRACT_DATA.statuses)
);
export const TERMINAL_COMMAND_STATUSES = Object.freeze(
  new Set(COMMAND_CONTRACT_DATA.terminalStatuses)
);
export const QUEUE_WRITE_COMMANDS = Object.freeze(
  new Set(COMMAND_CONTRACT_DATA.queueWriteTypes)
);
export const HANDOFF_CONTROL_COMMANDS = Object.freeze(
  new Set(COMMAND_CONTRACT_DATA.handoffControlTypes)
);
export const SNAPSHOT_GUARDED_COMMANDS = Object.freeze(
  new Set(COMMAND_CONTRACT_DATA.snapshotGuardedTypes)
);

const FINGERPRINT_RE = /^(?:md5:[0-9a-f]{32}|sha256:[0-9a-f]{64})$/;
const RESERVED_ENVELOPE_KEYS = new Set([
  'protocolVersion',
  'sessionId',
  'clientId',
  'commandId',
  'type',
  'payload',
  'revision',
  'expectedRevision',
  'expectedQueueRevision',
  'expectedEntryId',
  'expectedPlayId',
]);

export function isPlainObject(value) {
  if (!value || typeof value !== 'object' || Array.isArray(value)) return false;
  const proto = Object.getPrototypeOf(value);
  return proto === Object.prototype || proto === null;
}

export function validProtocolVersion(version) {
  return (
    Number.isSafeInteger(version) &&
    version >= 1 &&
    version <= COMMAND_LIMITS.maxSafeInteger
  );
}

export function isSupportedProtocolVersion(
  version,
  supported = SUPPORTED_PROTOCOL_VERSIONS
) {
  return validProtocolVersion(version) && supported.includes(version);
}

export function negotiateProtocolVersion(
  requested,
  supported = SUPPORTED_PROTOCOL_VERSIONS
) {
  if (requested === undefined || requested === null) {
    return { ok: true, protocolVersion: PLAYBACK_PROTOCOL_VERSION };
  }
  const available = [...supported]
    .filter(validProtocolVersion)
    .sort((a, b) => b - a);
  if (typeof requested === 'number') {
    return isSupportedProtocolVersion(requested, available)
      ? { ok: true, protocolVersion: requested }
      : { ok: false, error: 'INCOMPATIBLE_VERSION' };
  }
  if (Array.isArray(requested)) {
    const match = available.find(version => requested.includes(version));
    return match !== undefined
      ? { ok: true, protocolVersion: match }
      : { ok: false, error: 'INCOMPATIBLE_VERSION' };
  }
  if (isPlainObject(requested)) {
    if (Array.isArray(requested.supported)) {
      return negotiateProtocolVersion(requested.supported, available);
    }
    if (requested.protocolVersion !== undefined) {
      return negotiateProtocolVersion(requested.protocolVersion, available);
    }
    if (
      validProtocolVersion(requested.min) &&
      validProtocolVersion(requested.max) &&
      requested.min <= requested.max
    ) {
      const match = available.find(
        version => version >= requested.min && version <= requested.max
      );
      return match !== undefined
        ? { ok: true, protocolVersion: match }
        : { ok: false, error: 'INCOMPATIBLE_VERSION' };
    }
  }
  return { ok: false, error: 'INCOMPATIBLE_VERSION' };
}

export function validProtocolId(value, maxLength = COMMAND_LIMITS.maxIdLength) {
  if (typeof value !== 'string') return false;
  if (value.length === 0 || value.length > maxLength) return false;
  if (value.trim() !== value) return false;
  for (let i = 0; i < value.length; i++) {
    const code = value.charCodeAt(i);
    if (code <= 0x1f || (code >= 0x7f && code <= 0x9f)) return false;
  }
  return true;
}

export const validSessionId = value => validProtocolId(value);
export const validClientId = value => validProtocolId(value);
export const validCommandId = value => validProtocolId(value);
export const validCommandType = value =>
  validProtocolId(value, COMMAND_LIMITS.maxTypeLength);

export function validRevision(value) {
  return (
    Number.isSafeInteger(value) &&
    value >= 0 &&
    value <= COMMAND_LIMITS.maxSafeInteger
  );
}

export function normalizeRevision(value, fallback = 0) {
  if (!validRevision(value)) return fallback;
  return value === 0 ? 0 : value;
}

export function validCommandStatus(status) {
  return typeof status === 'string' && COMMAND_STATUSES.has(status);
}

export function isTerminalCommandStatus(status) {
  return typeof status === 'string' && TERMINAL_COMMAND_STATUSES.has(status);
}

export function normalizeErrorCode(error) {
  if (error === undefined || error === null) return undefined;
  const raw = String(error).trim();
  if (!raw) return 'UNKNOWN';
  let cleaned = '';
  for (
    let i = 0;
    i < raw.length && cleaned.length < COMMAND_LIMITS.maxErrorLength;
    i++
  ) {
    const code = raw.charCodeAt(i);
    if (code <= 0x1f || (code >= 0x7f && code <= 0x9f)) continue;
    cleaned += raw[i];
  }
  return cleaned || 'UNKNOWN';
}

export function validCommandFingerprint(value) {
  return typeof value === 'string' && FINGERPRINT_RE.test(value);
}

export function commandKey(sessionId, clientId, commandId) {
  return JSON.stringify([sessionId, clientId, commandId]);
}

function serializeCanonical(value, depth, maxDepth, seen) {
  if (value === null) return 'null';
  const kind = typeof value;
  if (kind === 'boolean') return value ? 'true' : 'false';
  if (kind === 'number') {
    if (!Number.isFinite(value)) return null;
    return value === 0 ? '0' : JSON.stringify(value);
  }
  if (kind === 'string') return JSON.stringify(value);
  if (kind !== 'object') return null;
  if (depth >= maxDepth) return null;
  if (seen.has(value)) return null;
  seen.add(value);
  try {
    if (Array.isArray(value)) {
      const parts = new Array(value.length);
      for (let i = 0; i < value.length; i++) {
        const item = value[i];
        if (item === undefined) {
          parts[i] = 'null';
          continue;
        }
        const encoded = serializeCanonical(item, depth + 1, maxDepth, seen);
        if (encoded === null) return null;
        parts[i] = encoded;
      }
      return '[' + parts.join(',') + ']';
    }
    if (!isPlainObject(value)) return null;
    const keys = Object.keys(value)
      .filter(key => value[key] !== undefined)
      .sort();
    const parts = [];
    for (const key of keys) {
      const encoded = serializeCanonical(value[key], depth + 1, maxDepth, seen);
      if (encoded === null) return null;
      parts.push(JSON.stringify(key) + ':' + encoded);
    }
    return '{' + parts.join(',') + '}';
  } finally {
    seen.delete(value);
  }
}

export function canonicalizeJson(
  value,
  maxDepth = COMMAND_LIMITS.maxPayloadDepth
) {
  return serializeCanonical(value, 0, maxDepth, new Set());
}

export function fingerprintCommand(envelope) {
  const canonical = canonicalizeJson(envelope, COMMAND_LIMITS.maxPayloadDepth);
  if (canonical === null) return null;
  return 'md5:' + md5(canonical);
}

export function createCommandEnvelope(input = {}) {
  const envelope = {
    protocolVersion: input.protocolVersion ?? PLAYBACK_PROTOCOL_VERSION,
    sessionId: input.sessionId,
    clientId: input.clientId ?? DEFAULT_COMMAND_CLIENT_ID,
    commandId: input.commandId,
    type: input.type,
    payload: input.payload === undefined ? {} : input.payload,
  };
  if (input.revision !== undefined) {
    envelope.revision = normalizeRevision(input.revision, input.revision);
  }
  if (input.expectedRevision !== undefined) {
    envelope.expectedRevision = normalizeRevision(
      input.expectedRevision,
      input.expectedRevision
    );
  }
  if (input.expectedQueueRevision !== undefined) {
    envelope.expectedQueueRevision = normalizeRevision(
      input.expectedQueueRevision,
      input.expectedQueueRevision
    );
  }
  if (input.expectedEntryId !== undefined) {
    envelope.expectedEntryId = input.expectedEntryId;
  }
  if (input.expectedPlayId !== undefined) {
    envelope.expectedPlayId = input.expectedPlayId;
  }
  return envelope;
}

export function normalizeCommandEnvelope(raw, options = {}) {
  if (!isPlainObject(raw)) return { ok: false, error: 'INVALID_ARGUMENT' };
  const supported = options.supportedVersions ?? SUPPORTED_PROTOCOL_VERSIONS;
  const protocolVersion =
    raw.protocolVersion === undefined && options.allowImplicitVersion
      ? PLAYBACK_PROTOCOL_VERSION
      : raw.protocolVersion;
  if (!isSupportedProtocolVersion(protocolVersion, supported)) {
    return { ok: false, error: 'INCOMPATIBLE_VERSION' };
  }
  if (!validSessionId(raw.sessionId)) {
    return { ok: false, error: 'INVALID_ARGUMENT' };
  }
  if (
    options.expectedSessionId !== undefined &&
    raw.sessionId !== options.expectedSessionId
  ) {
    return { ok: false, error: 'STALE_SESSION' };
  }
  if (
    !validClientId(raw.clientId) ||
    !validCommandId(raw.commandId) ||
    !validCommandType(raw.type) ||
    !isPlainObject(raw.payload)
  ) {
    return { ok: false, error: 'INVALID_ARGUMENT' };
  }
  const envelope = {
    protocolVersion: protocolVersion === 0 ? 0 : protocolVersion,
    sessionId: raw.sessionId,
    clientId: raw.clientId,
    commandId: raw.commandId,
    type: raw.type,
    payload: raw.payload,
  };
  for (const field of [
    'revision',
    'expectedRevision',
    'expectedQueueRevision',
  ]) {
    if (raw[field] === undefined) continue;
    if (!validRevision(raw[field])) {
      return { ok: false, error: 'INVALID_ARGUMENT' };
    }
    envelope[field] = normalizeRevision(raw[field]);
  }
  for (const field of ['expectedEntryId', 'expectedPlayId']) {
    if (raw[field] === undefined) continue;
    if (raw[field] !== null && !validProtocolId(raw[field])) {
      return { ok: false, error: 'INVALID_ARGUMENT' };
    }
    envelope[field] = raw[field];
  }
  for (const key of Object.keys(raw)) {
    if (RESERVED_ENVELOPE_KEYS.has(key) || raw[key] === undefined) continue;
    envelope[key] = raw[key];
  }
  if (options.computeFingerprint === false) {
    return { ok: true, envelope, fingerprint: null };
  }
  const fingerprint = fingerprintCommand(envelope);
  if (fingerprint === null) {
    return { ok: false, error: 'INVALID_ARGUMENT' };
  }
  return { ok: true, envelope, fingerprint };
}

export function normalizeCommandResult(raw, options = {}) {
  if (!isPlainObject(raw)) return null;
  const supported = options.supportedVersions ?? SUPPORTED_PROTOCOL_VERSIONS;
  const protocolVersion =
    raw.protocolVersion === undefined && options.allowImplicitVersion
      ? PLAYBACK_PROTOCOL_VERSION
      : raw.protocolVersion;
  if (!isSupportedProtocolVersion(protocolVersion, supported)) return null;
  if (
    !validSessionId(raw.sessionId) ||
    !validClientId(raw.clientId) ||
    !validCommandId(raw.commandId) ||
    !validRevision(raw.revision) ||
    !validCommandStatus(raw.status)
  ) {
    return null;
  }
  const queueRevision =
    raw.queueRevision === undefined && options.allowImplicitQueueRevision
      ? 0
      : raw.queueRevision;
  if (!validRevision(queueRevision)) return null;
  let error;
  if (raw.error !== undefined && raw.error !== null) {
    if (raw.status !== 'failed' || typeof raw.error !== 'string') return null;
    error = normalizeErrorCode(raw.error);
  }
  return Object.freeze({
    protocolVersion,
    commandId: raw.commandId,
    sessionId: raw.sessionId,
    clientId: raw.clientId,
    revision: normalizeRevision(raw.revision),
    queueRevision: normalizeRevision(queueRevision),
    status: raw.status,
    ...(error ? { error } : {}),
  });
}

export function normalizeStoredCommandRecord(raw, options = {}) {
  if (!isPlainObject(raw)) return null;
  const result = normalizeCommandResult(raw.result, {
    allowImplicitVersion: options.allowImplicitVersion,
    allowImplicitQueueRevision: true,
    supportedVersions: options.supportedVersions,
  });
  if (!result) return null;
  let fingerprint;
  if (raw.fingerprint !== undefined && raw.fingerprint !== null) {
    if (!validCommandFingerprint(raw.fingerprint)) return null;
    fingerprint = raw.fingerprint;
  }
  const now = options.now;
  const retryWindowMs = options.retryWindowMs ?? COMMAND_LIMITS.retryWindowMs;
  const recordedAtMs = validRevision(raw.recordedAtMs)
    ? normalizeRevision(raw.recordedAtMs)
    : validRevision(now)
      ? normalizeRevision(now)
      : 0;
  if (!validRevision(raw.expiresAtMs)) return null;
  let expiresAtMs = normalizeRevision(raw.expiresAtMs);
  if (validRevision(now) && expiresAtMs - now > retryWindowMs) {
    expiresAtMs = now + retryWindowMs;
  }
  return Object.freeze({
    result,
    ...(fingerprint ? { fingerprint } : {}),
    recordedAtMs,
    expiresAtMs,
  });
}
