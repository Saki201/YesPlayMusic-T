import { PlayerRuntime } from '@/playback/client/playerRuntime';
import { nextRepeatMode } from '@/playback/contract';

export { isLocalTrackId } from '@/playback/trackId';

// 命令和异步回调共用 Vue 包装的实例，避免属性赋值绕过响应式监听。
export default class Player extends PlayerRuntime {
  get playbackState() {
    return this.session.state.value;
  }

  setPlaying(playing) {
    return this.session.send('setPlaying', { playing });
  }
  play() {
    return this.setPlaying(true);
  }
  pause() {
    return this.setPlaying(false);
  }
  playOrPause() {
    return this.setPlaying(!this.playWhenReady);
  }
  stop() {
    return this.session.send('stop');
  }

  mute() {
    this.session.send('setMuted', { muted: this.volume !== 0 });
  }

  playNextTrack() {
    return this.session.send('next');
  }
  playPrevTrack() {
    return this.session.send('previous');
  }

  replacePlaylist(trackIds, id, type, firstTrackId = 'first', firstIndex) {
    return this.session.send('replaceQueue', {
      trackIds,
      source: { id, type },
      firstTrackId,
      firstIndex,
    });
  }

  addTrackToPlayNext(trackId, playNow = false) {
    return this.session.send('enqueue', { trackId, playNow });
  }
  playEntry(entryId) {
    return this.session.send('playEntry', { entryId });
  }
  playTrackOnListByID(id) {
    const entry = this.entries.find(e => e.trackId === id);
    if (entry) return this.playEntry(entry.entryId);
  }
  removeEntry(entryId) {
    return this.session.send('removeEntry', { entryId });
  }
  moveEntry(entryId, toIndex, expectedQueueRevision = this.queueRevision) {
    return this.session.send(
      'moveEntry',
      { entryId, toIndex },
      { expectedQueueRevision }
    );
  }

  clearPlayNextList() {
    return this.session.send('clearUpNext');
  }
  clearPlaylist() {
    return this.session.send('replaceQueue', { trackIds: [] });
  }
  switchRepeatMode() {
    this.repeatMode = nextRepeatMode(this.repeatMode);
  }
  switchShuffle() {
    this.shuffle = !this.shuffle;
  }
  switchReversed() {
    this.reversed = !this.reversed;
  }

  playPersonalFM() {
    if (this.isPersonalFM) return this.playOrPause();
    return this.session.send('playFM');
  }
  playNextFMTrack() {
    return this.session.send('playFM', { next: true });
  }
  moveToFMTrash() {
    return this.session.send('playFM', { next: true, trash: true });
  }
}
