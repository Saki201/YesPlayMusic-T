import { shallowRef } from 'vue';
import store from '@/store';

// WebView 只批准一个后继。帧边界、重叠和出声顺序由原生输出线程执行。
export class NativeTransition {
  constructor(player) {
    this.player = player;
    this.current = null;
    this.armedSlotId = shallowRef(null);
    this.settled = Promise.resolve();
  }

  get supported() {
    return typeof this.player._slot?.scheduleTransition === 'function';
  }

  get mixing() {
    return this.current?.started === true;
  }

  schedule(job) {
    const player = this.player;
    if (
      !job ||
      this.current ||
      !this.supported ||
      job.slot?.state() !== 'loaded' ||
      !job.slot.scheduleTransition ||
      !player.playWhenReady ||
      player.sessionPhase !== 'active' ||
      player.sleepTimer.mode === 'afterTrack' ||
      player.rangeLoop ||
      player.repeatMode === 'one' ||
      player.isPersonalFM ||
      player._preload !== job ||
      !player._usable(job)
    )
      return;

    const from = player._currentPlayContext;
    const settings = store.state.settings;
    const seconds = Number(settings.crossfadeSeconds) || 0;
    const fadeMs =
      !settings.enableGaplessPlayback &&
      seconds > 0 &&
      player.duration >= seconds + 5
        ? Math.round(seconds * 1000)
        : 0;
    const transition = { from, job, fadeMs, started: false };
    this.current = transition;
    job.slot.onTransitionStart = payload => this.start(transition, payload);
    job.slot.onTransitionComplete = payload =>
      this.complete(transition, payload);
    void this.arm(transition, fadeMs);
  }

  async arm(transition, fadeMs) {
    const { player } = this;
    const { from, job } = transition;
    try {
      await this.settled;
      if (this.current !== transition) return;
      await job.slot.setGain(player._effectiveVolume);
      if (this.current !== transition) return;
      await from.slot.scheduleTransition(
        job.slot,
        fadeMs,
        () => this.current === transition
      );
      if (this.current === transition && !transition.started)
        this.armedSlotId.value = from.slot.slotId;
    } catch {
      if (this.current !== transition) return;
      await this.cancel();
      if (player._preload === job) {
        player._dispose(job);
        job.failed = true;
      }
    }
  }

  matches(transition, payload) {
    return (
      this.current === transition &&
      payload.fromSlotId === transition.from.slot.slotId &&
      payload.slotId === transition.job.slot.slotId
    );
  }

  start(transition, payload) {
    if (!this.matches(transition, payload) || transition.started) return;
    const { player } = this;
    const { from, job } = transition;
    if (
      player._currentPlayContext !== from ||
      player._preload !== job ||
      !player._usable(job) ||
      !player.playWhenReady ||
      player.loading
    ) {
      void this.cancel();
      return;
    }
    transition.started = true;
    this.armedSlotId.value = null;
    player._preload = null;
    job.plan = {
      ...job.plan,
      automatic: true,
      nativeTransition: true,
      fadeMs: transition.fadeMs || -1,
    };
    player._pendingPlan = job;
    player._commit(job);
    player._session?.sync();
  }

  complete(transition, payload) {
    if (!this.matches(transition, payload)) return;
    if (!transition.started) this.start(transition, payload);
    if (!transition.started || this.current !== transition) return;
    this.detach(transition);
    this.current = null;
    this.player._finishFade();
    if (this.player.playWhenReady) this.player._prepareTransition();
  }

  // 旧槽结束事件可能早于目标槽的开始事件，先查询同一份原生事实再决定推进。
  handleEnd(job) {
    const transition = this.current;
    if (!transition || transition.from !== job) return false;
    void transition.job.slot.reconcile().then(async clock => {
      if (this.current !== transition || transition.started) return;
      if (clock?.transitionStarted) return;
      await this.cancel();
      if (this.player._currentPlayContext === job) this.player._onEnd(job);
    });
    return true;
  }

  updateVolume(volume) {
    const transition = this.current;
    if (transition && !transition.started) transition.job.slot.volume(volume);
  }

  detach(transition, cancelled = false) {
    this.armedSlotId.value = null;
    transition.job.slot.onTransitionStart = null;
    transition.job.slot.onTransitionComplete = null;
    transition.job.slot.stopTransitionTracking(cancelled);
  }

  cancel() {
    const transition = this.current;
    if (!transition) return this.settled;
    this.current = null;
    this.detach(transition, !transition.started);
    const keep = transition.started
      ? transition.job.slot
      : transition.from.slot;
    const cancel = keep.cancelTransition();
    this.settled = cancel
      .catch(() => {
        if (!transition.started && this.player._preload === transition.job) {
          this.player._dispose(transition.job);
          transition.job.failed = true;
        }
      })
      .then(() => {
        if (this.player._outgoingSlot === transition.from)
          this.player._finishFade();
      });
    return this.settled;
  }

  cancelFor(job) {
    if (this.current?.job === job || this.current?.from === job)
      void this.cancel();
  }
}
