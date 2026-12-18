import {
  COMMAND_IPC_CHANNELS,
  COMMAND_LIMITS,
  COMMAND_STORAGE_KEY,
  COMMAND_STORAGE_VERSION,
  PLAYBACK_PROTOCOL_VERSION,
  commandKey,
  isPlainObject,
  isTerminalCommandStatus,
  normalizeCommandResult,
  normalizeErrorCode,
  normalizeRevision,
  normalizeStoredCommandRecord,
  validClientId,
  validCommandId,
  validSessionId,
} from '../contract';

const textEncoder = new TextEncoder();

export function positiveLimit(value, fallback) {
  return Number.isSafeInteger(value) && value >= 1 ? value : fallback;
}

function utf8ByteLength(text) {
  return textEncoder.encode(text).length;
}

function pruneRecordMap(map, now, maxResults, maxInFlight, retryWindowMs) {
  let changed = false;
  for (const [key, record] of map) {
    if (isTerminalCommandStatus(record.result.status)) {
      let expiresAtMs = record.expiresAtMs;
      if (expiresAtMs - now > retryWindowMs) {
        expiresAtMs = now + retryWindowMs;
        map.set(key, Object.freeze({ ...record, expiresAtMs }));
        changed = true;
      }
      if (expiresAtMs <= now) {
        map.delete(key);
        changed = true;
      }
    }
  }
  let terminalCount = 0;
  let inFlightCount = 0;
  for (const record of map.values()) {
    if (isTerminalCommandStatus(record.result.status)) terminalCount++;
    else inFlightCount++;
  }
  if (terminalCount > maxResults) {
    for (const [key, record] of map) {
      if (terminalCount <= maxResults) break;
      if (isTerminalCommandStatus(record.result.status)) {
        map.delete(key);
        terminalCount--;
        changed = true;
      }
    }
  }
  if (inFlightCount > maxInFlight) {
    for (const [key, record] of map) {
      if (inFlightCount <= maxInFlight) break;
      if (!isTerminalCommandStatus(record.result.status)) {
        map.delete(key);
        inFlightCount--;
        changed = true;
      }
    }
  }
  return changed;
}

function mergeRecordIntoMap(map, rawRecord, options) {
  const { now, maxResults, maxInFlight, retryWindowMs, terminalOnly } = options;
  const record = normalizeStoredCommandRecord(rawRecord, {
    allowImplicitVersion: true,
    now,
    retryWindowMs,
  });
  if (!record) return { ok: false, error: 'INVALID_ARGUMENT', changed: false };
  const terminal = isTerminalCommandStatus(record.result.status);
  if (terminalOnly && !terminal) {
    return { ok: true, record, changed: false, skipped: true };
  }
  pruneRecordMap(map, now, maxResults, maxInFlight, retryWindowMs);
  if (terminal && record.expiresAtMs <= now) {
    return { ok: true, record, changed: false, expired: true };
  }
  const key = commandKey(
    record.result.sessionId,
    record.result.clientId,
    record.result.commandId
  );
  const existing = map.get(key);
  if (existing) {
    if (
      existing.fingerprint &&
      record.fingerprint &&
      existing.fingerprint !== record.fingerprint
    ) {
      return { ok: false, error: 'COMMAND_CONFLICT', changed: false };
    }
    const existingTerminal = isTerminalCommandStatus(existing.result.status);
    if (existingTerminal) {
      return { ok: true, record: existing, changed: false };
    }
    if (!terminal) {
      const next =
        record.result.revision >= existing.result.revision ? record : existing;
      if (next !== existing) map.set(key, next);
      return { ok: true, record: next, changed: next !== existing };
    }
  }
  // 重新插入以维持终态记录按提交顺序淘汰。
  map.delete(key);
  map.set(key, record);
  pruneRecordMap(map, now, maxResults, maxInFlight, retryWindowMs);
  return { ok: true, record, changed: true };
}

function filterRecordList(records, { sessionId, clientId, limit } = {}, cap) {
  const max =
    Number.isSafeInteger(limit) && limit >= 0 ? Math.min(limit, cap) : cap;
  if (max === 0) return [];
  const filtered = records.filter(
    record =>
      (sessionId === undefined || record.result.sessionId === sessionId) &&
      (clientId === undefined || record.result.clientId === clientId)
  );
  return filtered.slice(-max);
}

export function createMemoryCommandResultStore(options = {}) {
  const maxResults = positiveLimit(
    options.maxResults,
    COMMAND_LIMITS.maxResults
  );
  const maxInFlight = positiveLimit(
    options.maxInFlight,
    COMMAND_LIMITS.maxInFlight
  );
  const retryWindowMs = positiveLimit(
    options.retryWindowMs,
    COMMAND_LIMITS.retryWindowMs
  );
  const now =
    typeof options.now === 'function' ? options.now : () => Date.now();
  const entries = new Map();

  return {
    persistent: 'memory',
    get(sessionId, clientId, commandId) {
      if (
        !validSessionId(sessionId) ||
        !validClientId(clientId) ||
        !validCommandId(commandId)
      ) {
        return null;
      }
      pruneRecordMap(entries, now(), maxResults, maxInFlight, retryWindowMs);
      return entries.get(commandKey(sessionId, clientId, commandId)) ?? null;
    },
    set(record) {
      const outcome = mergeRecordIntoMap(entries, record, {
        now: now(),
        maxResults,
        maxInFlight,
        retryWindowMs,
        terminalOnly: false,
      });
      return outcome;
    },
    list(filter = {}) {
      pruneRecordMap(entries, now(), maxResults, maxInFlight, retryWindowMs);
      return filterRecordList(
        Array.from(entries.values()),
        filter,
        maxResults + maxInFlight
      );
    },
    prune() {
      return pruneRecordMap(
        entries,
        now(),
        maxResults,
        maxInFlight,
        retryWindowMs
      );
    },
    clear({ sessionId } = {}) {
      if (sessionId === undefined) {
        const cleared = entries.size;
        entries.clear();
        return { ok: true, cleared };
      }
      let cleared = 0;
      for (const [key, record] of entries) {
        if (record.result.sessionId === sessionId) {
          entries.delete(key);
          cleared++;
        }
      }
      return { ok: true, cleared };
    },
  };
}

export function createStorageCommandResultStore(storage, options = {}) {
  const key =
    typeof options.key === 'string' && options.key
      ? options.key
      : COMMAND_STORAGE_KEY;
  const maxResults = positiveLimit(
    options.maxResults,
    COMMAND_LIMITS.maxResults
  );
  const retryWindowMs = positiveLimit(
    options.retryWindowMs,
    COMMAND_LIMITS.retryWindowMs
  );
  const maxPersistedBytes = positiveLimit(
    options.maxPersistedBytes,
    COMMAND_LIMITS.maxPersistedBytes
  );
  const now =
    typeof options.now === 'function' ? options.now : () => Date.now();
  let readOnly = false;

  function load(currentNow) {
    const map = new Map();
    let raw;
    try {
      raw = storage?.getItem?.(key) ?? null;
    } catch {
      return { map, existed: false, readOnly: true };
    }
    if (raw === null) return { map, existed: false, readOnly: false };
    let parsed;
    try {
      parsed = JSON.parse(raw);
    } catch {
      return { map, existed: true, readOnly: false };
    }
    if (!isPlainObject(parsed)) return { map, existed: true, readOnly: false };
    if (
      Number.isSafeInteger(parsed.version) &&
      parsed.version > COMMAND_STORAGE_VERSION
    ) {
      readOnly = true;
      return { map, existed: true, readOnly: true };
    }
    if (parsed.version !== COMMAND_STORAGE_VERSION) {
      return { map, existed: true, readOnly: false };
    }
    const records = Array.isArray(parsed.records) ? parsed.records : [];
    let dirty = false;
    for (const item of records) {
      const normalized = normalizeStoredCommandRecord(item, {
        allowImplicitVersion: true,
        now: currentNow,
        retryWindowMs,
      });
      if (!normalized || !isTerminalCommandStatus(normalized.result.status)) {
        dirty = true;
        continue;
      }
      if (normalized.expiresAtMs !== item?.expiresAtMs) dirty = true;
      if (normalized.expiresAtMs <= currentNow) {
        dirty = true;
        continue;
      }
      map.set(
        commandKey(
          normalized.result.sessionId,
          normalized.result.clientId,
          normalized.result.commandId
        ),
        normalized
      );
    }
    if (pruneRecordMap(map, currentNow, maxResults, 0, retryWindowMs)) {
      dirty = true;
    }
    return { map, existed: true, readOnly: false, dirty };
  }

  function save(map, existed) {
    if (readOnly) return false;
    const records = Array.from(map.values());
    if (records.length === 0) {
      if (!existed) return true;
      try {
        if (typeof storage?.removeItem === 'function') {
          storage.removeItem(key);
        } else {
          storage?.setItem?.(
            key,
            JSON.stringify({ version: COMMAND_STORAGE_VERSION, records: [] })
          );
        }
        return true;
      } catch {
        return false;
      }
    }
    let encoded = JSON.stringify({
      version: COMMAND_STORAGE_VERSION,
      records,
    });
    while (records.length > 0 && utf8ByteLength(encoded) > maxPersistedBytes) {
      records.shift();
      encoded = JSON.stringify({
        version: COMMAND_STORAGE_VERSION,
        records,
      });
    }
    if (records.length === 0) return save(new Map(), existed);
    try {
      storage?.setItem?.(key, encoded);
      return true;
    } catch {
      return false;
    }
  }

  return {
    persistent: 'storage',
    get(sessionId, clientId, commandId) {
      if (
        !validSessionId(sessionId) ||
        !validClientId(clientId) ||
        !validCommandId(commandId)
      ) {
        return null;
      }
      const { map } = load(now());
      return map.get(commandKey(sessionId, clientId, commandId)) ?? null;
    },
    set(record) {
      if (!isTerminalCommandStatus(record?.result?.status)) {
        return { ok: true, skipped: true };
      }
      const currentNow = now();
      const loaded = load(currentNow);
      if (loaded.readOnly) return { ok: false, error: 'INCOMPATIBLE_VERSION' };
      const outcome = mergeRecordIntoMap(loaded.map, record, {
        now: currentNow,
        maxResults,
        maxInFlight: 0,
        retryWindowMs,
        terminalOnly: true,
      });
      if (!outcome.ok) return outcome;
      if (
        (loaded.dirty || outcome.changed) &&
        !save(loaded.map, loaded.existed)
      ) {
        return {
          ok: false,
          error: 'STORAGE_WRITE_FAILED',
          record: outcome.record,
        };
      }
      return outcome;
    },
    list(filter = {}) {
      const { map } = load(now());
      return filterRecordList(Array.from(map.values()), filter, maxResults);
    },
    prune() {
      if (readOnly) return false;
      const loaded = load(now());
      if (!loaded.existed || loaded.readOnly || !loaded.dirty) return false;
      return save(loaded.map, true);
    },
    clear({ sessionId } = {}) {
      if (readOnly) return { ok: false, cleared: 0 };
      const currentNow = now();
      const loaded = load(currentNow);
      if (loaded.readOnly) return { ok: false, cleared: 0 };
      if (!loaded.existed) return { ok: true, cleared: 0 };
      let cleared = 0;
      for (const [entryKey, record] of loaded.map) {
        if (sessionId === undefined || record.result.sessionId === sessionId) {
          loaded.map.delete(entryKey);
          cleared++;
        }
      }
      if (
        (cleared || loaded.dirty || sessionId === undefined) &&
        !save(loaded.map, true)
      )
        return { ok: false, cleared: 0 };
      return { ok: true, cleared };
    },
  };
}

function coerceRemoteRecord(raw, now, retryWindowMs) {
  if (!raw) return null;
  const wrapped = normalizeStoredCommandRecord(raw, {
    allowImplicitVersion: true,
    now,
    retryWindowMs,
  });
  if (wrapped) return wrapped;
  const result = normalizeCommandResult(raw, {
    allowImplicitVersion: true,
    allowImplicitQueueRevision: true,
  });
  if (!result) return null;
  return Object.freeze({
    result,
    recordedAtMs: now,
    expiresAtMs: now + retryWindowMs,
  });
}

export function createTauriCommandResultStore(invoke, options = {}) {
  const maxResults = positiveLimit(
    options.maxResults,
    COMMAND_LIMITS.maxResults
  );
  const retryWindowMs = positiveLimit(
    options.retryWindowMs,
    COMMAND_LIMITS.retryWindowMs
  );
  const now =
    typeof options.now === 'function' ? options.now : () => Date.now();
  const resolveToken = () =>
    typeof options.token === 'function' ? options.token() : options.token;

  function withToken(payload) {
    const token = resolveToken();
    return typeof token === 'string' && token ? { ...payload, token } : payload;
  }

  function call(channel, payload) {
    return invoke('ipc_send', { channel, args: [withToken(payload)] });
  }

  return {
    persistent: 'tauri',
    async getAsync(sessionId, clientId, commandId) {
      if (
        !validSessionId(sessionId) ||
        !validClientId(clientId) ||
        !validCommandId(commandId)
      ) {
        return null;
      }
      try {
        const raw = await call(COMMAND_IPC_CHANNELS.getCommandResult, {
          protocolVersion: PLAYBACK_PROTOCOL_VERSION,
          sessionId,
          clientId,
          commandId,
          includeRecord: true,
        });
        return coerceRemoteRecord(raw, now(), retryWindowMs);
      } catch {
        return null;
      }
    },
    async set(record) {
      const currentNow = now();
      const normalized = normalizeStoredCommandRecord(record, {
        allowImplicitVersion: true,
        now: currentNow,
        retryWindowMs,
      });
      if (!normalized) return { ok: false, error: 'INVALID_ARGUMENT' };
      try {
        const committed = await call(COMMAND_IPC_CHANNELS.recordCommandResult, {
          protocolVersion: PLAYBACK_PROTOCOL_VERSION,
          result: normalized.result,
          ...(normalized.fingerprint
            ? { fingerprint: normalized.fingerprint }
            : {}),
          recordedAtMs: normalized.recordedAtMs,
          expiresAtMs: normalized.expiresAtMs,
        });
        return {
          ok: true,
          record:
            coerceRemoteRecord(committed, now(), retryWindowMs) ?? normalized,
        };
      } catch (error) {
        return {
          ok: false,
          error: normalizeErrorCode(error?.message || error),
        };
      }
    },
    async listAsync(filter = {}) {
      try {
        const raw = await call(COMMAND_IPC_CHANNELS.listCommandResults, {
          protocolVersion: PLAYBACK_PROTOCOL_VERSION,
          ...(validSessionId(filter.sessionId)
            ? { sessionId: filter.sessionId }
            : {}),
          ...(validClientId(filter.clientId)
            ? { clientId: filter.clientId }
            : {}),
          ...(Number.isSafeInteger(filter.limit) && filter.limit >= 0
            ? { limit: Math.min(filter.limit, maxResults) }
            : {}),
          includeRecords: true,
        });
        if (!Array.isArray(raw)) return [];
        const currentNow = now();
        return raw
          .map(item => coerceRemoteRecord(item, currentNow, retryWindowMs))
          .filter(Boolean);
      } catch {
        return [];
      }
    },
    async clear({ sessionId } = {}) {
      try {
        const response = await call(COMMAND_IPC_CHANNELS.clearCommandResults, {
          protocolVersion: PLAYBACK_PROTOCOL_VERSION,
          ...(validSessionId(sessionId) ? { sessionId } : {}),
        });
        return {
          ok: true,
          cleared: normalizeRevision(response?.cleared, 0),
        };
      } catch {
        return { ok: false, cleared: 0 };
      }
    },
  };
}
