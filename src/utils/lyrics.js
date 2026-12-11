export function lyricParser(lrc) {
  const yrcRaw =
    (typeof lrc?.yrc === 'string' ? lrc.yrc : lrc?.yrc?.lyric) || '';
  const yrcLines = yrcRaw ? parseYrc(yrcRaw) : [];
  const useYrc = yrcLines.length > 0;
  // 同轴优先：主歌词采用逐字 YRC 时优先配对 ytlrc / yromalrc，避免与旧 LRC 时间轴错位漏译
  const tlyricRaw = useYrc
    ? lrc?.ytlrc?.lyric || lrc?.tlyric?.lyric || ''
    : lrc?.tlyric?.lyric || lrc?.ytlrc?.lyric || '';
  const romaRaw = useYrc
    ? lrc?.yromalrc?.lyric || lrc?.romalrc?.lyric || ''
    : lrc?.romalrc?.lyric || lrc?.yromalrc?.lyric || '';
  return {
    lyric: useYrc ? yrcLines : parseLyric(lrc?.lrc?.lyric || ''),
    tlyric: parseLyric(tlyricRaw),
    romalyric: parseLyric(romaRaw),
    lyricuser: lrc.lyricUser,
    transuser: lrc.transUser,
    hasYrc: useYrc,
  };
}

/**
 * 将主歌词与翻译/罗马音按时间戳对齐：
 * 1) 精确对齐（<=25ms 或 rawTime 相等），优先最近且未占用的行；
 * 2) 容差最近邻（<=0.8s），且要求副句离当前主句比离相邻主句更近，防止无译句抢走邻句翻译。
 */
export function matchSecondaryLyrics(mainLines, secondaryLines) {
  const main = Array.isArray(mainLines) ? mainLines : [];
  const sec = Array.isArray(secondaryLines) ? secondaryLines : [];
  const matched = new Array(main.length).fill(null);
  if (!main.length || !sec.length) return matched;

  const used = new Uint8Array(sec.length);

  // 辅助：在已按 time 升序的 sec 中用滑动下界指针快速定位候选区间（O(N+M)）
  const rawTimeIndex = new Map();
  for (let j = 0; j < sec.length; j++) {
    const rt = sec[j].rawTime;
    if (rt) {
      let bucket = rawTimeIndex.get(rt);
      if (!bucket) {
        bucket = [];
        rawTimeIndex.set(rt, bucket);
      }
      bucket.push(j);
    }
  }

  // Pass 1: 精确时间匹配（<=25ms 或 rawTime 相等）
  let ptr = 0;
  for (let i = 0; i < main.length; i++) {
    const l = main[i];
    while (ptr < sec.length && sec[ptr].time < l.time - 0.026) ptr++;
    let bestIdx = -1;
    let bestDiff = 0.026;
    for (let j = ptr; j < sec.length && sec[j].time <= l.time + 0.026; j++) {
      if (used[j]) continue;
      const d = Math.abs(sec[j].time - l.time);
      if (d < bestDiff) {
        bestDiff = d;
        bestIdx = j;
      }
    }
    if (bestIdx === -1 && l.rawTime) {
      const bucket = rawTimeIndex.get(l.rawTime);
      if (bucket) {
        for (const j of bucket) {
          if (!used[j]) {
            bestIdx = j;
            break;
          }
        }
      }
    }
    if (bestIdx >= 0) {
      matched[i] = sec[bestIdx].content;
      used[bestIdx] = 1;
    }
  }

  // Pass 2: 跨轴兜底（<=0.8s 最近邻唯一匹配且不越界抢邻句，滑动窗口 O(N+M)）
  const TOLERANCE = 0.8;
  ptr = 0;
  for (let i = 0; i < main.length; i++) {
    if (matched[i] !== null) continue;
    const l = main[i];
    const prevTime = i > 0 ? main[i - 1].time : -Infinity;
    const nextTime = i + 1 < main.length ? main[i + 1].time : Infinity;
    while (ptr < sec.length && sec[ptr].time < l.time - TOLERANCE) ptr++;
    let bestIdx = -1;
    let bestDiff = TOLERANCE;
    for (
      let j = ptr;
      j < sec.length && sec[j].time <= l.time + TOLERANCE;
      j++
    ) {
      if (used[j]) continue;
      const st = sec[j].time;
      const d = Math.abs(st - l.time);
      if (d >= bestDiff) continue;
      if (d > Math.abs(st - prevTime) || d > Math.abs(st - nextTime)) continue;
      bestDiff = d;
      bestIdx = j;
    }
    if (bestIdx >= 0) {
      matched[i] = sec[bestIdx].content;
      used[bestIdx] = 1;
    }
  }

  return matched;
}

/**
 * 解析网易云 YRC 逐字歌词，输出兼容 ParsedLyric 并附带 words: [{ t, end, txt }]
 */
export function parseYrc(text) {
  const out = [];
  const rows = String(text || '').split(/\r?\n/);
  for (const rawLine of rows) {
    const raw = rawLine.trim();
    if (!raw || raw.startsWith('{')) continue;
    const head = raw.match(/^\[(\d+),(\d+)\](.*)$/);
    if (!head) continue;
    const startMs = parseInt(head[1], 10);
    const lineStart = startMs / 1000;
    const lineDur = parseInt(head[2], 10) / 1000;
    const body = head[3] || '';
    const words = [];
    let re = /\((\d+),(\d+),?-?\d*\)([^(<]*)/g;
    let m;
    let matched = false;
    while ((m = re.exec(body))) {
      matched = true;
      if (!m[3]) continue;
      const wt = parseInt(m[1], 10) / 1000;
      const wd = parseInt(m[2], 10) / 1000;
      words.push({ t: wt, end: wt + wd, txt: m[3] });
    }
    if (!matched) {
      re = /<(\d+),(\d+),?-?\d*>([^<]*)/g;
      while ((m = re.exec(body))) {
        if (!m[3]) continue;
        const wt = lineStart + parseInt(m[1], 10) / 1000;
        const wd = parseInt(m[2], 10) / 1000;
        words.push({ t: wt, end: wt + wd, txt: m[3] });
      }
    }
    const content = words.map(w => w.txt).join('') || body.replace(/^\s+/, '');
    if (!content) continue;
    const mins = Math.floor(startMs / 60000)
      .toString()
      .padStart(2, '0');
    const secs = Math.floor((startMs % 60000) / 1000)
      .toString()
      .padStart(2, '0');
    const cs = Math.floor((startMs % 1000) / 10)
      .toString()
      .padStart(2, '0');
    out.push({
      rawTime: `[${mins}:${secs}.${cs}]`,
      time: lineStart,
      end: lineStart + lineDur,
      content: trimContent(content),
      words: words.length ? words : null,
    });
  }
  out.sort((a, b) => a.time - b.time);
  return out;
}

// regexr.com/6e52n
const extractLrcRegex =
  /^(?<lyricTimestamps>(?:\[.+?\])+)(?!\[)(?<content>.+)$/gm;
const extractTimestampRegex =
  /\[(?<min>\d+):(?<sec>\d+)(?:\.|:)*(?<ms>\d+)*\]/g;

/**
 * @typedef {{time: number, rawTime: string, content: string}} ParsedLyric
 */

/**
 * Parse the lyric string.
 *
 * @param {string} lrc The `lrc` input.
 * @returns {ParsedLyric[]} The parsed lyric.
 * @example parseLyric("[00:00.00] Hello, World!\n[00:00.10] Test\n");
 */
function parseLyric(lrc) {
  /** @type {ParsedLyric[]} */
  const parsedLyrics = [];

  const rawText = String(lrc || '').trim();
  if (!rawText) return parsedLyrics;

  // 解析 LRC 标准 [offset:±ms] 标签：正值表示歌词整体提前显示（时间戳减 offset）
  let offsetSec = 0;
  const offsetMatch = rawText.match(/^\s*\[offset:\s*([+-]?\d+)\s*\]/im);
  if (offsetMatch) {
    offsetSec = parseInt(offsetMatch[1], 10) / 1000;
  }

  for (const line of rawText.matchAll(extractLrcRegex)) {
    const { lyricTimestamps, content } = line.groups;
    const cleaned = trimContent(content);

    for (const timestamp of lyricTimestamps.matchAll(extractTimestampRegex)) {
      const { min, sec, ms } = timestamp.groups;
      const msNum = ms ? Number(ms.padEnd(3, '0').slice(0, 3)) : 0;
      const validCs = Math.floor(msNum / 10)
        .toString()
        .padStart(2, '0');
      const rawTime = `[${min.padStart(2, '0')}:${sec.padStart(2, '0')}.${validCs}]`;
      const time = Math.max(
        0,
        Number(min) * 60 + Number(sec) + msNum / 1000 - offsetSec
      );

      parsedLyrics.push({ rawTime, time, content: cleaned });
    }
  }

  // O(N log N) 稳定排序，替代原 O(N^2) binarySearch + splice 移位
  parsedLyrics.sort((a, b) => a.time - b.time);
  return parsedLyrics;
}

/**
 * @param {string} content
 * @returns {string}
 */
function trimContent(content) {
  let t = content.trim();
  return t.length < 1 ? content : t;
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
    const progress = vm.player.seek(null, false) ?? 0;
    const lines = vm.lyricToShow;
    let low = 0;
    let high = lines.length;
    while (low < high) {
      const mid = (low + high) >>> 1;
      if (lines[mid].time <= progress) low = mid + 1;
      else high = mid;
    }
    const index = low - 1;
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
