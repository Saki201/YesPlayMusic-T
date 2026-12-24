import schema from '../../contracts/plugins/theme.v2.json';

function checkFields(value, rule, path) {
  if (!value || typeof value !== 'object' || Array.isArray(value)) {
    throw new Error('INVALID_MANIFEST: 主题配置必须为对象 ' + path);
  }
  for (const [key, field] of Object.entries(value)) {
    const name = path + '.' + key;
    if (!Object.hasOwn(rule, key))
      throw new Error('INVALID_MANIFEST: 未知主题配置 ' + name);
    const bounds = rule[key];
    let valid;
    if (bounds === 'boolean') valid = typeof field === 'boolean';
    else if (!Array.isArray(bounds)) {
      checkFields(field, bounds, name);
      continue;
    } else if (typeof bounds[0] === 'number') {
      valid =
        (bounds[2] === 'float'
          ? Number.isFinite(field)
          : Number.isInteger(field)) &&
        field >= bounds[0] &&
        field <= bounds[1];
    } else valid = bounds.includes(field);
    if (!valid) throw new Error('INVALID_MANIFEST: 主题参数越界 ' + name);
  }
}

export function validateThemeV2(engine) {
  checkFields(engine, schema, 'themeEngine');
  return engine;
}

export function validateEngineManifest(manifest, permissions, optional) {
  if (manifest.manifestVersion < 2) {
    if (Object.hasOwn(manifest, 'themeEngine'))
      throw new Error(
        'INCOMPATIBLE_VERSION: themeEngine 需要 v2 或更高版本清单'
      );
    return;
  }
  const engine = validateThemeV2(manifest.themeEngine);
  if (
    !manifest.contributes.some(
      c => c?.slot === 'theme.tokens' && (c.scope ?? 'global') === 'global'
    )
  )
    throw new Error('INVALID_MANIFEST: 主题需声明全局样式');
  if (engine.layout && !permissions.includes('ui.layout.replace'))
    throw new Error('INVALID_MANIFEST: 主题布局需要 ui.layout.replace');
  if (
    (engine.ambient?.enabled ||
      [...permissions, ...optional].includes('visualization.read')) &&
    !permissions.includes('playback.read')
  )
    throw new Error('INVALID_MANIFEST: 封面氛围或频谱需要 playback.read');
}
