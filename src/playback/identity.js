// 标准播放标识按序比较，旧后端的不透明标识按退役集合判定。
export function parsePlaySeq(playId) {
  if (typeof playId !== 'string') return null;
  const match = /^play-(\d+)$/.exec(playId);
  if (!match) return null;
  const seq = Number(match[1]);
  return Number.isSafeInteger(seq) ? seq : null;
}

export function isPlayIdOlder(incoming, current) {
  if (incoming == null || current == null || incoming === current) return false;
  const nextSeq = parsePlaySeq(incoming);
  const curSeq = parsePlaySeq(current);
  return nextSeq !== null && curSeq !== null && nextSeq < curSeq;
}

export function rememberRetired(set, value, limit = 64) {
  if (value === undefined || value === null || set.has(value)) return;
  set.add(value);
  if (set.size > limit) {
    set.delete(set.values().next().value);
  }
}
