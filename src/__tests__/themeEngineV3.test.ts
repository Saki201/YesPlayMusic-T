import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import {
  buildStoredPluginZip,
  validatePluginArchive,
  validateClientLayout,
} from '@/extensions/contract';
import { compileSurface, preferenceKey } from '@/extensions/surface';

const [manifest, tokens, navigation] = Array.from(
  readFileSync('docs/THEME-V3.md', 'utf8').matchAll(/```json\s+([\s\S]*?)```/g),
  m => JSON.parse(m[1])
);
const check = (surface, version = 3) =>
  validateClientLayout(
    'client.navigation',
    { ...navigation, surface },
    { ...manifest, manifestVersion: version }
  );
const layout = navigation.surface;
describe('主题引擎 3.0', () => {
  it('导入文档示例并将所有规则限定在桌面宿主范围', async () => {
    const archive = buildStoredPluginZip({
      'manifest.json': manifest,
      'theme.json': tokens,
      'nav.json': navigation,
    });
    const pkg = await validatePluginArchive(new Uint8Array(archive).buffer);
    const css = compileSurface(pkg.views['nav.json'].surface);
    expect(css.match(/#app\.has-surface/g)).toHaveLength(layout.rules.length);
    expect(css).toContain("html[data-mobile='false']");
    expect(css).toContain('.queue-drawer{width:380px}');
    expect(css).toContain(':not(:has(> .ext-modal-backdrop))');
  });
  it('隔离旧协议和账户偏好', () => {
    for (const version of [1, 2])
      expect(() => check(layout, version)).toThrow();
    expect(preferenceKey('guest', manifest.id)).not.toBe(
      preferenceKey('other', manifest.id)
    );
    expect(() =>
      validateClientLayout('client.home', navigation, manifest)
    ).toThrow();
  });
  it('拒绝无权限的操作、缺失入口和重复分组', () => {
    const group = layout.groups[0];
    expect(() => check({ ...layout, groups: [group, group] })).toThrow();
    for (const action of ['fm', 'unknown']) {
      expect(() =>
        check({
          ...layout,
          groups: [
            { ...group, items: [...group.items, { action, label: '播放' }] },
          ],
        })
      ).toThrow();
    }
    expect(() =>
      check({ ...layout, groups: [{ ...group, items: group.items.slice(1) }] })
    ).toThrow();
  });
  it.each([
    { selector: 'body' },
    { selector: '& a,body' },
    { selector: '& + div' },
    { style: 'background:url(x)' },
    { style: 'color:red}body{display:none' },
    { style: 'background:U/**/RL(x)' },
    { style: 'background:image-set("x" 1x)' },
    { style: 'color:expression(1)' },
    { style: 'content:"text"' },
    { media: 'print' },
    { mode: 'all' },
  ])('禁止越界规则 %j', patch => {
    expect(() =>
      check({ ...layout, rules: [{ ...layout.rules[0], ...patch }] })
    ).toThrow();
  });
  it('拒绝非法配色和超额规则', () => {
    expect(() =>
      check({
        ...layout,
        palettes: [
          {
            name: '测试',
            mode: 'dark',
            note: '说明',
            colors: ['#ffffff', '#000000'],
            accent: 'url(x)',
          },
        ],
      })
    ).toThrow();
    expect(() =>
      check({ ...layout, rules: Array(641).fill(layout.rules[0]) })
    ).toThrow();
  });
});
