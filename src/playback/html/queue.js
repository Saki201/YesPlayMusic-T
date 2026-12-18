import { queueEntry } from '../contract';

// 原始顺序和随机顺序共享条目，重复歌曲各自保留身份。
function shuffled(entries, first) {
  const result = entries.slice();
  if (first) {
    const index = result.indexOf(first);
    [result[0], result[index]] = [first, result[0]];
  }
  const start = first ? 1 : 0;
  for (let i = result.length - 1; i > start; i--) {
    const j = start + Math.floor(Math.random() * (i - start + 1));
    [result[i], result[j]] = [result[j], result[i]];
  }
  return result;
}

export class PlaybackQueue {
  constructor() {
    this.sequence = 0;
    this.revision = 0;
    // 切歌只改变游标，持久化只在主列表或随机排列变化时重新编码大数组。
    this.layoutRevision = 0;
    this.entries = [];
    this.randomOrder = null;
    this.upNext = [];
    this.cursor = -1;
    this.reversed = false;
    this.repeatMode = 'off';
    this.history = [];
  }

  create(trackId) {
    return queueEntry(++this.sequence, trackId);
  }

  get order() {
    return this.randomOrder ?? this.entries;
  }

  get anchor() {
    return this.order[this.cursor];
  }

  get shuffle() {
    return this.randomOrder !== null;
  }

  replace(ids, firstTrackId, firstIndex) {
    this.layoutRevision++;
    this.entries = ids.map(id => this.create(id));
    const first =
      firstIndex == null
        ? this.entries.find(e => e.trackId === firstTrackId)
        : this.entries[firstIndex];
    if (this.shuffle) this.randomOrder = shuffled(this.entries, first);
    this.cursor = -1;
    this.history = [];
    this.revision++;
    return first ?? this.order[0];
  }

  setMode({
    shuffle = this.shuffle,
    reversed = this.reversed,
    repeatMode = this.repeatMode,
  }) {
    if (
      this.shuffle === shuffle &&
      this.reversed === reversed &&
      this.repeatMode === repeatMode
    ) {
      return;
    }
    if (this.shuffle !== shuffle) {
      this.layoutRevision++;
      const anchor = this.anchor;
      this.randomOrder = shuffle ? shuffled(this.entries, anchor) : null;
      this.cursor = anchor ? this.order.indexOf(anchor) : -1;
    }
    this.reversed = reversed;
    this.repeatMode = repeatMode;
    this.revision++;
  }

  locate(entryId) {
    for (const list of [this.upNext, this.order]) {
      const index = list.findIndex(item => item.entryId === entryId);
      if (index >= 0) return { list, index };
    }
    return null;
  }

  clearUpNext() {
    if (!this.upNext.length) return;
    this.upNext = [];
    this.revision++;
  }

  enqueue(trackId, first = false) {
    const entry = this.create(trackId);
    if (first) this.upNext.unshift(entry);
    else this.upNext.push(entry);
    this.revision++;
    return entry;
  }

  // 准备期间不移动游标。连续按下一首时从上一个候选继续规划。
  plan(direction = 1, from = null) {
    if (direction < 0 && !from && this.history.length) {
      return { entry: this.history[this.history.length - 1], previous: true };
    }
    const pendingIndex = from ? this.upNext.indexOf(from) : -1;
    if (
      direction > 0 &&
      (!from || pendingIndex >= 0) &&
      this.upNext[pendingIndex + 1]
    ) {
      return { entry: this.upNext[pendingIndex + 1] };
    }
    const order = this.order;
    const step = this.reversed ? -direction : direction;
    const index = from && pendingIndex < 0 ? order.indexOf(from) : this.cursor;
    let next = index + step;
    if (index < 0) next = step > 0 ? 0 : order.length - 1;
    if (this.repeatMode === 'all' && order.length) {
      next = (next + order.length) % order.length;
    }
    return order[next] ? { entry: order[next] } : null;
  }

  commit({ entry, previous }, current) {
    if (previous) this.history.pop();
    else if (current && current !== entry) {
      this.history.push(current);
      if (this.history.length > 100) this.history.shift();
    }
    const pending = this.upNext.indexOf(entry);
    if (pending >= 0) this.upNext.splice(pending, 1);
    else {
      const index = this.order.indexOf(entry);
      if (index >= 0) this.cursor = index;
    }
    if (current !== entry) this.revision++;
  }

  applyNativePosition(
    entryId,
    current,
    { cursor, upNextCount, queueRevision }
  ) {
    const anchor = this.order[cursor];
    let entry = current;
    if (current?.entryId !== entryId) {
      if (anchor?.entryId === entryId) entry = anchor;
      else {
        const found = this.locate(entryId);
        if (!found) return null;
        entry = found.list[found.index];
      }
      this.commit({ entry }, current);
    }
    if (Number.isInteger(cursor)) this.cursor = cursor;
    if (upNextCount < this.upNext.length)
      this.upNext.splice(0, this.upNext.length - upNextCount);
    if (queueRevision > this.revision) this.revision = queueRevision;
    return entry;
  }

  move(list, from, to) {
    if (from === to || !list[from] || !list[to]) return;
    const anchor = this.anchor;
    const [entry] = list.splice(from, 1);
    list.splice(to, 0, entry);
    if (list === this.order) this.layoutRevision++;
    if (anchor && list === this.order) this.cursor = list.indexOf(anchor);
    this.revision++;
  }

  remove(list, index) {
    const entry = list[index];
    if (!entry) return;
    const anchor = this.anchor;
    list.splice(index, 1);
    if (list === this.order) {
      this.layoutRevision++;
      if (this.shuffle) this.entries.splice(this.entries.indexOf(entry), 1);
      if (entry === anchor) this.cursor = this.reversed ? index : index - 1;
      else if (index < this.cursor) this.cursor--;
    }
    this.history = this.history.filter(item => item !== entry);
    this.revision++;
    return entry;
  }
}
