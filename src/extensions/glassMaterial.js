import { validateThemeV2 } from './themeV2';

export function readGlassQuality() {
  try {
    const value = localStorage.getItem('ypm.glassQuality');
    if (['high', 'off', 'standard'].includes(value)) return value;
  } catch {
    // 隐私浏览模式下依然可以加载主题。
  }
  return 'theme';
}

export function glassQuality(material, preference, platform) {
  if (!material) return 'off';
  const target = preference === 'theme' ? material.quality : preference;
  if (target === 'off') return 'off';
  return target === 'high' && platform === 'desktop' ? 'high' : 'standard';
}

export function compileMaterial(root, material, preference, platform) {
  validateThemeV2({ material });
  const quality = glassQuality(material, preference, platform);
  const mobile = platform === 'mobile';
  const bar = root + ' #app .ext-shell-bar.is-' + platform;
  const dock = mobile
    ? '.mobile-tabbar'
    : '.theme-dock,.surface-nav,:where(.has-surface > .queue-overlay) > .queue-drawer,:where(.has-surface > .dl-overlay) > .dl-drawer';
  const targets =
    root +
    ' #app :is(' +
    dock +
    ',.ext-glass,.ext-shell-bar.is-' +
    platform +
    ')';
  const navigation = root + ' #app.has-surface .surface-nav';
  const opaque =
    targets +
    (mobile ? '' : ',' + navigation) +
    '{background:var(--color-solid-bg) !important;backdrop-filter:none !important;box-shadow:none !important}';
  if (quality === 'off') return opaque;
  const blur = material.blur ?? 15;
  const saturation = material.saturation ?? 1.35;
  const edge = material.highlight ?? 0.65;
  const amount = (material.opacity ?? 0.8) * 100;
  const baseFilter = 'blur(' + blur + 'px) saturate(' + saturation + ')';
  return (
    targets +
    '{' +
    'background-color:color-mix(in srgb,var(--ypm-plugin-surface,var(--color-navbar-bg)) ' +
    amount +
    '%, transparent) !important;' +
    'background-image:linear-gradient(154deg,rgba(255,255,255,' +
    edge * 0.23 +
    '),transparent 42%,rgba(165,205,255,' +
    edge * 0.14 +
    ')),linear-gradient(var(--glass-tint,var(--ypm-panel-tint,transparent)),transparent) !important;' +
    'box-shadow:inset 0 1px 0 rgba(255,255,255,' +
    edge +
    '),inset 0 -1px 1px rgba(224,238,255,' +
    edge * 0.46 +
    '),0 8px 28px #151c3522 !important;' +
    'backdrop-filter:' +
    baseFilter +
    ' !important;}' +
    (quality === 'high' && !mobile
      ? navigation +
        '{backdrop-filter:' +
        baseFilter +
        ' var(--ypm-lens, ) !important;}'
      : '') +
    bar +
    '{--glass-tint:var(--ypm-control-tint,transparent);border-radius:' +
    (material.radius ?? 34) +
    'px !important;' +
    (quality === 'high'
      ? 'backdrop-filter:' + baseFilter + ' var(--ypm-lens, ) !important;'
      : '') +
    '}' +
    '@media (prefers-reduced-transparency:reduce),(forced-colors:active){' +
    opaque +
    '}' +
    '@supports not (backdrop-filter:blur(1px)){' +
    opaque +
    '}'
  );
}

// 将倒角区域的内法线编码成两通道位移图。仅大小或材质变化时重建。
export function paintDisplacement(bytes, w, h, radius, bevel) {
  const r = Math.min(radius, w / 2, h / 2);
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const px = x + 0.5 - w / 2,
        py = y + 0.5 - h / 2;
      const u = Math.abs(px) - w / 2 + r,
        v = Math.abs(py) - h / 2 + r;
      const dx = Math.max(0, u),
        dy = Math.max(0, v);
      const size = Math.sqrt(dx * dx + dy * dy);
      const d = size + Math.min(Math.max(u, v), 0) - r;
      const t = Math.max(0, Math.min(1, 1 + d / bevel));
      const a = t * t * (3 - 2 * t) * 127.5;
      const i = (y * w + x) * 4;
      bytes[i] = 127.5 - a * Math.sign(px) * (size ? dx / size : Number(u > v));
      bytes[i + 1] =
        127.5 - a * Math.sign(py) * (size ? dy / size : Number(v >= u));
      bytes[i + 3] = 255;
    }
  }
  return bytes;
}
