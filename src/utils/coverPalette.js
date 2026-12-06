// Pear Wall 封面四象限柔雾取色引擎
// 从封面提取 4 组柔和深色系主色调驱动播放页流体网格，兼顾生命力与白色文字高对比度

const MAX_CACHE = 48;
const paletteCache = new Map();

const DEFAULT_PALETTE = Object.freeze({
  base: '#0d1320',
  c1: 'rgba(58, 99, 181, 0.72)',
  c2: 'rgba(84, 72, 168, 0.62)',
  c3: 'rgba(34, 118, 146, 0.58)',
  c4: 'rgba(42, 62, 112, 0.68)',
  glow: 'rgba(58, 99, 181, 0.36)',
});

function clamp(v, min, max) {
  return Math.max(min, Math.min(max, v));
}

function rgbToHsl(r, g, b) {
  const rn = r / 255;
  const gn = g / 255;
  const bn = b / 255;
  const max = Math.max(rn, gn, bn);
  const min = Math.min(rn, gn, bn);
  let h = 0;
  let s = 0;
  const l = (max + min) / 2;
  if (max !== min) {
    const d = max - min;
    s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
    switch (max) {
      case rn:
        h = (gn - bn) / d + (gn < bn ? 6 : 0);
        break;
      case gn:
        h = (bn - rn) / d + 2;
        break;
      default:
        h = (rn - gn) / d + 4;
        break;
    }
    h *= 60;
  }
  return [h, s * 100, l * 100];
}

function hslToRgb(h, s, l) {
  const hh = ((h % 360) + 360) % 360;
  const sn = clamp(s, 0, 100) / 100;
  const ln = clamp(l, 0, 100) / 100;
  const c = (1 - Math.abs(2 * ln - 1)) * sn;
  const x = c * (1 - Math.abs(((hh / 60) % 2) - 1));
  const m = ln - c / 2;
  let r = 0;
  let g = 0;
  let b = 0;
  if (hh < 60) {
    r = c;
    g = x;
  } else if (hh < 120) {
    r = x;
    g = c;
  } else if (hh < 180) {
    g = c;
    b = x;
  } else if (hh < 240) {
    g = x;
    b = c;
  } else if (hh < 300) {
    r = x;
    b = c;
  } else {
    r = c;
    b = x;
  }
  return [
    Math.round((r + m) * 255),
    Math.round((g + m) * 255),
    Math.round((b + m) * 255),
  ];
}

function hslRgba(h, s, l, a) {
  const [r, g, b] = hslToRgb(h, s, l);
  return `rgba(${r}, ${g}, ${b}, ${a})`;
}

function hslHex(h, s, l) {
  const [r, g, b] = hslToRgb(h, s, l);
  return `#${[r, g, b].map(v => v.toString(16).padStart(2, '0')).join('')}`;
}

function buildMeshPalette(quadrants) {
  // 对 4 象限色值做柔雾丝绒归一化：限制亮度避免白底过曝、补足微弱色差赋予流动层次
  const hsls = quadrants.map(([r, g, b]) => rgbToHsl(r, g, b));
  const primary = hsls.reduce(
    (best, cur) => (cur[1] > best[1] ? cur : best),
    hsls[0]
  );
  const baseHue = primary[0];
  const baseSat = clamp(primary[1] * 0.55, 16, 44);
  const base = hslHex(baseHue, baseSat, 9.5);

  const normalizeOrb = (hsl, idx) => {
    let [h, s, l] = hsl;
    if (s < 14) {
      // 低饱和灰白封面：借主色相做柔和偏移，避免死灰一块
      h = (baseHue + (idx - 1.5) * 22 + 360) % 360;
      s = 26 + (idx % 2) * 10;
    } else {
      const hueDiff = Math.abs(((h - baseHue + 540) % 360) - 180);
      if (hueDiff < 12 && idx % 2 === 1) {
        h = (h + (idx === 1 ? 18 : -20) + 360) % 360;
      }
      s = clamp(s * 0.85, 28, 64);
    }
    l = clamp(l * 0.62 + 12, 24, 44);
    const alphas = [0.76, 0.68, 0.62, 0.7];
    return hslRgba(h, s, l, alphas[idx] ?? 0.66);
  };

  return {
    base,
    c1: normalizeOrb(hsls[0], 0),
    c2: normalizeOrb(hsls[1], 1),
    c3: normalizeOrb(hsls[2], 2),
    c4: normalizeOrb(hsls[3], 3),
    glow: hslRgba(
      baseHue,
      clamp(primary[1], 24, 62),
      clamp(primary[2], 32, 54),
      0.38
    ),
  };
}

function fallbackPaletteFromSeed(seedStr) {
  const str = String(seedStr || '');
  if (!str) return DEFAULT_PALETTE;
  let hash = 2166136261;
  for (let i = 0; i < str.length; i++) {
    hash ^= str.charCodeAt(i);
    hash = Math.imul(hash, 16777619);
  }
  const h = Math.abs(hash) % 360;
  return {
    base: hslHex(h, 28, 9.5),
    c1: hslRgba(h, 48, 36, 0.74),
    c2: hslRgba((h + 28) % 360, 44, 32, 0.66),
    c3: hslRgba((h + 332) % 360, 40, 30, 0.62),
    c4: hslRgba((h + 14) % 360, 36, 26, 0.68),
    glow: hslRgba(h, 46, 42, 0.36),
  };
}

function sampleImageQuadrants(img) {
  const size = 24;
  const canvas = document.createElement('canvas');
  canvas.width = size;
  canvas.height = size;
  const ctx = canvas.getContext('2d', { willReadFrequently: true });
  if (!ctx) return null;
  ctx.drawImage(img, 0, 0, size, size);
  const { data } = ctx.getImageData(0, 0, size, size);
  const sums = [
    [0, 0, 0, 0],
    [0, 0, 0, 0],
    [0, 0, 0, 0],
    [0, 0, 0, 0],
  ];
  const half = size / 2;
  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      const idx = (y * size + x) * 4;
      const a = data[idx + 3];
      if (a < 24) continue;
      const r = data[idx];
      const g = data[idx + 1];
      const b = data[idx + 2];
      // 给具有一定饱和度的像素略高权重，避免大片白边/黑边吞掉主题色
      const max = Math.max(r, g, b);
      const min = Math.min(r, g, b);
      const weight = 1 + ((max - min) / 255) * 1.8;
      const q = (y >= half ? 2 : 0) + (x >= half ? 1 : 0);
      sums[q][0] += r * weight;
      sums[q][1] += g * weight;
      sums[q][2] += b * weight;
      sums[q][3] += weight;
    }
  }
  return sums.map(([r, g, b, w]) =>
    w > 0 ? [r / w, g / w, b / w] : [48, 72, 128]
  );
}

function putCache(key, palette) {
  if (paletteCache.size >= MAX_CACHE) {
    const firstKey = paletteCache.keys().next().value;
    if (firstKey !== undefined) paletteCache.delete(firstKey);
  }
  paletteCache.set(key, palette);
}

export function getDefaultCoverPalette() {
  return DEFAULT_PALETTE;
}

export function peekCoverPalette(url) {
  if (!url) return null;
  return paletteCache.get(url) || null;
}

export function extractCoverPalette(url, seedKey = '') {
  if (!url || typeof window === 'undefined' || typeof Image === 'undefined') {
    return Promise.resolve(fallbackPaletteFromSeed(seedKey));
  }
  const cached = paletteCache.get(url);
  if (cached) return Promise.resolve(cached);

  return new Promise(resolve => {
    const img = new Image();
    img.crossOrigin = 'anonymous';
    img.decoding = 'async';
    let settled = false;
    const finish = palette => {
      if (settled) return;
      settled = true;
      putCache(url, palette);
      resolve(palette);
    };
    const timer = setTimeout(() => {
      finish(fallbackPaletteFromSeed(seedKey || url));
    }, 2200);

    img.onload = () => {
      clearTimeout(timer);
      try {
        const quads = sampleImageQuadrants(img);
        if (quads) {
          finish(buildMeshPalette(quads));
          return;
        }
      } catch {
        // 跨域未返回 ACAO 头时安全降级为基于封面的稳定柔和色板
      }
      finish(fallbackPaletteFromSeed(seedKey || url));
    };
    img.onerror = () => {
      clearTimeout(timer);
      finish(fallbackPaletteFromSeed(seedKey || url));
    };
    img.src = url;
  });
}
