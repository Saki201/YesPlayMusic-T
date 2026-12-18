import { shallowRef } from 'vue';
import { createDisposableScope } from '@/utils/platformAdapter';

const MIN_INTERVAL_MS = 1000;
const NATIVE = Object.freeze({
  supported: true,
  accuracy: 'native-clock',
  minIntervalMs: MIN_INTERVAL_MS,
});
const APPROXIMATE = Object.freeze({ ...NATIVE, accuracy: 'approx-html' });
const UNAVAILABLE = Object.freeze({ supported: false, reason: 'UNSUPPORTED' });
const SWITCHING = Object.freeze({
  supported: false,
  reason: 'SWITCH_IN_PROGRESS',
});
const AFTER_TRACK = Object.freeze({
  supported: false,
  reason: 'SLEEP_TIMER_ACTIVE',
});

function slotDurationMs(slot) {
  return Math.round(slot?.duration() * 1000);
}

// 区间规则属于当前播放实例。原生槽接管边界，其他槽由宿主时钟调度。
export class RangeLoopController {
  constructor(parentScope = null) {
    this._scope = createDisposableScope();
    parentScope?.add(() => this.dispose());
    this._ruleRef = shallowRef(null);
    this._targetRef = shallowRef(null);
    this._pendingRef = shallowRef(null);
    this.candidate = null;
    this.timer = null;
    this._timerDisposer = null;
  }

  get rule() {
    return this._ruleRef.value;
  }

  set rule(value) {
    this._ruleRef.value = value ?? null;
  }

  get target() {
    return this._targetRef.value;
  }

  set target(value) {
    this._targetRef.value = value ?? null;
  }

  get pending() {
    return this._pendingRef.value;
  }

  set pending(value) {
    this._pendingRef.value = value ?? null;
  }

  capability(player, duration = slotDurationMs(player._slot)) {
    if (player.sessionPhase !== 'active') return SWITCHING;
    if (player.sleepTimer.mode === 'afterTrack') return AFTER_TRACK;
    if (!Number.isFinite(duration) || duration < MIN_INTERVAL_MS)
      return UNAVAILABLE;
    return player._slot.setRangeLoop ? NATIVE : APPROXIMATE;
  }

  set(player, options) {
    const { expectedEntryId, expectedPlayId } = options;
    if (
      !player.playId ||
      (expectedEntryId !== undefined &&
        expectedEntryId !== player.currentEntryId) ||
      (expectedPlayId !== undefined && expectedPlayId !== player.playId)
    )
      return { ok: false, error: 'STALE_SNAPSHOT' };
    const duration = slotDurationMs(player._slot);
    const capability = this.capability(player, duration);
    if (!capability.supported) return { ok: false, error: capability.reason };
    const startMs = Math.round(Number(options.startMs));
    const endMs = Math.round(Number(options.endMs));
    if (
      !Number.isSafeInteger(startMs) ||
      !Number.isSafeInteger(endMs) ||
      startMs < 0 ||
      endMs > duration ||
      endMs - startMs < MIN_INTERVAL_MS
    )
      return { ok: false, error: 'INVALID_ARGUMENT' };
    player.clearPreloadedTrack();
    if (player._pendingPlan?.plan.automatic) player._cancelPending();
    return this.apply(player, {
      ownerId: String(options.ownerId || 'host'),
      ownerGeneration: Number(options.ownerGeneration || 0),
      entryId: player.currentEntryId,
      playId: player.playId,
      startMs,
      endMs,
    });
  }

  clear(player, ownerId) {
    if (!this.target)
      return { ok: true, cleared: false, completion: this.pending };
    if (ownerId && this.target.ownerId !== ownerId)
      return { ok: false, error: 'NOT_OWNER' };
    return this.apply(player, null);
  }

  forSlot(slot) {
    if (!this.target) return null;
    return this.target.endMs <= slotDurationMs(slot) ? this.target : null;
  }

  bind(player) {
    const rule = this.forSlot(player._slot);
    if (rule) this.apply(player, rule);
    else this.reset();
  }

  apply(player, rule) {
    const slot = player._slot || this.candidate;
    const next =
      rule &&
      Object.freeze({
        ...rule,
        accuracy: slot?.setRangeLoop ? NATIVE.accuracy : APPROXIMATE.accuracy,
      });
    const replacing = Boolean(this.target || this.rule);
    this.target = next;
    this.pending = null;
    this.stopTimer();
    const commit = () => {
      this.rule = next;
      this.syncTimer(player);
      player._session?.sync();
      return next ? { ok: true, rangeLoop: next } : { ok: true, cleared: true };
    };
    if (!slot?.setRangeLoop) return commit();
    const current = () =>
      this.pending === completion && (player._slot || this.candidate) === slot;
    const completion = slot.setRangeLoop(next).then(
      () => {
        if (!current()) return { ok: false, error: 'SUPERSEDED' };
        this.pending = null;
        return commit();
      },
      async error => {
        if (!current()) return { ok: false, error: 'SUPERSEDED' };
        // 清除或替换失败时释放旧槽，保留已经开始准备的手选曲目。
        this.reset();
        if (replacing) {
          if (player.loading && player._slot === slot)
            await player._recover(player._currentPlayContext, 'SEEK_FAILED');
          else player._stop();
          await slot.dispose().catch(() => {});
        }
        player._session?.sync();
        return { ok: false, error: String(error?.message || error) };
      }
    );
    this.pending = completion;
    return { ok: true, completion };
  }

  reset() {
    this.stopTimer();
    this.pending = null;
    this.candidate = null;
    this.rule = this.target = null;
  }

  stopTimer() {
    this._timerDisposer?.();
    this._timerDisposer = null;
    if (this.timer !== null) clearInterval(this.timer);
    this.timer = null;
  }

  syncTimer(player) {
    this.stopTimer();
    const rule = this.rule;
    if (!rule || !player.playing || player._slot?.setRangeLoop) return;
    const id = setInterval(() => {
      if (
        rule.entryId !== player.currentEntryId ||
        rule.playId !== player.playId
      ) {
        this.reset();
        return;
      }
      if (player.seek() * 1000 >= rule.endMs - 40)
        player._seekTo(rule.startMs / 1000);
    }, 100);
    this.timer = id;
    this._timerDisposer = this._scope.add(() => {
      if (this.timer === id) this.timer = null;
      clearInterval(id);
    });
  }

  dispose() {
    this.reset();
    this._scope.dispose();
  }
}
