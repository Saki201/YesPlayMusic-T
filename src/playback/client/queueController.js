import { reactive, shallowRef, toRaw } from 'vue';
import { PlaybackQueue } from '@/playback/html/queue';
import { syncAndroidNativeQueue } from '@/playback/native/androidAudioSlot';
import { androidReady } from './backends';
import { proposeNext } from './nextPolicy';

/**
 * 队列领域控制器：
 * 管理主队列/插队列表/随机顺序、模式切换、来源元数据、后继策略与 Android 原生队列同步。
 */
export class PlaybackQueueController {
  constructor() {
    this._queueRef = shallowRef(reactive(new PlaybackQueue()));
    this._playlistSourceRef = shallowRef({});
    this._nextPolicyResolver = null;
    this._policyPlanSeq = 0;
  }

  get queue() {
    return this._queueRef.value;
  }

  setQueue(nextQueue) {
    if (!nextQueue) return;
    const raw = toRaw(nextQueue);
    this._queueRef.value = raw === nextQueue ? reactive(nextQueue) : nextQueue;
  }

  get entries() {
    return this.queue.order;
  }

  get upNext() {
    return this.queue.upNext;
  }

  get revision() {
    return this.queue.revision;
  }

  get repeatMode() {
    return this.queue.repeatMode;
  }

  get shuffle() {
    return this.queue.shuffle;
  }

  get reversed() {
    return this.queue.reversed;
  }

  get anchor() {
    return this.queue.anchor;
  }

  get cursor() {
    return this.queue.cursor;
  }

  currentIndexFor(entry) {
    return this.queue.anchor === entry ? this.queue.cursor : -1;
  }

  get playlistSource() {
    return this._playlistSourceRef.value;
  }

  set playlistSource(source) {
    this._playlistSourceRef.value = source || {};
  }

  get nextPolicyResolver() {
    return this._nextPolicyResolver;
  }

  createEntry(trackId) {
    return this.queue.create(trackId);
  }

  setMode(mode, { isPersonalFM = false } = {}) {
    if (isPersonalFM) return false;
    const before = this.revision;
    this.queue.setMode(mode);
    return before !== this.revision;
  }

  replace(trackIds, firstTrackId, firstIndex) {
    return this.queue.replace(trackIds, firstTrackId, firstIndex);
  }

  enqueue(trackId, playNow = false) {
    return this.queue.enqueue(trackId, playNow);
  }

  clearUpNext() {
    this.queue.clearUpNext();
  }

  locate(entryId) {
    return this.queue.locate(entryId);
  }

  move(list, from, to) {
    if (from === to) return false;
    this.queue.move(list, from, to);
    return true;
  }

  remove(list, index, { currentEntry, pendingPlan } = {}) {
    const entry = list[index];
    const isCurrent = currentEntry === entry;
    const successor = isCurrent ? this.queue.plan() : null;
    const removingTarget = pendingPlan?.entry === entry;
    this.queue.remove(list, index);
    return {
      entry,
      isCurrent,
      successor,
      cancelPending: Boolean(removingTarget && !pendingPlan.plan.automatic),
    };
  }

  plan(direction = 1, from = null) {
    return this.queue.plan(direction, from);
  }

  commit(plan, currentEntry) {
    this.queue.commit(plan, currentEntry);
  }

  /**
   * 预加载、自动衔接和手动下一首共享同一候选。交接时才移动游标。
   */
  planNext({
    from = null,
    allowPolicyAtEnd = false,
    isPersonalFM = false,
    personalFMNextTrack = null,
    currentTrackID = 0,
    preloadPlan = null,
  } = {}) {
    if (!from && preloadPlan) return preloadPlan;
    if (isPersonalFM) {
      if (!personalFMNextTrack?.id || personalFMNextTrack.id === currentTrackID)
        return null;
      return {
        entry: this.createEntry(personalFMNextTrack.id),
        track: personalFMNextTrack,
        fm: true,
      };
    }
    const plan = this.plan(1, from);
    if (
      this._nextPolicyResolver &&
      !this.upNext.length &&
      this.entries.length > 1 &&
      (plan || allowPolicyAtEnd)
    ) {
      return { ...plan, policy: true, from };
    }
    return plan;
  }

  setNextPolicyResolver(resolver) {
    if (this._nextPolicyResolver === resolver) return false;
    this._nextPolicyResolver = resolver;
    return true;
  }

  resolveNextPolicy(job, { currentEntryId, reason }) {
    return proposeNext(job, this._nextPolicyResolver, this.entries, {
      planId: ++this._policyPlanSeq,
      queueRevision: job.revision,
      currentEntryId: job.plan.from?.entryId ?? currentEntryId,
      reason,
    });
  }

  findEntryByTrackId(trackId) {
    return this.entries.find(e => e.trackId === trackId) || null;
  }

  pickFirstPlayableEntry() {
    return this.anchor || this.upNext[0] || this.entries[0] || null;
  }

  syncAndroidNativeQueue(player, { activeBackend }) {
    if (activeBackend === 'native' && androidReady()) {
      syncAndroidNativeQueue(player);
    }
  }

  reset() {
    this._playlistSourceRef.value = {};
    this._queueRef.value = reactive(new PlaybackQueue());
  }
}
