import { shallowRef, watch } from 'vue';
import {
  COMMAND_LIMITS,
  DEFAULT_COMMAND_CLIENT_ID,
  HANDOFF_CONTROL_COMMANDS,
  PLAYBACK_PROTOCOL_VERSION,
  QUEUE_WRITE_COMMANDS,
  SNAPSHOT_GUARDED_COMMANDS,
  SUPPORTED_PROTOCOL_VERSIONS,
  commandKey,
  createCommandEnvelope,
  isPlainObject,
  isTerminalCommandStatus,
  negotiateProtocolVersion,
  normalizeCommandEnvelope,
  normalizeErrorCode,
  normalizeRevision,
  normalizeStoredCommandRecord,
  validClientId,
  validCommandId,
  validCommandType,
  validRevision,
  validSessionId,
} from '../contract';

import {
  createStorageCommandResultStore,
  createTauriCommandResultStore,
  positiveLimit,
} from './commandResults';

export {
  createMemoryCommandResultStore,
  createStorageCommandResultStore,
  createTauriCommandResultStore,
} from './commandResults';

const OUTPUT = Object.freeze({
  backend: 'html',
  mode: 'system',
  sampleRateHz: null,
  verified: false,
});
const millis = seconds => Math.round(seconds * 1000);

function generateSessionId() {
  return crypto.getRandomValues(new Uint32Array(4)).join('-');
}

function createDefaultCommandResultStore(options) {
  if (options.resultStore !== undefined) return options.resultStore;
  if (options.persistResults === false) return null;
  const storeOptions = {
    maxResults: options.resultLimit,
    retryWindowMs: options.resultTtlMs,
    now: options.now,
    key: options.storageKey,
    token: options.token,
  };
  if (options.storage) {
    return createStorageCommandResultStore(options.storage, storeOptions);
  }
  if (typeof options.invoke === 'function') {
    return createTauriCommandResultStore(options.invoke, storeOptions);
  }
  // 宿主返回令牌后再绑定结果仓库。切换档案期间只使用会话内存。
  return null;
}

export class PlaybackCoordinator {
  constructor(player, options = {}) {
    this.player = player;
    this.protocolVersion = PLAYBACK_PROTOCOL_VERSION;
    this.sessionId = validSessionId(options.sessionId)
      ? options.sessionId
      : generateSessionId();
    this.defaultClientId = validClientId(
      options.defaultClientId ?? options.clientId
    )
      ? (options.defaultClientId ?? options.clientId)
      : DEFAULT_COMMAND_CLIENT_ID;
    this.revision = normalizeRevision(
      options.revision ?? options.initialRevision,
      0
    );
    this.sequence = 0;
    this.resultLimit = positiveLimit(
      options.resultLimit,
      COMMAND_LIMITS.maxResults
    );
    this.resultTtlMs = positiveLimit(
      options.resultTtlMs,
      COMMAND_LIMITS.retryWindowMs
    );
    this._now =
      typeof options.now === 'function' ? options.now : () => Date.now();
    this.writer = shallowRef(null);
    this._projectionSequence = 0;
    this._projectionEpoch = 0;
    this._sessionEpoch = 0;
    this._storeEpoch = 0;
    this._retainedSessionIds = [];
    this._activeCommandId = undefined;
    this._disposed = false;
    this.pending = new Map();
    this.results = new Map();
    this._persistTimers = new Set();
    this.listeners = new Set();
    this.resultStore = createDefaultCommandResultStore({
      ...options,
      resultLimit: this.resultLimit,
      resultTtlMs: this.resultTtlMs,
      now: this._now,
    });
    this._hydrateSync();
    this.state = shallowRef(Object.freeze(this._read()));
    this.unwatch = watch(
      () => this._read(),
      state => this.sync(state)
    );
  }
  bindHost(invoke, token) {
    if (this._disposed) return;
    this.writer.value = token || null;
    const store = token
      ? createTauriCommandResultStore(invoke, { token })
      : null;
    // 新 WebView 使用新会话，旧结果仅按原命令标识查询。
    void this.attachResultStore(store, { hydrate: false });
  }
  nextProjectionStamp() {
    const token = this.writer.value;
    if (!token || this._disposed) return null;
    return {
      protocolVersion: this.protocolVersion,
      token,
      epoch: this._projectionEpoch,
      sequence: ++this._projectionSequence,
    };
  }
  _resultPersistenceKind() {
    return this.resultStore?.persistent ?? 'memory-only';
  }
  _read() {
    const p = this.player;
    const duration = p.duration;
    return {
      loadGeneration: p.loadGeneration,
      queueRevision: normalizeRevision(p.queueRevision, 0),
      currentEntryId: p.currentEntryId,
      pendingEntryId: p.pendingEntryId,
      playId: p.playId,
      status: p.status,
      playing: p.playing,
      loading: p.loading,
      playWhenReady: p.playWhenReady,
      durationMs: duration ? millis(duration) : null,
      seekSeq: p.seekSeq,
      volume: p.volume,
      muted: p.volume === 0,
      repeatMode: p.repeatMode,
      shuffle: p.shuffle,
      reversed: p.reversed,
      lastError: p.lastError,
      sessionPhase: p.sessionPhase || 'active',
      activeBackend: p.activeBackend || 'html',
      rangeLoopCapability: p.rangeLoopCapability,
      rangeLoop: p.rangeLoop || null,
    };
  }
  connect(options = {}) {
    const negotiation = negotiateProtocolVersion(options?.protocolVersion);
    if (!negotiation.ok) {
      return {
        ok: false,
        error: negotiation.error,
        protocolVersion: this.protocolVersion,
        supportedProtocolVersions: SUPPORTED_PROTOCOL_VERSIONS,
        sessionId: this.sessionId,
      };
    }
    if (options?.clientId !== undefined && !validClientId(options.clientId)) {
      return {
        ok: false,
        error: 'INVALID_ARGUMENT',
        protocolVersion: this.protocolVersion,
        supportedProtocolVersions: SUPPORTED_PROTOCOL_VERSIONS,
        sessionId: this.sessionId,
      };
    }
    const snapshot = this.getSnapshot();
    return {
      ok: true,
      protocolVersion: negotiation.protocolVersion,
      sessionId: this.sessionId,
      revision: snapshot.revision,
      ...(options?.clientId !== undefined
        ? { clientId: options.clientId }
        : {}),
      snapshot,
      capabilities: {
        backend: snapshot.activeBackend,
        rangeLoop: snapshot.rangeLoopCapability,
        protocolVersion: this.protocolVersion,
        supportedProtocolVersions: SUPPORTED_PROTOCOL_VERSIONS,
        retryWindowMs: this.resultTtlMs,
        maxResults: this.resultLimit,
        pageSizeLimit: COMMAND_LIMITS.pageSizeLimit,
        resultPersistence: this._resultPersistenceKind(),
      },
    };
  }
  getCapabilities() {
    return this.connect().capabilities;
  }
  getSnapshot() {
    this.sync();
    return this._snapshot();
  }
  _snapshot() {
    return Object.freeze({
      protocolVersion: this.protocolVersion,
      sessionId: this.sessionId,
      revision: this.revision,
      ...this.state.value,
      positionMs: millis(this.player.seek()),
      playbackRate: 1,
      output: this.player.outputInfo || OUTPUT,
    });
  }
  subscribe(listener) {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }
  getQueuePage({
    queueRevision,
    offset = 0,
    limit = 100,
    upNext = false,
  } = {}) {
    const p = this.player;
    if (queueRevision !== p.queueRevision)
      return { error: 'QUEUE_CONFLICT', queueRevision: p.queueRevision };
    if (
      !Number.isSafeInteger(offset) ||
      offset < 0 ||
      !Number.isSafeInteger(limit) ||
      limit < 1 ||
      limit > COMMAND_LIMITS.pageSizeLimit
    )
      return { error: 'INVALID_ARGUMENT' };
    const entries = upNext ? p.upNext : p.entries;
    return {
      queueRevision,
      offset,
      total: entries.length,
      entries: entries.slice(offset, offset + limit),
    };
  }
  sync(state = this._read(), commandId = this._activeCommandId, reset = false) {
    if (this._disposed) return;
    if (
      !reset &&
      !Object.keys(state).some(key => state[key] !== this.state.value[key])
    )
      return;
    this.state.value = Object.freeze(state);
    if (!reset && this.revision < COMMAND_LIMITS.maxSafeInteger) {
      this.revision++;
    }
    this._settle();
    if (!this.listeners.size) return;
    const event = Object.freeze({
      protocolVersion: this.protocolVersion,
      sessionId: this.sessionId,
      revision: this.revision,
      type: 'stateChanged',
      ...(validCommandId(commandId) ? { commandId } : {}),
      payload: this._snapshot(),
    });
    for (const listener of this.listeners) listener(event);
  }
  send(type, payload = {}, guards = {}) {
    if (this._disposed) return this._result(guards, 'failed', 'STALE_SESSION');
    const body = payload;
    const hasExplicitEnvelope =
      guards?.idempotent === true ||
      guards?.commandId !== undefined ||
      guards?.clientId !== undefined ||
      guards?.sessionId !== undefined ||
      guards?.protocolVersion !== undefined;
    const clientId = guards?.clientId ?? this.defaultClientId;
    const commandId = guards?.commandId ?? `${clientId}-${++this.sequence}`;
    const command = createCommandEnvelope({
      protocolVersion: guards?.protocolVersion ?? this.protocolVersion,
      sessionId: guards?.sessionId ?? this.sessionId,
      clientId,
      commandId,
      type,
      payload: body,
      revision: guards?.revision,
      expectedRevision: guards?.expectedRevision,
    });
    if (QUEUE_WRITE_COMMANDS.has(type)) {
      command.expectedQueueRevision = guards?.expectedQueueRevision;
    }
    if (SNAPSHOT_GUARDED_COMMANDS.has(type)) {
      command.expectedEntryId =
        guards?.expectedEntryId ?? body?.expectedEntryId;
      command.expectedPlayId = guards?.expectedPlayId ?? body?.expectedPlayId;
    }
    if (
      hasExplicitEnvelope ||
      QUEUE_WRITE_COMMANDS.has(type) ||
      type === 'next' ||
      type === 'previous' ||
      type === 'setRangeLoop' ||
      type === 'clearRangeLoop'
    ) {
      return this._dispatch(command, true);
    }
    // 音量、拖动等连续控制没有重试标识时无需持久化。
    this._fillLocalGuards(command);
    if (
      !validCommandType(type) ||
      !isPlainObject(body) ||
      (command.revision !== undefined && !validRevision(command.revision)) ||
      (command.expectedRevision !== undefined &&
        !validRevision(command.expectedRevision)) ||
      (command.expectedQueueRevision !== undefined &&
        !validRevision(command.expectedQueueRevision))
    ) {
      return this._result(command, 'failed', 'INVALID_ARGUMENT');
    }
    return this._apply(command);
  }
  _result(command, status, error) {
    const normalizedError =
      status === 'failed' ? normalizeErrorCode(error) : undefined;
    const resultSessionId = validSessionId(command?.sessionId)
      ? command.sessionId
      : this.sessionId;
    return Object.freeze({
      protocolVersion: this.protocolVersion,
      commandId: validCommandId(command?.commandId) ? command.commandId : null,
      sessionId: resultSessionId,
      clientId: validClientId(command?.clientId) ? command.clientId : null,
      revision: this.revision,
      queueRevision: normalizeRevision(this.player.queueRevision, 0),
      status,
      ...(normalizedError ? { error: normalizedError } : {}),
    });
  }
  _prune(now = this._now()) {
    let clamped = false;
    for (const [key, value] of this.results) {
      if (value.expiresAtMs - now > this.resultTtlMs) {
        value.expiresAtMs = now + this.resultTtlMs;
        clamped = true;
      }
      if (value.expiresAtMs <= now) {
        this.results.delete(key);
      }
    }
    while (this.results.size > this.resultLimit) {
      const oldest = this.results.keys().next().value;
      this.results.delete(oldest);
    }
    if (clamped) {
      try {
        this.resultStore?.prune?.();
      } catch {
        // 忽略同步存储裁剪失败。
      }
    }
  }
  _cacheStoredRecord(rawRecord) {
    const now = this._now();
    const normalized = normalizeStoredCommandRecord(rawRecord, {
      allowImplicitVersion: true,
      now,
      retryWindowMs: this.resultTtlMs,
    });
    if (!normalized) return null;
    if (isTerminalCommandStatus(normalized.result.status)) {
      if (normalized.expiresAtMs <= now) return null;
      if (normalized.result.sessionId === this.sessionId) {
        const key = commandKey(
          normalized.result.sessionId,
          normalized.result.clientId,
          normalized.result.commandId
        );
        if (!this.pending.has(key) && !this.results.has(key)) {
          this.results.set(key, {
            fingerprint: normalized.fingerprint,
            result: normalized.result,
            recordedAtMs: normalized.recordedAtMs,
            expiresAtMs: normalized.expiresAtMs,
          });
          this._prune(now);
        }
      }
    }
    return normalized;
  }
  _hydrateSync() {
    if (typeof this.resultStore?.list !== 'function') return;
    let items;
    try {
      items = this.resultStore.list({ sessionId: this.sessionId });
    } catch {
      return;
    }
    if (!Array.isArray(items) || !items.length) return;
    const sorted = [...items].sort(
      (a, b) => (a?.recordedAtMs ?? 0) - (b?.recordedAtMs ?? 0)
    );
    for (const item of sorted) {
      if (isTerminalCommandStatus(item?.result?.status)) {
        this._cacheStoredRecord(item);
      }
    }
  }
  async hydrateCommandResults(options = {}) {
    if (this._disposed || !this.resultStore) return [];
    const epoch = this._storeEpoch;
    const filter = options.all
      ? { clientId: options.clientId, limit: options.limit }
      : {
          sessionId: options.sessionId ?? this.sessionId,
          clientId: options.clientId,
          limit: options.limit,
        };
    let items;
    try {
      if (typeof this.resultStore.listAsync === 'function') {
        items = await this.resultStore.listAsync(filter);
      } else if (typeof this.resultStore.list === 'function') {
        items = this.resultStore.list(filter);
      } else {
        return [];
      }
    } catch {
      return [];
    }
    if (this._disposed || epoch !== this._storeEpoch || !Array.isArray(items)) {
      return [];
    }
    const sorted = [...items].sort(
      (a, b) => (a?.recordedAtMs ?? 0) - (b?.recordedAtMs ?? 0)
    );
    const hydrated = [];
    for (const item of sorted) {
      const normalized = this._cacheStoredRecord(item);
      if (normalized) hydrated.push(normalized.result);
    }
    return hydrated;
  }
  attachResultStore(store, { hydrate = true } = {}) {
    this._cancelPersistRetries();
    this._storeEpoch++;
    this.resultStore = store ?? null;
    if (!hydrate || !this.resultStore) return Promise.resolve([]);
    this._hydrateSync();
    return this.hydrateCommandResults();
  }
  _cancelPersistRetries() {
    for (const timer of this._persistTimers) clearTimeout(timer);
    this._persistTimers.clear();
  }
  async _persist(record, sessionEpoch = this._sessionEpoch, attempt = 0) {
    const store = this.resultStore;
    if (this._disposed || !store?.set || sessionEpoch !== this._sessionEpoch)
      return;
    const stored = Object.freeze({
      result: record.result,
      ...(record.fingerprint ? { fingerprint: record.fingerprint } : {}),
      recordedAtMs: record.recordedAtMs,
      expiresAtMs: record.expiresAtMs,
    });
    try {
      const outcome = await store.set(stored);
      if (outcome?.ok !== false) return;
      if (
        [
          'COMMAND_CONFLICT',
          'INVALID_ARGUMENT',
          'INCOMPATIBLE_VERSION',
          'STALE_SESSION',
          'FORBIDDEN',
        ].includes(outcome.error)
      )
        return;
    } catch {
      // 通道或磁盘暂时不可用时，只重试写入终态。
    }
    if (
      attempt >= 2 ||
      this._disposed ||
      store !== this.resultStore ||
      sessionEpoch !== this._sessionEpoch ||
      !isTerminalCommandStatus(stored.result.status)
    )
      return;
    const timer = setTimeout(
      () => {
        this._persistTimers.delete(timer);
        if (store === this.resultStore && stored.expiresAtMs > this._now())
          void this._persist(stored, sessionEpoch, attempt + 1);
      },
      50 * (attempt + 1)
    );
    this._persistTimers.add(timer);
  }
  _record(sessionId, clientId, commandId) {
    if (sessionId === this.sessionId) this.sync();
    this._prune();
    const key = commandKey(sessionId, clientId, commandId);
    const memory = this.pending.get(key) || this.results.get(key);
    if (memory) return memory;
    const stored = this.resultStore?.get?.(sessionId, clientId, commandId);
    return stored ? this._cacheStoredRecord(stored) : null;
  }
  getCommandResult(clientId, commandId, sessionId) {
    const implicit = sessionId === undefined;
    if (implicit) sessionId = this.sessionId;
    if (
      !validSessionId(sessionId) ||
      !validClientId(clientId) ||
      !validCommandId(commandId)
    ) {
      return null;
    }
    let record = this._record(sessionId, clientId, commandId);
    // 两参数旧调用者可继续查交接前的本地回执。显式三元组只精确匹配。
    if (implicit && !record) {
      for (const previousSessionId of this._retainedSessionIds) {
        const key = commandKey(previousSessionId, clientId, commandId);
        record = this.pending.get(key) || this.results.get(key);
        if (record) break;
      }
    }
    return record?.result ?? null;
  }
  async queryCommandResult(clientId, commandId, sessionId = this.sessionId) {
    if (
      !validSessionId(sessionId) ||
      !validClientId(clientId) ||
      !validCommandId(commandId)
    ) {
      return null;
    }
    const local = this.getCommandResult(clientId, commandId, sessionId);
    if (local && isTerminalCommandStatus(local.status)) return local;
    if (this._disposed || typeof this.resultStore?.getAsync !== 'function') {
      return local;
    }
    const epoch = this._storeEpoch;
    let raw;
    try {
      raw = await this.resultStore.getAsync(sessionId, clientId, commandId);
    } catch {
      return local;
    }
    if (this._disposed) return null;
    if (epoch !== this._storeEpoch) {
      return null;
    }
    const normalized = this._cacheStoredRecord(raw);
    if (!normalized) return local;
    if (
      normalized.result.sessionId !== sessionId ||
      normalized.result.clientId !== clientId ||
      normalized.result.commandId !== commandId
    ) {
      return local;
    }
    return normalized.result;
  }
  _fillLocalGuards(command) {
    if (
      QUEUE_WRITE_COMMANDS.has(command.type) &&
      command.expectedQueueRevision === undefined
    )
      command.expectedQueueRevision = this.player.queueRevision;
    if (SNAPSHOT_GUARDED_COMMANDS.has(command.type)) {
      if (command.expectedEntryId === undefined)
        command.expectedEntryId = this.player.currentEntryId;
      if (command.expectedPlayId === undefined)
        command.expectedPlayId = this.player.playId;
    }
  }
  dispatch(command) {
    return this._dispatch(command, false);
  }
  _dispatch(command, local) {
    const fail = code => this._result(command, 'failed', code);
    if (this._disposed) return fail('STALE_SESSION');
    const normalized = normalizeCommandEnvelope(command, {
      expectedSessionId: this.sessionId,
      supportedVersions: SUPPORTED_PROTOCOL_VERSIONS,
    });
    if (!normalized.ok) return fail(normalized.error);
    const { envelope, fingerprint } = normalized;
    const key = commandKey(
      envelope.sessionId,
      envelope.clientId,
      envelope.commandId
    );
    const cached = this._record(
      envelope.sessionId,
      envelope.clientId,
      envelope.commandId
    );
    if (cached) {
      return cached.fingerprint && cached.fingerprint === fingerprint
        ? cached.result
        : fail('COMMAND_CONFLICT');
    }
    // 自动补齐的版本取首次执行时的值，重试比较调用方原始负载。
    if (this.pending.size >= COMMAND_LIMITS.maxInFlight) return fail('BUSY');
    // 切换意图只在首次执行时求值，重复投递不能反向切换。
    if (envelope.type === 'toggle') {
      envelope.type = 'setPlaying';
      envelope.payload = { playing: !this.player.playWhenReady };
    }
    if (local) this._fillLocalGuards(envelope);
    const now = this._now();
    const epoch = this._sessionEpoch;
    const record = {
      meta: {
        protocolVersion: envelope.protocolVersion,
        sessionId: envelope.sessionId,
        clientId: envelope.clientId,
        commandId: envelope.commandId,
        type: envelope.type,
        ...(envelope.type === 'setPlaying'
          ? { playing: envelope.payload.playing }
          : {}),
      },
      fingerprint,
      recordedAtMs: now,
      expiresAtMs: now + this.resultTtlMs,
      result: this._result(envelope, 'accepted'),
    };
    this.pending.set(key, record);
    try {
      record.result = this._apply(envelope, record);
    } catch (error) {
      record.result = fail(error?.message || 'UNKNOWN');
    }
    if (record.completion) {
      this._persist(record, epoch);
      record.completion.then(
        outcome => {
          if (this.pending.get(key) !== record) return;
          record.result = this._result(
            record.meta,
            outcome?.ok ? 'completed' : 'failed',
            outcome?.error
          );
          this._finish(key, record, epoch);
        },
        error => {
          if (this.pending.get(key) !== record) return;
          record.result = this._result(
            record.meta,
            'failed',
            error?.message || error || 'UNKNOWN'
          );
          this._finish(key, record, epoch);
        }
      );
      return record.result;
    }
    if (record.result.status === 'accepted') {
      record.generation = this.player.loadGeneration;
      record.seekSeq = this.player.seekSeq;
      record.playId = this.player.playId;
      this._persist(record, epoch);
    } else {
      this._finish(key, record, epoch);
    }
    return record.result;
  }
  _finish(key, record, epoch = this._sessionEpoch) {
    if (this._disposed || epoch !== this._sessionEpoch) return;
    this.pending.delete(key);
    if (record.finalRevision !== undefined) {
      record.result = Object.freeze({
        ...record.result,
        revision: record.finalRevision,
        queueRevision: record.finalQueueRevision,
      });
    }
    const now = this._now();
    record.recordedAtMs = now;
    record.expiresAtMs = now + this.resultTtlMs;
    this.results.delete(key);
    this.results.set(key, record);
    this._prune(now);
    this._persist(record, epoch);
  }
  _settle() {
    const p = this.player;
    for (const [key, record] of this.pending) {
      if (record.generation === undefined) continue;
      const { meta } = record;
      let error;
      if (meta.type === 'seekTo') {
        if (record.seekSeq !== p.seekSeq || record.playId !== p.playId)
          error = 'SUPERSEDED';
        else if (p.status === 'seeking') continue;
      } else if (meta.type === 'setPlaying') {
        if (p.playWhenReady !== meta.playing)
          error = p.lastError?.code || 'SUPERSEDED';
        else if (p.playing !== p.playWhenReady) continue;
      } else if (record.generation !== p.loadGeneration)
        error = p.lastError?.code || 'SUPERSEDED';
      else if (p.lastError) error = p.lastError.code;
      else if (p.loading || (p.playWhenReady && !p.playing)) continue;
      record.result = this._result(meta, error ? 'failed' : 'completed', error);
      this._finish(key, record);
    }
  }
  _apply(command, record) {
    const {
      type,
      expectedRevision,
      expectedQueueRevision,
      expectedEntryId,
      expectedPlayId,
      payload,
    } = command;
    const p = this.player;
    const fail = code => this._result(command, 'failed', code);
    if (
      (p.sessionPhase === 'switching' || p.sessionPhase === 'recovering') &&
      !HANDOFF_CONTROL_COMMANDS.has(type)
    )
      return fail('SWITCH_IN_PROGRESS');
    if (expectedRevision !== undefined && expectedRevision !== this.revision)
      return fail('STALE_SNAPSHOT');
    if (
      QUEUE_WRITE_COMMANDS.has(type) &&
      expectedQueueRevision !== p.queueRevision
    )
      return fail('QUEUE_CONFLICT');
    if (
      SNAPSHOT_GUARDED_COMMANDS.has(type) &&
      (!p.playId ||
        expectedEntryId !== p.currentEntryId ||
        expectedPlayId !== p.playId)
    )
      return fail('STALE_SNAPSHOT');
    const generation = p.loadGeneration;
    const previousCommandId = this._activeCommandId;
    this._activeCommandId = command.commandId;
    try {
      const error = p.execute(type, payload);
      if (error instanceof Promise) {
        if (record) record.completion = error;
        return this._result(command, 'accepted');
      }
      if (error) return fail(error);
      this.sync();
    } finally {
      this._activeCommandId = previousCommandId;
    }
    const pending =
      type === 'setPlaying'
        ? p.playing !== payload.playing
        : type === 'seekTo'
          ? p.status === 'seeking'
          : generation !== p.loadGeneration &&
            (p.loading || (p.playWhenReady && !p.playing));
    return this._result(command, pending ? 'accepted' : 'completed');
  }
  reset(options = {}) {
    const previousSessionId = this.sessionId;
    const previousRevision = this.revision;
    const preserveResults = options?.preserveResults === true;
    this._projectionEpoch++;
    if (!preserveResults) this._sessionEpoch++;
    this._storeEpoch++;
    this.sessionId = validSessionId(options?.sessionId)
      ? options.sessionId
      : generateSessionId();
    this.revision = normalizeRevision(options?.revision, 0);
    const retained = this._retainedSessionIds;
    if (preserveResults) {
      this._retainedSessionIds = [previousSessionId, ...retained.slice(0, 3)];
      for (const record of this.pending.values()) {
        if (record.meta.sessionId !== previousSessionId) continue;
        record.finalRevision = previousRevision;
        record.finalQueueRevision = this.state.value.queueRevision;
      }
    } else {
      this.sequence = 0;
      this._cancelPersistRetries();
      this.pending.clear();
      this.results.clear();
      this._retainedSessionIds = [];
    }
    if (
      !preserveResults &&
      options?.clearPersisted !== false &&
      this.resultStore?.clear
    ) {
      try {
        const sessions = options?.clearAll
          ? [undefined]
          : [previousSessionId, ...retained];
        for (const sessionId of sessions) {
          const clearing = this.resultStore.clear(
            sessionId === undefined ? {} : { sessionId }
          );
          if (clearing && typeof clearing.catch === 'function') {
            clearing.catch(() => {});
          }
        }
      } catch {
        // 清理外部存储失败时仍保证新会话内存状态隔离。
      }
    }
    if (validSessionId(options?.sessionId)) {
      this._hydrateSync();
    }
    this.sync(this._read(), undefined, true);
  }
  dispose() {
    this.writer.value = null;
    this._disposed = true;
    this._sessionEpoch++;
    this._projectionEpoch++;
    this._storeEpoch++;
    this._cancelPersistRetries();
    this.unwatch();
    this.listeners.clear();
    this.pending.clear();
    this.results.clear();
  }
}

export { PlaybackCoordinator as PlaybackSession };
