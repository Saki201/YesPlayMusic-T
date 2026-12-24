/**
 * Windows 11 Mica / Acrylic / Mica Alt 透明画布浮层挖空协调器
 *
 * 在 Win11 系统材质模式下，WebView2 根画布为透明（alpha = 0）以透出 DWM 原生云母/亚克力；
 * Chromium 对半透明底层执行 backdrop-filter 时会以 SrcOver 叠画，无法遮蔽下方 <main> 文字，
 * 导致预选框/菜单/抽屉出现锐利文字重影。
 * 此处仅在「系统材质且无自定义壁纸」时对 main.main-stage 生成与浮层精确对齐的 evenodd 圆角挖空，
 * 使浮层直接透出真实的 Win11 DWM 材质且零文字重影；自定义壁纸与默认模式下自动跳过。
 */

let hostEl = null;
const cutouts = new Map();
let rafId = 0;
let resizeBound = false;

function isSystemBackdropOnly() {
  if (typeof document === 'undefined') return false;
  const root = document.documentElement;
  const mode = root.getAttribute('data-backdrop') || 'none';
  const hasCustomBg = root.getAttribute('data-custom-bg') === 'true';
  return !hasCustomBg && ['mica', 'acrylic', 'tabbed'].includes(mode);
}

function buildRoundedHole(rect, mainRect, radius) {
  const mainW = mainRect.width;
  const mainH = mainRect.height;
  if (mainW <= 0 || mainH <= 0) return '';

  const left = Math.max(0, rect.left - mainRect.left);
  const top = Math.max(0, rect.top - mainRect.top);
  const right = Math.min(mainW, rect.right - mainRect.left);
  const bottom = Math.min(mainH, rect.bottom - mainRect.top);
  const w = right - left;
  const h = bottom - top;
  if (w <= 0.5 || h <= 0.5) return '';

  const r = Math.max(0, Number(radius) || 0);
  const rTop = rect.top >= mainRect.top - 0.5 ? Math.min(r, w / 2, h / 2) : 0;
  const rBot =
    rect.bottom <= mainRect.bottom + 0.5 ? Math.min(r, w / 2, h / 2) : 0;

  const x0 = +left.toFixed(2);
  const y0 = +top.toFixed(2);
  const x1 = +right.toFixed(2);
  const y1 = +bottom.toFixed(2);
  const rt = +rTop.toFixed(2);
  const rb = +rBot.toFixed(2);

  return [
    `M ${(x0 + rt).toFixed(2)} ${y0}`,
    `H ${(x1 - rt).toFixed(2)}`,
    rt > 0 ? `A ${rt} ${rt} 0 0 1 ${x1} ${(y0 + rt).toFixed(2)}` : '',
    `V ${(y1 - rb).toFixed(2)}`,
    rb > 0 ? `A ${rb} ${rb} 0 0 1 ${(x1 - rb).toFixed(2)} ${y1}` : '',
    `H ${(x0 + rb).toFixed(2)}`,
    rb > 0 ? `A ${rb} ${rb} 0 0 1 ${x0} ${(y1 - rb).toFixed(2)}` : '',
    `V ${(y0 + rt).toFixed(2)}`,
    rt > 0 ? `A ${rt} ${rt} 0 0 1 ${(x0 + rt).toFixed(2)} ${y0}` : '',
    'Z',
  ]
    .filter(Boolean)
    .join(' ');
}

function isViewportHidden() {
  return (
    typeof document !== 'undefined' &&
    (document.hidden ||
      (typeof window !== 'undefined' &&
        (window.innerWidth <= 0 || window.innerHeight <= 0)))
  );
}

function applyMaskNow() {
  if (!hostEl) return;
  if (cutouts.size === 0 || !isSystemBackdropOnly()) {
    if (hostEl.style.clipPath) {
      hostEl.style.clipPath = '';
    }
    return;
  }
  if (isViewportHidden()) return;

  const mainRect = hostEl.getBoundingClientRect();
  const mainW = +mainRect.width.toFixed(2);
  const mainH = +mainRect.height.toFixed(2);
  if (mainW <= 0 || mainH <= 0) {
    hostEl.style.clipPath = '';
    return;
  }

  const holes = [];
  for (const [id, entry] of cutouts.entries()) {
    if (!entry.el || !entry.el.isConnected) {
      entry.ro?.disconnect?.();
      cutouts.delete(id);
      continue;
    }
    // 主区域的裁剪也作用于其子树，内嵌浮层不能在自身位置挖空。
    if (hostEl.contains(entry.el)) continue;
    const rect = entry.el.getBoundingClientRect();
    if (rect.width <= 0.5 || rect.height <= 0.5) continue;
    const sub = buildRoundedHole(rect, mainRect, entry.radius);
    if (sub) holes.push(sub);
  }

  if (holes.length === 0) {
    if (hostEl.style.clipPath) {
      hostEl.style.clipPath = '';
    }
    return;
  }

  const outer = `M 0 0 H ${mainW} V ${mainH} H 0 Z`;
  hostEl.style.clipPath = `path(evenodd, "${outer} ${holes.join(' ')}")`;
}

function scheduleRefresh() {
  if (rafId) return;
  rafId = requestAnimationFrame(() => {
    rafId = 0;
    applyMaskNow();
  });
}

function onWindowResize() {
  if (isViewportHidden()) return;
  scheduleRefresh();
}

function syncWindowListeners() {
  if (typeof window === 'undefined') return;
  if (cutouts.size > 0 && !resizeBound) {
    window.addEventListener('resize', onWindowResize, { passive: true });
    resizeBound = true;
  } else if (cutouts.size === 0 && resizeBound) {
    window.removeEventListener('resize', onWindowResize);
    resizeBound = false;
  }
}

export function setBackdropMaskHost(el) {
  if (hostEl && hostEl !== el && hostEl.style.clipPath) {
    hostEl.style.clipPath = '';
  }
  hostEl = el || null;
  applyMaskNow();
}

export function observeBackdropCutout(id, el, radius = 12) {
  if (!id || !el) return;
  const prev = cutouts.get(id);
  if (prev) {
    prev.ro?.disconnect?.();
  }
  let ro = null;
  if (typeof ResizeObserver !== 'undefined') {
    ro = new ResizeObserver(() => scheduleRefresh());
    ro.observe(el);
  }
  cutouts.set(id, { el, radius, ro });
  syncWindowListeners();
  applyMaskNow();
}

export function unobserveBackdropCutout(id) {
  const prev = cutouts.get(id);
  if (prev) {
    prev.ro?.disconnect?.();
    cutouts.delete(id);
  }
  syncWindowListeners();
  applyMaskNow();
}

export function refreshBackdropMask(immediate = false) {
  if (immediate) {
    if (rafId) {
      cancelAnimationFrame(rafId);
      rafId = 0;
    }
    applyMaskNow();
  } else {
    scheduleRefresh();
  }
}

export function createBackdropMaskTracker(
  id,
  defaultDurationMs = 260,
  radius = 0
) {
  let maskTrackRaf = 0;

  const stop = () => {
    if (maskTrackRaf) {
      cancelAnimationFrame(maskTrackRaf);
      maskTrackRaf = 0;
    }
  };

  const start = (durationMs = defaultDurationMs) => {
    stop();
    const endAt = performance.now() + durationMs;
    const tick = now => {
      refreshBackdropMask(true);
      if (now < endAt) {
        maskTrackRaf = requestAnimationFrame(tick);
      } else {
        maskTrackRaf = 0;
      }
    };
    maskTrackRaf = requestAnimationFrame(tick);
  };

  return {
    start,
    stop,
    enter(el, cornerRadius = radius) {
      if (!el) return;
      observeBackdropCutout(id, el, cornerRadius);
      start(defaultDurationMs);
    },
    afterEnter() {
      stop();
      refreshBackdropMask(true);
    },
    leave() {
      start(defaultDurationMs);
    },
    afterLeave() {
      stop();
      unobserveBackdropCutout(id);
    },
    dispose() {
      stop();
      unobserveBackdropCutout(id);
    },
  };
}
