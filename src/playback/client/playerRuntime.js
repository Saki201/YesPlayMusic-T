import store from '@/store';
import { createDisposableScope } from '@/utils/platformAdapter';
import { AudioEffectsController } from '@/playback/client/audioEffects';
import { FmCollectionController } from '@/playback/client/fmCollectionController';
import { HandoffController } from '@/playback/client/handoffController';
import { PlaybackPersistenceController } from '@/playback/client/persistenceController';
import { PlaybackQueueController } from '@/playback/client/queueController';
import { RangeLoopController } from '@/playback/client/rangeLoop';
import { SleepTimerController } from '@/playback/client/sleepTimer';
import { AudioSlotManager } from '@/playback/client/slotManager';
import {
  describeSourceFailure,
  SourceResolutionPipeline,
} from '@/playback/client/sourcePipeline';
import { TransitionController } from '@/playback/client/transitionController';
import { PlaybackTelemetryController } from '@/playback/client/telemetryController';
import { markRaw } from 'vue';
import audioEngine from '@/utils/audioEngine';
import { repeatModeFromLegacy, validTrackId } from '@/playback/contract';
import { restorePlayer } from '@/playback/html/storage';
import { PlaybackCoordinator } from '@/playback/client/session';

const PLAY_PAUSE_FADE_DURATION = 200;
const MAX_CONSECUTIVE_FAILURES = 5;

export class PlayerRuntime {
  constructor() {
    this._scope = markRaw(createDisposableScope());
    this._queueController = markRaw(new PlaybackQueueController());
    this._sourcePipeline = markRaw(new SourceResolutionPipeline());
    this._slotManager = markRaw(new AudioSlotManager(this._scope));
    this._handoffController = markRaw(new HandoffController());
    this._transition = markRaw(new TransitionController(this, this._scope));
    this._fm = markRaw(new FmCollectionController());
    this._effects = markRaw(new AudioEffectsController());
    this._playing = false;
    this._progress = 0;
    this._enabled = false;
    this._entry = null;
    this._pendingPlan = null;
    this._playWhenReady = false;
    this._playSequence = 0;
    this._ended = false;
    this._waiting = false;
    this._seeking = false;
    this._seekSeq = 0;
    this._lastError = null;
    this._persistence = markRaw(new PlaybackPersistenceController());
    this._telemetry = markRaw(new PlaybackTelemetryController(this._scope));
    this._session = null;
    this._currentTrack = { id: 0 };
    this._loading = false;
    this._pendingTrackId = null;
    this._loadingStage = '';
    this._switchSeq = 0;
    this._consecutiveFailures = 0;
    this._seekGraceUntil = 0;
    this._loop = markRaw(new RangeLoopController(this._scope));
    this._sleep = markRaw(new SleepTimerController(this._scope));
  }
  // 仅读取当前活动槽的聚合特征，不向插件暴露槽位、音频元素或原始 PCM。
  openVisualizationSource() {
    const slot = this._slot;
    if (!slot || slot.state() !== 'loaded') return null;
    const tap = slot.isNative
      ? { read: () => slot.readSpectrum() }
      : audioEngine.openVisualization(slot.node);
    if (!tap) return null;
    return {
      current: () => slot === this._slot && slot.state() === 'loaded',
      period: slot.backendKind === 'android-media3' ? 80 : 50,
      read: tap.read,
      dispose: tap.dispose,
    };
  }

  get _queue() {
    return this._queueController.queue;
  }
  set _queue(value) {
    this._queueController.setQueue(value);
  }
  get _playlistSource() {
    return this._queueController.playlistSource;
  }
  set _playlistSource(value) {
    this._queueController.playlistSource = value;
  }
  get _audioSourceMeta() {
    return this._sourcePipeline.audioSourceMeta;
  }
  set _audioSourceMeta(value) {
    this._sourcePipeline.audioSourceMeta = value;
  }
  get _trackQualityOverride() {
    return this._sourcePipeline.trackQualityOverride;
  }
  set _trackQualityOverride(value) {
    this._sourcePipeline.trackQualityOverride = value;
  }
  get _slot() {
    return this._slotManager.slot;
  }
  set _slot(value) {
    this._slotManager.slot = value;
  }
  get _pendingSlot() {
    return this._slotManager.pendingSlot;
  }
  set _pendingSlot(value) {
    this._slotManager.pendingSlot = value;
  }
  get _currentPlayContext() {
    return this._slotManager.currentPlayContext;
  }
  set _currentPlayContext(value) {
    this._slotManager.currentPlayContext = value;
  }
  get _outgoingSlot() {
    return this._slotManager.outgoingSlot;
  }
  set _outgoingSlot(value) {
    this._slotManager.outgoingSlot = value;
  }
  get _signalChain() {
    return this._slotManager.signalChain;
  }
  set _signalChain(value) {
    this._slotManager.signalChain = value;
  }
  get _handoff() {
    return this._handoffController.coordinator;
  }
  get _nativeTransition() {
    return this._transition.native;
  }
  get _preload() {
    return this._transition.preload;
  }
  set _preload(value) {
    this._transition.preload = value;
  }
  get _isPersonalFM() {
    return this._fm.isPersonalFM;
  }
  set _isPersonalFM(value) {
    this._fm.isPersonalFM = value;
  }
  get _personalFMTrack() {
    return this._fm.personalFMTrack;
  }
  set _personalFMTrack(value) {
    this._fm.personalFMTrack = value;
  }
  get _personalFMNextTrack() {
    return this._fm.personalFMNextTrack;
  }
  set _personalFMNextTrack(value) {
    this._fm.personalFMNextTrack = value;
  }
  get _volume() {
    return this._effects.volume;
  }
  set _volume(value) {
    this._effects.volume = value;
  }
  get _volumeBeforeMuted() {
    return this._effects.volumeBeforeMuted;
  }
  set _volumeBeforeMuted(value) {
    this._effects.volumeBeforeMuted = value;
  }
  get _lastScrobbledKey() {
    return this._telemetry.lastScrobbledKey;
  }
  set _lastScrobbledKey(value) {
    this._telemetry.lastScrobbledKey = value;
  }
  get _playedSeconds() {
    return this._telemetry.playedSeconds;
  }
  set _playedSeconds(value) {
    this._telemetry.playedSeconds = value;
  }
  get saveProgress() {
    return this._persistence.saveProgress;
  }
  set saveProgress(fn) {
    this._persistence.saveProgress = fn;
  }
  get claimPlaybackWriter() {
    return this._persistence.claimPlaybackWriter;
  }
  set claimPlaybackWriter(fn) {
    this._persistence.claimPlaybackWriter = fn;
  }
  init(restore = restorePlayer, scope = 'guest') {
    this._persistence.restoreWith(this, restore);
    const recovery = this._handoffController.recoverInterruptedHandoff(
      scope,
      this.currentTrackID
    );
    if (recovery && recovery.entryId === this.currentEntryId && this._entry) {
      this._progress = recovery.positionMs / 1000;
      this._playWhenReady = false;
    }
    // 在应用启动阶段建立投影，生命周期与播放页的挂载无关。
    this.session.sync();
    if (this._entry)
      this._select({ entry: this._entry, resume: true, fm: this.isPersonalFM });
    if (this._fm.needsPrefetch()) this._fetchFM();
  }
  get session() {
    if (!this._session) {
      const session = markRaw(new PlaybackCoordinator(this));
      this._session = session;
      this._scope.add(() => session.dispose());
    }
    return this._session;
  }
  get repeatMode() {
    return this._queueController.repeatMode;
  }
  set repeatMode(repeatMode) {
    this.session.send('setQueueMode', { repeatMode });
  }
  get shuffle() {
    return this._queueController.shuffle;
  }
  set shuffle(shuffle) {
    this.session.send('setQueueMode', { shuffle });
  }
  get reversed() {
    return this._queueController.reversed;
  }
  set reversed(reversed) {
    this.session.send('setQueueMode', { reversed });
  }
  _setQueueMode(mode) {
    if (
      this._queueController.setMode(mode, { isPersonalFM: this.isPersonalFM })
    )
      this._queueChanged();
  }
  get volume() {
    return this._volume;
  }
  set volume(volume) {
    this.session.send('setVolume', { volume });
  }
  _setVolume(volume) {
    this._effects.setVolume(volume);
    this._applyVolume();
  }
  setDucked(ducked) {
    this._effects.setDucked(ducked);
    this._applyVolume();
  }
  get _effectiveVolume() {
    return this._effects.effectiveVolume;
  }
  _applyVolume() {
    this._effects.applyVolume({
      slot: this._slot,
      playWhenReady: this.playWhenReady,
      playing: this.playing,
      handoff: this._handoff,
      transition: this._transition,
      finishFade: () => this._finishFade(),
    });
  }
  get entries() {
    return this._queueController.entries;
  }
  get upNext() {
    return this._queueController.upNext;
  }
  get current() {
    return this._queueController.currentIndexFor(this._entry);
  }
  get queueRevision() {
    return this._queueController.revision;
  }
  get currentEntryId() {
    return this._entry?.entryId ?? null;
  }
  get pendingEntryId() {
    return this._pendingPlan?.entry?.entryId ?? null;
  }
  get playId() {
    return this._entry ? 'play-' + this._playSequence : null;
  }
  get playWhenReady() {
    return this._playWhenReady;
  }
  get seekSeq() {
    return this._seekSeq;
  }
  get lastError() {
    return this._lastError;
  }
  get status() {
    if (this._seeking) return 'seeking';
    if (this._waiting) return 'buffering';
    if (this._playing) return 'playing';
    if (this._loading) return this._pendingSlot ? 'preparing' : 'resolving';
    if (this._lastError && (!this._slot || this._ended)) return 'error';
    if (this._ended) return 'ended';
    if (this._slot && this.playWhenReady) return 'preparing';
    return this._entry ? 'paused' : 'idle';
  }
  get enabled() {
    return this._enabled;
  }
  get playing() {
    return this._playing;
  }
  get loading() {
    return this._loading;
  }
  get pendingTrackId() {
    return this._pendingTrackId;
  }
  get loadingStage() {
    return this._loadingStage;
  }
  get currentTrack() {
    return this._currentTrack;
  }
  get currentTrackID() {
    return this._currentTrack?.id ?? 0;
  }
  get playlistSource() {
    return this._playlistSource;
  }
  get personalFMNextTrack() {
    return this._personalFMNextTrack;
  }
  get isPersonalFM() {
    return this._isPersonalFM;
  }
  get personalFMTrack() {
    return this._personalFMTrack;
  }
  get currentTrackDuration() {
    const trackDuration = this._currentTrack.dt || 1000;
    let duration = ~~(trackDuration / 1000);
    return duration > 1 ? duration - 1 : duration;
  }
  get duration() {
    return this._slot?.duration() || (this.currentTrack.dt || 0) / 1000;
  }
  get progress() {
    return this._progress;
  }
  set progress(value) {
    this.seek(value);
  }
  get isCurrentTrackLiked() {
    const liked = store.state.liked;
    void liked.songsRev;
    if (liked.songsSet) {
      return liked.songsSet.has(this.currentTrack?.id);
    }
    return liked.songs.includes(this.currentTrack?.id);
  }
  get audioSourceBadge() {
    return this._sourcePipeline.audioSourceBadge;
  }
  get trackQualityOverride() {
    return this._trackQualityOverride;
  }
  get sleepTimer() {
    return this._sleep.state;
  }
  _updateClock() {
    const active = this._playing && !this._waiting && !this._seeking;
    this._telemetry.updateClock({
      active,
      keepTicking: this._sleep.isCountdownActive,
      onTick: () => this._tick(),
    });
  }
  _tick() {
    this._tickSleepTimer();
    if (!this.playing || !this.playWhenReady || this._waiting || this._seeking)
      return;
    this._progress = this.seek();
    this._telemetry.maybeSaveProgress(this._progress, this.saveProgress);
    this._sourcePipeline.maybeCachePlayedTrack(
      this._currentPlayContext,
      this._listened()
    );
    if (!this.loading) this._prepareTransition();
  }
  _listened() {
    return this._telemetry.listenedSeconds();
  }
  _clearGaplessTimer() {
    this._transition.clearGaplessTimer();
  }
  _sleepContext() {
    return {
      playWhenReady: this.playWhenReady,
      slot: this._slot,
      effectiveVolume: this._effectiveVolume,
      updateClock: () => this._updateClock(),
      pauseImmediate: () => this._pause(true),
    };
  }
  _tickSleepTimer() {
    if (this.sleepTimer.mode === 'off') return;
    this._sleep.tick({
      ...this._sleepContext(),
      duration: this.duration,
      progress: this._progress,
      playing: this.playing,
    });
  }
  setSleepTimer(minutes, action = 'pause') {
    this._sleep.setCountdown(minutes, action, this._sleepContext());
  }
  setSleepTimerAfterTrack(action = 'pause') {
    this._sleep.setAfterTrack(action, {
      ...this._sleepContext(),
      clearRangeLoop: () => this.clearRangeLoop(),
      clearPreload: () => this.clearPreloadedTrack(),
      cancelAutoPending: () => {
        if (this._pendingPlan?.plan.automatic) this._cancelPending();
      },
    });
  }
  clearSleepTimer() {
    this._sleep.clear(this._sleepContext());
  }

  _isWebAudioNeeded() {
    return this._effects.isWebAudioNeeded();
  }
  _computeNormGainDb(track) {
    return this._effects.computeNormGainDb(track, {
      playlistSource: this.playlistSource,
      shuffle: this.shuffle,
      audioSourceMeta: this._audioSourceMeta,
      currentPlayContext: this._currentPlayContext,
    });
  }
  get activeBackend() {
    return this._handoffController.activeBackend;
  }
  get sessionPhase() {
    return this._handoffController.sessionPhase;
  }
  get backgroundSlotId() {
    const slot = this._slot;
    if (
      !slot?.canWake ||
      !this.playWhenReady ||
      this.sleepTimer.mode !== 'off' ||
      this._loop.pending
    )
      return null;
    return this.rangeLoop || this._transition.armedSlotId.value === slot.slotId
      ? slot.slotId
      : null;
  }
  get signalChain() {
    return this._signalChain;
  }
  get rangeLoop() {
    return this._loop.rule;
  }
  get rangeLoopCapability() {
    return this._loop.capability(this);
  }
  setNextPolicyResolver(resolver) {
    if (!this._queueController.setNextPolicyResolver(resolver)) return;
    this.clearPreloadedTrack();
    this._invalidatePolicyPlan();
  }
  setRangeLoop(options = {}) {
    return this._loop.set(this, options);
  }
  clearRangeLoop(ownerId = null) {
    return this._loop.clear(this, ownerId);
  }
  get outputInfo() {
    return this._handoffController.getOutputInfo(this._signalChain);
  }
  _syncAndroidNativeQueue() {
    this._queueController.syncAndroidNativeQueue(this, {
      activeBackend: this.activeBackend,
    });
  }
  reconcileAndroidNativeSession() {
    if (this.sessionPhase !== 'active' || this.loading) return null;
    return this._slot?.reconcile?.() ?? null;
  }
  _handleDeviceLost() {
    this._handoff.recordControlIntent('deviceLost');
    this._lastError = Object.freeze({
      code: 'DEVICE_LOST',
      entryId: this._entry?.entryId || null,
    });
    this._playWhenReady = false;
    this._pauseNow();
    store.dispatch('showToast', '音频输出设备已断开，已自动暂停播放');
  }
  async switchAudioBackend(targetBackend) {
    const checkpoint = {
      trackId: this.currentTrackID,
      entryId: this.currentEntryId,
      playId: this.playId,
      lastScrobbled: this._telemetry.lastScrobbledKey || null,
      positionMs: Math.round(this.seek() * 1000),
      playWhenReady: this.playWhenReady,
      muted: this.volume === 0,
      volume: this._effectiveVolume,
    };
    return this._handoffController.switchAudioBackend(targetBackend, {
      player: this,
      sources: this._sourcePipeline.sources,
      loading: this.loading,
      checkpoint,
      beforeSwitch: () => {
        this.clearPreloadedTrack();
        this._finishFade();
      },
      onAfterSwitch: () => this._session?.sync(),
      onRetained: () => {
        if (this.playWhenReady && !this.playing && this._slot) this._start();
      },
      onCommitted: () => {
        this.session.reset({ clearPersisted: false, preserveResults: true });
        this._slot?.setSessionContext?.({
          sessionId: this.session.sessionId,
          playId: this.playId,
        });
        this._syncAndroidNativeQueue();
      },
      onFailed: (result, savedCheckpoint) => {
        this._playWhenReady = false;
        if (this._slot?.state() === 'loaded') this._pauseNow();
        else {
          this._progress =
            (result.positionMs ?? savedCheckpoint.positionMs) / 1000;
          this._setPlaying(false);
          this._dispose(this._currentPlayContext);
          this._currentPlayContext = this._slot = null;
          this._signalChain = null;
        }
      },
    });
  }

  updateLoudnessNormalization(mode) {
    const normGainDb = this._computeNormGainDb(this._currentTrack);
    this._effects.updateLoudnessNormalization(mode, {
      activeBackend: this.activeBackend,
      slot: this._slot,
      currentTrack: this._currentTrack,
      playing: this.playing,
      loading: this.loading,
      normGainDb,
      clearPreload: () => this.clearPreloadedTrack(),
      reload: stage => this._reload(stage),
    });
  }
  updateEqualizer(enabled, gains) {
    this._effects.updateEqualizer(enabled, gains, {
      activeBackend: this.activeBackend,
      slot: this._slot,
      currentTrack: this._currentTrack,
      playing: this.playing,
      loading: this.loading,
      normGainDb: this._computeNormGainDb(this._currentTrack),
      clearPreload: () => this.clearPreloadedTrack(),
      reload: stage => this._reload(stage),
    });
  }
  _buildScrobblePayload(track, { action, time = 0, completed = false }) {
    return this._telemetry._buildScrobblePayload(track, {
      action,
      time,
      completed,
      isPersonalFM: this.isPersonalFM,
      playlistSource: this.playlistSource,
      audioSourceMeta: this._audioSourceMeta,
      currentPlayContext: this._currentPlayContext,
    });
  }
  _reportStartPlay(track) {
    this._telemetry.reportStartPlay(track, {
      playId: this.playId,
      currentTrack: this.currentTrack,
      isPersonalFM: this.isPersonalFM,
      playlistSource: this.playlistSource,
      audioSourceMeta: this._audioSourceMeta,
      currentPlayContext: this._currentPlayContext,
    });
  }
  flushScrobbleBeforeUnload() {
    this._scrobble(false, true);
  }
  _scrobble(completed = false, exiting = false) {
    this._telemetry.scrobbleTrack(this._currentTrack, {
      playId: this.playId,
      completed,
      exiting,
      isPersonalFM: this.isPersonalFM,
      playlistSource: this.playlistSource,
      audioSourceMeta: this._audioSourceMeta,
      currentPlayContext: this._currentPlayContext,
    });
  }
  _playDiscordPresence(track, seekTime = 0) {
    return this._telemetry.playDiscordPresence(track, seekTime);
  }
  _pauseDiscordPresence(track) {
    return this._telemetry.pauseDiscordPresence(track);
  }

  // 预加载、自动衔接和手动下一首共享同一候选。交接时才移动游标。
  _planNext(from = null, allowPolicyAtEnd = false) {
    return this._queueController.planNext({
      from,
      allowPolicyAtEnd,
      isPersonalFM: this.isPersonalFM,
      personalFMNextTrack: this.personalFMNextTrack,
      currentTrackID: this.currentTrackID,
      preloadPlan: this._preload?.plan,
    });
  }
  _prepareTransition() {
    this._transition.prepare({
      player: this,
      sessionPhase: this.sessionPhase,
      sleepTimerMode: this.sleepTimer.mode,
      loopTarget: this._loop.target,
      rangeLoop: this.rangeLoop,
      isPersonalFM: this.isPersonalFM,
      repeatMode: this.repeatMode,
      activeBackend: this.activeBackend,
      duration: this.duration,
      progress: this.progress,
      playWhenReady: () => this.playWhenReady,
      waiting: () => this._waiting,
      seek: () => this.seek(),
      isUsable: job => this._usable(job),
      planNext: () => this._planNext(),
      createJob: plan => this._job(plan),
      resolveJob: job => this._resolve(job),
      disposeJob: job => this._dispose(job),
      selectPlan: plan => this._select(plan),
    });
  }
  _usable(job) {
    return this._sourcePipeline.isJobUsable(job, {
      queueRevision: this.queueRevision,
      webAudioNeeded: this._isWebAudioNeeded(),
    });
  }
  clearPreloadedTrack() {
    this._transition.clearPreload(job => this._dispose(job));
  }
  _dispose(job) {
    this._slotManager.disposeJob(job, {
      onBeforeDispose: current => this._transition.cancelNativeFor(current),
    });
  }
  _finishFade() {
    this._slotManager.finishFade(job => this._dispose(job));
  }
  _takeCollectionOutput() {
    return this._slotManager.takeCollectionOutput();
  }
  _clearPending() {
    this._takeCollectionOutput()?.cancel();
    this._slotManager.clearWatchdog();
    this._pendingSlot = null;
    this._pendingPlan = null;
    this._loading = false;
    this._loadingStage = '';
    this._pendingTrackId = null;
  }
  _cancelPending() {
    void this._transition.cancelNative();
    this._switchSeq++;
    this._clearGaplessTimer();
    this._dispose(this._pendingPlan);
    this._clearPending();
  }

  _job(plan) {
    return this._sourcePipeline.createJob(plan, {
      queueRevision: this.queueRevision,
      webAudioNeeded: this._isWebAudioNeeded(),
    });
  }
  _select(plan, outputLease) {
    this._cancelPending();
    this._prepareSelection(plan, outputLease);
  }
  _prepareSelection(plan, outputLease) {
    if (!plan.resume && !plan.automatic) this.clearRangeLoop();
    if (!plan.automatic && !plan.resume && !plan.keepIntent) {
      this._playWhenReady = true;
      this._consecutiveFailures = 0;
    }
    this._loading = true;
    this._pendingTrackId = plan.entry?.trackId ?? null;
    this._lastError = null;
    const ready = this._transition.takeMatchingPreload(plan, job =>
      this._usable(job)
    );
    if (ready) {
      outputLease?.cancel();
      ready.plan = plan;
      this._pendingPlan = ready;
      this._watchDeadline(ready);
      if (ready.slot) this._awaitReady(ready);
      else if (ready.source) {
        ready.source.cacheController?.abort();
        ready.source.cacheSpec = null;
        this._buffer(ready, ready.source);
      } else this._loadingStage = '正在加载歌曲…';
      return;
    }
    this.clearPreloadedTrack();
    const job = this._job(plan);
    job.outputLease = outputLease;
    this._pendingPlan = job;
    this._loadingStage = plan.stage || '正在加载歌曲信息…';
    this._resolve(job);
  }
  // 同一轮加载共享总时限，切换备用来源不能重置计时。
  _watchDeadline(job) {
    this._slotManager.watchDeadline(job, () =>
      this._fail(job, 'NETWORK_TIMEOUT')
    );
  }
  _preopenOutput() {
    return this._slotManager.preopenOutput({
      playWhenReady: this.playWhenReady,
      isSwitching: this._handoffController.isSwitching,
      activeBackend: this.activeBackend,
    });
  }
  async _resolve(job) {
    // 用户已发起播放时，设备协商可以覆盖选曲策略的异步等待。预载任务不占设备。
    if (job === this._pendingPlan) job.outputLease ??= this._preopenOutput();
    // 策略等待属于加载任务。手选、预加载提升和异步回退共享同一世代及播放意图。
    if (job.plan.policy) {
      const entry = await this._queueController.resolveNextPolicy(job, {
        currentEntryId: this.currentEntryId,
        reason: job === this._preload || job.plan.automatic ? 'auto' : 'manual',
      });
      if (job.cancelled) return;
      if (job.revision !== this.queueRevision) {
        if (job === this._preload) this.clearPreloadedTrack();
        else this._invalidatePolicyPlan();
        return;
      }
      if (!entry && !job.entry) {
        this._dispose(job);
        this._clearPending();
        this._endQueue();
        return;
      }
      if (entry && entry !== job.entry) {
        job.fallbackEntry = job.entry;
        job.entry = entry;
        job.plan.entry = entry;
      }
      if (job === this._pendingPlan) {
        this._pendingTrackId = job.entry.trackId;
        this._session?.sync();
      }
    }
    this._watchDeadline(job);
    job.track ??= await this._sourcePipeline
      .loadTrackDetail(
        job.entry.trackId,
        job.plan.resume ? this._currentTrack : null
      )
      .catch(error =>
        this._fail(
          job,
          this._sourcePipeline.errorCode(error) || 'TRACK_UNAVAILABLE'
        )
      );
    if (job.cancelled) return;
    if (!job.track) {
      this._fail(job, 'TRACK_UNAVAILABLE');
      return;
    }
    this._sourcePipeline.warmTrackCover(job.track);
    const resolution = await this._sourcePipeline
      .resolveForJob(job, {
        isPreload: () => this._preload === job,
        onStage: stage => {
          if (job === this._pendingPlan) this._loadingStage = stage;
        },
        onClearDeadline: () => this._slotManager.clearDeadline(job),
      })
      .catch(error =>
        this._fail(
          job,
          this._sourcePipeline.errorCode(error) || 'SOURCE_UNAVAILABLE'
        )
      );
    if (
      job.cancelled ||
      resolution?.status === 'cancelled' ||
      resolution?.status === 'promoted'
    )
      return;
    if (!resolution?.source) {
      this._fail(job, 'SOURCE_UNAVAILABLE');
      return;
    }
    this._buffer(job, resolution.source);
  }
  _buffer(job, source) {
    job.source = source;
    if (job === this._preload) this._slotManager.clearDeadline(job);
    job.webAudio = this._isWebAudioNeeded();
    const slot = this._slotManager.createSlotForJob(this, job, {
      activeBackend: this.activeBackend,
      resumePosition: job.plan.resume ? this.seek() : 0,
    });
    slot.onError = code => {
      if (job.slot === slot) this._recover(job, code);
    };
    if (job === this._pendingPlan) this._awaitReady(job);
    else if (job === this._preload && this._transition.nativeSupported) {
      slot.onReady = () => this._transition.scheduleNative(job);
      if (slot.state() === 'loaded') this._transition.scheduleNative(job);
    }
  }
  _awaitReady(job) {
    const slot = job.slot;
    this._pendingSlot = slot;
    this._loadingStage = '正在缓冲音频…';
    this._slotManager.startWatchdog(job, () => this._recover(job, 'timeout'));
    slot.onReady = () => this._ready(job, slot);
    if (slot.state() === 'loaded') this._ready(job, slot);
  }
  _ready(job, slot) {
    if (job !== this._pendingPlan || slot !== job.slot) return;
    this._slotManager.clearWatchdog();
    slot.onReady = null;
    if (!this.playWhenReady || job.plan.resume) {
      this._commit(job);
      return;
    }
    // 静音确认启动后才交接游标、插播和旧曲。启动失败可继续播放原曲。
    slot.onInterrupted = () => {
      if (this._pendingSlot === slot) this._fail(job, 'START_INTERRUPTED');
    };
    slot.play(() => {
      if (this._pendingSlot === slot) this._commit(job);
    });
  }
  async _recover(job, code) {
    if (job.cancelled || !job.slot) return;
    if (job === this._preload) return this._fail(job, code);
    if (job === this._currentPlayContext) {
      this._handoff.cancel('SUPERSEDED');
      this._progress = this._ended ? 0 : this.seek();
      this._setPlaying(false);
      this._currentPlayContext = null;
      this._slot = null;
      this._signalChain = null;
      if (this.loading) {
        this._dispose(job);
        return;
      }
      job.plan = {
        entry: job.entry,
        resume: true,
        interrupted: true,
        fm: this.isPersonalFM,
      };
      this._pendingPlan = job;
      this._pendingTrackId = job.track.id;
      this._loading = true;
      this._watchDeadline(job);
    }
    this._slotManager.clearWatchdog();
    this._pendingSlot = null;
    this._slotManager.unloadSlot(job.slot);
    job.slot = null;
    this._sourcePipeline.release(job.source);
    job.source.blobUrl = null;
    const recovery = await this._sourcePipeline
      .recoverForJob(job, code, {
        onStage: stage => {
          this._loadingStage = stage;
        },
      })
      .catch(error =>
        this._fail(
          job,
          this._sourcePipeline.errorCode(error) || 'SOURCE_UNAVAILABLE'
        )
      );
    if (job.cancelled || recovery?.status === 'cancelled') return;
    if (recovery?.source) return this._buffer(job, recovery.source);
    this._fail(job, recovery?.code || 'SOURCE_UNAVAILABLE');
  }
  _fail(job, code) {
    if (job.cancelled) return;
    const plan = job.plan;
    // 建议项失败时回到决策前的内置后继，避免从建议项之后跳过尚未播放的条目。
    if (
      plan.policy &&
      job.fallbackEntry &&
      job.revision === this.queueRevision &&
      code !== 'AUTH_REQUIRED' &&
      code !== 'STALE_SESSION'
    ) {
      const fallback = { entry: job.fallbackEntry };
      if (job === this._preload) {
        this._dispose(job);
        this._preload = this._job(fallback);
        this._resolve(this._preload);
      } else {
        this._select({
          ...fallback,
          automatic: plan.automatic,
          keepIntent: true,
        });
      }
      return;
    }
    if (job === this._preload) {
      this._dispose(job);
      job.failed = true;
      return;
    }
    this._cancelPending();
    this._lastError = Object.freeze({ code, entryId: job.entry.entryId });
    const reason = describeSourceFailure(code);
    store.dispatch('showToast', `无法播放 ${job.track?.name || ''}，${reason}`);
    if (this._slot && !this._ended) {
      this._playWhenReady = this.playWhenReady && this._slot.playing();
      // 本轮衔接失败只在自然结束时重新解析，避免淡化窗口逐秒重试。
      if (plan.automatic) {
        job.failed = true;
        this._preload = job;
      }
      return;
    }
    if (
      (plan.automatic || plan.replace || plan.interrupted || plan.removed) &&
      code !== 'AUTH_REQUIRED' &&
      code !== 'STALE_SESSION' &&
      !plan.fm &&
      this.playWhenReady &&
      ++this._consecutiveFailures < MAX_CONSECUTIVE_FAILURES
    ) {
      const next = this._queueController.plan(1, job.entry);
      if (next && next.entry !== job.entry) {
        this._select({
          ...next,
          automatic: true,
          source: plan.source,
          replace: plan.replace,
        });
        return;
      }
    }
    this._playWhenReady = false;
  }

  _commit(job) {
    if (job !== this._pendingPlan) return;
    const { plan, slot, track, entry, source } = job;
    const previous = this._currentPlayContext;
    const resumePosition = plan.resume ? this.seek() : 0;
    const fadeMs = this._playing && this.playWhenReady ? plan.fadeMs || 0 : 0;
    this._slotManager.clearDeadline(job);
    this._finishFade();
    this._clearPending();
    this._playing = false;
    this._waiting = false;
    this._seeking = false;
    this._seekGraceUntil = 0;
    this._updateClock();
    if (!plan.resume) {
      this._scrobble(fadeMs < 0);
      this._playSequence++;
      this._telemetry.resetPlayedSeconds();
      if (!plan.fm)
        this._queueController.commit(
          plan,
          plan.replace || this.isPersonalFM || plan.removed ? null : this._entry
        );
      this._loop.reset();
      if (plan.source) this._playlistSource = plan.source;
      this._sourcePipeline.clearForCommit();
    }
    this._slotManager.handoffOutgoing(previous, fadeMs, {
      nativeTransition: Boolean(plan.nativeTransition),
      onDispose: job => this._dispose(job),
    });
    this._entry = entry;
    this._enabled = true;
    this._ended = false;
    this._currentTrack = track;
    this._audioSourceMeta = source.audioSourceMeta;
    this._slot = slot;
    this._currentPlayContext = job;
    this._progress = plan.nativeTransition ? slot.seek() : resumePosition;
    this._isPersonalFM = Boolean(plan.fm);
    if (plan.fm) {
      this._fm.onCommitFMTrack(track, plan.trashId);
    }
    this._bindSlot(job, resumePosition);
    if (slot.backendKind === 'android-media3') this._syncAndroidNativeQueue();
    const node = slot.node;
    if (slot.playing()) {
      if (node) audioEngine.resume(node);
      this._started(plan.nativeTransition ? -1 : fadeMs);
    } else if (this.playWhenReady) this._start();
    else {
      slot.volume(this._effectiveVolume);
      if (node) audioEngine.suspend();
      this._telemetry.setTitle(null);
    }
  }
  _bindSlot(job, resumePosition = 0) {
    this._slotManager.bindSlot(this, job, {
      resumePosition,
      isWebAudioNeeded: () => this._isWebAudioNeeded(),
      computeNormGainDb: track => this._computeNormGainDb(track),
      onError: (_currentJob, code) => this._recover(job, code),
      onEnd: () => this._onEnd(job),
      onInterrupted: () => this._pause(true),
      onDeviceLost: () => this._handleDeviceLost(),
      onWaiting: () => {
        this._progress = this.seek();
        this._waiting = true;
        this._clearGaplessTimer();
        this._updateClock();
      },
      onPlaying: () => {
        this._waiting = false;
        this._updateClock();
      },
      onSeeked: () => {
        this._seeking = false;
        this._progress = this.seek();
        this._updateClock();
      },
      bindLoop: () => this._loop.bind(this),
      applyOutputDevice: () => this.setOutputDevice(),
    });
  }
  _onEnd(job) {
    if (this._currentPlayContext !== job || this._ended) return;
    if (this._transition.handleNativeEnd(job)) return;
    this._handoff.cancel('SUPERSEDED');
    const slot = job.slot;
    this._progress = slot.seek();
    this._setPlaying(false);
    this._ended = true;
    const expected = (job.track.dt || 0) / 1000;
    if (
      !this.loading &&
      !job.track._local &&
      ((slot.duration() > 0 && slot.duration() < 45 && expected > 90) ||
        (this.progress > 0 && this.progress < 20 && expected > 60))
    ) {
      this._progress = 0;
      this._recover(job, 2);
      return;
    }
    this._scrobble(true);
    if (this._sleep.handleTrackEnded(this._sleepContext())) return;
    // Media3 已独占后继选择，只有服务确认无后继时才会发出 ended。
    if (slot.backendKind === 'android-media3' && !this.isPersonalFM) {
      this._playWhenReady = false;
      return;
    }
    if (this.loading || !this.playWhenReady) return;
    if (
      this.rangeLoop &&
      this.rangeLoop.entryId === this.currentEntryId &&
      this.rangeLoop.playId === this.playId
    ) {
      this._ended = false;
      this._seekTo(this.rangeLoop.startMs / 1000);
      this._start();
      return;
    }
    if (!this.isPersonalFM && this.repeatMode === 'one') {
      this._replay();
      return;
    }
    this._advance(true);
  }
  _replay() {
    this._playSequence++;
    this._slot?.setSessionContext?.({ playId: this.playId });
    this._syncAndroidNativeQueue();
    this._telemetry.resetPlayedSeconds();
    this._ended = false;
    this._progress = 0;
    if (this._refreshExpired(0)) return;
    this._slot.seek(0);
    this._start();
  }

  _setPlaying(value) {
    this._playing = value;
    if (!value) {
      this._waiting = false;
      this._clearGaplessTimer();
      this._loop.stopTimer();
      audioEngine.suspend();
    } else if (this.rangeLoop) this._loop.syncTimer(this);
    this._updateClock();
  }
  _pauseNow() {
    void this._transition.cancelNative();
    this._handoff.recordControlIntent('pause');
    this._finishFade();
    const slot = this._slot;
    if (slot) {
      this._progress = this.seek();
      slot.pause();
      slot.volume(this._effectiveVolume);
    }
    this._setPlaying(false);
    this._telemetry.setTitle(null);
    this._pauseDiscordPresence(this.currentTrack);
  }
  _start() {
    const slot = this._slot;
    if (slot.playing()) {
      if (this.playing)
        slot.fade(
          slot.volume(),
          this._effectiveVolume,
          PLAY_PAUSE_FADE_DURATION
        );
      return;
    }
    slot.volume(0);
    if (slot.node) audioEngine.resume(slot.node);
    slot.play(() => this._started(0));
  }
  _started(fadeMs) {
    this._consecutiveFailures = 0;
    if (fadeMs < 0) this._slot.volume(this._effectiveVolume);
    else
      this._slot.fade(
        0,
        this._effectiveVolume,
        fadeMs || PLAY_PAUSE_FADE_DURATION
      );
    this._setPlaying(true);
    this._reportStartPlay(this._currentTrack);
    this._telemetry.setTitle(this._currentTrack);
    this._playDiscordPresence(this._currentTrack, this.seek());
    if (this._transition.nativeSupported) this._prepareTransition();
  }
  _setIntent(value) {
    if (this._handoff.recordControlIntent(value ? 'play' : 'pause')) {
      this._playWhenReady = value;
      if (!value && this._slot) this._pauseNow();
      return;
    }
    if (value === this.playWhenReady) return;
    if (value && !this._entry && !this.loading) {
      const entry = this._queueController.pickFirstPlayableEntry();
      if (entry) this._select({ entry });
      return;
    }
    this._playWhenReady = value;
    if (value) {
      if (this.loading && !this._playing) return;
      if (!this._slot) this._reload('正在重新加载…');
      else if (this._ended) this._replay();
      else if (!this._refreshExpired()) this._start();
      return;
    }
    this._pause(false);
  }
  _pause(immediate) {
    void this._transition.cancelNative();
    this._takeCollectionOutput()?.cancel();
    if (this._pendingPlan?.outputLease) {
      this._pendingPlan.outputLease.cancel();
      this._pendingPlan.outputLease = null;
    }
    this._playWhenReady = false;
    this._clearGaplessTimer();
    if (this._pendingPlan?.plan.automatic && !this._ended)
      this._cancelPending();
    else if (this._pendingSlot?.state() === 'loaded') {
      const job = this._pendingPlan;
      const slot = this._pendingSlot;
      if (slot.pauseConfirmed) {
        slot.pauseConfirmed().then(
          confirmed => {
            if (confirmed) this._ready(job, slot);
          },
          code => {
            if (this._pendingSlot === slot) this._recover(job, code);
          }
        );
      } else {
        slot.pause();
        this._commit(job);
      }
      return;
    }
    this._finishFade();
    if (immediate || !this.playing || this._waiting) {
      this._pauseNow();
      return;
    }
    this._slot.fade(this._slot.volume(), 0, PLAY_PAUSE_FADE_DURATION, () =>
      this._pauseNow()
    );
  }
  _stop() {
    this._handoff.recordControlIntent('stop');
    this._cancelPending();
    this.clearPreloadedTrack();
    this._finishFade();
    this._playWhenReady = false;
    this._seeking = false;
    this._setPlaying(false);
    this._scrobble();
    this._dispose(this._currentPlayContext);
    this._currentPlayContext = null;
    this._slot = null;
    this._signalChain = null;
    this._entry = null;
    this._currentTrack = { id: 0 };
    this._sourcePipeline.clearForStop();
    this._ended = false;
    this._lastError = null;
    this._progress = 0;
    this._enabled = false;
    this._fm.clearForStop();
    this.clearSleepTimer();
    this._loop.reset();
    this._pauseDiscordPresence(null);
    this._telemetry.setTitle(null);
  }
  seek(time = null) {
    if (time !== null) {
      this.session.send('seekTo', { positionMs: Math.round(time * 1000) });
      return this.progress;
    }
    if (!this._slot || this._slot.node?.seeking) return this.progress;
    const position = this._slot.seek();
    if (
      Date.now() < this._seekGraceUntil &&
      Math.abs(position - this.progress) > 3
    )
      return this.progress;
    return position;
  }
  _seekTo(seconds) {
    void this._transition.cancelNative();
    this._clearGaplessTimer();
    if (this._pendingPlan?.plan.automatic) this._cancelPending();
    this._seekSeq++;
    this._progress = this.duration ? Math.min(seconds, this.duration) : seconds;
    const restart = this._ended && this.progress < this.duration;
    if (restart) {
      this._ended = false;
      if (this.playWhenReady && !this.loading) {
        this._playSequence++;
        this._slot?.setSessionContext?.({ playId: this.playId });
        this._syncAndroidNativeQueue();
        this._telemetry.resetPlayedSeconds();
      }
    }
    if (this._refreshExpired(this.progress)) {
      this._persistence.saveCurrentProgress(this.progress);
      return;
    }
    this._seekGraceUntil = Date.now() + 1200;
    this._slot?.seek(this.progress);
    this._seeking = Boolean(this._slot?.node?.seeking);
    if (restart && this.playWhenReady && !this.loading) this._start();
    this._updateClock();
    if (this.playing)
      this._playDiscordPresence(this.currentTrack, this.progress);
    else this._persistence.saveCurrentProgress(this.progress);
  }
  _setMuted(muted) {
    if (!this._effects.setMuted(muted)) return;
    this._applyVolume();
  }
  setOutputDevice() {
    this._slotManager.setOutputDevice({
      activeBackend: this.activeBackend,
      onBeforeChange: () => void this._transition.cancelNative(),
    });
  }
  _refreshExpired(position) {
    if (
      this.loading ||
      !this._sourcePipeline.isExpired(this._currentPlayContext?.source)
    )
      return false;
    // 释放过期槽后，重连期间的连续定位只更新待恢复位置。
    this._progress = position ?? this.seek();
    this._setPlaying(false);
    this._dispose(this._currentPlayContext);
    this._currentPlayContext = null;
    this._slot = null;
    this._signalChain = null;
    this._reload('正在刷新音源…');
    return true;
  }
  _reload(stage) {
    if (!this._entry || this._handoff.isSwitching) return;
    this._select({
      entry: this._entry,
      track: this.currentTrack,
      fm: this.isPersonalFM,
      resume: true,
      stage,
    });
  }
  switchQuality(overrideQuality = null) {
    if (this._handoff.isSwitching) return;
    this.clearPreloadedTrack();
    if (
      !this._entry ||
      !this._sourcePipeline.setQualityOverride(
        this.currentTrack,
        overrideQuality
      )
    )
      return;
    this._reload('正在切换音质…');
  }

  _advance(automatic = false) {
    if (this.isPersonalFM) {
      this._selectFM(true, automatic);
      return;
    }
    const from = this._pendingPlan?.plan.automatic
      ? null
      : this._pendingPlan?.entry;
    const plan = this._planNext(from, !this.loading);
    if (plan) {
      this._select({ ...plan, automatic });
      return;
    }
    if (!automatic && this.loading) return;
    this._endQueue();
  }
  _endQueue() {
    this._playWhenReady = false;
    this._pauseNow();
    this._ended = Boolean(this._entry);
  }
  _invalidatePolicyPlan() {
    const pending = this._pendingPlan;
    if (!pending?.plan.policy) return;
    this._dispose(pending);
    this._clearPending();
    const { automatic, from } = pending.plan;
    if (automatic && !this._ended) return;
    const plan = this._queueController.plan(
      1,
      pending.revision === this.queueRevision ? from : null
    );
    if (plan) this._prepareSelection({ ...plan, automatic, keepIntent: true });
    else this._endQueue();
  }
  _previous() {
    if (this.isPersonalFM) return;
    const plan = this._queueController.plan(-1);
    if (plan) this._select(plan);
  }
  _queueChanged() {
    this.clearPreloadedTrack();
    this._syncAndroidNativeQueue();
    if (this._pendingPlan?.plan.policy) this._invalidatePolicyPlan();
    else if (this._pendingPlan?.plan.automatic) {
      this._cancelPending();
      if (this._ended && this.playWhenReady) this._advance(true);
    }
  }
  _replaceQueue({ trackIds, firstTrackId, firstIndex, source, keepIntent }) {
    const entry = this._queueController.replace(
      trackIds,
      firstTrackId,
      firstIndex
    );
    if (!entry) {
      this._queueController.clearUpNext();
      this._stop();
      return;
    }
    // 仅列表请求的延续可以接管预开，租约不进入队列协议。
    const lease = keepIntent ? this._takeCollectionOutput() : null;
    this._select(
      { entry, source, replace: true, keepIntent },
      lease?.needsRenewal() ? null : lease
    );
  }
  async _loadCollection(type, id, firstTrackId, fetchRows) {
    return this._fm.loadCollection(type, id, firstTrackId, fetchRows, {
      isSwitching: () => this._handoffController.isSwitching,
      cancelPending: () => this._cancelPending(),
      clearPreload: () => this.clearPreloadedTrack(),
      getGeneration: () => this._switchSeq,
      beginCollectionLoad: (trackId, stage) => {
        this._playWhenReady = true;
        this._loading = true;
        this._pendingTrackId = trackId;
        this._loadingStage = stage;
        this._slotManager.setCollectionOutput(this._preopenOutput());
      },
      clearPending: () => this._clearPending(),
      restoreIntent: () => {
        this._playWhenReady = this.playing;
      },
      sendReplaceQueue: payload => this.session.send('replaceQueue', payload),
    });
  }
  playAlbumByID(id, first = 'first') {
    return this._loadCollection(
      'album',
      id,
      first,
      this._fm.fetchAlbumTracks(id)
    );
  }
  playArtistByID(id, first = 'first') {
    return this._loadCollection(
      'artist',
      id,
      first,
      this._fm.fetchArtistTracks(id)
    );
  }
  playPlaylistByID(id, first = 'first', noCache = false) {
    return this._loadCollection(
      'playlist',
      id,
      first,
      this._fm.fetchPlaylistTracks(id, noCache)
    );
  }
  playIntelligenceListById(id, first = 'first', noCache = false) {
    return this._loadCollection(
      'playlist',
      id,
      first,
      this._fm.fetchIntelligenceTracks(id, noCache)
    );
  }

  _enqueue({ trackId, playNow }) {
    const entry = this._queueController.enqueue(trackId, playNow);
    if (playNow) this._select({ entry });
    else this._queueChanged();
  }
  _removeEntry(list, index) {
    const { entry, isCurrent, successor, cancelPending } =
      this._queueController.remove(list, index, {
        currentEntry: this._entry,
        pendingPlan: this._pendingPlan,
      });
    if (cancelPending) {
      this._cancelPending();
      this._playWhenReady = this.playing;
    }
    if (isCurrent) {
      if (successor && successor.entry !== entry)
        this._select({ ...successor, removed: true, keepIntent: true });
      else this._stop();
    } else this._queueChanged();
  }
  _clearUpNext() {
    if (
      this._pendingPlan &&
      !this._pendingPlan.plan.automatic &&
      this.upNext.includes(this._pendingPlan.entry)
    ) {
      this._cancelPending();
      this._playWhenReady = this.playing;
    }
    this._queueController.clearUpNext();
    this._queueChanged();
  }
  _fetchFM() {
    return this._fm.fetchFM();
  }
  async _selectFM(next, automatic = false, trashId = null) {
    return this._fm.selectFM(
      { next, automatic, trashId },
      {
        cancelPending: () => this._cancelPending(),
        clearLastError: () => {
          this._lastError = null;
        },
        setPlayWhenReady: value => {
          this._playWhenReady = value;
        },
        getGeneration: () => this._switchSeq,
        beginLoading: stage => {
          this._loading = true;
          this._loadingStage = stage;
        },
        preopenOutput: () => {
          this._slotManager.setCollectionOutput(this._preopenOutput());
        },
        takeCollectionOutput: () => this._takeCollectionOutput(),
        clearPending: () => this._clearPending(),
        onUnavailable: () => {
          this._playWhenReady = this.playWhenReady && this.playing;
          this._lastError = Object.freeze({ code: 'FM_UNAVAILABLE' });
        },
        resolveEntry: track =>
          this._preload?.plan.fm && this._preload.entry.trackId === track.id
            ? this._preload.entry
            : this._queueController.createEntry(track.id),
        prepareSelection: (plan, lease) => this._prepareSelection(plan, lease),
      }
    );
  }

  get loadGeneration() {
    return this._switchSeq;
  }
  get audioSourceDescription() {
    return this._sourcePipeline.getAudioSourceDescription(
      this._currentPlayContext
    );
  }
  execute(type, payload) {
    switch (type) {
      case 'setPlaying':
        if (typeof payload.playing !== 'boolean') return 'INVALID_ARGUMENT';
        if (
          payload.playing &&
          !this._entry &&
          !this.loading &&
          !this.entries.length &&
          !this.upNext.length
        )
          return 'EMPTY_QUEUE';
        return this._setIntent(payload.playing);
      case 'stop':
        return this._stop();
      case 'next':
        return this._advance();
      case 'previous':
        return this._previous();
      case 'seekTo':
        if (!Number.isSafeInteger(payload.positionMs) || payload.positionMs < 0)
          return 'INVALID_ARGUMENT';
        return this._seekTo(payload.positionMs / 1000);
      case 'setRangeLoop': {
        const res = this.setRangeLoop(payload);
        return res.ok ? res.completion : res.error;
      }
      case 'clearRangeLoop': {
        const res = this.clearRangeLoop(payload?.ownerId || null);
        return res.ok ? res.completion : res.error;
      }
      case 'setVolume':
        if (!Number.isFinite(payload.volume)) return 'INVALID_ARGUMENT';
        return this._setVolume(Math.min(1, Math.max(0, payload.volume)));
      case 'setMuted':
        if (typeof payload.muted !== 'boolean') return 'INVALID_ARGUMENT';
        return this._setMuted(payload.muted);
      case 'setQueueMode': {
        const repeatMode =
          payload.repeatMode === undefined
            ? this.repeatMode
            : repeatModeFromLegacy(payload.repeatMode);
        if (
          !repeatMode ||
          (payload.shuffle !== undefined &&
            typeof payload.shuffle !== 'boolean') ||
          (payload.reversed !== undefined &&
            typeof payload.reversed !== 'boolean')
        )
          return 'INVALID_ARGUMENT';
        return this._setQueueMode({ ...payload, repeatMode });
      }
      case 'replaceQueue':
        if (
          !Array.isArray(payload.trackIds) ||
          !payload.trackIds.every(validTrackId) ||
          (payload.firstIndex != null &&
            (!Number.isInteger(payload.firstIndex) ||
              payload.firstIndex < 0 ||
              payload.firstIndex >= payload.trackIds.length ||
              (payload.firstTrackId != null &&
                payload.firstTrackId !== 'first' &&
                payload.trackIds[payload.firstIndex] !== payload.firstTrackId)))
        )
          return 'INVALID_ARGUMENT';
        return this._replaceQueue(payload);
      case 'enqueue':
        if (!validTrackId(payload.trackId)) return 'INVALID_ARGUMENT';
        return this._enqueue(payload);
      case 'clearUpNext':
        return this._clearUpNext();
      case 'playEntry':
      case 'removeEntry':
      case 'moveEntry': {
        const target = this._queueController.locate(payload.entryId);
        if (!target) return 'STALE_SNAPSHOT';
        const { list, index } = target;
        if (type === 'playEntry') return this._select({ entry: list[index] });
        if (type === 'removeEntry') return this._removeEntry(list, index);
        if (!Number.isSafeInteger(payload.toIndex) || !list[payload.toIndex])
          return 'INVALID_ARGUMENT';
        if (index !== payload.toIndex) {
          this._queueController.move(list, index, payload.toIndex);
          this._queueChanged();
        }
        return;
      }
      case 'playFM':
        this._selectFM(
          payload.next,
          false,
          payload.trash ? this.personalFMTrack.id : null
        );
        return;
      default:
        return 'UNSUPPORTED';
    }
  }
  resetAccount() {
    this._handoff.recordControlIntent('authRevoked');
    this._telemetry.resetAccount();
    this._stop();
    this._fm.resetAccount();
    this._queueController.reset();
    this._session?.reset();
  }
  get disposed() {
    return this._scope.disposed;
  }
  dispose() {
    if (this.disposed) return;
    try {
      this._stop();
    } finally {
      this._scope.dispose();
      this._fm.resetAccount();
      this._handoffController.releaseNativeIfActive();
    }
  }
}
