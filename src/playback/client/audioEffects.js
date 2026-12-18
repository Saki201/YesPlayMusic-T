import { shallowRef } from 'vue';
import store from '@/store';
import audioEngine, { computeTrackNormalizationDb } from '@/utils/audioEngine';
import { configureNativeDsp } from '@/playback/native/nativeAudioSlot';

/**
 * 音频音量与 DSP 效果控制器：
 * 管理主音量、静音记忆、Duck 降音、十段均衡器、响度归一化及 Web Audio / Native DSP 挂载。
 */
export class AudioEffectsController {
  constructor() {
    this._volumeRef = shallowRef(1);
    this._volumeBeforeMutedRef = shallowRef(1);
    this._duckedRef = shallowRef(false);
  }

  get volume() {
    return this._volumeRef.value;
  }

  set volume(value) {
    this._volumeRef.value = value;
  }

  get volumeBeforeMuted() {
    return this._volumeBeforeMutedRef.value;
  }

  set volumeBeforeMuted(value) {
    this._volumeBeforeMutedRef.value = value;
  }

  get ducked() {
    return this._duckedRef.value;
  }

  set ducked(value) {
    this._duckedRef.value = Boolean(value);
  }

  get effectiveVolume() {
    return this.ducked ? this.volume * 0.28 : this.volume;
  }

  setVolume(value) {
    this.volume = value;
  }

  setMuted(muted) {
    if (muted === (this.volume === 0)) return false;
    if (muted) this.volumeBeforeMuted = this.volume;
    this.volume = muted ? 0 : this.volumeBeforeMuted || 1;
    return true;
  }

  setDucked(ducked) {
    this.ducked = ducked;
  }

  applyVolume({
    slot,
    playWhenReady,
    playing,
    handoff,
    transition,
    finishFade,
  }) {
    const effective = this.effectiveVolume;
    handoff.recordControlIntent(this.volume === 0 ? 'mute' : 'unmute', {
      volume: effective,
    });
    if (effective === 0 || this.ducked) {
      void transition.cancelNative();
      finishFade();
    }
    transition.updateNativeVolume(effective);
    if (playWhenReady || !playing) {
      slot?.volume(effective);
    }
  }

  isWebAudioNeeded() {
    return (
      store.state.settings?.eqEnabled === true ||
      (store.state.settings?.loudnessNormalization || 'off') !== 'off'
    );
  }

  computeNormGainDb(
    track,
    { playlistSource, shuffle, audioSourceMeta, currentPlayContext }
  ) {
    const mode = store.state.settings?.loudnessNormalization || 'off';
    if (mode === 'off') return 0;
    const isAlbumContext = playlistSource?.type === 'album' && !shuffle;
    const activeLevel =
      audioSourceMeta?.level || currentPlayContext?.source?.actualLevel || '';
    return computeTrackNormalizationDb(track, mode, {
      isAlbumContext,
      activeLevel,
    });
  }

  ensureWebAudioAttached({
    slot,
    currentTrack,
    playing,
    loading,
    normGainDb,
    reload,
  }) {
    if (!slot || slot.isNative) return;
    const eqEnabled = store.state.settings?.eqEnabled === true;
    const eqGains = store.state.settings?.eqGains;
    const normMode = store.state.settings?.loudnessNormalization || 'off';
    const node = slot.node;
    const src = node?.src || '';
    const isSameOrigin =
      src.startsWith('blob:') ||
      src.startsWith(window.location.origin) ||
      src.startsWith('/');
    if (node && isSameOrigin) {
      audioEngine.attachAudioElement(
        node,
        eqEnabled,
        eqGains,
        normMode,
        normGainDb
      );
      if (playing) audioEngine.resume(node);
      else audioEngine.suspend();
    } else if (currentTrack?.id) {
      if (!loading) reload('正在启用音效处理…');
    }
  }

  updateLoudnessNormalization(
    mode,
    {
      activeBackend,
      slot,
      currentTrack,
      playing,
      loading,
      normGainDb,
      clearPreload,
      reload,
    }
  ) {
    const wasActive = audioEngine.isActive;
    audioEngine.updateNormalization(mode, normGainDb);
    if (activeBackend === 'native') {
      const settings = store.state.settings || {};
      configureNativeDsp(
        settings.eqEnabled === true,
        settings.eqGains,
        normGainDb
      );
    }
    const nowActive = audioEngine.isActive;
    if (nowActive !== wasActive) {
      clearPreload();
    }
    if (nowActive && !wasActive && slot && !slot.isNative) {
      this.ensureWebAudioAttached({
        slot,
        currentTrack,
        playing,
        loading,
        normGainDb,
        reload,
      });
    }
  }

  updateEqualizer(
    enabled,
    gains,
    {
      activeBackend,
      slot,
      currentTrack,
      playing,
      loading,
      normGainDb,
      clearPreload,
      reload,
    }
  ) {
    const wasActive = audioEngine.isActive;
    audioEngine.update(enabled, gains);
    if (activeBackend === 'native') {
      configureNativeDsp(enabled, gains, normGainDb);
    }
    const nowActive = audioEngine.isActive;
    if (nowActive !== wasActive) {
      clearPreload();
    }
    if (nowActive && !wasActive && slot && !slot.isNative) {
      this.ensureWebAudioAttached({
        slot,
        currentTrack,
        playing,
        loading,
        normGainDb,
        reload,
      });
    }
  }
}
