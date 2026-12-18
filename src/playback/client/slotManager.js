import { shallowRef } from 'vue';
import store from '@/store';
import audioEngine from '@/utils/audioEngine';
import { createDisposableScope } from '@/utils/platformAdapter';
import { selectNativeOutputDevice } from '@/playback/native/nativeAudioSlot';
import {
  createPlaybackSlot,
  preopenPlaybackOutput,
  supportsNativeSource,
} from './backends';
import { bindAndroidSession } from './androidSession';
import { releaseSource } from '@/playback/html/sources';
import { registerTimeout } from './timers';

const SOURCE_DEADLINE_MS = 45000;
const LOAD_WATCHDOG_ONLINE_MS = 15000;
const LOAD_WATCHDOG_LOCAL_MS = 8000;

/**
 * 音频槽位生命周期管理器：
 * 持有当前/待命/淡出槽位、加载看门狗、任务总时限、预开输出租约及设备路由。
 */
export class AudioSlotManager {
  constructor(parentScope) {
    this._scope = createDisposableScope();
    parentScope?.add(() => this.dispose());

    this._slotRef = shallowRef(null);
    this._pendingSlotRef = shallowRef(null);
    this._currentContextRef = shallowRef(null);
    this._outgoingSlotRef = shallowRef(null);
    this._signalChainRef = shallowRef(null);

    this._collectionOutput = null;
    this._outgoingTimerCancel = null;
    this._watchdogCancel = null;
  }

  get slot() {
    return this._slotRef.value;
  }

  set slot(value) {
    this._slotRef.value = value ?? null;
  }

  get pendingSlot() {
    return this._pendingSlotRef.value;
  }

  set pendingSlot(value) {
    this._pendingSlotRef.value = value ?? null;
  }

  get currentPlayContext() {
    return this._currentContextRef.value;
  }

  set currentPlayContext(value) {
    this._currentContextRef.value = value ?? null;
  }

  get outgoingSlot() {
    return this._outgoingSlotRef.value;
  }

  set outgoingSlot(value) {
    this._outgoingSlotRef.value = value ?? null;
  }

  get signalChain() {
    return this._signalChainRef.value;
  }

  set signalChain(value) {
    this._signalChainRef.value = value ?? null;
  }

  preopenOutput({ playWhenReady, isSwitching, activeBackend }) {
    if (
      playWhenReady &&
      !this.slot &&
      !isSwitching &&
      activeBackend === 'native'
    ) {
      return preopenPlaybackOutput();
    }
    return null;
  }

  setCollectionOutput(lease) {
    this._collectionOutput = lease || null;
  }

  takeCollectionOutput() {
    const lease = this._collectionOutput;
    this._collectionOutput = null;
    return lease;
  }

  cancelCollectionOutput() {
    this.takeCollectionOutput()?.cancel();
  }

  createSlotForJob(player, job, { activeBackend, resumePosition }) {
    const native = activeBackend === 'native' && supportsNativeSource(job);
    if (!native) job.outputLease?.cancel();
    const slot = createPlaybackSlot(
      player,
      job,
      native ? 'native' : 'html',
      resumePosition,
      0
    );
    job.outputLease = null;
    job.slot = slot;
    return slot;
  }

  watchDeadline(job, onTimeout) {
    this.clearDeadline(job);
    job.deadlineCancel = registerTimeout(
      this._scope,
      () => onTimeout(job),
      SOURCE_DEADLINE_MS
    );
  }

  clearDeadline(job) {
    if (!job) return;
    job.deadlineCancel?.();
    job.deadlineCancel = null;
  }

  startWatchdog(job, onTimeout) {
    this.clearWatchdog();
    const timeout = job.track?._local
      ? LOAD_WATCHDOG_LOCAL_MS
      : LOAD_WATCHDOG_ONLINE_MS;
    this._watchdogCancel = registerTimeout(
      this._scope,
      () => {
        this._watchdogCancel = null;
        onTimeout(job);
      },
      timeout
    );
  }

  clearWatchdog() {
    this._watchdogCancel?.();
    this._watchdogCancel = null;
  }

  handoffOutgoing(previous, fadeMs, { nativeTransition, onDispose }) {
    if (nativeTransition && previous) {
      this.outgoingSlot = previous;
      previous.slot.onEnd = previous.slot.onError = null;
      return;
    }
    if (fadeMs && previous) {
      this.outgoingSlot = previous;
      const old = previous.slot;
      old.onEnd = old.onError = null;
      if (fadeMs > 0) old.fade(old.volume(), 0, fadeMs);
      this._outgoingTimerCancel = registerTimeout(
        this._scope,
        () => this.finishFade(onDispose),
        fadeMs < 0 ? 120 : fadeMs + 100
      );
      return;
    }
    onDispose?.(previous);
  }

  finishFade(onDispose) {
    this._outgoingTimerCancel?.();
    this._outgoingTimerCancel = null;
    const outgoing = this.outgoingSlot;
    this.outgoingSlot = null;
    if (outgoing) onDispose?.(outgoing);
  }

  bindSlot(
    player,
    job,
    {
      resumePosition = 0,
      isWebAudioNeeded,
      computeNormGainDb,
      onError,
      onEnd,
      onInterrupted,
      onDeviceLost,
      onWaiting,
      onPlaying,
      onSeeked,
      bindLoop,
      applyOutputDevice,
    }
  ) {
    const { slot, track } = job;
    if (slot.isNative && slot.backendKind !== 'android-media3') {
      slot.setSessionContext?.({
        sessionId: player.session.sessionId,
        playId: player.playId,
      });
    }
    slot.onError = code => {
      if (this.slot === slot) onError(job, code);
    };
    slot.onReady = null;
    slot.onEnd = () => {
      if (this.slot === slot) onEnd(job);
    };
    slot.onInterrupted = () => {
      if (this.slot === slot) onInterrupted();
    };
    slot.onDeviceLost = () => {
      if (this.slot === slot) onDeviceLost();
    };
    if (slot.backendKind === 'android-media3') bindAndroidSession(player, job);
    bindLoop?.();
    this.signalChain = slot.isNative ? slot.signalChain : null;
    const node = slot.node;
    if (node) {
      node.onpause = () => {
        if (this.slot === slot && node.paused && !node.ended && slot.playing())
          slot.onInterrupted();
      };
      node.onwaiting = () => {
        if (this.slot !== slot) return;
        onWaiting();
      };
      node.onplaying = () => {
        if (this.slot !== slot) return;
        onPlaying();
      };
      node.onseeked = () => {
        if (this.slot !== slot || node.seeking) return;
        onSeeked();
      };
      if (resumePosition > 0) slot.seek(resumePosition);
      if (isWebAudioNeeded()) {
        const settings = store.state.settings;
        audioEngine.attachAudioElement(
          node,
          settings.eqEnabled === true,
          settings.eqGains,
          settings.loudnessNormalization || 'off',
          computeNormGainDb(track)
        );
      }
      applyOutputDevice();
    }
  }

  setOutputDevice({ activeBackend, onBeforeChange }) {
    onBeforeChange?.();
    const deviceId = store.state.settings.outputDevice;
    if (this.slot?.isNative ?? activeBackend === 'native') {
      selectNativeOutputDevice(deviceId);
      return;
    }
    const node = this.slot?.node;
    if (!node || typeof node.setSinkId !== 'function') {
      return;
    }
    if (!deviceId || (deviceId === 'default' && !node.sinkId)) {
      return;
    }
    try {
      const p = node.setSinkId(deviceId);
      if (p && typeof p.catch === 'function') {
        p.catch(() => {});
      }
    } catch (_) {
      /* ignore */
    }
  }

  unloadSlot(slot) {
    if (!slot) return;
    if (slot.node) audioEngine.detachAudioElement(slot.node);
    slot.unload();
  }

  disposeJob(job, { onBeforeDispose } = {}) {
    if (!job || job.cancelled) return;
    onBeforeDispose?.(job);
    job.cancelled = true;
    job.cancelPolicy?.();
    job.outputLease?.cancel();
    this.clearDeadline(job);
    if (job.slot) {
      this.unloadSlot(job.slot);
    }
    releaseSource(job.source);
  }

  dispose() {
    this.cancelCollectionOutput();
    this.clearWatchdog();
    this._outgoingTimerCancel?.();
    this._outgoingTimerCancel = null;
    this._scope.dispose();
  }
}
