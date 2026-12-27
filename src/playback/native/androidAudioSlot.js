import { isPlayIdOlder, rememberRetired } from '../identity';
import { markRaw, toRaw } from 'vue';
import { entryIdFromSerial, entrySerial, queueLayout } from '../contract';
import { checkpointState } from '../html/storage';

function clampVolume(v) {
  const n = Number(v);
  if (!Number.isFinite(n)) return 1;
  return Math.max(0, Math.min(1, n));
}

function getAndroidBridge(override) {
  if (override) return override;
  return typeof window !== 'undefined' ? window.__YPM_ANDROID__ || null : null;
}

function parseJsonSafe(raw) {
  if (!raw) return null;
  if (typeof raw === 'object') return raw;
  try {
    return JSON.parse(String(raw));
  } catch {
    return null;
  }
}

export function isAndroidNativeBridgeAvailable(bridge) {
  const b = getAndroidBridge(bridge);
  return Boolean(
    b &&
    typeof b.nativePrepare === 'function' &&
    typeof b.nativeStart === 'function'
  );
}

const MAX_SYNC_RECONCILE_PASSES = 2;
const ANDROID_EVENT_WATCHDOG_MS = 10000;
const ANDROID_FALLBACK_POLL_MS = 2000;

function isAndroidEventHookReady() {
  return (
    typeof window !== 'undefined' &&
    typeof window.__YPM_ANDROID_NATIVE_EVENT__ === 'function'
  );
}

function normalizeSnapshot(raw) {
  const snapshot = parseJsonSafe(raw);
  if (!snapshot || typeof snapshot !== 'object') return null;
  snapshot.currentEntryId = entryIdFromSerial(snapshot.currentEntryId);
  snapshot.approvedNextEntryId = entryIdFromSerial(
    snapshot.approvedNextEntryId
  );
  if (snapshot.lastError)
    snapshot.lastError.entryId = entryIdFromSerial(snapshot.lastError.entryId);
  return snapshot;
}

function signalChainSignature(chain) {
  if (!chain || typeof chain !== 'object') return '';
  const input = chain.input || {};
  const decode = chain.decode || {};
  const proc = chain.processing || {};
  const output = chain.output || {};
  return [
    input.codec ?? '',
    input.quality ?? '',
    decode.sampleRateHz ?? '',
    decode.bitDepth ?? '',
    decode.channels ?? '',
    proc.volume ?? '',
    proc.muted ? 1 : 0,
    output.actualDeviceName ?? '',
    output.sampleRateHz ?? '',
    output.underruns ?? '',
  ].join(':');
}

// 全局单一 Android Media3 原生事件总线：避免按槽位重复绑定 window 回调导致泄漏
const eventListeners = new Set();
const activeAndroidSlots = new Map();
let activeAndroidSlot = null;
let installedEventHook = null;

function cleanupAndroidEventHook() {
  if (
    activeAndroidSlot !== null ||
    activeAndroidSlots.size > 0 ||
    eventListeners.size > 0 ||
    !installedEventHook
  )
    return;
  if (
    typeof window !== 'undefined' &&
    window.__YPM_ANDROID_NATIVE_EVENT__ === installedEventHook
  ) {
    delete window.__YPM_ANDROID_NATIVE_EVENT__;
  }
  installedEventHook = null;
}

function ensureAndroidEventHook() {
  if (typeof window === 'undefined') return;
  if (typeof window.__YPM_ANDROID_NATIVE_EVENT__ === 'function') return;
  const handler = raw => {
    const payload = parseJsonSafe(raw);
    if (!payload || typeof payload !== 'object') return;
    const slotId = payload.slotId ?? payload.activeSlotId;
    const target =
      slotId !== undefined && slotId !== null
        ? activeAndroidSlots.get(slotId)
        : activeAndroidSlot;
    if (target) {
      target._handleNativeEvent(payload);
    }
    for (const fn of eventListeners) {
      try {
        fn(payload);
      } catch {
        /* ignore subscriber errors */
      }
    }
  };
  installedEventHook = handler;
  window.__YPM_ANDROID_NATIVE_EVENT__ = handler;
}

export function subscribeAndroidNativeEvents(listener) {
  ensureAndroidEventHook();
  eventListeners.add(listener);
  return () => {
    eventListeners.delete(listener);
    cleanupAndroidEventHook();
  };
}

export function getAndroidNativeCapabilities(bridge) {
  const b = getAndroidBridge(bridge);
  if (!b?.getNativeAudioCapabilities) {
    return { backend: 'unavailable', available: false };
  }
  const parsed = parseJsonSafe(b.getNativeAudioCapabilities());
  return parsed || { backend: 'unavailable', available: false };
}

export function getAndroidNativeSnapshot(bridge) {
  const b = getAndroidBridge(bridge);
  if (!b?.nativeGetSnapshot) return null;
  const raw = b.nativeGetSnapshot();
  if (raw && typeof raw.then === 'function') return null;
  return normalizeSnapshot(raw);
}

export function getAndroidNativeSignalChain(bridge) {
  const snap = getAndroidNativeSnapshot(bridge);
  return snap?.signalChain || null;
}

// 仅向已确认同一布局的服务发送增量，切换账号时队列对象随之更换。
const acknowledgedLayouts = new WeakMap();

export function syncAndroidNativeQueue(player, bridge) {
  const b = getAndroidBridge(bridge);
  if (!b?.nativeSyncQueue) return false;
  const raw = toRaw(player);
  const queue = toRaw(raw._queue);
  const sessionId = player.session.sessionId;
  const state = checkpointState(raw, queue);
  const previous = acknowledgedLayouts.get(queue);
  const syncSlotSession = () => {
    const slot = raw._slot;
    slot?.setSessionContext?.({ sessionId, playId: player.playId });
  };
  try {
    if (
      previous?.bridge === b &&
      previous.sessionId === sessionId &&
      previous.layout === queue.layoutRevision &&
      b.nativeSyncQueue(JSON.stringify({ sessionId, state }))
    ) {
      syncSlotSession();
      return true;
    }
    const payload = { sessionId, queue: queueLayout(queue), state };
    if (!b.nativeSyncQueue(JSON.stringify(payload))) return false;
    acknowledgedLayouts.set(queue, {
      bridge: b,
      layout: queue.layoutRevision,
      sessionId,
    });
    syncSlotSession();
    return true;
  } catch (error) {
    console.warn('[播放] 同步 Android 队列失败', error);
    return false;
  }
}

export function syncAndroidAuthProfile(scope, cookie, bridge) {
  const b = getAndroidBridge(bridge);
  if (!b?.syncAuthProfile) return true;
  try {
    const saved = b.syncAuthProfile(
      String(scope || 'guest'),
      String(cookie || '')
    );
    return saved === true;
  } catch {
    return false;
  }
}

export function revokeAndroidAuthProfile(bridge) {
  const b = getAndroidBridge(bridge);
  if (!b?.revokeAuthProfile) return true;
  try {
    return b.revokeAuthProfile() === true;
  } catch {
    return false;
  }
}

export function disposeAllAndroidNativeAudio(bridge) {
  const b = getAndroidBridge(bridge);
  activeAndroidSlots.clear();
  activeAndroidSlot = null;
  cleanupAndroidEventHook();
  return b?.nativeDispose?.('') === true;
}

// 与 HtmlAudioSlot / NativeAudioSlot 同构的 Android Media3 ExoPlayer 音频槽位适配器
export class AndroidNativeAudioSlot {
  constructor(options = {}) {
    this.isNative = true;
    this.backendKind = 'android-media3';
    this.node = null;
    this._bridge = getAndroidBridge(options.bridge);
    this._state = 'loading'; // 'loading' | 'loaded' | 'unloaded'
    this._playing = false;
    this._pendingStart = null;
    this._volume = clampVolume(options.volume ?? 1);
    this._muted = Boolean(options.muted);
    this._durationSec = Math.max(0, Number(options.durationMs || 0) / 1000);
    this._anchorMs = Math.max(
      0,
      Math.round((Number(options.initialPositionSec) || 0) * 1000)
    );
    this._anchorAt = performance.now();
    this._slotId = null;
    this._seekSeq = 0;
    this._clockTimer = null;
    this._reconciling = false;
    this._reconcilePromise = null;
    this._refreshReconcile = false;
    this._stateEpoch = 0;
    this._controlToken = 0;
    this._terminal = false;
    this._sessionId =
      typeof options.sessionId === 'string' && options.sessionId
        ? options.sessionId
        : null;
    this._playId =
      typeof options.playId === 'string' && options.playId
        ? options.playId
        : null;
    this._retiredPlayIds = new Set();
    this._lastEntryId =
      typeof options.entryId === 'string' && options.entryId
        ? options.entryId
        : null;
    this._queueRevision =
      Number.isSafeInteger(options.queueRevision) && options.queueRevision >= 0
        ? options.queueRevision
        : null;
    this._revision =
      Number.isSafeInteger(options.revision) && options.revision >= 0
        ? options.revision
        : null;
    this._lastTransitionRevision = null;
    this._lastAppliedKey = null;
    this.signalChain = null;

    this.onReady = null;
    this.onError = null;
    this.onEnd = null;
    this.onInterrupted = null;
    this.onDeviceLost = null;
    this.onNativeTransition = null;
    this.onNativeState = null;
    this.acceptSession =
      typeof options.acceptSession === 'function'
        ? options.acceptSession
        : null;
    this._generation =
      Number.isSafeInteger(options.loadGeneration) &&
      options.loadGeneration >= 0
        ? options.loadGeneration
        : 0;

    if (!isAndroidNativeBridgeAvailable(this._bridge)) {
      queueMicrotask(() => {
        if (this._state !== 'unloaded') this.onError?.('UNSUPPORTED');
      });
      return;
    }

    ensureAndroidEventHook();
    queueMicrotask(() => this._prepare(options));
  }

  _prepare(options) {
    if (this._state === 'unloaded') return;
    try {
      const req = {
        entryId: entrySerial(options.entryId),
        trackId: options.trackId ?? options.localTrackId,
        localTrackId: options.localTrackId || null,
        title: String(options.title || ''),
        artist: String(options.artist || ''),
        album: String(options.album || ''),
        coverUrl: String(options.coverUrl || ''),
        durationMs: Math.max(0, Math.round(Number(options.durationMs) || 0)),
        sourceUrl: String(options.src || ''),
        isLocal: Boolean(options.isLocal || options.localTrackId),
        quality: options.quality || null,
        initialPositionMs: this._anchorMs,
        volume: this._volume,
        muted: this._muted,
      };
      const res = parseJsonSafe(
        this._bridge.nativePrepare(JSON.stringify(req))
      );
      if (this._state === 'unloaded') {
        if (res?.slotId) this._bridge.nativeDispose?.(res.slotId);
        return;
      }
      if (!res?.ok || !res.slotId) {
        this._state = 'unloaded';
        this.onError?.(res?.error || 'PREPARE_FAILED');
        return;
      }
      if (
        (res.sessionId != null &&
          this._sessionId !== null &&
          res.sessionId !== this._sessionId) ||
        (Number.isSafeInteger(res.loadGeneration) &&
          res.loadGeneration < this._generation) ||
        (res.playId != null &&
          this._playId !== null &&
          res.playId !== this._playId)
      ) {
        this._bridge.nativeDispose?.(res.slotId);
        this._state = 'unloaded';
        this.onError?.('STALE_SESSION');
        return;
      }
      this._slotId = res.slotId;
      this._advanceVersions(res, { allowSessionBind: true });
      if (res.durationMs > 0) this._durationSec = res.durationMs / 1000;
      this._anchorMs = Number(res.positionMs) || this._anchorMs;
      this._anchorAt = performance.now();
      this.signalChain = res.signalChain || null;
      this._state = 'loaded';
      ensureAndroidEventHook();
      activeAndroidSlots.set(this._slotId, this);
      if (
        !activeAndroidSlot ||
        !activeAndroidSlot.playing() ||
        activeAndroidSlot._slotId === this._slotId
      ) {
        activeAndroidSlot = this;
      }
      this.onReady?.();
    } catch (err) {
      if (this._state === 'unloaded') return;
      this._state = 'unloaded';
      this.onError?.(String(err?.message || err || 'PREPARE_FAILED'));
    }
  }

  setSessionContext({ sessionId, loadGeneration, playId } = {}) {
    if (sessionId !== undefined && sessionId !== null) {
      if (this._sessionId !== null && this._sessionId !== sessionId) {
        this._revision = null;
        this._lastTransitionRevision = null;
        this._queueRevision = null;
        this._retiredPlayIds.clear();
        this._lastAppliedKey = null;
      }
      this._sessionId = String(sessionId);
    }
    if (Number.isSafeInteger(loadGeneration) && loadGeneration >= 0) {
      this._generation = Math.max(this._generation, loadGeneration);
    }
    if (playId !== undefined) {
      if (this._playId !== null && this._playId !== playId) {
        if (isPlayIdOlder(playId, this._playId)) return;
        rememberRetired(this._retiredPlayIds, this._playId);
      }
      this._playId = playId ?? null;
    }
  }

  _advanceVersions(payload, { allowSessionBind = false } = {}) {
    if (!payload || typeof payload !== 'object') return;
    if (
      allowSessionBind &&
      this._sessionId === null &&
      typeof payload.sessionId === 'string' &&
      payload.sessionId
    ) {
      this._sessionId = payload.sessionId;
    }
    if (
      Number.isSafeInteger(payload.loadGeneration) &&
      payload.loadGeneration > this._generation
    ) {
      this._generation = payload.loadGeneration;
    }
    if (
      Number.isSafeInteger(payload.seekSeq) &&
      payload.seekSeq > this._seekSeq
    ) {
      this._seekSeq = payload.seekSeq;
    }
    if (
      Number.isSafeInteger(payload.queueRevision) &&
      payload.queueRevision >= 0 &&
      (this._queueRevision === null ||
        payload.queueRevision > this._queueRevision)
    ) {
      this._queueRevision = payload.queueRevision;
    }
    if (
      Number.isSafeInteger(payload.revision) &&
      payload.revision >= 0 &&
      (this._revision === null || payload.revision > this._revision)
    ) {
      this._revision = payload.revision;
    }
    if (
      payload.playId !== undefined &&
      payload.playId !== null &&
      payload.playId !== this._playId &&
      !isPlayIdOlder(payload.playId, this._playId) &&
      !this._retiredPlayIds.has(payload.playId)
    ) {
      if (this._playId !== null) {
        rememberRetired(this._retiredPlayIds, this._playId);
      }
      this._playId = payload.playId;
    }
  }

  _startClockSync() {
    this._stopClockSync();
    if (
      this._state !== 'loaded' ||
      (!this._playing && !this._pendingStart) ||
      !this._bridge.nativeGetSnapshot ||
      this._reconcilePromise ||
      this._reconciling
    )
      return;
    const intervalMs =
      this._playing && isAndroidEventHookReady()
        ? ANDROID_EVENT_WATCHDOG_MS
        : ANDROID_FALLBACK_POLL_MS;
    this._clockTimer = setTimeout(() => {
      this._clockTimer = null;
      this.reconcile(false);
    }, intervalMs);
  }

  _consumeSnapshot(raw) {
    const snap = normalizeSnapshot(raw);
    if (!snap?.ok || !snap.active || snap.activeSlotId !== this._slotId)
      return null;
    return this._applyState(snap, { fromSnapshot: true }) ? snap : null;
  }

  _reconcileAsync(initial, slotId, startEpoch) {
    let run;
    run = (async () => {
      try {
        let pending = initial;
        let epoch = startEpoch;
        let result = null;
        do {
          this._refreshReconcile = false;
          const resolved = await pending;
          if (this._state !== 'loaded' || this._slotId !== slotId) return null;
          if (epoch !== this._stateEpoch || this._refreshReconcile) {
            if (!this._refreshReconcile) return null;
            epoch = this._stateEpoch;
          } else {
            result = this._consumeSnapshot(resolved);
            if (!this._refreshReconcile) return result;
            epoch = this._stateEpoch;
          }
          if (!this._bridge?.nativeGetSnapshot) return result;
          pending = this._bridge.nativeGetSnapshot();
        } while (pending != null);
        return result;
      } catch {
        return null;
      } finally {
        if (this._reconcilePromise === run) {
          this._reconcilePromise = null;
          this._refreshReconcile = false;
        }
        this._startClockSync();
      }
    })();
    this._reconcilePromise = run;
    return run;
  }

  reconcile(refresh = false) {
    if (this._state !== 'loaded' || !this._slotId) return null;
    if (this._reconcilePromise) {
      this._refreshReconcile ||= refresh;
      return this._reconcilePromise;
    }
    if (this._reconciling) {
      this._refreshReconcile ||= refresh;
      return null;
    }
    this._stopClockSync();
    if (!this._bridge?.nativeGetSnapshot) return null;
    const slotId = this._slotId;
    const epoch = this._stateEpoch;
    this._refreshReconcile = false;
    const initial = this._bridge.nativeGetSnapshot();
    if (initial && typeof initial.then === 'function') {
      return this._reconcileAsync(initial, slotId, epoch);
    }
    this._reconciling = true;
    let deferred = null;
    try {
      let current = initial;
      let result = null;
      let passes = 0;
      while (passes++ < MAX_SYNC_RECONCILE_PASSES) {
        this._refreshReconcile = false;
        result = this._consumeSnapshot(current);
        if (
          !this._refreshReconcile ||
          this._state !== 'loaded' ||
          this._slotId !== slotId ||
          !this._bridge?.nativeGetSnapshot
        )
          break;
        const next = this._bridge.nativeGetSnapshot();
        if (next && typeof next.then === 'function') {
          deferred = next;
          break;
        }
        current = next;
      }
      return result;
    } finally {
      this._reconciling = false;
      this._refreshReconcile = false;
      if (deferred && this._state === 'loaded' && this._slotId === slotId) {
        void this._reconcileAsync(deferred, slotId, this._stateEpoch);
      } else {
        this._startClockSync();
      }
    }
  }

  _stopClockSync() {
    if (this._clockTimer) {
      clearTimeout(this._clockTimer);
      this._clockTimer = null;
    }
  }

  _accepts(payload, { allowTransition = false } = {}) {
    if (!payload || typeof payload !== 'object') return false;
    const slotId = payload.slotId ?? payload.activeSlotId;
    if (this._state !== 'loaded') return false;
    if (slotId !== undefined && slotId !== null && slotId !== this._slotId)
      return false;
    if (
      payload.sessionId !== undefined &&
      payload.sessionId !== null &&
      this._sessionId !== null &&
      payload.sessionId !== this._sessionId
    )
      return false;
    if (
      Number.isSafeInteger(payload.loadGeneration) &&
      payload.loadGeneration < this._generation
    )
      return false;
    if (
      Number.isSafeInteger(payload.seekSeq) &&
      payload.seekSeq < this._seekSeq
    )
      return false;
    if (
      Number.isSafeInteger(payload.revision) &&
      payload.revision >= 0 &&
      this._revision !== null &&
      payload.revision < this._revision
    )
      return false;
    if (
      payload.playId !== undefined &&
      payload.playId !== null &&
      this._playId !== null &&
      payload.playId !== this._playId
    ) {
      if (
        isPlayIdOlder(payload.playId, this._playId) ||
        this._retiredPlayIds.has(payload.playId)
      )
        return false;
      if (!allowTransition) return false;
    }
    if (this.acceptSession && !this.acceptSession(payload)) return false;
    return true;
  }

  _applyState(payload, { fromSnapshot = false } = {}) {
    if (!payload || typeof payload !== 'object') return false;
    const transition = payload.type === 'mediaTransition';
    const entryId = transition
      ? entryIdFromSerial(payload.entryId)
      : payload.currentEntryId;
    const hasLoadGen = Number.isSafeInteger(payload.loadGeneration);
    const hasRevision =
      Number.isSafeInteger(payload.revision) && payload.revision >= 0;
    const hasQueueRev =
      Number.isSafeInteger(payload.queueRevision) && payload.queueRevision >= 0;
    const generationAdvanced =
      hasLoadGen && payload.loadGeneration > this._generation;
    const queueAdvanced =
      hasQueueRev &&
      this._queueRevision !== null &&
      payload.queueRevision > this._queueRevision;
    const entryChanged = Boolean(entryId && entryId !== this._lastEntryId);
    if (
      !this._accepts(payload, {
        allowTransition:
          transition || entryChanged || generationAdvanced || queueAdvanced,
      })
    )
      return false;
    if (transition) {
      if (hasLoadGen && payload.loadGeneration === this._generation)
        return false;
      if (hasRevision && payload.revision === this._lastTransitionRevision)
        return false;
      if (
        payload.playId != null &&
        this._playId !== null &&
        payload.playId === this._playId &&
        !entryChanged &&
        !generationAdvanced &&
        !queueAdvanced
      )
        return false;
      if (
        !hasLoadGen &&
        !hasRevision &&
        payload.playId == null &&
        entryId &&
        !entryChanged &&
        !queueAdvanced
      )
        return false;
    }
    // 快照可能先于过渡事件到达，同曲循环只有播放实例发生变化。
    const newPlay =
      payload.playId != null &&
      this._playId !== null &&
      payload.playId !== this._playId;
    const shouldNotifyTransition = Boolean(
      entryId && (transition || entryChanged || queueAdvanced || newPlay)
    );
    if (
      shouldNotifyTransition &&
      this.onNativeTransition?.({ ...payload, entryId }) === false
    )
      return false;
    if (this._state !== 'loaded') return false;
    const prevEstimateMs = this.seek() * 1000;
    const nextPlaying =
      typeof payload.playing === 'boolean' ? payload.playing : this._playing;
    const nextPositionMs =
      transition || Number.isFinite(payload.positionMs)
        ? (payload.positionMs ?? 0)
        : this._anchorMs;
    const nextDurationMs =
      payload.durationMs > 0
        ? payload.durationMs
        : Math.round(this._durationSec * 1000);
    const stateKey = [
      payload.sessionId ?? this._sessionId ?? '',
      hasLoadGen ? payload.loadGeneration : this._generation,
      hasQueueRev ? payload.queueRevision : (this._queueRevision ?? ''),
      Number.isSafeInteger(payload.seekSeq) ? payload.seekSeq : this._seekSeq,
      payload.playId ?? this._playId ?? '',
      entryId ?? this._lastEntryId ?? '',
      nextPlaying ? 1 : 0,
      typeof payload.playWhenReady === 'boolean'
        ? payload.playWhenReady
          ? 1
          : 0
        : '',
      nextPositionMs,
      nextDurationMs,
      payload.lastError?.code ?? '',
      payload.lastError?.entryId ?? '',
      signalChainSignature(payload.signalChain || this.signalChain),
    ].join('|');
    const anchorMoved = Math.abs(prevEstimateMs - nextPositionMs) > 1;
    const duplicate =
      !transition &&
      !shouldNotifyTransition &&
      !generationAdvanced &&
      stateKey === this._lastAppliedKey &&
      !anchorMoved;

    this._advanceVersions(payload);
    if (entryId) this._lastEntryId = entryId;
    if (transition && hasRevision)
      this._lastTransitionRevision = payload.revision;
    if (!fromSnapshot) this._stateEpoch++;
    if (transition || generationAdvanced || payload.playing === true) {
      this._terminal = false;
    }
    activeAndroidSlot = this;
    if (transition || Number.isFinite(payload.positionMs)) {
      this._anchorMs = payload.positionMs ?? 0;
      this._anchorAt = performance.now();
    }
    if (payload.durationMs > 0) this._durationSec = payload.durationMs / 1000;
    if (payload.signalChain) this.signalChain = payload.signalChain;
    this._playing = nextPlaying;
    this._lastAppliedKey = stateKey;
    if (!duplicate) this.onNativeState?.(payload);
    // 缓冲期间可能先收到 prepare 阶段排队的暂停事件，只有当前快照能确认意图已撤回。
    if (
      this._pendingStart &&
      (newPlay ||
        entryChanged ||
        (fromSnapshot && payload.playWhenReady === false))
    ) {
      this._pendingStart = null;
      this.onInterrupted?.();
    }
    this._confirmStart();
    return true;
  }

  _confirmStart() {
    // nativeStart 接受播放意图时 Media3 可能仍在缓冲。仅在实际播放后提交一次。
    const pending = this._playing ? this._pendingStart : null;
    if (pending) this._pendingStart = null;
    this._startClockSync();
    pending?.onStarted?.();
  }

  _handleNativeEvent(payload) {
    if (!payload || typeof payload !== 'object') return;
    if (payload.type === 'state' || payload.type === 'mediaTransition') {
      this._applyState({
        ...payload,
        currentEntryId: entryIdFromSerial(payload.currentEntryId),
      });
      return;
    }
    const generationAdvanced =
      Number.isSafeInteger(payload.loadGeneration) &&
      payload.loadGeneration > this._generation;
    if (!this._accepts(payload, { allowTransition: generationAdvanced }))
      return;
    this._advanceVersions(payload);
    this._stateEpoch++;
    this._lastAppliedKey = null;
    if (
      !['deviceLost', 'ended', 'error'].includes(payload.type) ||
      this._terminal
    )
      return;
    this._terminal = true;
    this._playing = false;
    this._stopClockSync();
    const pending = this._pendingStart;
    this._pendingStart = null;
    if (payload.type === 'deviceLost') {
      if (Number.isFinite(payload.positionMs)) {
        this._anchorMs = payload.positionMs;
      }
      this._anchorAt = performance.now();
      if (pending && !this.onDeviceLost) this.onInterrupted?.();
      else this.onDeviceLost?.();
      return;
    }
    if (payload.type === 'ended') {
      if (this._durationSec > 0) {
        this._anchorMs = Math.round(this._durationSec * 1000);
      }
      this._anchorAt = performance.now();
      if (pending) this.onInterrupted?.();
      else this.onEnd?.();
      return;
    }
    this.onError?.(payload.code || 'MEDIA3_ERROR');
  }

  readSpectrum() {
    if (!this.playing() || !this._slotId) return null;
    return parseJsonSafe(this._bridge.nativeReadSpectrum?.(this._slotId));
  }

  state() {
    return this._state;
  }

  playing() {
    return this._state === 'loaded' && this._playing;
  }

  duration() {
    return this._state === 'unloaded' ? 0 : this._durationSec;
  }

  volume(val) {
    if (val === undefined) return this._volume;
    this._volume = clampVolume(val);
    this._muted = this._volume === 0;
    if (this._slotId && this._state !== 'unloaded') {
      try {
        this._bridge?.nativeSetGain?.(this._slotId, this._volume, this._muted);
      } catch {
        /* ignore */
      }
    }
    return this;
  }

  fade(_from, to, _durationMs, onComplete) {
    this.volume(to);
    onComplete?.();
    return this;
  }

  seek(pos) {
    if (pos === undefined || pos === null) {
      if (this._state === 'unloaded') return 0;
      const elapsed = this._playing ? performance.now() - this._anchorAt : 0;
      const ms = this._anchorMs + Math.max(0, elapsed);
      const sec = ms / 1000;
      return this._durationSec > 0 ? Math.min(sec, this._durationSec) : sec;
    }
    try {
      this.seekConfirmed(Math.round(Math.max(0, Number(pos) || 0) * 1000));
    } catch {
      this.onError?.('SEEK_FAILED');
    }
    return this;
  }

  seekConfirmed(targetMs) {
    if (this._state !== 'loaded' || !this._slotId)
      throw new Error('STALE_SESSION');
    const res = parseJsonSafe(
      this._bridge.nativeSeek(this._slotId, targetMs, ++this._seekSeq)
    );
    if (!res?.ok || !Number.isFinite(res.positionMs))
      throw new Error('SEEK_FAILED');
    this._stateEpoch++;
    this._terminal = false;
    this._lastAppliedKey = null;
    this._anchorMs = res.positionMs;
    this._anchorAt = performance.now();
  }

  play(onStarted) {
    if (this._playing || this._pendingStart || this._state !== 'loaded') return;
    try {
      const res = parseJsonSafe(this._bridge?.nativeStart?.(this._slotId));
      if (this._state !== 'loaded') return;
      if (!res?.ok) {
        this.onError?.(res?.error || 'START_FAILED');
        return;
      }
      if (!this._accepts(res, { allowTransition: true })) return;
      this._advanceVersions(res, { allowSessionBind: true });
      const startedEntry = entryIdFromSerial(res.currentEntryId);
      if (startedEntry) this._lastEntryId = startedEntry;
      if (res.durationMs > 0) this._durationSec = res.durationMs / 1000;
      this._stateEpoch++;
      this._controlToken++;
      this._terminal = false;
      this._lastAppliedKey = null;
      this._anchorMs = Number(res.positionMs ?? this._anchorMs);
      this._anchorAt = performance.now();
      this._playing = Boolean(res.playing);
      activeAndroidSlot = this;
      if (res.signalChain) {
        this.signalChain = res.signalChain;
      } else {
        const snap = getAndroidNativeSnapshot(this._bridge);
        if (
          snap?.signalChain &&
          (!snap.activeSlotId || snap.activeSlotId === this._slotId)
        ) {
          this.signalChain = snap.signalChain;
        }
      }
      this._pendingStart = { onStarted };
      this._confirmStart();
    } catch (err) {
      if (this._state === 'loaded') {
        this.onError?.(String(err?.message || err || 'START_FAILED'));
      }
    }
  }

  pause() {
    if (this._state === 'unloaded') return this;
    this._pendingStart = null;
    this._stateEpoch++;
    this._controlToken++;
    this._lastAppliedKey = null;
    this._anchorMs = Math.round(this.seek() * 1000);
    this._anchorAt = performance.now();
    this._playing = false;
    this._stopClockSync();
    if (this._slotId) {
      try {
        const res = parseJsonSafe(this._bridge?.nativePause?.(this._slotId));
        if (res?.ok && this._accepts(res) && Number.isFinite(res.positionMs)) {
          this._advanceVersions(res);
          this._anchorMs = res.positionMs;
          this._anchorAt = performance.now();
        }
      } catch {
        /* ignore */
      }
    }
    return this;
  }

  async release(shouldContinue = () => true) {
    if (this._state === 'unloaded') {
      return { silent: true, positionMs: this._anchorMs };
    }
    const slotId = this._slotId;
    const token = ++this._controlToken;
    this._pendingStart = null;
    this._stopClockSync();
    this._stateEpoch++;
    const res = parseJsonSafe(await this._bridge.nativePause(slotId));
    if (!res?.ok || res.playing !== false) throw new Error('PAUSE_FAILED');
    if (
      this._state !== 'loaded' ||
      this._slotId !== slotId ||
      token !== this._controlToken ||
      !shouldContinue()
    )
      throw new Error('SUPERSEDED');
    this.dispose();
    return { silent: true, positionMs: res.positionMs };
  }

  unload() {
    this._dispose();
    return this;
  }

  dispose() {
    if (!this._dispose()) throw new Error('RELEASE_FAILED');
  }

  _dispose() {
    if (this._state === 'unloaded') return true;
    const sid = this._slotId;
    if (sid) {
      try {
        if (this._bridge.nativeDispose(sid) !== true) return false;
      } catch {
        return false;
      }
    }
    this._state = 'unloaded';
    this._playing = false;
    this._pendingStart = null;
    this._slotId = null;
    this._reconciling = false;
    this._reconcilePromise = null;
    this._refreshReconcile = false;
    this._stateEpoch++;
    this._controlToken++;
    this._terminal = true;
    this._lastAppliedKey = null;
    this._retiredPlayIds.clear();
    this._stopClockSync();
    if (sid && activeAndroidSlots.get(sid) === this) {
      activeAndroidSlots.delete(sid);
    }
    if (activeAndroidSlot === this) {
      let fallback = null;
      for (const candidate of activeAndroidSlots.values()) {
        fallback = candidate;
      }
      activeAndroidSlot = fallback;
    }
    cleanupAndroidEventHook();
    this.onReady =
      this.onError =
      this.onEnd =
      this.onInterrupted =
      this.onDeviceLost =
      this.onNativeTransition =
      this.onNativeState =
      this.acceptSession =
        null;
    return true;
  }
}

export function createAndroidNativeAudioSlot(options) {
  return markRaw(new AndroidNativeAudioSlot(options));
}
