import schema from '../../contracts/plugins/surface.v3.json';

const patterns = Object.fromEntries(
  Object.entries(schema.patterns).map(([name, source]) => [
    name,
    new RegExp(source, 'u'),
  ])
);
const functions = new RegExp(schema.patterns.func, 'gu');
const properties = new Set(schema.properties);

function validStyle(text) {
  if (text.includes('/*') || text.includes('*/')) return false;
  for (const [, name] of text.matchAll(functions))
    if (!schema.functions.includes(name)) return false;
  return text.split(';').every(declaration => {
    const [prop, value, extra] = declaration.split(':');
    return (
      value?.trim() &&
      extra === undefined &&
      (properties.has(prop) || patterns.property.test(prop)) &&
      (prop !== 'content' || value === '""')
    );
  });
}

// 两端读取相同的字段表。带 ! 的字段必填，三元组表示有上下限的数组。
function accepts(value, rule) {
  if (Array.isArray(rule)) {
    if (typeof rule[1] !== 'number') return rule.includes(value);
    return (
      Array.isArray(value) &&
      value.length >= rule[1] &&
      value.length <= rule[2] &&
      value.every(item => accepts(item, rule[0]))
    );
  }
  if (typeof rule === 'number')
    return Number.isInteger(value) && value >= 0 && value <= rule;
  if (rule === 'bool') return typeof value === 'boolean';
  if (rule === 'action') return schema.actions.includes(value);
  if (Object.hasOwn(patterns, rule))
    return (
      typeof value === 'string' &&
      patterns[rule].test(value) &&
      (rule !== 'style' || validStyle(value))
    );
  const fields = schema.types[rule];
  if (!fields || !value || typeof value !== 'object' || Array.isArray(value))
    return false;
  for (const key of Object.keys(fields))
    if (key.endsWith('!') && !Object.hasOwn(value, key.slice(0, -1)))
      return false;
  return Object.entries(value).every(([key, field]) => {
    if (key.endsWith('!')) return false;
    const name = Object.hasOwn(fields, key) ? key : key + '!';
    return Object.hasOwn(fields, name) && accepts(field, fields[name]);
  });
}

export function preferenceKey(profile, pluginId) {
  return 'ypm.surface.' + profile + ':' + pluginId;
}

export function validateSurface(surface, slot, manifest) {
  if (
    slot !== 'client.navigation' ||
    manifest?.manifestVersion !== 3 ||
    !manifest.permissions?.includes('ui.layout.replace') ||
    !accepts(surface, 'surface')
  )
    throw new Error('INVALID_MANIFEST: 桌面主题布局或样式不合法');
  if (new Set(surface.groups.map(g => g.id)).size !== surface.groups.length)
    throw new Error('INVALID_MANIFEST: 导航分组 ID 重复');
  const actions = surface.groups.flatMap(group =>
    group.items.map(item => item.action)
  );
  if (
    !actions.includes('home') ||
    (!surface.preferences &&
      !actions.includes('settings') &&
      !actions.includes('preferences')) ||
    (actions.includes('fm') &&
      !(manifest.grantedPermissions ?? manifest.permissions).includes(
        'playback.control'
      ))
  )
    throw new Error('INVALID_MANIFEST: 缺少主页、设置入口或播放权限');
}

export function validateRules(rules) {
  if (!accepts(rules, schema.types.surface['rules!']))
    throw new Error('INVALID_MANIFEST: 桌面样式规则不合法');
}

export function compileSurface(surface, root = ' #app.has-surface') {
  // 每条规则只有一个相对选择器。宿主的授权对话框挂在 body，打开期间停用所有外部布局样式。
  return surface.rules
    .map(({ selector, style, mode, media, target }) => {
      const scope =
        "html[data-mobile='false'] body:not(:has(> .ext-modal-backdrop))" +
        (mode ? '[data-theme="' + mode + '"]' : '') +
        (target === 'menu' ? ' [data-interface-menu]' : root);
      const css = scope + selector.slice(1) + '{' + style + '}';
      return media ? '@media ' + media + '{' + css + '}' : css;
    })
    .join('');
}
