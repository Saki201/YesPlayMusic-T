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

  const used = new Array(sec.length).fill(false);

  // Pass 1: 精确时间匹配（同轴 yrc+ytlrc / lrc+tlyric 几乎 100% 在此命中）
  for (let i = 0; i < main.length; i++) {
    const l = main[i];
    let bestIdx = -1;
    let bestDiff = 0.026;
    for (let j = 0; j < sec.length; j++) {
      if (used[j]) continue;
      const d = Math.abs(sec[j].time - l.time);
      if (d < bestDiff || (sec[j].rawTime === l.rawTime && bestIdx === -1)) {
        bestDiff = d;
        bestIdx = j;
      }
    }
    if (bestIdx >= 0) {
      matched[i] = sec[bestIdx].content;
      used[bestIdx] = true;
    }
  }

  // Pass 2: 跨轴兜底（仅存在 yrc + 旧 tlyric 时），最近邻唯一匹配且不越界抢邻句
  const TOLERANCE = 0.8;
  for (let i = 0; i < main.length; i++) {
    if (matched[i] !== null) continue;
    const l = main[i];
    const prevTime = i > 0 ? main[i - 1].time : -Infinity;
    const nextTime = i + 1 < main.length ? main[i + 1].time : Infinity;
    let bestIdx = -1;
    let bestDiff = TOLERANCE;
    for (let j = 0; j < sec.length; j++) {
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
      used[bestIdx] = true;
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
  /**
   * A sorted list of parsed lyric and its timestamp.
   *
   * @type {ParsedLyric[]}
   * @see binarySearch
   */
  const parsedLyrics = [];

  /**
   * Find the appropriate index to push our parsed lyric.
   * @param {ParsedLyric} lyric
   */
  const binarySearch = lyric => {
    let time = lyric.time;

    let low = 0;
    let high = parsedLyrics.length - 1;

    while (low <= high) {
      const mid = Math.floor((low + high) / 2);
      const midTime = parsedLyrics[mid].time;
      if (midTime === time) {
        return mid;
      } else if (midTime < time) {
        low = mid + 1;
      } else {
        high = mid - 1;
      }
    }

    return low;
  };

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

      /** @type {ParsedLyric} */
      const parsedLyric = { rawTime, time, content: trimContent(content) };
      parsedLyrics.splice(binarySearch(parsedLyric), 0, parsedLyric);
    }
  }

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
