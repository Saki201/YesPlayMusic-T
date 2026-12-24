import { readFileSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { resolve } from 'node:path';
import { buildStoredPluginZip } from '../src/extensions/pluginZip.mjs';

const directory = new URL('../src/extensions/interface/', import.meta.url);
const read = file => JSON.parse(readFileSync(new URL(file, directory), 'utf8'));

export function defaultFiles() {
  const templates = {};
  for (const group of ['pages', 'chrome', 'player', 'lists', 'shell']) {
    for (const [name, tree] of Object.entries(read(group + '.json'))) {
      if (Object.hasOwn(templates, name)) throw new Error('重复模板 ' + name);
      templates[name] = tree;
    }
  }
  return {
    'manifest.json': read('manifest.json'),
    'theme.json': read('theme.json'),
    'interface.json': {
      type: 'Interface',
      templates,
      osd: read('../../../contracts/plugins/osd.v3.json'),
    },
  };
}
if (
  process.argv[1] &&
  resolve(process.argv[1]) === fileURLToPath(import.meta.url)
) {
  const output = new URL(
    '../examples/themes/Default.ypmplugin',
    import.meta.url
  );
  const files = defaultFiles();
  const bytes = buildStoredPluginZip(files);
  if (process.argv.includes('--check')) {
    if (!readFileSync(output).equals(bytes))
      throw new Error(
        '默认主题包已过期，请运行 node scripts/build-default-theme.mjs'
      );
  } else writeFileSync(output, bytes);
  console.log(
    '默认主题已校验，共 ' +
      Object.keys(files['interface.json'].templates).length +
      ' 个模板，' +
      bytes.length +
      ' 字节'
  );
}
