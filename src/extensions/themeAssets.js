const formats = {
  woff2: 'font/woff2',
  png: 'image/png',
  jpg: 'image/jpeg',
  jpeg: 'image/jpeg',
  webp: 'image/webp',
};
const limits = {
  font: [1024, 0],
  background: [2048, 4096],
  texture: [512, 1024],
  icon: [128, 512],
};
const totalLimit = 3 * 1024 * 1024;
function invalid(reason) {
  throw new Error('INVALID_MANIFEST: 主题资源' + reason);
}

export function assetEntries(assets) {
  const entries = new Map();
  if (assets == null) return entries;
  if (
    typeof assets !== 'object' ||
    Array.isArray(assets) ||
    Object.keys(assets).some(
      key => !['font', 'background', 'texture', 'icons'].includes(key)
    )
  )
    invalid('字段非法');
  const { icons = {} } = assets;
  if (
    !icons ||
    typeof icons !== 'object' ||
    Array.isArray(icons) ||
    Object.keys(icons).length > 64
  )
    invalid('图标清单非法');
  function add(kind, path) {
    if (
      typeof path !== 'string' ||
      !path.startsWith('assets/') ||
      path.length > 240 ||
      /[\\:]/.test(path) ||
      Array.from(path).some(char => char < ' ' || char.charCodeAt(0) === 127) ||
      path.split('/').some(part => !part || part === '.' || part === '..')
    )
      invalid('路径非法');
    const ext = path.split('.').pop().toLowerCase();
    if (
      !Object.hasOwn(formats, ext) ||
      (kind === 'font') !== (ext === 'woff2') ||
      (kind === 'icon' && !['webp', 'png'].includes(ext))
    )
      invalid('格式非法');
    entries.set(path, { kind, mime: formats[ext] });
  }
  for (const kind of ['font', 'background', 'texture'])
    if (assets[kind] != null) add(kind, assets[kind]);
  for (const [name, path] of Object.entries(icons)) {
    if (!/^[a-z][a-z0-9-]{0,47}$/.test(name)) invalid('图标名称非法');
    add('icon', path);
  }
  return entries;
}

// 先从文件头读取尺寸，在创建任何图片或字体对象前限定解码预算。
function dimensions(data, mime) {
  const tag = offset =>
    String.fromCharCode(
      ...new Uint8Array(data.buffer, data.byteOffset + offset, 4)
    );
  if (
    mime === 'image/png' &&
    data.byteLength >= 33 &&
    data.getUint32(0) === 0x89504e47 &&
    data.getUint32(4) === 0x0d0a1a0a &&
    tag(12) === 'IHDR'
  )
    return [data.getUint32(16), data.getUint32(20)];
  if (
    mime === 'image/webp' &&
    data.byteLength >= 30 &&
    tag(0) === 'RIFF' &&
    tag(8) === 'WEBP'
  ) {
    if (tag(12) === 'VP8X')
      return [24, 27].map(
        i => 1 + data.getUint16(i, true) + data.getUint8(i + 2) * 65536
      );
    if (tag(12) === 'VP8L' && data.getUint8(20) === 0x2f) {
      const packed = data.getUint32(21, true);
      return [1 + (packed & 16383), 1 + ((packed >>> 14) & 16383)];
    }
    if (
      tag(12) === 'VP8 ' &&
      data.getUint16(23) === 0x9d01 &&
      data.getUint8(25) === 0x2a
    )
      return [26, 28].map(i => data.getUint16(i, true) & 16383);
  }
  if (
    mime === 'image/jpeg' &&
    data.byteLength >= 12 &&
    data.getUint16(0) === 0xffd8
  ) {
    let pos = 2;
    while (pos + 9 <= data.byteLength && data.getUint8(pos) === 255) {
      const marker = data.getUint8(pos + 1);
      if (marker === 255) {
        pos++;
        continue;
      }
      const length = data.getUint16(pos + 2);
      if (length < 2 || pos + length + 2 > data.byteLength || marker === 0xda)
        break;
      if ([0xc0, 0xc1, 0xc2].includes(marker) && length >= 8)
        return [data.getUint16(pos + 7), data.getUint16(pos + 5)];
      pos += 2 + length;
    }
  }
  return [0, 0];
}

function validateBytes(bytes, { kind, mime }, remaining) {
  const [kb, side] = limits[kind];
  if (!bytes?.length || bytes.length > Math.min(remaining, kb * 1024))
    invalid('缺失或过大');
  const data = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  if (kind === 'font') {
    if (
      bytes.length <= 48 ||
      data.getUint32(0) !== 0x774f4632 ||
      data.getUint32(8) !== bytes.length ||
      !data.getUint16(12) ||
      !data.getUint32(16) ||
      data.getUint32(16) > 8 * 1024 * 1024 ||
      !data.getUint32(20) ||
      data.getUint32(20) > bytes.length - 48
    )
      invalid('字体头损坏');
  } else if (dimensions(data, mime).some(n => n < 1 || n > side))
    invalid('图片格式或尺寸非法');
  return remaining - bytes.length;
}

export function encodeThemeAssets(assets, files) {
  const packed = {};
  let remaining = totalLimit;
  for (const [path, spec] of assetEntries(assets)) {
    const bytes = files[path];
    remaining = validateBytes(bytes, spec, remaining);
    let raw = '';
    for (let i = 0; i < bytes.length; i += 16384)
      raw += String.fromCharCode(...bytes.subarray(i, i + 16384));
    packed[path] = btoa(raw);
  }
  return packed;
}

// 仅宿主生成的 blob 地址进入样式，文件名和第三方字符串不会插入选择器。
export function mountThemeAssets(root, platform, assets, packed) {
  const urls = new Map();
  const style = document.createElement('style');
  function dispose() {
    style.remove();
    for (const url of urls.values()) URL.revokeObjectURL(url);
    urls.clear();
  }
  try {
    let remaining = totalLimit;
    for (const [path, spec] of assetEntries(assets)) {
      const encoded = packed?.[path];
      if (
        typeof encoded !== 'string' ||
        encoded.length > Math.ceil(remaining / 3) * 4
      )
        invalid('内容缺失或过大');
      const raw = atob(encoded);
      const bytes = new Uint8Array(raw.length);
      for (let i = 0; i < raw.length; i++) bytes[i] = raw.charCodeAt(i);
      remaining = validateBytes(bytes, spec, remaining);
      urls.set(
        path,
        URL.createObjectURL(new Blob([bytes], { type: spec.mime }))
      );
    }
    const rules = [];
    const url = path => 'url("' + urls.get(path) + '")';
    if (assets.font) {
      const family = 'YpmPack-' + platform;
      rules.push(
        '@font-face{font-family:' +
          family +
          ';src:' +
          url(assets.font) +
          ' format("woff2");font-display:swap}',
        root +
          ' [data-theme-surface] {--app-font-family:' +
          family +
          ',Barlow,system-ui,sans-serif;font-family:var(--app-font-family)}',
        root +
          ' #app :is(.ext-host-bar,.ext-panel) {--app-font-family:system-ui,sans-serif;font-family:var(--app-font-family)}'
      );
    }
    if (assets.background)
      rules.push(
        root +
          ' [data-theme-surface]:not(:has(> .app-bg-layer))::before {content:"";position:fixed;inset:0;pointer-events:none;background:' +
          url(assets.background) +
          ' center / cover no-repeat;opacity:var(--theme-background-opacity,0.25)}'
      );
    if (assets.texture)
      rules.push(
        root +
          ' [data-theme-surface]:not(:has(> .app-bg-layer))::after {content:"";position:fixed;inset:0;pointer-events:none;background:' +
          url(assets.texture) +
          ' repeat;opacity:var(--theme-texture-opacity,0.12)}'
      );
    for (const [name, path] of Object.entries(assets.icons || {})) {
      const selector =
        root +
        ' #app .svg-icon[data-icon="' +
        name +
        '"]:not(.ext-host-bar *, .win-controls *, .ext-panel *)';
      rules.push(
        selector +
          '{background:currentColor;mask:' +
          url(path) +
          ' center / contain no-repeat}',
        selector + ' > use {display:none}'
      );
    }
    style.setAttribute('data-ypm-theme-assets', platform);
    style.textContent = rules.join('\n');
    document.head.appendChild(style);
    return dispose;
  } catch (error) {
    dispose();
    throw error;
  }
}
