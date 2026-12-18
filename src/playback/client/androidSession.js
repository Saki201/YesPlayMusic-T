import { loadTrack, releaseSource } from '../html/sources';
import { parsePlaySeq } from '../identity';

// 当前会话只接受 Media3 已执行的结果。恢复时可能已经跳过多首歌和插播。
export function bindAndroidSession(player, job) {
  const { slot } = job;
  slot.acceptSession = payload =>
    player._slot === slot &&
    (!payload.sessionId || payload.sessionId === player.session.sessionId) &&
    !(payload.queueRevision < player.queueRevision);

  slot.onNativeTransition = payload => {
    const { entryId, queueRevision } = payload;
    const queue = player._queue;
    const changed = entryId !== player.currentEntryId;
    const sequence = parsePlaySeq(payload.playId);
    if (sequence !== null && sequence < player._playSequence) return false;
    const repeated =
      sequence !== null
        ? sequence > player._playSequence
        : payload.type === 'mediaTransition';
    if (!changed && !repeated && !(queueRevision > queue.revision)) return true;
    const target = queue.applyNativePosition(entryId, player._entry, payload);
    if (!target) return false;
    if (!changed && !repeated) return true;
    player._handoff.cancel('SUPERSEDED');
    player._playSequence = sequence ?? player._playSequence + 1;
    player._progress = 0;
    player._playedSeconds = 0;
    player._ended = false;
    player._lastError = null;
    player.clearRangeLoop();
    if (!changed) return true;
    releaseSource(job.source);
    player._entry = job.entry = target;
    player._currentTrack = job.track = { id: target.trackId };
    job.source = { sourceType: 'android' };
    job.attempted.clear();
    job.failedLevels.clear();
    player._audioSourceMeta = null;
    player._trackQualityOverride = null;
    const playId = player.playId;
    void loadTrack(target.trackId)
      .then(track => {
        if (
          track &&
          player._slot === slot &&
          job.entry === target &&
          player.playId === playId
        ) {
          player._currentTrack = job.track = track;
          player.session.sync();
        }
      })
      .catch(() => {});
    return true;
  };

  slot.onNativeState = payload => {
    if (payload.signalChain) player._signalChain = payload.signalChain;
    player._progress = slot.seek();
    if (player.sessionPhase === 'active' && !player.loading) {
      if (typeof payload.playWhenReady === 'boolean')
        player._playWhenReady = payload.playWhenReady;
      if (player.playing !== slot.playing()) player._setPlaying(slot.playing());
      if (payload.lastError)
        player._lastError = Object.freeze(payload.lastError);
    }
    player.session.sync();
  };
}
