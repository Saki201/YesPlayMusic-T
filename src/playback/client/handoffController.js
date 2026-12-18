import { markRaw, shallowRef } from 'vue';
import store from '@/store';
import { androidReady, nativeSupported, releaseNativeOutput } from './backends';
import { BackendHandoffCoordinator } from './handoff';
import { slotAdapters } from './slotHandoff';

/**
 * 后端交接领域控制器：
 * 统筹 BackendHandoffCoordinator 与 slotAdapters，提供响应式后端阶段与输出元信息投影。
 */
export class HandoffController {
  constructor(initialBackend) {
    const backend =
      initialBackend ??
      (store.state.settings?.audioBackend === 'native' && nativeSupported()
        ? 'native'
        : 'html');
    this.coordinator = markRaw(new BackendHandoffCoordinator(backend));
    this._scope = null;
    this._activeBackendRef = shallowRef(this.coordinator.activeBackend);
    this._phaseRef = shallowRef(this.coordinator.phase);
  }

  _syncRefs() {
    this._activeBackendRef.value = this.coordinator.activeBackend;
    this._phaseRef.value = this.coordinator.phase;
  }

  get scope() {
    return this._scope;
  }

  set scope(value) {
    this._scope = value ?? null;
  }

  get activeBackend() {
    void this._activeBackendRef.value;
    return this.coordinator.activeBackend || 'html';
  }

  get sessionPhase() {
    void this._phaseRef.value;
    return this.coordinator.phase || 'active';
  }

  get isSwitching() {
    return this.coordinator.isSwitching;
  }

  getOutputInfo(signalChain) {
    if (this.activeBackend === 'native') {
      if (androidReady()) {
        return Object.freeze({
          backend: 'android-media3',
          mode: 'audiotrack',
          sampleRateHz: signalChain?.output?.sampleRateHz ?? null,
          verified: false,
        });
      }
      return Object.freeze({
        backend: 'wasapi-shared',
        mode: 'shared',
        sampleRateHz: signalChain?.output?.sampleRateHz ?? null,
        verified: false,
      });
    }
    return Object.freeze({
      backend: 'html',
      mode: 'system',
      sampleRateHz: null,
      verified: false,
    });
  }

  recoverInterruptedHandoff(scope, trackId) {
    this._scope = scope;
    const recovery = this.coordinator.recoverInterruptedHandoff(scope, trackId);
    this._syncRefs();
    return recovery;
  }

  recordControlIntent(kind, payload) {
    return this.coordinator.recordControlIntent(kind, payload);
  }

  cancel(reason) {
    this.coordinator.cancel(reason);
    this._syncRefs();
  }

  async switchAudioBackend(
    targetBackend,
    {
      player,
      sources,
      loading,
      checkpoint,
      beforeSwitch,
      onRetained,
      onCommitted,
      onFailed,
      onAfterSwitch,
    }
  ) {
    if (!['html', 'native'].includes(targetBackend))
      return { ok: false, error: 'INVALID_ARGUMENT' };
    if (targetBackend === 'native' && !nativeSupported())
      return { ok: false, error: 'UNSUPPORTED' };
    if (loading || this.isSwitching)
      return { ok: false, error: 'SWITCH_IN_PROGRESS' };

    beforeSwitch?.();

    const switching = this.coordinator.switchBackend({
      targetBackend,
      checkpoint: {
        scope: this._scope,
        ...checkpoint,
      },
      adapters: slotAdapters(player, sources),
    });
    this._syncRefs();
    onAfterSwitch?.(false);

    const result = await switching;
    this._syncRefs();

    if (result.retained) {
      onRetained?.(result);
    } else if (result.recovered || (result.ok && !result.noop)) {
      onCommitted?.(result);
    } else if (!result.ok && !result.cancelled) {
      onFailed?.(result, checkpoint);
    }
    onAfterSwitch?.(Boolean(result.recovered || (result.ok && !result.noop)));
    return result;
  }

  releaseNativeIfActive() {
    if (this.activeBackend === 'native') {
      void releaseNativeOutput().catch(() => {});
    }
  }
}
