import { markRaw, shallowRef } from 'vue';
import store from '@/store';
import { createDisposableScope } from '@/utils/platformAdapter';
import { sourceExpired } from '@/playback/html/sources';
import { androidReady } from './backends';
import { NativeTransition } from './nativeTransition';
import { registerTimeout } from './timers';

const PRELOAD_TRIGGER_ELAPSED_SEC = 8;
const PRELOAD_TRIGGER_REMAINING_SEC = 30;

/**
 * 预加载与曲间衔接控制器：
 * 管理下一首预载任务、HTML 无缝衔接定时器、交叉淡化触发以及原生 NativeTransition 协调。
 */
export class TransitionController {
  constructor(player, parentScope) {
    this._scope = createDisposableScope();
    parentScope?.add(() => this.dispose());

    this._preloadRef = shallowRef(null);
    this._gaplessCancel = null;
    this.native = markRaw(new NativeTransition(player));
  }

  get preload() {
    return this._preloadRef.value;
  }

  set preload(job) {
    this._preloadRef.value = job ?? null;
  }

  get nativeSupported() {
    return this.native.supported;
  }

  get nativeMixing() {
    return this.native.mixing;
  }

  get armedSlotId() {
    return this.native.armedSlotId;
  }

  clearGaplessTimer() {
    this._gaplessCancel?.();
    this._gaplessCancel = null;
  }

  cancelNative() {
    return this.native.cancel();
  }

  cancelNativeFor(job) {
    this.native.cancelFor(job);
  }

  updateNativeVolume(volume) {
    this.native.updateVolume(volume);
  }

  handleNativeEnd(job) {
    return this.native.handleEnd(job);
  }

  scheduleNative(job) {
    this.native.schedule(job);
  }

  clearPreload(disposeJob) {
    void this.native.cancel();
    this.clearGaplessTimer();
    const job = this.preload;
    this.preload = null;
    if (job) disposeJob(job);
  }

  takeMatchingPreload(plan, isUsable) {
    const ready = this.preload;
    if (
      ready &&
      ready.entry === plan.entry &&
      (!ready.cancelPolicy || plan.policy) &&
      isUsable(ready) &&
      !plan.resume
    ) {
      this.preload = null;
      return ready;
    }
    return null;
  }

  prepare({
    player,
    sessionPhase,
    sleepTimerMode,
    loopTarget,
    rangeLoop,
    isPersonalFM,
    repeatMode,
    activeBackend,
    duration,
    progress,
    playWhenReady,
    waiting,
    seek,
    isUsable,
    planNext,
    createJob,
    resolveJob,
    disposeJob,
    selectPlan,
  }) {
    this.native.player = player;
    if (
      sessionPhase !== 'active' ||
      sleepTimerMode === 'afterTrack' ||
      loopTarget ||
      rangeLoop ||
      (!isPersonalFM && repeatMode === 'one') ||
      (activeBackend === 'native' && androidReady())
    )
      return;
    if (this.native.mixing) return;

    const nativeScheduling = this.native.supported;
    const settings = store.state.settings;
    const remaining = duration - progress;
    const nearEnd = duration > 0 && remaining <= PRELOAD_TRIGGER_REMAINING_SEC;

    if (!nativeScheduling && progress < PRELOAD_TRIGGER_ELAPSED_SEC && !nearEnd)
      return;
    if (this.preload?.failed) return;

    // 短效链接等到真正切歌时刷新，避免长曲播放期间按秒重复预取。
    if (sourceExpired(this.preload?.source)) {
      disposeJob(this.preload);
      this.preload.failed = true;
      return;
    }
    if (this.preload && !isUsable(this.preload)) {
      this.clearPreload(disposeJob);
    }
    if (settings.preloadNextTrack !== false && !this.preload) {
      const plan = planNext();
      if (plan) {
        const job = createJob(plan);
        this.preload = job;
        resolveJob(job);
      }
    }
    if (nativeScheduling) {
      this.native.schedule(this.preload);
      return;
    }
    if (!nearEnd || remaining <= 0 || isPersonalFM) return;
    if (settings.enableGaplessPlayback) {
      const ready = this.preload;
      if (
        this._gaplessCancel ||
        remaining > 1.6 ||
        remaining <= 0.04 ||
        ready?.slot?.state() !== 'loaded'
      )
        return;
      this._gaplessCancel = registerTimeout(
        this._scope,
        () => {
          this._gaplessCancel = null;
          if (
            this.preload === ready &&
            isUsable(ready) &&
            playWhenReady() &&
            !waiting() &&
            duration - seek() < 0.15
          ) {
            selectPlan({ ...ready.plan, automatic: true, fadeMs: -1 });
          }
        },
        Math.max(10, (remaining - 0.045) * 1000)
      );
      return;
    }
    const fade = Number(settings.crossfadeSeconds);
    if (remaining > 0.3 && remaining <= fade && duration >= fade + 5) {
      const plan = planNext();
      if (plan) {
        selectPlan({ ...plan, automatic: true, fadeMs: remaining * 1000 });
      }
    }
  }

  dispose() {
    this.clearGaplessTimer();
    this._scope.dispose();
  }
}
