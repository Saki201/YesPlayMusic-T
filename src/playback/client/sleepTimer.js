import { shallowRef } from 'vue';
import store from '@/store';
import {
  createDisposableScope,
  getPlatformAdapter,
} from '@/utils/platformAdapter';
import { registerTimeout } from './timers';

function getElectronIpc() {
  const platform = getPlatformAdapter();
  return platform.capabilities.hasIpc ? platform.ipc : null;
}

const DEFAULT_SLEEP_TIMER = Object.freeze({
  mode: 'off',
  action: 'pause',
  endAt: 0,
  remainingSec: 0,
});

/**
 * 睡眠定时领域控制器：
 * 管理倒计时/播完本首状态、最后 20 秒渐弱淡出及到期动作。
 */
export class SleepTimerController {
  constructor(parentScope) {
    this._scope = createDisposableScope();
    parentScope?.add(() => this.dispose());

    this._stateRef = shallowRef({ ...DEFAULT_SLEEP_TIMER });
    this._fading = false;
    this._exitCancel = null;
  }

  get state() {
    return this._stateRef.value;
  }

  get isCountdownActive() {
    return this.state.mode === 'countdown';
  }

  get isAfterTrack() {
    return this.state.mode === 'afterTrack';
  }

  _applyFade(seconds, { playing, playWhenReady, slot, effectiveVolume }) {
    if (!playing || !playWhenReady || !slot) return;
    this._fading = true;
    slot.fade(
      slot.volume(),
      effectiveVolume * Math.max(0.03, seconds / 20),
      900
    );
  }

  restoreFadeVolume({ playWhenReady, slot, effectiveVolume }) {
    if (!this._fading) return;
    this._fading = false;
    if (playWhenReady) slot?.volume(effectiveVolume);
  }

  tick({
    duration,
    progress,
    playing,
    playWhenReady,
    slot,
    effectiveVolume,
    updateClock,
    pauseImmediate,
  }) {
    const st = this.state;
    if (!st || st.mode === 'off') return;
    if (st.mode === 'afterTrack') {
      const pos = typeof progress === 'number' ? progress : 0;
      if (duration > 25 && duration - pos > 0 && duration - pos <= 20) {
        this._applyFade(duration - pos, {
          playing,
          playWhenReady,
          slot,
          effectiveVolume,
        });
      }
      return;
    }
    if (st.mode !== 'countdown') return;
    const left = Math.max(0, Math.ceil((st.endAt - Date.now()) / 1000));
    this._stateRef.value = { ...st, remainingSec: left };
    store.commit('updateSleepTimer', this.state);
    if (left > 0 && left <= 20) {
      this._applyFade(left, {
        playing,
        playWhenReady,
        slot,
        effectiveVolume,
      });
    }
    if (left <= 0) {
      const action = st.action;
      this.clear({ playWhenReady, slot, effectiveVolume, updateClock });
      this.triggerAction(action, pauseImmediate);
    }
  }

  handleTrackEnded({
    playWhenReady,
    slot,
    effectiveVolume,
    updateClock,
    pauseImmediate,
  }) {
    if (this.state.mode !== 'afterTrack') return false;
    const action = this.state.action;
    this.clear({ playWhenReady, slot, effectiveVolume, updateClock });
    this.triggerAction(action, pauseImmediate);
    return true;
  }

  triggerAction(action, pauseImmediate) {
    pauseImmediate();
    if (action === 'exit' && process.env.IS_ELECTRON) {
      store.dispatch('showToast', '睡眠定时到达，即将退出应用');
      this._exitCancel?.();
      this._exitCancel = registerTimeout(
        this._scope,
        () => {
          this._exitCancel = null;
          getElectronIpc()?.send('exitApp');
        },
        600
      );
    } else {
      store.dispatch('showToast', '睡眠定时到达，已暂停播放');
    }
  }

  setCountdown(
    minutes,
    action = 'pause',
    { playWhenReady, slot, effectiveVolume, updateClock }
  ) {
    this.restoreFadeVolume({ playWhenReady, slot, effectiveVolume });
    const mins = Math.max(1, Number(minutes) || 0);
    const endAt = Date.now() + mins * 60 * 1000;
    this._stateRef.value = {
      mode: 'countdown',
      action,
      endAt,
      remainingSec: mins * 60,
    };
    updateClock();
    store.commit('updateSleepTimer', { ...this.state });
  }

  setAfterTrack(
    action = 'pause',
    {
      clearRangeLoop,
      clearPreload,
      cancelAutoPending,
      playWhenReady,
      slot,
      effectiveVolume,
      updateClock,
    }
  ) {
    clearRangeLoop();
    clearPreload();
    cancelAutoPending();
    this.restoreFadeVolume({ playWhenReady, slot, effectiveVolume });
    this._stateRef.value = {
      mode: 'afterTrack',
      action,
      endAt: 0,
      remainingSec: 0,
    };
    updateClock();
    store.commit('updateSleepTimer', { ...this.state });
  }

  clear({ playWhenReady, slot, effectiveVolume, updateClock }) {
    this.restoreFadeVolume({ playWhenReady, slot, effectiveVolume });
    this._stateRef.value = { ...DEFAULT_SLEEP_TIMER };
    updateClock();
    store.commit('updateSleepTimer', { ...this.state });
  }

  dispose() {
    this._exitCancel?.();
    this._exitCancel = null;
    this._scope.dispose();
  }
}
