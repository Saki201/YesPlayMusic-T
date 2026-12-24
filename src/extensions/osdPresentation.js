import defaults from '../../contracts/plugins/osd.v3.json';

export const defaultOsd = Object.freeze(defaults);

const fonts = {
  serif: 'Georgia, SimSun, serif',
  system: 'system-ui, sans-serif',
  mono: 'Consolas, monospace',
  sans: 'Barlow, "Microsoft YaHei", sans-serif',
  rounded: 'ui-rounded, "Microsoft YaHei", sans-serif',
};

const choices = {
  order: ['primary-first', 'secondary-first'],
  align: ['user', 'left', 'center', 'right'],
  layout: ['user', 'single', 'double'],
  font: ['user', ...Object.keys(fonts)],
  motion: ['none', 'fade', 'rise', 'zoom'],
  curve: ['linear', 'ease', 'ease-in', 'ease-out', 'ease-in-out'],
};

const bounds = {
  gap: [0, 20],
  sizePercent: [60, 150],
  subSizePercent: [35, 100],
  weight: [100, 900],
  subWeight: [100, 900],
  subOpacity: [20, 100],
  durationMs: [0, 900],
  angle: [0, 360],
};

function isColor(value) {
  return typeof value === 'string' && /^#[a-f0-9]{6}$/i.test(value);
}

function validField(name, value) {
  if (Object.hasOwn(choices, name)) return choices[name].includes(value);
  if (Object.hasOwn(bounds, name)) {
    const [min, max] = bounds[name];
    return Number.isInteger(value) && value >= min && value <= max;
  }
  return (
    ['start', 'end', 'base', 'preview'].includes(name) &&
    (value === 'user' || isColor(value))
  );
}

// 只传递纯数据。主窗口已校验的包仍须在歌词窗口独立校验。
export function validateOsd(input) {
  if (
    !input ||
    typeof input !== 'object' ||
    Array.isArray(input) ||
    !Object.entries(input).every(([name, value]) => validField(name, value))
  )
    throw new Error('INVALID_MANIFEST: 桌面歌词模板参数无效');
  return input;
}

export function osdMessage(tokens, dark, osd) {
  const get = key =>
    (dark ? tokens['dark.osd.' + key] : null) ?? tokens['osd.' + key];
  const start = get('start');
  const end = get('end');
  const font = get('font');
  const message = {};
  if (isColor(start)) message.start = start;
  if (isColor(end)) message.end = end;
  if (typeof font === 'string' && Object.hasOwn(fonts, font))
    message.font = font;
  if (osd != null) message.osd = { ...validateOsd(osd) };
  return message;
}

export function readOsdMessage(data) {
  if (!data || typeof data !== 'object' || Array.isArray(data)) return null;
  const legacy = osdMessage(
    {
      'osd.start': data.start,
      'osd.end': data.end,
      'osd.font': data.font,
    },
    false
  );
  let osd = defaultOsd;
  if (Object.hasOwn(data, 'osd')) {
    try {
      osd = { ...defaultOsd, ...validateOsd(data.osd) };
    } catch {
      return null;
    }
  }
  const resolve = key => (osd[key] === 'user' ? legacy[key] : osd[key]);
  const colors = [resolve('start'), resolve('end')].filter(isColor);
  const font = resolve('font');
  return { colors, font: font ? fonts[font] : '', osd };
}

// 字号、单双行和对齐方式是临时投影，绝不覆盖用户的原始设置。
export function osdMetrics(osd, fontSize, layoutMode, alignMode) {
  const align = osd.align === 'user' ? alignMode : osd.align;
  const layout = osd.layout === 'user' ? layoutMode : osd.layout;
  const primary = Math.round((fontSize * osd.sizePercent) / 100);
  const secondary = Math.round((primary * osd.subSizePercent) / 100);
  const single = layout === 'single';
  const secondHeight = single
    ? 0
    : osd.gap + ((primary * osd.subSizePercent) / 100) * 1.3;
  const height = Math.ceil(38 + primary * 1.35 + secondHeight + 12) + 8;
  return {
    align,
    layout,
    primary,
    secondary,
    height: Math.max(height, single ? 84 : 100),
  };
}

export function applyOsdPresentation(root, osd) {
  const set = (name, value) => root.style.setProperty(name, value);
  root.dataset.motion = osd.motion;
  root.style.gap = osd.gap + 'px';
  set('--osd-main-order', osd.order === 'primary-first' ? '0' : '1');
  set('--osd-sub-order', osd.order === 'primary-first' ? '1' : '0');
  set('--osd-main-weight', String(osd.weight));
  set('--osd-sub-weight', String(osd.subWeight));
  set('--osd-sub-opacity', String(osd.subOpacity / 100));
  set('--osd-duration', osd.durationMs + 'ms');
  set('--osd-curve', osd.curve);
  for (const key of ['base', 'preview']) {
    const variable = '--osd-' + key;
    if (osd[key] === 'user') root.style.removeProperty(variable);
    else set(variable, osd[key]);
  }
}
