import { isPlayIdOlder, rememberRetired } from '../identity';
import { markRaw, shallowRef } from 'vue';

function clampVolume(v) {
  const n = Number(v);
  if (!Number.isFinite(n)) return 1;
  return Math.max(0, Math.min(1, n));
}

function tauriCore() {
  return typeof window !== 'undefined' && process.env.IS_TAURI
    ? window.__TAURI__?.core || null
    : null;
}

export function nativeAudioInvoke() {
  const core = tauriCore();
  if (!core) return;
  return window.__TAURI_INTERNALS__?.invokeAudio || core.invoke;
}

// 全局单一原生音频事件派发器：避免按曲目重复注册 Tauri 事件监听导致泄漏
const activeSlots = new Map();
const bridgeReady = shallowRef(false);
let unlistenPromise = null;
let nextPrepareId = 0;
const EVENT_WATCHDOG_MS = 10000;
const FALLBACK_POLL_MS = 1500;

function hasClockPayload(payload) {
  return (
    Number.isFinite(payload.positionMs) &&
    payload.positionMs >= 0 &&
    typeof payload.playing === 'boolean'
  );
}

function ensureNativeEventBridge() {
  if (unlistenPromise) return;
  const ev = globalThis.window?.__TAURI__?.event;
  if (!ev?.listen) return;
  // 同步异常和异步拒绝都回退到定时读钟，已经准备好的槽仍可播放和释放。
  const subscribe = () =>
    ev.listen('native-audio-event', event => {
      if (registration !== unlistenPromise) return;
      const payload = event?.payload;
      if (!payload || typeof payload !== 'object') return;
      if (payload.type === 'resumed') {
        for (const slot of activeSlots.values()) {
          if (
            (slot.playing() || slot._transitionFromId) &&
            slot._acceptsMessage(payload)
          )
            void slot.reconcile(true);
        }
      } else if (payload.slotId) {
        const slot = activeSlots.get(payload.slotId);
        if (!slot) return;
        if (hasClockPayload(payload)) {
          slot._handleNativeClockEvent(payload);
        } else if (
          slot._acceptsMessage(payload, { allowRevisionEqual: false })
        ) {
          void slot.reconcile(true);
        }
      }
    });
  const registration = Promise.resolve()
    .then(subscribe)
    .then(unlisten => {
      if (typeof unlisten !== 'function') {
        if (registration === unlistenPromise) unlistenPromise = null;
        return null;
      }
      if (registration === unlistenPromise) {
        bridgeReady.value = true;
        for (const slot of activeSlots.values()) slot._rescheduleClockSync();
      }
      return unlisten;
    })
    .catch(() => {
      if (registration === unlistenPromise) unlistenPromise = null;
      return null;
    });
  unlistenPromise = registration;
}

export async function getNativeAudioCapabilities(invoke) {
  const fn = invoke || tauriCore()?.invoke;
  if (!fn) return { backend: 'unavailable', available: false };
  try {
    return await fn('audio_get_capabilities');
  } catch {
    return { backend: 'unavailable', available: false };
  }
}

export async function listNativeAudioDevices(invoke) {
  const fn = invoke || tauriCore()?.invoke;
  if (!fn) return [];
  try {
    return (await fn('audio_list_devices')) || [];
  } catch {
    return [];
  }
}

export async function getNativeSignalChain(invoke) {
  const fn = invoke || tauriCore()?.invoke;
  if (!fn) return null;
  try {
    return (await fn('audio_get_signal_chain')) || null;
  } catch {
    return null;
  }
}

export function configureNativeDsp(
  eqEnabled,
  eqGains,
  normalizationDb,
  invoke
) {
  const fn = invoke || tauriCore()?.invoke;
  if (!fn) return;
  void fn('audio_configure_dsp', {
    eqEnabled: Boolean(eqEnabled),
    eqGains: Array.isArray(eqGains)
      ? eqGains.map(Number)
      : new Array(10).fill(0),
    normalizationDb: Number(normalizationDb) || 0,
  }).catch(() => {});
}

const outputId = id => (id && id !== 'default' ? String(id) : null);

// 只等待登记，设备协商与音源解析并行。预开失败时仍由正式准备报告设备错误。
export function preopenNativeOutput(deviceId, invoke = nativeAudioInvoke()) {
  if (!invoke) return null;
  const requestedAt = performance.now();
  let renewAt = Infinity;
  const ready = invoke('audio_preopen', { deviceId: outputId(deviceId) })
    .catch(() => null)
    .then(lease => {
      // 仅在列表移交时判断一次，给后续曲目和音源解析留至少半个租期。
      renewAt = lease ? requestedAt + lease.validForMs / 2 : 0;
      return lease?.leaseId;
    });
  return {
    ready,
    needsRenewal: () => performance.now() >= renewAt,
    cancel() {
      void ready
        .then(leaseId =>
          leaseId ? invoke('audio_cancel_preopen', { leaseId }) : null
        )
        .catch(() => {});
    },
  };
}

export function selectNativeOutputDevice(deviceId, invoke) {
  const fn = invoke || tauriCore()?.invoke;
  if (!fn) return;
  void fn('audio_select_device', {
    deviceId: outputId(deviceId),
  }).catch(() => {});
}

export async function disposeAllNativeAudio(invoke) {
  const fn = invoke || tauriCore()?.invoke;
  if (!fn) return;
  await fn('audio_dispose', { slotId: null });
}

// 与 HtmlAudioSlot 同构的 Windows Rust WASAPI 音频槽位适配器
export class NativeAudioSlot {
  constructor(options = {}) {
    this.isNative = true;
    this.node = null;
    this._invoke = options.invoke || nativeAudioInvoke();
    this._state = 'loading'; // 'loading' | 'loaded' | 'unloaded'
    this._playing = false;
    this._volume = clampVolume(options.volume ?? 1);
    this._muted = Boolean(options.muted);
    this._durationSec = 0;
    this._anchorMs = Math.max(
      0,
      Math.round((Number(options.initialPositionSec) || 0) * 1000)
    );
    this._anchorAt = performance.now();
    this._slotId = null;
    this._seekSeq = 0;
    // 区间变更也进入本地定位队列，只有 audio_seek 会推进原生 seekSeq。
    this._confirmedSeekSeq = 0;
    this._latestSeek = 0;
    this._rangeLoop = null;
    this._positionUpdate = null;
    this._control = Promise.resolve();
    this._playToken = 0;
    this._fadeTimer = null;
    this._clockTimer = null;
    this._clockRead = null;
    this._refreshClock = false;
    this._terminal = false;
    this._transitionFromId = null;
    this._transitionStarted = false;
    this._transitionCompleted = false;
    this._sessionId =
      typeof options.sessionId === 'string' && options.sessionId
        ? options.sessionId
        : null;
    this._loadGeneration =
      Number.isSafeInteger(options.loadGeneration) &&
      options.loadGeneration >= 0
        ? options.loadGeneration
        : null;
    this._seenLoadGeneration = this._loadGeneration;
    this._playId =
      typeof options.playId === 'string' && options.playId
        ? options.playId
        : null;
    this._seenPlayId = this._playId;
    this._retiredPlayIds = new Set();
    this._lastClockRevision =
      Number.isSafeInteger(options.revision) && options.revision >= 0
        ? options.revision
        : null;
    this.acceptSession =
      typeof options.acceptSession === 'function'
        ? options.acceptSession
        : null;
    this.signalChain = null;

    this.onReady = null;
    this.onError = null;
    this.onEnd = null;
    this.onInterrupted = null;
    this.onDeviceLost = null;
    this.onTransitionStart = null;
    this.onTransitionComplete = null;

    if (!this._invoke) {
      queueMicrotask(() => {
        if (this._state !== 'unloaded') this.onError?.('UNSUPPORTED');
      });
      return;
    }

    this._prepare(options);
  }

  async _prepare(options) {
    try {
      if (options.outputLease) {
        await options.outputLease.ready;
        if (this._state === 'unloaded') {
          options.outputLease.cancel();
          return;
        }
      }
      this._requestId = ++nextPrepareId;
      const prepared = await this._invoke('audio_prepare', {
        req: {
          requestId: this._requestId,
          sourceUrl: String(options.src || ''),
          localTrackId: options.localTrackId || null,
          nativeCacheGrant: options.nativeCacheGrant || null,
          extHint: options.extHint || null,
          quality: options.quality || null,
          initialPositionMs: this._anchorMs,
          deviceId: outputId(options.deviceId),
          volume: this._volume,
          muted: this._muted,
          eqEnabled: Boolean(options.eqEnabled),
          eqGains: Array.isArray(options.eqGains) ? options.eqGains : null,
          normalizationDb: Number(options.normalizationDb) || 0,
        },
      });
      if (
        this._state === 'unloaded' ||
        (prepared?.sessionId != null &&
          this._sessionId !== null &&
          prepared.sessionId !== this._sessionId) ||
        (Number.isSafeInteger(prepared?.loadGeneration) &&
          this._loadGeneration !== null &&
          prepared.loadGeneration !== this._loadGeneration) ||
        (prepared?.playId != null &&
          this._playId !== null &&
          prepared.playId !== this._playId)
      ) {
        if (prepared?.slotId) {
          void this._invoke('audio_dispose', { slotId: prepared.slotId }).catch(
            () => {}
          );
        }
        if (this._state !== 'unloaded') {
          this._state = 'unloaded';
          this.onError?.('STALE_SESSION');
        }
        return;
      }
      this._slotId = prepared.slotId;
      this._recordIdentity(prepared);
      this._durationSec = (prepared.durationMs || 0) / 1000;
      this._anchorMs = prepared.positionMs || 0;
      this._anchorAt = performance.now();
      this.signalChain = prepared.signalChain || null;
      this._state = 'loaded';
      activeSlots.set(this._slotId, this);
      ensureNativeEventBridge();
      this.onReady?.();
    } catch (err) {
      if (this._state === 'unloaded') return;
      this._state = 'unloaded';
      const msg = String(err?.message || err || '');
      if (msg.includes('DEVICE_LOST')) this.onError?.('DEVICE_LOST');
      else if (msg.includes('UNSUPPORTED')) this.onError?.(4);
      else if (msg.includes('DECODE_FAILED')) this.onError?.(3);
      else this.onError?.(2);
    }
  }

  setSessionContext({ sessionId, loadGeneration, playId } = {}) {
    if (sessionId !== undefined && sessionId !== null) {
      if (this._sessionId !== null && this._sessionId !== sessionId) {
        this._lastClockRevision = null;
        this._retiredPlayIds.clear();
        this._seenPlayId = null;
      }
      this._sessionId = String(sessionId);
    }
    if (Number.isSafeInteger(loadGeneration) && loadGeneration >= 0) {
      this._loadGeneration = loadGeneration;
      this._seenLoadGeneration = loadGeneration;
    }
    if (playId !== undefined) {
      if (this._playId !== null && this._playId !== playId) {
        rememberRetired(this._retiredPlayIds, this._playId);
      }
      this._playId = playId ?? null;
      if (this._playId !== null) this._seenPlayId = this._playId;
    }
  }

  _acceptsMessage(
    payload,
    { allowRevisionEqual = true, ignoreTerminal = false } = {}
  ) {
    if (!payload || typeof payload !== 'object') return false;
    if (this._state !== 'loaded') return false;
    if (!ignoreTerminal && this._terminal) return false;
    const slotId = payload.slotId;
    if (slotId !== undefined && slotId !== null && slotId !== this._slotId)
      return false;
    if (
      payload.sessionId !== undefined &&
      payload.sessionId !== null &&
      this._sessionId !== null &&
      payload.sessionId !== this._sessionId
    )
      return false;
    if (Number.isSafeInteger(payload.loadGeneration)) {
      if (
        this._loadGeneration !== null &&
        payload.loadGeneration !== this._loadGeneration
      )
        return false;
      if (
        this._seenLoadGeneration !== null &&
        payload.loadGeneration < this._seenLoadGeneration
      )
        return false;
    }
    if (payload.playId !== undefined && payload.playId !== null) {
      if (this._retiredPlayIds.has(payload.playId)) return false;
      if (this._playId !== null && payload.playId !== this._playId)
        return false;
      if (
        this._playId === null &&
        this._seenPlayId !== null &&
        isPlayIdOlder(payload.playId, this._seenPlayId)
      )
        return false;
    }
    if (
      Number.isSafeInteger(payload.revision) &&
      payload.revision >= 0 &&
      this._lastClockRevision !== null &&
      (allowRevisionEqual
        ? payload.revision < this._lastClockRevision
        : payload.revision <= this._lastClockRevision)
    )
      return false;
    if (this.acceptSession && !this.acceptSession(payload)) return false;
    return true;
  }

  _recordIdentity(payload) {
    if (!payload || typeof payload !== 'object') return;
    if (Number.isSafeInteger(payload.revision) && payload.revision >= 0) {
      this._lastClockRevision =
        this._lastClockRevision === null
          ? payload.revision
          : Math.max(this._lastClockRevision, payload.revision);
    }
    if (
      Number.isSafeInteger(payload.loadGeneration) &&
      payload.loadGeneration >= 0
    ) {
      this._seenLoadGeneration =
        this._seenLoadGeneration === null
          ? payload.loadGeneration
          : Math.max(this._seenLoadGeneration, payload.loadGeneration);
    }
    if (
      payload.playId !== undefined &&
      payload.playId !== null &&
      !isPlayIdOlder(payload.playId, this._seenPlayId)
    ) {
      if (this._seenPlayId !== null && this._seenPlayId !== payload.playId) {
        rememberRetired(this._retiredPlayIds, this._seenPlayId);
      }
      this._seenPlayId = payload.playId;
    }
  }

  _startClockSync() {
    this._stopClockSync();
    if (
      this._state !== 'loaded' ||
      !this._playing ||
      this._terminal ||
      this._clockRead ||
      this._positionUpdate
    )
      return;
    const intervalMs = bridgeReady.value ? EVENT_WATCHDOG_MS : FALLBACK_POLL_MS;
    this._clockTimer = setTimeout(() => {
      this._clockTimer = null;
      if (this._state !== 'loaded' || !this._playing || this._terminal) return;
      void this.reconcile(false);
    }, intervalMs);
  }

  _rescheduleClockSync() {
    if (
      this._state !== 'loaded' ||
      !this._playing ||
      this._terminal ||
      this._clockRead ||
      this._positionUpdate ||
      !this._clockTimer
    )
      return;
    this._startClockSync();
  }

  get slotId() {
    return this._slotId;
  }

  get canWake() {
    return bridgeReady.value;
  }

  _handleNativeClockEvent(payload) {
    if (!this._acceptsMessage(payload, { allowRevisionEqual: false })) return;
    if (
      Number.isSafeInteger(payload.seekSeq) &&
      payload.seekSeq < this._confirmedSeekSeq
    )
      return;
    if (this._positionUpdate || this._clockRead) {
      this._refreshClock = true;
      return;
    }
    if (this._applyClock(payload) && this._playing && !this._terminal) {
      this._startClockSync();
    }
  }

  reconcile(refresh = false) {
    if (this._state !== 'loaded' || this._terminal)
      return Promise.resolve(null);
    if (this._positionUpdate) {
      this._refreshClock ||= refresh;
      return Promise.resolve(null);
    }
    if (this._clockRead) {
      this._refreshClock ||= refresh;
      return this._clockRead;
    }
    this._stopClockSync();
    let read;
    read = this._readClock(() => this._clockRead === read);
    this._clockRead = read;
    return read;
  }

  async _readClock(isCurrentRead) {
    const slotId = this._slotId;
    let token = this._playToken;
    let seekSeq = this._seekSeq;
    try {
      let clock = null;
      // 恢复和曲目边界可能同时到达，在途采样完成后只补读一次最新事实。
      do {
        this._refreshClock = false;
        clock = await this._invoke('audio_read_clock', { slotId });
        if (
          this._state !== 'loaded' ||
          this._terminal ||
          this._slotId !== slotId ||
          this._positionUpdate
        )
          return null;
        if (token !== this._playToken || seekSeq !== this._seekSeq) {
          clock = null;
          if (!this._refreshClock) return null;
          token = this._playToken;
          seekSeq = this._seekSeq;
        }
      } while (this._refreshClock);
      if (!clock || !this._applyClock(clock)) return null;
      return clock;
    } catch {
      return null;
    } finally {
      if (isCurrentRead()) {
        this._clockRead = null;
        if (!this._positionUpdate || this._state !== 'loaded' || this._terminal)
          this._refreshClock = false;
      }
      if (
        this._state === 'loaded' &&
        this._playing &&
        !this._terminal &&
        !this._clockRead &&
        !this._positionUpdate
      ) {
        this._startClockSync();
      }
    }
  }

  _applyClock(clock) {
    if (!this._acceptsMessage(clock)) return false;
    if (
      Number.isSafeInteger(clock.seekSeq) &&
      clock.seekSeq < this._confirmedSeekSeq
    )
      return false;
    this._recordIdentity(clock);
    this._anchorMs = Number.isFinite(clock.positionMs) ? clock.positionMs : 0;
    this._anchorAt = performance.now();
    if (clock.durationMs > 0) this._durationSec = clock.durationMs / 1000;
    if (clock.transitionStarted || clock.transitionCompleted)
      this._handleTransition(clock);
    if (this._state !== 'loaded' || this._terminal) return true;
    if (clock.deviceLost) this._handleDeviceLost();
    else if (clock.decodeFailed) this._handleDecodeError();
    else if (clock.ended) this._handleNativeEnded();
    return true;
  }

  _handleTransition(payload) {
    if (
      this._state !== 'loaded' ||
      !this._transitionFromId ||
      payload.fromSlotId !== this._transitionFromId
    )
      return;
    if (!this._transitionStarted) {
      this._transitionStarted = true;
      this._playing = true;
      this._startClockSync();
      this.onTransitionStart?.(payload);
    }
    if (
      this._state === 'loaded' &&
      payload.transitionCompleted &&
      !this._transitionCompleted
    ) {
      this._transitionCompleted = true;
      this.onTransitionComplete?.(payload);
    }
  }

  async scheduleTransition(next, fadeMs, isCurrent) {
    while (this._positionUpdate) await this._positionUpdate;
    if (!isCurrent()) return;
    if (this._state !== 'loaded' || next._state !== 'loaded')
      throw new Error('STALE_SESSION');
    next._transitionFromId = this._slotId;
    next._transitionStarted = next._transitionCompleted = false;
    const pending = this._invoke('audio_schedule_transition', {
      fromSlotId: this._slotId,
      toSlotId: next._slotId,
      fadeMs,
    });
    // 撤销与暂停必须排在已发出的预约之后，避免原生线程池反序执行。
    this._control = pending.catch(() => {});
    const clock = await pending.catch(error => {
      if (next._transitionFromId === this._slotId && !next._transitionStarted) {
        next._transitionFromId = null;
      }
      throw error;
    });
    if (!clock) throw new Error('UNSUPPORTED');
    if (isCurrent() && !next._transitionStarted) next._applyClock(clock);
    return clock;
  }

  stopTransitionTracking(cancelled = false) {
    this._transitionFromId = null;
    if (cancelled) this._playing = false;
    if (!this._playing) this._stopClockSync();
  }

  cancelTransition() {
    return this._command('audio_cancel_transition');
  }

  _stopClockSync() {
    if (this._clockTimer) {
      clearTimeout(this._clockTimer);
      this._clockTimer = null;
    }
  }

  _handleNativeEnded() {
    if (this._state !== 'loaded' || this._terminal) return;
    this._terminal = true;
    this._playToken++;
    this._playing = false;
    this._stopClockSync();
    if (this._durationSec > 0)
      this._anchorMs = Math.round(this._durationSec * 1000);
    this._anchorAt = performance.now();
    this.onEnd?.();
  }

  _handleDecodeError() {
    if (this._state !== 'loaded' || this._terminal) return;
    this._terminal = true;
    this._playToken++;
    this._playing = false;
    this._stopClockSync();
    this.onError?.(3);
  }

  _handleDeviceLost() {
    if (this._state !== 'loaded' || this._terminal) return;
    this._terminal = true;
    this._playToken++;
    this._anchorMs = Math.round(this.seek() * 1000);
    this._anchorAt = performance.now();
    this._playing = false;
    this._stopClockSync();
    this.onDeviceLost?.();
  }

  readSpectrum() {
    if (!this.playing() || !this._slotId) return null;
    return this._invoke('audio_read_spectrum', { slotId: this._slotId });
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

  async setGain(value, fadeMs = 0) {
    clearTimeout(this._fadeTimer);
    this._fadeTimer = null;
    this._volume = clampVolume(value);
    this._muted = this._volume === 0;
    if (this._state !== 'loaded') return;
    await this._invoke('audio_set_gain', {
      slotId: this._slotId,
      volume: this._volume,
      muted: this._muted,
      fadeMs,
    });
  }

  volume(val) {
    if (val === undefined) return this._volume;
    void this.setGain(val).catch(() => {});
    return this;
  }

  fade(_from, to, durationMs, onComplete) {
    if (this._state === 'unloaded') return this;
    const fadeMs = Math.max(0, Math.round(durationMs));
    void this.setGain(to, fadeMs).catch(() => {});
    if (onComplete) this._fadeTimer = setTimeout(onComplete, fadeMs);
    return this;
  }

  setRangeLoop(rule) {
    if (
      !this._positionUpdate &&
      this._rangeLoop?.startMs === rule?.startMs &&
      this._rangeLoop?.endMs === rule?.endMs
    )
      return Promise.resolve();
    return this._reposition({ rule });
  }

  // 定位和区间变更都会重建解码时钟，按提交顺序执行。只合并尚未发出的拖动。
  _reposition({ positionMs, rule }) {
    const seq = ++this._seekSeq;
    const seeking = positionMs !== undefined;
    if (seeking) this._latestSeek = seq;
    const apply = async () => {
      if (this._state !== 'loaded') throw new Error('STALE_SESSION');
      this._terminal = false;
      const slotId = this._slotId;
      let position;
      if (seeking) {
        if (seq !== this._latestSeek) return;
        position = await this._invoke('audio_seek', {
          slotId,
          positionMs,
          seekSeq: seq,
        });
        this._confirmedSeekSeq = seq;
      } else {
        position = await this._invoke('audio_set_range_loop', {
          slotId,
          rule: rule ? { startMs: rule.startMs, endMs: rule.endMs } : null,
        });
      }
      if (this._state !== 'loaded') throw new Error('STALE_SESSION');
      if (!seeking) this._rangeLoop = rule;
      if (seq === this._seekSeq && Number.isFinite(position)) {
        this._anchorMs = position;
        this._anchorAt = performance.now();
      }
    };
    const update = this._positionUpdate
      ? this._positionUpdate.then(apply, apply)
      : apply();
    this._positionUpdate = update;
    return update.finally(() => {
      if (this._positionUpdate === update) {
        this._positionUpdate = null;
        if (this._state === 'loaded' && !this._terminal) {
          if (this._refreshClock && !this._clockRead) {
            this._refreshClock = false;
            void this.reconcile(false);
          } else if (this._playing && !this._clockTimer && !this._clockRead) {
            this._startClockSync();
          }
        }
      }
    });
  }

  seek(pos) {
    if (pos === undefined || pos === null) {
      if (this._state === 'unloaded') return 0;
      const elapsed = this._playing ? performance.now() - this._anchorAt : 0;
      const ms = this._anchorMs + Math.max(0, elapsed);
      if (this._rangeLoop && ms >= this._rangeLoop.endMs) {
        const { startMs, endMs } = this._rangeLoop;
        return (startMs + ((ms - endMs) % (endMs - startMs))) / 1000;
      }
      const sec = ms / 1000;
      return this._durationSec > 0 ? Math.min(sec, this._durationSec) : sec;
    }
    const targetMs = Math.round(Math.max(0, Number(pos) || 0) * 1000);
    void this.seekConfirmed(targetMs).catch(() => {});
    return this;
  }

  async seekConfirmed(targetMs) {
    if (this._state === 'unloaded') return;
    this._anchorMs = targetMs;
    this._anchorAt = performance.now();
    if (this._state === 'loaded')
      return this._reposition({ positionMs: targetMs });
  }

  // 同一槽的控制命令串行发送。新意图立即使旧回执失效。
  _command(name) {
    const result = this._control.then(() => {
      if (this._state === 'loaded')
        return this._invoke(name, { slotId: this._slotId });
    });
    this._control = result.catch(() => {});
    return result;
  }

  async play(onStarted) {
    if (this._playing || this._state !== 'loaded') return;
    this._terminal = false;
    const token = ++this._playToken;
    const seekSeq = this._seekSeq;
    try {
      while (this._positionUpdate) {
        await this._positionUpdate;
        if (token !== this._playToken) return;
      }
      const clock = await this._command('audio_start');
      // 即使新槽已收到暂停意图，旧槽的原生释放仍然生效。
      if (clock?.retiredSlotId && clock.retiredSlotId !== this._slotId)
        activeSlots.get(clock.retiredSlotId)?._detach();
      if (token !== this._playToken || this._state !== 'loaded') return;
      if (clock && !this._acceptsMessage(clock, { ignoreTerminal: true }))
        return;
      if (clock) this._recordIdentity(clock);
      if (!clock?.playing) {
        this.onInterrupted?.();
        return;
      }
      if (seekSeq === this._seekSeq) {
        this._anchorMs = clock.positionMs;
        this._anchorAt = performance.now();
      }
      this._playing = true;
      this._startClockSync();
    } catch (err) {
      if (token !== this._playToken) return;
      const message = String(err?.message || err);
      if (message.includes('DEVICE_LOST')) this._handleDeviceLost();
      else if (message.includes('DECODE_FAILED')) this._handleDecodeError();
      else this.onError?.('play');
      return;
    }
    onStarted?.();
  }

  pause() {
    void this.pauseConfirmed().catch(() => {});
    return this;
  }

  async pauseConfirmed() {
    if (this._state !== 'loaded') return;
    const token = ++this._playToken;
    const seekSeq = this._seekSeq;
    clearTimeout(this._fadeTimer);
    this._anchorMs = Math.round(this.seek() * 1000);
    this._playing = false;
    this._stopClockSync();
    let clock;
    try {
      clock = await this._command('audio_pause');
    } catch (error) {
      if (token !== this._playToken) return false;
      throw error;
    }
    if (token !== this._playToken || this._state !== 'loaded') return false;
    if (clock && !this._acceptsMessage(clock, { ignoreTerminal: true }))
      return false;
    if (clock) this._recordIdentity(clock);
    if (clock?.playing !== false) throw new Error('PAUSE_FAILED');
    if (seekSeq === this._seekSeq) this._anchorMs = clock.positionMs;
    return true;
  }

  async release(shouldContinue = () => true) {
    const confirmed = await this.pauseConfirmed();
    if (!confirmed || !shouldContinue()) throw new Error('SUPERSEDED');
    const positionMs = this._anchorMs;
    await this.dispose();
    return { silent: true, positionMs };
  }

  unload() {
    void this.dispose().catch(() => {});
    return this;
  }

  _detach() {
    const sid = this._slotId;
    this._playToken++;
    this._seekSeq++;
    clearTimeout(this._fadeTimer);
    this._fadeTimer = null;
    this._state = 'unloaded';
    this._playing = false;
    this._slotId = null;
    this._clockRead = null;
    this._refreshClock = false;
    this._lastClockRevision = null;
    this._retiredPlayIds.clear();
    this._transitionFromId = null;
    this._stopClockSync();
    this.onReady =
      this.onError =
      this.onEnd =
      this.onInterrupted =
      this.onDeviceLost =
      this.onTransitionStart =
      this.onTransitionComplete =
      this.acceptSession =
        null;
    if (sid) {
      if (activeSlots.get(sid) === this) activeSlots.delete(sid);
      if (!activeSlots.size && unlistenPromise) {
        void unlistenPromise.then(unlisten => unlisten?.()).catch(() => {});
        unlistenPromise = null;
        bridgeReady.value = false;
      }
    }
    return sid;
  }

  async dispose() {
    if (this._state === 'unloaded') return this._disposal;
    const sid = this._detach();
    if (sid) {
      this._disposal = this._invoke('audio_dispose', { slotId: sid });
    } else if (this._requestId) {
      this._disposal = this._invoke('audio_cancel_prepare', {
        requestId: this._requestId,
      });
    }
    return this._disposal;
  }
}

export function createNativeAudioSlot(options) {
  return markRaw(new NativeAudioSlot(options));
}
