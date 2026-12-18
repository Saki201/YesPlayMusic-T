// 文件时间以毫秒计算，转换为播放时钟的秒数后供所有界面使用。
function timestamp(minutes, seconds, fraction = '') {
  return (
    Number(minutes) * 60000 +
    Number(seconds) * 1000 +
    Number(fraction.padEnd(3, '0').slice(0, 3))
  );
}

function offsetOf(text, fallback = 0) {
  const offset = text.match(/^\s*\[offset:\s*([+-]?\d+)\s*\]/im);
  return offset ? -Number(offset[1]) : fallback;
}

// 多个行标签共享一段增强 LRC 时，词时间以第一行的标签为基准平移。
function enhancedWords(body, start, shift) {
  const marks = /<(\d+):(\d+)(?:[.:](\d+))?>/g;
  const words = [];
  let cursor = 0;
  let time = start;
  for (const mark of body.matchAll(marks)) {
    const next = Math.max(time, timestamp(mark[1], mark[2], mark[3]) + shift);
    const txt = body.slice(cursor, mark.index);
    if (txt) words.push({ t: time / 1000, end: next / 1000, txt });
    time = next;
    cursor = mark.index + mark[0].length;
  }
  if (!cursor) return null;
  if (cursor < body.length)
    words.push({ t: time / 1000, end: null, txt: body.slice(cursor) });
  return words;
}

function parseLrc(text, offset) {
  const result = [];
  for (const raw of text.split(/\r?\n/)) {
    const row = raw.trim();
    const stamps = [];
    let cursor = 0;
    const tags = /\[(\d+):(\d+)(?:[.:](\d+))?\]/y;
    let tag;
    while ((tag = tags.exec(row))) {
      stamps.push(timestamp(tag[1], tag[2], tag[3]));
      cursor = tags.lastIndex;
    }
    if (!stamps.length) continue;
    const body = row.slice(cursor).trim();
    if (!body) continue;
    for (const stamp of stamps) {
      const start = Math.max(0, stamp + offset);
      const words = body.includes('<')
        ? enhancedWords(body, start, stamp - stamps[0] + offset)
        : null;
      const content = words
        ? words
            .map(word => word.txt)
            .join('')
            .trim()
        : body;
      if (content) result.push({ time: start / 1000, content, words });
    }
  }
  return result;
}

function parseYrc(text, offset) {
  const result = [];
  for (const row of text.split(/\r?\n/)) {
    const head = row.trim().match(/^\[(\d+),(\d+)\](.*)$/);
    if (!head) continue;
    const start = Number(head[1]) + offset;
    const body = head[3];
    const words = [];
    const tags = /\((\d+),(\d+)(?:,-?\d+)?\)|<(\d+),(\d+)(?:,-?\d+)?>/g;
    let cursor = 0;
    for (const mark of body.matchAll(tags)) {
      if (cursor) words[words.length - 1].txt = body.slice(cursor, mark.index);
      const t =
        mark[1] == null ? start + Number(mark[3]) : Number(mark[1]) + offset;
      const end = t + Number(mark[2] ?? mark[4]);
      words.push({
        t: Math.max(0, t) / 1000,
        end: Math.max(0, end) / 1000,
        txt: '',
      });
      cursor = mark.index + mark[0].length;
    }
    if (cursor) words[words.length - 1].txt = body.slice(cursor);
    const content = (
      words.length ? words.map(w => w.txt).join('') : body
    ).trim();
    if (content)
      result.push({
        time: Math.max(0, start) / 1000,
        end: Math.max(0, start + Number(head[2])) / 1000,
        content,
        words: words.length ? words : null,
      });
  }
  return result;
}

// 旧合并文件中同一时刻可能有和声，也可能有译文。保留原始声部并在同一行展示。
function groupVoices(rows) {
  rows.sort((a, b) => a.time - b.time);
  const lines = [];
  for (const row of rows) {
    let line = lines[lines.length - 1];
    if (!line || row.time !== line.time) {
      line = {
        time: row.time,
        end: row.end,
        content: row.content,
        words: row.words,
        voices: [row],
        translation: null,
        romanization: null,
      };
      lines.push(line);
    } else {
      line.voices.push(row);
      line.content += ' / ' + row.content;
      line.words = null;
      if (row.end > line.end) line.end = row.end;
    }
  }
  return lines;
}

// 两条已排序的时间轴只向前移动。每句副歌词只属于最近的主句，空缺不顺延。
function align(lines, text, key, offset) {
  if (!text || !lines.length) return false;
  let i = 0;
  let best = Infinity;
  let matched = false;
  for (const row of groupVoices(parseLrc(text, offsetOf(text, offset)))) {
    while (
      i + 1 < lines.length &&
      row.time * 2 > lines[i].time + lines[i + 1].time
    ) {
      i++;
      best = Infinity;
    }
    const diff = Math.abs(row.time - lines[i].time);
    if (diff <= 0.8 && diff < best) {
      lines[i][key] = row.content;
      best = diff;
      matched = true;
    }
  }
  return matched;
}

export function lyricText(value) {
  return typeof value === 'string' ? value : value?.lyric || '';
}

export function createLyricsDocument(data, track) {
  const yrc = lyricText(data.yrc);
  const yrcOffset = offsetOf(yrc);
  const timed = yrc ? parseYrc(yrc, yrcOffset) : [];
  const useYrc = timed.length > 0;
  const primary = useYrc ? yrc : lyricText(data.lrc);
  const offsetMs = useYrc ? yrcOffset : offsetOf(primary);
  let rows = (useYrc ? timed : parseLrc(primary, offsetMs)).filter(
    row => !/^作[词曲]\s*[:：]\s*无$/.test(row.content)
  );
  if (rows.length <= 10 && rows.some(row => row.content === '纯音乐，请欣赏')) {
    const artist = track.ar?.[0]?.name;
    if (artist)
      rows = rows.filter(
        row => row.content.match(/^作[词曲]\s*[:：]\s*(.+)$/)?.[1] !== artist
      );
    if (rows.length === 1) rows = [];
  }
  const lines = groupVoices(rows);
  const secondary = (plain, timed) =>
    useYrc
      ? lyricText(timed) || lyricText(plain)
      : lyricText(plain) || lyricText(timed);
  const hasTranslation = align(
    lines,
    secondary(data.tlyric, data.ytlrc),
    'translation',
    offsetMs
  );
  const hasRomanization = align(
    lines,
    secondary(data.romalrc, data.yromalrc),
    'romanization',
    offsetMs
  );
  // 明确的副轨与旧合并行完全相同时，仅从展示文本去重，保留原始声部。
  if (hasTranslation || hasRomanization)
    for (const line of lines) {
      if (line.voices.length === 1) continue;
      const primary = line.voices.filter(
        voice =>
          voice.content !== line.translation &&
          voice.content !== line.romanization
      );
      if (primary.length) {
        line.content = primary.map(voice => voice.content).join(' / ');
        if (primary.length === 1) line.words = primary[0].words;
      }
    }
  for (const [i, line] of lines.entries()) {
    const next = lines[i + 1]?.time ?? (track.dt / 1000 || line.time + 5);
    const words = line.words;
    const last = words?.[words.length - 1];
    if (last && last.end == null) last.end = Math.max(last.t, next);
    line.end ??= last?.end ?? Math.max(line.time, next);
  }
  return Object.freeze({
    trackKey: track.id,
    offsetMs,
    lines,
    hasTranslation,
    hasRomanization,
  });
}

export function activeLyricIndex(lines, seconds) {
  let low = 0;
  let high = lines.length;
  while (low < high) {
    const mid = (low + high) >>> 1;
    if (lines[mid].time <= seconds) low = mid + 1;
    else high = mid;
  }
  return low - 1;
}

/**
 * @param {string} lyric
 */
export async function copyLyric(lyric) {
  const textToCopy = lyric;
  if (navigator.clipboard && navigator.clipboard.writeText) {
    try {
      await navigator.clipboard.writeText(textToCopy);
    } catch (err) {
      alert('复制失败，请手动复制！');
    }
  } else {
    const tempInput = document.createElement('textarea');
    tempInput.value = textToCopy;
    tempInput.style.position = 'absolute';
    tempInput.style.left = '-9999px';
    document.body.appendChild(tempInput);
    tempInput.select();
    try {
      document.execCommand('copy');
    } catch (err) {
      alert('复制失败，请手动复制！');
    }
    document.body.removeChild(tempInput);
  }
}

/** 仅在歌词行切换时更新 Vue 状态，逐字进度直接写入高亮行。 */
export function createLyricProgress(vm, lineIdPrefix) {
  let frame = 0;
  let lastTick = -Infinity;
  let disposed = false;
  let wordLine;
  let wordElements;
  let fills = [];
  const visible = () =>
    !disposed && vm.lyricProgressVisible && !document.hidden;
  const running = () =>
    visible() && vm.player.playing && vm.lyricToShow.length > 0;

  function paint(index, words, progress) {
    const line = document.getElementById(lineIdPrefix + index);
    if (line !== wordLine) {
      wordLine = line;
      wordElements = line?.getElementsByClassName('yrc-word');
      fills = [];
    }
    if (!wordElements) return;
    for (let i = 0; i < wordElements.length && i < words.length; i++) {
      const { t, end } = words[i];
      const fill =
        progress >= end
          ? 1000
          : progress <= t
            ? 0
            : Math.round(
                Math.min(1, (progress - t) / Math.max(0.02, end - t)) * 1000
              );
      if (fills[i] !== fill) {
        fills[i] = fill;
        wordElements[i].style.setProperty('--wp', `${fill / 10}%`);
      }
    }
  }

  function sync(behavior, forceScroll = false) {
    if (!visible()) return;
    const progress = vm.player.seek();
    const lines = vm.lyricToShow;
    const index = activeLyricIndex(lines, progress);
    const words = lines[index]?.words;
    const changed = index !== vm.highlightLyricIndex;
    if (changed) vm.highlightLyricIndex = index;
    if (changed || behavior || forceScroll) {
      // Vue 切换高亮行时会重新挂载逐字节点，在本次 DOM 提交后立即绘制。
      vm.$nextTick(() => {
        if (!visible() || index !== vm.highlightLyricIndex) return;
        wordLine = undefined;
        if (words?.length) paint(index, words, progress);
        if (forceScroll || !vm.isUserScrollingLyrics) {
          vm.scrollToCurrentLyric(behavior || 'smooth');
        }
      });
    } else if (words?.length) {
      paint(index, words, progress);
    }
  }

  function tick(now) {
    frame = 0;
    if (!running()) return;
    const hasWords = vm.lyricToShow[vm.highlightLyricIndex]?.words?.length;
    if (now - lastTick >= (hasWords ? 32 : 160)) {
      lastTick = now;
      sync();
    }
    frame = requestAnimationFrame(tick);
  }

  function stop() {
    cancelAnimationFrame(frame);
    frame = 0;
    wordLine = undefined;
    wordElements = undefined;
    fills = [];
  }

  function refresh(behavior, { forceScroll = false } = {}) {
    if (!running()) stop();
    sync(behavior, forceScroll);
    if (running() && !frame) {
      lastTick = performance.now();
      frame = requestAnimationFrame(tick);
    }
  }

  return {
    refresh,
    dispose() {
      disposed = true;
      stop();
    },
  };
}
