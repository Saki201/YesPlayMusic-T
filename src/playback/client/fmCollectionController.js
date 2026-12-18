import { shallowRef } from 'vue';
import { getAlbum } from '@/api/album';
import { getArtist } from '@/api/artist';
import { fmTrash, personalFM } from '@/api/others';
import { getPlaylistDetail, intelligencePlaylist } from '@/api/playlist';
import store from '@/store';
import { validTrackId } from '@/playback/contract';

/**
 * 私人 FM 与集合曲单加载控制器：
 * 管理私人 FM 状态/预取/拉黑，以及专辑/歌手/歌单/心动列表的异步加载与世代防竞态。
 */
export class FmCollectionController {
  constructor() {
    this._isPersonalFMRef = shallowRef(false);
    this._personalFMTrackRef = shallowRef({ id: 0 });
    this._personalFMNextTrackRef = shallowRef({ id: 0 });
    this._fmRequest = null;
  }

  get isPersonalFM() {
    return this._isPersonalFMRef.value;
  }

  set isPersonalFM(value) {
    this._isPersonalFMRef.value = Boolean(value);
  }

  get personalFMTrack() {
    return this._personalFMTrackRef.value;
  }

  set personalFMTrack(track) {
    this._personalFMTrackRef.value = track || { id: 0 };
  }

  get personalFMNextTrack() {
    return this._personalFMNextTrackRef.value;
  }

  set personalFMNextTrack(track) {
    this._personalFMNextTrackRef.value = track || { id: 0 };
  }

  needsPrefetch() {
    return (
      !this.personalFMTrack.id ||
      !this.personalFMNextTrack.id ||
      this.personalFMTrack.id === this.personalFMNextTrack.id
    );
  }

  fetchFM() {
    if (this._fmRequest) return this._fmRequest;
    const request = personalFM()
      .then(result => {
        if (this._fmRequest !== request) return;
        const tracks = result?.data || [];
        if (!this.personalFMTrack.id && tracks.length) {
          this.personalFMTrack = tracks[0];
        }
        this.personalFMNextTrack = tracks.find(
          t => t.id !== this.personalFMTrack.id
        ) || { id: 0 };
      })
      .catch(() => {})
      .finally(() => {
        if (this._fmRequest === request) this._fmRequest = null;
      });
    this._fmRequest = request;
    return request;
  }

  onCommitFMTrack(track, trashId) {
    this.personalFMTrack = track;
    if (this.personalFMNextTrack.id === track.id) {
      this.personalFMNextTrack = { id: 0 };
    }
    if (!this.personalFMNextTrack.id) {
      void this.fetchFM();
    }
    if (trashId) {
      fmTrash(trashId).catch(() => {});
    }
  }

  async selectFM(
    { next = false, automatic = false, trashId = null },
    {
      cancelPending,
      clearLastError,
      setPlayWhenReady,
      getGeneration,
      beginLoading,
      preopenOutput,
      takeCollectionOutput,
      clearPending,
      onUnavailable,
      resolveEntry,
      prepareSelection,
    }
  ) {
    cancelPending();
    clearLastError();
    if (!automatic) setPlayWhenReady(true);

    let lease;
    if (!this.personalFMTrack.id || (next && !this.personalFMNextTrack.id)) {
      const generation = getGeneration();
      beginLoading('正在获取私人 FM…');
      preopenOutput();
      await this.fetchFM();
      if (generation !== getGeneration()) return;
      lease = takeCollectionOutput();
      clearPending();
    }

    const track = next ? this.personalFMNextTrack : this.personalFMTrack;
    if (!track?.id) {
      lease?.cancel();
      onUnavailable();
      store.dispatch('showToast', '暂时无法获取私人 FM');
      return;
    }

    const entry = resolveEntry(track);
    prepareSelection(
      { entry, track, fm: true, automatic, trashId, keepIntent: true },
      lease?.needsRenewal() ? null : lease
    );
  }

  async loadCollection(
    type,
    id,
    firstTrackId,
    fetchRows,
    {
      isSwitching,
      cancelPending,
      clearPreload,
      getGeneration,
      beginCollectionLoad,
      clearPending,
      restoreIntent,
      sendReplaceQueue,
    }
  ) {
    if (isSwitching()) return;
    cancelPending();
    clearPreload();
    const generation = getGeneration();
    beginCollectionLoad(
      firstTrackId === 'first' ? null : firstTrackId,
      '正在加载歌曲列表…'
    );
    const tracks = await fetchRows().catch(() => null);
    if (generation !== getGeneration()) return;
    const trackIds = tracks?.map(track => track?.id).filter(validTrackId);
    if (!trackIds?.length) {
      clearPending();
      restoreIntent();
      store.dispatch('showToast', '无法获取歌曲列表');
      return;
    }
    const result = sendReplaceQueue({
      trackIds,
      source: { id, type },
      firstTrackId,
      keepIntent: true,
    });
    if (result?.status === 'failed' && generation === getGeneration()) {
      clearPending();
      restoreIntent();
    }
  }

  fetchAlbumTracks(id) {
    return async () => (await getAlbum(id))?.songs;
  }

  fetchArtistTracks(id) {
    return async () => (await getArtist(id))?.hotSongs;
  }

  fetchPlaylistTracks(id, noCache = false) {
    return async () =>
      (await getPlaylistDetail(id, noCache))?.playlist?.trackIds;
  }

  fetchIntelligenceTracks(id, noCache = false) {
    return async () => {
      const tracks = (await getPlaylistDetail(id, noCache))?.playlist?.trackIds;
      if (!tracks?.length) return;
      const songId = tracks[Math.floor(Math.random() * tracks.length)].id;
      return (await intelligencePlaylist({ id: songId, pid: id }))?.data;
    };
  }

  clearForStop() {
    this.isPersonalFM = false;
  }

  resetAccount() {
    this._fmRequest = null;
    this.isPersonalFM = false;
    this.personalFMTrack = { id: 0 };
    this.personalFMNextTrack = { id: 0 };
  }
}
