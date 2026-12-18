import { getLyric, peekLyricCache } from '@/api/track';
import { createLyricsDocument } from '@/utils/lyrics';
import { normalizeTrackId } from '@/utils/requestCache';

// 网络响应已有缓存，只保留当前歌曲的一份解析结果供视图和浮窗共享。
let previousData;
let previousDocument;
let documentRevision = 0;
function documentFor(data, track) {
  const normalizedTrackKey = normalizeTrackId(track?.id);
  if (
    data !== previousData ||
    normalizeTrackId(previousDocument?.trackKey) !== normalizedTrackKey
  ) {
    previousDocument = createLyricsDocument(data, track);
    previousData = data;
    documentRevision++;
  }
  return previousDocument;
}

// 只投影脚本可显示的字段。截断时不得把代理对拆成无效的 JSON 字符串。
function excerpt(text, limit = 512) {
  if (text == null || text.length <= limit) return text;
  return text.slice(0, limit).replace(/[\uD800-\uDBFF]$/, '');
}

function lyricLine({ time, end, content, translation, romanization, words }) {
  return {
    startMs: Math.round(time * 1000),
    endMs: Math.round(end * 1000),
    content: excerpt(content),
    translation: excerpt(translation),
    romanization: excerpt(romanization),
    words:
      words?.slice(0, 64).map(({ t, end, txt }) => ({
        startMs: Math.round(t * 1000),
        endMs: Math.round(end * 1000),
        text: excerpt(txt, 64),
      })) ?? null,
  };
}

export async function getLyricsPage(track, options, isCurrent) {
  const { offset = 0, limit = 50, documentRevision: expected } = options;
  if (
    !Number.isSafeInteger(offset) ||
    offset < 0 ||
    !Number.isSafeInteger(limit) ||
    limit < 1 ||
    limit > 100
  )
    return { error: 'INVALID_ARGUMENT' };
  if (!track?.id) return { error: 'LYRICS_UNAVAILABLE' };
  const data = peekLyricCache(track.id) ?? (await getLyric(track.id));
  if (!isCurrent()) return null;
  if (!data) return { error: 'LYRICS_UNAVAILABLE' };
  const doc = documentFor(data, track);
  if (expected != null && expected !== documentRevision)
    return { error: 'LYRICS_CONFLICT', documentRevision };
  return {
    documentRevision,
    offset,
    total: doc.lines.length,
    offsetMs: doc.offsetMs,
    hasTranslation: doc.hasTranslation,
    hasRomanization: doc.hasRomanization,
    lines: doc.lines.slice(offset, offset + limit).map(lyricLine),
  };
}

export class LyricsReader {
  document = null;
  loading = false;
  mode = 'translation';
  sequence = 0;

  dispose() {
    this.sequence++;
    this.document = null;
    this.loading = false;
    this.mode = 'translation';
  }
  get lines() {
    return this.document?.lines || [];
  }
  get switchable() {
    return this.document?.hasTranslation && this.document.hasRomanization;
  }
  toggle() {
    this.mode = this.mode === 'translation' ? 'romanization' : 'translation';
  }

  apply(data, track) {
    this.document = data ? documentFor(data, track) : null;
    if (this.document)
      this.mode =
        this.document.hasTranslation || !this.document.hasRomanization
          ? 'translation'
          : 'romanization';
  }
  async load(track, reloadLocal = false) {
    const seq = ++this.sequence;
    const id = track?.id;
    const cached = id && peekLyricCache(id);
    this.apply(cached, track);
    this.loading = Boolean(id && !cached);
    if (!id) return false;
    const data = await getLyric(id, { reloadLocal }).catch(() => null);
    if (seq !== this.sequence) return false;
    if (data && data !== cached) this.apply(data, track);
    this.loading = false;
    return true;
  }
}

async function safeUnlisten(fn) {
  if (typeof fn !== 'function') return;
  try {
    await fn();
  } catch {
    // 忽略取消监听失败，避免销毁流程中断。
  }
}

// 浮窗在状态同步后按曲请求一次。主窗切歌或浮窗重建时废弃旧异步结果。
export function startOsdLyrics(player) {
  const events = typeof window === 'undefined' ? null : window.__TAURI__?.event;
  const isAndroid =
    process.env.IS_ANDROID === true || process.env.IS_ANDROID === 'true';
  if (isAndroid || typeof events?.listen !== 'function') return () => {};
  let disposed = false;
  let generation = 0;
  let unlisten = null;
  const onRequest = async event => {
    if (disposed) return;
    const payload = event?.payload;
    const track = player?.currentTrack;
    const trackId = track?.id;
    if (!trackId || payload?.id !== trackId) return;
    const current = ++generation;
    try {
      const data = await getLyric(trackId);
      if (
        disposed ||
        !data ||
        current !== generation ||
        player.currentTrackID !== trackId ||
        player.currentTrack?.id !== trackId
      )
        return;
      const doc = documentFor(data, track);
      const lines = doc.lines.map(
        ({ time, end, content, words, translation, romanization }) => ({
          time,
          end,
          txt: content,
          words,
          tr: doc.hasTranslation ? translation : romanization,
        })
      );
      await events.emitTo?.('lyrics', 'osd-lyrics-document', {
        id: trackId,
        seq: payload.seq,
        lines,
      });
    } catch {
      // 请求失败、歌词格式异常或浮窗已关闭时，只放弃本次发布。
    }
  };
  async function register() {
    try {
      const fn = await events.listen('osd-lyrics-request', onRequest, {
        target: 'main',
      });
      if (disposed) void safeUnlisten(fn);
      else unlisten = fn;
    } catch {
      disposed = true;
    }
  }
  void register();
  return () => {
    if (disposed) return;
    disposed = true;
    generation++;
    const fn = unlisten;
    unlisten = null;
    void safeUnlisten(fn);
  };
}
