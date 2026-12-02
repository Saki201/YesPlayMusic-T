export function lyricParser(lrc) {
  const yrcRaw =
    (typeof lrc?.yrc === 'string' ? lrc.yrc : lrc?.yrc?.lyric) || '';
  const yrcLines = yrcRaw ? parseYrc(yrcRaw) : [];
  const tlyricRaw = lrc?.tlyric?.lyric || lrc?.ytlrc?.lyric || '';
  return {
    lyric: yrcLines.length ? yrcLines : parseLyric(lrc?.lrc?.lyric || ''),
    tlyric: parseLyric(tlyricRaw),
    romalyric: parseLyric(lrc?.romalrc?.lyric || ''),
    lyricuser: lrc.lyricUser,
    transuser: lrc.transUser,
    hasYrc: yrcLines.length > 0,
  };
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
    const lineStart = parseInt(head[1], 10) / 1000;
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
    const mins = Math.floor(lineStart / 60)
      .toString()
      .padStart(2, '0');
    const secs = Math.floor(lineStart % 60)
      .toString()
      .padStart(2, '0');
    const cs = Math.floor((lineStart % 1) * 100)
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

  for (const line of lrc.trim().matchAll(extractLrcRegex)) {
    const { lyricTimestamps, content } = line.groups;

    for (const timestamp of lyricTimestamps.matchAll(extractTimestampRegex)) {
      const { min, sec, ms } = timestamp.groups;
      const validMs = ms?.slice(0, 2) ?? '00';
      const rawTime = `[${min}:${sec}.${validMs}]`;
      const time = Number(min) * 60 + Number(sec) + Number(validMs) * 0.01;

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
