import audioEngine from '@/utils/audioEngine';
import {
  androidReady,
  createPlaybackSlot,
  releaseNativeOutput,
  supportsNativeSource,
} from './backends';
import { loadTrack, releaseSource, sourceExpired } from '../html/sources';

// 起播期间可以反复切换播放意图，只有最后一个动作的实际回执能结束等待。
function waitForSlot(slot, intent, start) {
  return new Promise((resolve, reject) => {
    const previousError = slot.onError;
    const previousDeviceLost = slot.onDeviceLost;
    let done = false;
    let requested;
    let requestId = 0;
    function finish(error) {
      if (done) return;
      done = true;
      slot.onReady = slot.onInterrupted = null;
      slot.onError = previousError;
      slot.onDeviceLost = previousDeviceLost;
      intent.onChange = null;
      if (error)
        reject(error instanceof Error ? error : new Error(String(error)));
      else resolve();
    }

    function update() {
      if (intent.cancelled) return finish(intent.cancelReason);
      if (!start) return;
      const volume = intent.muted ? 0 : intent.volume;
      if (slot.volume() !== volume) slot.volume(volume);
      if (requested === intent.playWhenReady) return;
      requested = intent.playWhenReady;
      const currentRequest = ++requestId;
      if (requested)
        slot.play(() => {
          if (currentRequest === requestId && intent.playWhenReady) finish();
        });
      else if (slot.pauseConfirmed) {
        slot.pauseConfirmed().then(
          confirmed => {
            if (
              confirmed &&
              currentRequest === requestId &&
              !intent.playWhenReady
            )
              finish();
          },
          error => {
            if (currentRequest === requestId && !intent.playWhenReady)
              finish(error);
          }
        );
      } else {
        slot.pause();
        if (currentRequest === requestId && !intent.playWhenReady) finish();
      }
    }

    slot.onError = finish;
    slot.onDeviceLost = () => finish('DEVICE_LOST');
    slot.onInterrupted = () => finish('START_INTERRUPTED');
    intent.onChange = update;
    if (start) update();
    else if (slot.state() === 'loaded') finish();
    else slot.onReady = () => finish();
  });
}

export function slotAdapters(player, sources) {
  const job = player._currentPlayContext;
  const old = player._slot;
  const entry = player._entry;
  const generation = player.loadGeneration;
  const isCurrent = () =>
    player.loadGeneration === generation &&
    player._currentPlayContext === job &&
    player._entry === entry;

  function adapter(kind) {
    let candidate;
    let disposed = false;
    let failure = null;
    async function prepare({ positionMs, intent }) {
      if (!job) return;
      // Media3 后台切歌或原链接过期时，按当前条目重新解析。
      if (!job.source.sourceUrl || sourceExpired(job.source)) {
        const cancelled = () => disposed || intent.cancelled || !isCurrent();
        const track = await loadTrack(entry.trackId, player.currentTrack);
        if (cancelled()) throw new Error('CANCELLED');
        if (!track) throw new Error('TRACK_UNAVAILABLE');
        const source = await sources.resolve(track, {
          cancelled,
          attempted: new Set(),
          levelOverride: job.levelOverride,
        });
        if (cancelled()) {
          releaseSource(source);
          throw new Error('CANCELLED');
        }
        if (!source) throw new Error('SOURCE_UNAVAILABLE');
        releaseSource(job.source);
        job.source = source;
        job.track = track;
      }
      if (kind === 'native' && !supportsNativeSource(job))
        throw new Error('UNSUPPORTED');
      job.webAudio = player._isWebAudioNeeded();
      candidate = createPlaybackSlot(player, job, kind, positionMs / 1000, 0);
      candidate.onError = code => {
        failure = code instanceof Error ? code : new Error(String(code));
      };
      candidate.onDeviceLost = () => {
        failure = new Error('DEVICE_LOST');
      };
      await waitForSlot(candidate, intent, false);
      // 原生规则在旧槽确认后才能转交。等待超时时原槽仍有输出权。
      if (player._loop?.pending) await player._loop.pending;
    }

    async function release() {
      if (!isCurrent() || player._slot !== old) throw new Error('SUPERSEDED');
      const owner = player._handoff.ownerToken;
      const canRelease = () =>
        owner === player._handoff.ownerToken &&
        isCurrent() &&
        player._slot === old;
      let result = { silent: true, positionMs: 0 };
      if (old) {
        result = await old.release(canRelease);
        if (old.node) audioEngine.detachAudioElement(old.node);
        if (!canRelease()) throw new Error('SUPERSEDED');
        player._progress = result.positionMs / 1000;
        player._setPlaying(false);
        player._slot = job.slot = null;
      } else if (kind === 'native') await releaseNativeOutput();
      if (kind === 'html' && androidReady())
        window.__YPM_ANDROID__.stopService?.();
      return result;
    }

    async function takeover(token, { intent, positionMs }) {
      if (!candidate) return { positionMs, playing: false };
      const slot = candidate;
      function checkOwner() {
        if (token !== player._handoff.ownerToken || !isCurrent() || disposed)
          throw new Error('SUPERSEDED');
        if (failure) throw failure;
      }
      checkOwner();
      if (kind === 'html' && androidReady() && player.claimPlaybackWriter) {
        await player.claimPlaybackWriter();
        checkOwner();
      }
      if (slot.seekConfirmed) await slot.seekConfirmed(positionMs);
      else slot.seek(positionMs / 1000);
      checkOwner();
      if (slot.setGain) {
        await slot.setGain(intent.muted ? 0 : intent.volume);
        checkOwner();
      }
      const volume = intent.muted ? 0 : intent.volume;
      if (slot.volume() !== volume) slot.volume(volume);
      // 候选槽接收撤权请求，启动及提交前均等待清除回执。
      const loop = player._loop;
      const rule = slot.setRangeLoop && loop?.forSlot(slot);
      try {
        if (rule) {
          loop.candidate = slot;
          await slot.setRangeLoop(rule);
          checkOwner();
        }
        while (
          (rule && loop.pending) ||
          intent.playWhenReady !== slot.playing()
        ) {
          if (rule && loop.pending) await loop.pending;
          else await waitForSlot(slot, intent, true);
          checkOwner();
        }
      } finally {
        if (loop?.candidate === slot) loop.candidate = null;
      }
      player._slot = job.slot = slot;
      player._bindSlot(job);
      player._playWhenReady = intent.playWhenReady;
      player._setPlaying(slot.playing());
      if (slot.node && slot.playing()) audioEngine.resume(slot.node);
      return {
        positionMs: Math.round(slot.seek() * 1000),
        playing: slot.playing(),
      };
    }

    async function dispose() {
      disposed = true;
      if (!candidate) return;
      if (candidate.node) audioEngine.detachAudioElement(candidate.node);
      await candidate.dispose();
    }

    async function rebuild(state) {
      const token = player._handoff.ownerToken;
      await prepare(state);
      await takeover(token, state);
    }

    return { prepare, release, takeover, dispose, rebuild };
  }

  return { html: adapter('html'), native: adapter('native') };
}
