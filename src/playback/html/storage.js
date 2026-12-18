import { toRaw, watch } from 'vue';
import md5 from '@/utils/md5';
import {
  addEventListenerDisposable,
  createDisposableScope,
  createIdempotentDisposer,
} from '@/utils/platformAdapter';
import {
  queueEntry,
  queueLayout,
  queueState,
  repeatModeFromLegacy,
  serial,
  trackRef,
  validTrackId,
} from '../contract';
import { PlaybackQueue } from './queue';

// 保留旧版歌曲 ID 数组，用额外的序号在重复歌曲和随机排列之间恢复同一条目。
const ids = list => list.map(entry => entry.trackId);

function restoreOrder(entries, saved) {
  const occurrences = new Map();
  for (let i = entries.length - 1; i >= 0; i--) {
    const entry = entries[i];
    if (!occurrences.has(entry.trackId)) occurrences.set(entry.trackId, []);
    occurrences.get(entry.trackId).push(entry);
  }
  const order = [];
  const byId = new Map(entries.map(entry => [serial(entry), entry]));
  const used = new Set();
  const tracks = Array.isArray(saved._shuffledList) ? saved._shuffledList : [];
  for (const [index, id] of tracks.entries()) {
    let entry = byId.get(saved.shuffledEntryIds?.[index]);
    if (entry?.trackId !== id || used.has(entry)) {
      const pool = occurrences.get(id);
      do {
        entry = pool?.pop();
      } while (entry && used.has(entry));
    }
    if (entry) {
      order.push(entry);
      used.add(entry);
    }
  }
  for (const entry of entries) if (!used.has(entry)) order.push(entry);
  return order;
}

function readValue(key) {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

function parseRecord(data) {
  try {
    const saved = JSON.parse(data);
    return saved && typeof saved === 'object' && !Array.isArray(saved)
      ? saved
      : null;
  } catch {
    return null;
  }
}

export function restorePlayer(
  player,
  saved = parseRecord(readValue('player')),
  position = readValue('playerCurrentTrackTime')
) {
  if (!saved) return;
  const queue = player._queue;
  const used = new Set();
  const restore = (trackId, number) => {
    if (
      !Number.isSafeInteger(number) ||
      number <= 0 ||
      number === Number.MAX_SAFE_INTEGER ||
      used.has(number)
    ) {
      number = queue.sequence + 1;
    }
    used.add(number);
    queue.sequence = Math.max(queue.sequence, number);
    return queueEntry(number, trackId);
  };
  const entries = (tracks, keys) => {
    const result = [];
    if (!Array.isArray(tracks)) return result;
    for (const [index, id] of tracks.entries()) {
      if (validTrackId(id)) result.push(restore(id, keys?.[index]));
    }
    return result;
  };
  queue.entries = entries(saved._list, saved.entryIds);
  queue.upNext = entries(saved._playNextList, saved.nextEntryIds);
  if (saved._shuffle === true)
    queue.randomOrder = restoreOrder(queue.entries, saved);
  queue.reversed = saved._reversed === true;
  queue.repeatMode = repeatModeFromLegacy(saved._repeatMode) ?? 'off';
  if (Number.isSafeInteger(saved.queueRevision) && saved.queueRevision >= 0)
    queue.revision = saved.queueRevision;
  const cursor = queue.shuffle ? saved._shuffledCurrent : saved._current;
  queue.cursor = Number.isInteger(cursor) && queue.order[cursor] ? cursor : -1;
  const original = queue.entries[saved._current];
  if (
    queue.shuffle &&
    original &&
    (queue.cursor < 0 ||
      (original.trackId === saved._currentTrack?.id &&
        queue.anchor.trackId !== original.trackId))
  )
    queue.cursor = queue.order.indexOf(original);
  for (const key of ['_volume', '_volumeBeforeMuted']) {
    if (Number.isFinite(saved[key]))
      player[key] = Math.max(0, Math.min(1, saved[key]));
  }
  if (saved._playlistSource?.type)
    player._playlistSource = saved._playlistSource;
  for (const key of ['_personalFMTrack', '_personalFMNextTrack']) {
    if (saved[key]?.id && validTrackId(saved[key].id)) player[key] = saved[key];
  }
  const track = saved._currentTrack;
  if (!saved._enabled || !track?.id || !validTrackId(track.id)) return;
  player._enabled = true;
  player._isPersonalFM = saved._isPersonalFM === true;
  player._currentTrack = track;
  if (queue.cursor < 0 && !player._isPersonalFM && saved.currentEntry == null)
    queue.cursor = queue.order.findIndex(entry => entry.trackId === track.id);
  const anchor = queue.anchor;
  player._entry =
    anchor?.trackId === track.id &&
    !player._isPersonalFM &&
    (saved.currentEntry == null || serial(anchor) === saved.currentEntry)
      ? anchor
      : restore(track.id, saved.currentEntry);
  const progress = Number(position ?? saved._progress);
  if (Number.isFinite(progress) && progress > 0)
    player._progress =
      track.dt > 0 ? Math.min(progress, track.dt / 1000) : progress;
}

export function saveProgress(seconds, key = 'playerCurrentTrackTime') {
  try {
    localStorage.setItem(key, String(seconds));
  } catch {
    // 存储不可用时仍允许播放。
  }
}

function legacySnapshot(player) {
  const raw = toRaw(player);
  const queue = toRaw(raw._queue);
  return {
    _list: ids(queue.entries),
    _playNextList: ids(queue.upNext),
    _shuffledList: queue.shuffle ? ids(queue.order) : [],
    _current: queue.shuffle
      ? queue.entries.indexOf(queue.anchor)
      : queue.cursor,
    _shuffledCurrent: queue.shuffle ? queue.cursor : 0,
    entryIds: queue.entries.map(serial),
    nextEntryIds: queue.upNext.map(serial),
    shuffledEntryIds: queue.randomOrder?.map(serial),
    currentEntry: serial(raw._entry),
    queueRevision: queue.revision,
    _repeatMode: queue.repeatMode === 'all' ? 'on' : queue.repeatMode,
    _shuffle: queue.shuffle,
    _reversed: queue.reversed,
    _enabled: raw.enabled,
    _playlistSource: raw.playlistSource,
    _currentTrack: raw.currentTrack,
    _volume: raw.volume,
    _volumeBeforeMuted: raw._volumeBeforeMuted,
    _isPersonalFM: raw.isPersonalFM,
    _personalFMTrack: raw.personalFMTrack,
    _personalFMNextTrack: raw.personalFMNextTrack,
    _progress: raw.seek(),
  };
}

export function savePlayer(
  player,
  key = 'player',
  timeKey = 'playerCurrentTrackTime'
) {
  const saved = legacySnapshot(player);
  try {
    localStorage.setItem(key, JSON.stringify(saved));
    saveProgress(saved._progress, timeKey);
  } catch (error) {
    console.warn('[播放] 保存队列失败', error.name);
  }
}

export function persistPlayback(player, save = () => savePlayer(player)) {
  const queue = player._queue;
  let savedRevision = queue.revision;
  let timer = null;
  const scope = createDisposableScope();
  const clearTimer = () => {
    if (timer !== null) {
      clearTimeout(timer);
      timer = null;
    }
  };
  const flush = () => {
    clearTimer();
    savedRevision = queue.revision;
    return save();
  };
  scope.add(
    watch(
      [
        () => player.queueRevision,
        () => player.playId,
        () => player.enabled,
        () => player.playing,
        () => player.volume,
        () => player.personalFMTrack,
        () => player.personalFMNextTrack,
      ],
      ([, playId, enabled, playing], [, previous, wasEnabled, wasPlaying]) => {
        clearTimer();
        if (
          playId !== previous ||
          enabled !== wasEnabled ||
          (wasPlaying && !playing)
        )
          return flush();
        timer = setTimeout(flush, 600);
      }
    )
  );
  const onExit = () => {
    player.flushScrobbleBeforeUnload();
    flush();
  };
  scope.add(
    addEventListenerDisposable(
      typeof window !== 'undefined' ? window : null,
      'beforeunload',
      onExit
    )
  );
  return createIdempotentDisposer(() => {
    const hadPendingTimer = timer !== null;
    clearTimer();
    scope.dispose();
    if (queue === player._queue) {
      if (hadPendingTimer || player.playing || savedRevision !== queue.revision)
        flush();
      player.saveProgress = null;
    }
  });
}

function sourceRef(source) {
  return typeof source?.type === 'string'
    ? { type: source.type, id: validTrackId(source.id) ? source.id : null }
    : null;
}

export function checkpointState(player, queue = toRaw(player._queue)) {
  return {
    ...queueState(player, queue),
    source: sourceRef(player.playlistSource),
    volume: player.volume,
    volumeBeforeMuted: player._volumeBeforeMuted,
    personalFm: player.isPersonalFM,
    fmTrack: trackRef(player.personalFMTrack),
    fmNext: trackRef(player.personalFMNextTrack),
    positionMs: Math.round(player.seek() * 1000),
    playWhenReady: player.playWhenReady,
    playId: player.playId,
    lastScrobbled: player._lastScrobbledKey || null,
  };
}

function restoreTrack(track) {
  if (!track) return { id: 0 };
  return { ...track, ar: track.artists || [], al: track.album || {} };
}

const LEGACY_BACKUP = 'playback.legacyBackup';

function readLegacySnapshot(suffix) {
  return {
    player: localStorage.getItem('player' + suffix),
    playerCurrentTrackTime: localStorage.getItem(
      'playerCurrentTrackTime' + suffix
    ),
  };
}

// 公共键只供旧版读取。首次导出先原样封存迁移源，后续导出不再覆盖它。
export function exportPlaybackBackup(player) {
  const saved = legacySnapshot(player);
  for (const key of [
    '_currentTrack',
    '_personalFMTrack',
    '_personalFMNextTrack',
  ])
    saved[key] = restoreTrack(trackRef(saved[key]));
  saved._playlistSource = sourceRef(saved._playlistSource) || {};
  const encoded = JSON.stringify(saved);
  const restored = { _queue: new PlaybackQueue(), _progress: 0 };
  restorePlayer(restored, JSON.parse(encoded), null);
  const queue = toRaw(player._queue);
  const matches = (left, right) =>
    left.length === right.length &&
    left.every(
      (entry, index) =>
        entry.entryId === right[index].entryId &&
        entry.trackId === right[index].trackId
    );
  if (
    !matches(queue.order, restored._queue.order) ||
    !matches(queue.upNext, restored._queue.upNext) ||
    serial(restored._entry) !== saved.currentEntry ||
    restored._queue.cursor !== queue.cursor
  )
    throw new Error('播放队列无法导出为旧版存档');
  const backup = {
    player: encoded,
    playerCurrentTrackTime: String(restored._progress),
  };
  const previous = readLegacySnapshot('');
  if (localStorage.getItem(LEGACY_BACKUP) === null)
    localStorage.setItem(LEGACY_BACKUP, JSON.stringify(previous));
  try {
    localStorage.setItem('player', backup.player);
    localStorage.setItem(
      'playerCurrentTrackTime',
      backup.playerCurrentTrackTime
    );
  } catch (error) {
    for (const key of Object.keys(previous)) {
      try {
        if (previous[key] === null) localStorage.removeItem(key);
        else localStorage.setItem(key, previous[key]);
      } catch {
        // 公共键恢复失败时，独立封存的迁移源仍然可用。
      }
    }
    throw error;
  }
  return backup;
}

function restoreCheckpoint(player, { queue: layout, state }) {
  const queue = player._queue;
  const unpack = ([id, trackId]) => {
    queue.sequence = Math.max(queue.sequence, id);
    return queueEntry(id, trackId);
  };
  queue.entries = layout.entries.map(unpack);
  if (layout.shuffled) {
    const byId = new Map(queue.entries.map(entry => [serial(entry), entry]));
    queue.randomOrder = layout.shuffled.map(id => byId.get(id));
  }
  queue.cursor = queue.order[state.cursor] ? state.cursor : -1;
  queue.upNext = state.upNext.map(unpack);
  queue.reversed = state.reversed;
  queue.repeatMode = state.repeatMode;
  queue.revision = state.queueRevision ?? 0;
  player._volume = state.volume;
  player._volumeBeforeMuted = state.volumeBeforeMuted;
  player._playlistSource = state.source || {};
  player._personalFMTrack = restoreTrack(state.fmTrack);
  player._personalFMNextTrack = restoreTrack(state.fmNext);
  if (!state.track || !state.current) return;
  player._entry =
    serial(queue.anchor) === state.current
      ? queue.anchor
      : unpack([state.current, state.track.id]);
  player._enabled = true;
  player._currentTrack = restoreTrack(state.track);
  const sequence = Number(state.playId?.match(/^play-(\d+)$/)?.[1]);
  if (Number.isSafeInteger(sequence)) {
    player._lastScrobbledKey = state.lastScrobbled || '';
    // 已结束上报的收听在再次播放时使用新的身份。
    player._playSequence =
      sequence + Number(state.lastScrobbled === state.playId);
  }
  player._isPersonalFM = state.personalFm;
  player._progress =
    Math.min(state.positionMs, state.track.dt || Infinity) / 1000;
}

function playbackMirror(scope) {
  const key = 'playback.mirror.' + scope;
  const layout = parseRecord(readValue(key + '.queue'));
  const state = parseRecord(readValue(key + '.state'));
  return layout &&
    state &&
    layout.layout === state.layout &&
    Array.isArray(layout.queue?.entries) &&
    Array.isArray(state.state?.upNext)
    ? { queue: layout.queue, state: state.state }
    : null;
}

// 原生存档只在结构变化时传输主队列。写入成功后才更新本地已确认版本。
function nativeWriter(player, invoke, opened, onMigrated, scope) {
  const { token, checkpoint } = opened;
  let writerEpoch = opened.writerEpoch;
  const raw = toRaw(player);
  const queue = raw._queue;
  let revision = 0;
  let snapshotVersion = queue.layoutRevision;
  let layoutSnapshot = queueLayout(queue);
  let savedLayout = checkpoint ? snapshotVersion : -1;
  let mirrorLayout = -1;
  let pending;
  let writing;
  let claiming;
  const mirrorKey = 'playback.mirror.' + scope;
  function mirror(state, layout, data) {
    try {
      if (layout !== mirrorLayout) {
        localStorage.setItem(
          mirrorKey + '.queue',
          JSON.stringify({ layout, queue: data })
        );
        mirrorLayout = layout;
      }
      localStorage.setItem(
        mirrorKey + '.state',
        JSON.stringify({ layout, state })
      );
    } catch (error) {
      console.warn('[播放] 保存本地恢复副本失败', error.name);
    }
  }
  async function drain() {
    while (pending) {
      const { state, layout, data } = pending;
      pending = null;
      try {
        const payload = { token, writerEpoch, revision: ++revision, state };
        if (layout !== savedLayout) payload.queue = data;
        const saved = await invoke('playback_save', payload);
        if (saved === false) {
          savedLayout = -1;
          continue;
        }
        savedLayout = layout;
        mirror(state, layout, data);
        if (onMigrated) {
          onMigrated();
          onMigrated = null;
        }
      } catch (error) {
        if (error === 'STALE_SESSION') break;
        if (error === 'STALE_WRITER') {
          savedLayout = -1;
          continue;
        }
        console.warn('[播放] 保存恢复点失败', error);
      }
    }
    writing = null;
  }
  const save = function () {
    if (snapshotVersion !== queue.layoutRevision) {
      snapshotVersion = queue.layoutRevision;
      layoutSnapshot = queueLayout(queue);
    }
    // 状态与布局必须属于同一次捕获，切号或重排不能改动等待中的旧请求。
    pending = {
      state: checkpointState(raw, queue),
      layout: snapshotVersion,
      data: layoutSnapshot,
    };
    return (writing ??= drain());
  };
  save.claim = () => {
    if (!claiming) {
      claiming = (async () => {
        if (writing) await writing;
        writerEpoch = await invoke('playback_claim_writer', { token });
        savedLayout = -1;
        return save();
      })().finally(() => {
        claiming = null;
      });
    }
    return claiming;
  };
  return save;
}

function legacyOwner(legacyScope) {
  try {
    const key = 'playback.legacyOwner';
    let owner = localStorage.getItem(key);
    if (!owner) {
      owner = legacyScope;
      localStorage.setItem(key, owner);
    }
    return owner;
  } catch (error) {
    console.warn('[播放] 无法记录旧档归属', error.name);
  }
}

function readPlaybackSnapshot(scope, owner) {
  try {
    const scoped = readLegacySnapshot('.' + scope);
    if (scoped.player !== null || scope !== owner) return scoped;
    const original = localStorage.getItem(LEGACY_BACKUP);
    const source =
      original === null ? readLegacySnapshot('') : parseRecord(original);
    return { ...source, imported: true };
  } catch (error) {
    console.warn('[播放] 无法读取播放存档', error.name);
  }
}

// 恢复点是提交依据。原生写入成功与浏览器记账之间退出时，下次开档补记即可。
function migrationJournal(scope, checkpoint, original) {
  const key = 'playback.migration.' + scope;
  function record(entry, step) {
    try {
      localStorage.setItem(key, JSON.stringify({ ...entry, step }));
    } catch (error) {
      console.warn('[播放] 无法保存迁移记录', error.name);
    }
  }
  if (checkpoint) {
    const previous = parseRecord(readValue(key));
    if (previous?.step === 'pending') record(previous, 'committed');
    return;
  }
  if (!original) return;
  const entry = {
    source: 'localStorage.player',
    sourceVersion: readValue('appVersion'),
    targetVersion: 1,
    digest: md5(
      original.player + '\n' + (original.playerCurrentTrackTime ?? '')
    ),
  };
  record(entry, 'pending');
  return () => record(entry, 'committed');
}

export async function startPlaybackStorage(
  player,
  scope,
  invoke,
  legacyScope = scope,
  isCurrent = () => true
) {
  player.saveProgress = null;
  const owner = legacyOwner(legacyScope);
  const key = 'player.' + scope;
  const timeKey = 'playerCurrentTrackTime.' + scope;
  const queue = player._queue;
  const generation = player.loadGeneration;
  let opened;
  if (invoke) {
    try {
      opened = await invoke('playback_open', { scope });
    } catch (error) {
      if (!isCurrent()) return;
      const mirror = playbackMirror(scope);
      if (
        mirror &&
        queue === player._queue &&
        generation === player.loadGeneration
      )
        restoreCheckpoint(player, mirror);
      console.warn('[播放] 无法打开原生存档，本次仅使用内存队列', error);
      return;
    }
  }
  if (!isCurrent() || queue !== player._queue) return;
  const changed = generation !== player.loadGeneration || queue.revision > 0;
  const original =
    changed || opened?.checkpoint ? null : readPlaybackSnapshot(scope, owner);
  const legacy = original ? parseRecord(original.player) : null;
  if (!changed) {
    if (opened?.checkpoint) restoreCheckpoint(player, opened.checkpoint);
    else
      restorePlayer(player, legacy, original?.playerCurrentTrackTime ?? null);
  }

  const write = opened
    ? nativeWriter(
        player,
        invoke,
        opened,
        migrationJournal(scope, opened.checkpoint, legacy && original),
        scope
      )
    : () => savePlayer(player, key, timeKey);
  let lastWrite;
  const save = () => {
    lastWrite = write();
    return lastWrite;
  };
  player.claimPlaybackWriter = write.claim || null;
  player.saveProgress = opened
    ? save
    : seconds => saveProgress(seconds, timeKey);
  const stop = persistPlayback(player, save);
  if (changed || (legacy && (opened || original.imported))) void save();
  let stopped = false;
  return () => {
    if (!stopped) {
      stopped = true;
      stop();
      if (queue === player._queue) player.claimPlaybackWriter = null;
    }
    return lastWrite;
  };
}
