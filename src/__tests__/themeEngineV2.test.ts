import { afterEach, describe, expect, it, vi } from 'vitest';
import { readFileSync } from 'node:fs';
import {
  buildStoredPluginZip,
  capabilitySupportsManifest,
  validateManifest,
  validatePluginArchive,
  validateViewTree,
} from '@/extensions/contract';
import { ExtensionManager } from '@/extensions/manager';
import {
  compileMaterial,
  glassQuality,
  paintDisplacement,
} from '@/extensions/glassMaterial';
import { validateThemeV2 } from '@/extensions/themeV2';
import DeclarativeView from '@/extensions/DeclarativeView.vue';

vi.mock('@/api/track', () => ({ getLyric: vi.fn(), peekLyricCache: vi.fn() }));
vi.mock('@/utils/auth', () => ({ isLoggedIn: () => false }));
vi.mock('@/utils/mobile', () => ({ mobileState: { isMobile: false } }));

const engine = {
  material: { quality: 'high', blur: 10 },
  ambient: { enabled: true },
};
const spectrum = 'visualization.read';
const theme = {
  id: 'org.ypm.lumi',
  name: '主题',
  version: '2.0.0',
  targets: ['web'],
  manifestVersion: 2,
  sdk: { min: 2, max: 2 },
  themeEngine: engine,
  permissions: ['ui.contribute', 'playback.read', 'ui.player.replace'],
  optionalPermissions: [spectrum],
  contributes: [
    { slot: 'theme.tokens', tokens: 'theme.json' },
    { slot: 'player.page', platform: 'desktop', view: 'page.json' },
  ],
};
const { themeEngine: _, ...common } = theme;
const legacy = {
  ...common,
  manifestVersion: 1,
  sdk: { min: 1, max: 1 },
  version: '1.0.0',
};
const visual = { type: 'Visualizer', source: 'spectrum' };
const glass = { type: 'Glass', children: [visual] };
const tree = (node, manifest) =>
  validateViewTree(node, 1, { count: 0 }, manifest);

describe('主题引擎 2.0', () => {
  afterEach(() => vi.unstubAllGlobals());

  it('制作文档前三个 JSON 可直接打成有效 v2 主题', async () => {
    const tutorial = readFileSync('docs/THEME-V2.md', 'utf8');
    const examples = Array.from(
      tutorial.matchAll(/```json\s+([\s\S]*?)```/g),
      match => JSON.parse(match[1])
    );
    const [manifest, tokens, bar, motion] = examples;
    const zip = buildStoredPluginZip({
      'manifest.json': manifest,
      'theme.json': tokens,
      'bar.json': bar,
    });
    const pkg = await validatePluginArchive(new Uint8Array(zip).buffer);
    expect(pkg.manifest.manifestVersion).toBe(2);
    expect(validateThemeV2(motion)).toEqual(motion);
  });

  it('隔离清单版本、可选授权与嵌套视图', () => {
    for (const manifest of [legacy, theme])
      expect(validateManifest(manifest)).toBe(true);
    expect(capabilitySupportsManifest('permissions', spectrum, legacy)).toBe(
      false
    );
    expect(capabilitySupportsManifest('permissions', spectrum, theme)).toBe(
      true
    );
    expect(() => validateManifest({ ...legacy, themeEngine: engine })).toThrow(
      /INCOMPATIBLE_VERSION/
    );
    expect(() => validateManifest({ ...theme, sdk: legacy.sdk })).toThrow(
      /INCOMPATIBLE_VERSION/
    );
    expect(() =>
      validateManifest({
        ...theme,
        permissions: ['ui.contribute', 'ui.player.replace'],
      })
    ).toThrow(/playback.read/);
    expect(() =>
      validateManifest({ ...theme, themeEngine: { layout: {} } })
    ).toThrow(/ui.layout.replace/);
    expect(() => tree(visual, legacy)).toThrow();
    expect(() => tree({ type: 'Glass' }, legacy)).toThrow();
    expect(() => tree(glass, theme)).not.toThrow();
    expect(() => tree(glass, { ...theme, optionalPermissions: [] })).toThrow(
      /visualization.read/
    );
    expect(() => tree({ ...visual, source: 'pcm' }, theme)).toThrow();
  });

  it.each([
    { material: { radius: '0;}body{display:none' } },
    { material: { bevel: 0 } },
    { material: { dispersion: 0.05 } },
    { material: { blur: 1.25 } },
    { ambient: { durationMs: Infinity } },
    { ambient: { enabled: 'true' } },
    { motion: { spring: { stiffness: 39 } } },
    { motion: { spring: { script: 'alert(1)' } } },
    { layout: { barAlign: 'url(https://example.org)' } },
    { material: null },
    JSON.parse('{"__proto__":{"opacity":1}}'),
  ])('拒绝未知参数与越界值 %#', bad => {
    expect(() => validateThemeV2(bad)).toThrow(/INVALID_MANIFEST/);
  });

  it('高档仅桌面开启，关闭及系统辅助功能使用不透明底色', () => {
    const { material } = engine;
    expect(glassQuality(material, 'theme', 'mobile')).toBe('standard');
    expect(glassQuality(material, 'high', 'mobile')).toBe('standard');
    expect(glassQuality(material, 'theme', 'desktop')).toBe('high');
    const css = (pref, p = 'desktop') =>
      compileMaterial('html', material, pref, p);
    expect(css('high')).toContain('var(--ypm-lens');
    expect(css('high')).toContain('forced-colors:active');
    expect(css('high', 'mobile')).not.toContain('var(--ypm-lens');
    expect(css('standard')).not.toContain('var(--ypm-lens');
    expect(css('off')).not.toContain('blur(');
    expect(css('off')).toContain('backdrop-filter:none');
  });

  it('圆角位移图中心保持中性，相对两条边向内折射', () => {
    const bytes = paintDisplacement(
      new Uint8ClampedArray(100 * 40 * 4),
      100,
      40,
      20,
      12
    );
    const at = (x, y) =>
      Array.from(bytes.slice((y * 100 + x) * 4, (y * 100 + x) * 4 + 4));
    expect(at(50, 20)).toEqual([128, 128, 0, 255]);
    expect(at(0, 20)[0]).toBeGreaterThan(250);
    expect(at(99, 20)[0]).toBeLessThan(5);
    expect(at(50, 0)[1]).toBeGreaterThan(250);
    expect(at(50, 39)[1]).toBeLessThan(5);
  });

  it('全屏播放页遮挡播放栏时暂停后台采样', () => {
    const active = (slotName, visible = true) =>
      DeclarativeView.computed.activityVisible.call({
        visible,
        slotName,
        $store: { state: { showLyrics: true } },
      });
    expect(active('player.bar')).toBe(false);
    expect(active('player.page')).toBe(true);
    expect(active('player.page', false)).toBe(false);
  });

  it('旧包原位升级 Lumi 2，拒绝或撤回频谱后主题仍可用，重启后保留用户偏好', async () => {
    const saved = new Map();
    vi.stubGlobal('localStorage', {
      getItem: k => saved.get(k) ?? null,
      setItem: (k, v) => saved.set(k, v),
    });
    const bytes = new Uint8Array(
      readFileSync('examples/themes/Lumi-2.ypmplugin')
    );
    const { manifest } = await validatePluginArchive(bytes.buffer);
    const id = manifest.id;
    let manager = new ExtensionManager();
    const init = () => manager.init({ state: { data: {} } }, { invoke: null });
    try {
      await init();
      await manager.installPackage({
        bytes: buildStoredPluginZip({
          'manifest.json': legacy,
          'theme.json': { '--color-body-bg': '#ffffff' },
          'page.json': { type: 'Text', text: '旧版' },
        }),
        grantedPermissions: legacy.permissions,
      });
      await manager.applyTheme('desktop', id);
      expect(manager.activeEngine).toBeNull();
      await manager.installPackage({
        bytes,
        grantedPermissions: manifest.permissions,
      });
      await manager.applyTheme('desktop', id);
      expect(manager.activeEngine).toEqual(manifest.themeEngine);
      expect(manager.getPlugin(id).grantedPermissions).not.toContain(spectrum);
      await manager.updatePermissions(id, [spectrum], []);
      expect(manager.getPlugin(id).grantedPermissions).toContain(spectrum);
      await manager.updatePermissions(id, [], [spectrum]);
      expect(manager.getPlugin(id).grantedPermissions).not.toContain(spectrum);
      expect(manager.resolveSlot('desktop', 'player.page').mode).toBe('plugin');
      manager.setGlassQuality('off');
      manager.dispose();
      manager = new ExtensionManager();
      await init();
      expect(manager.state.glassQuality).toBe('off');
      expect(manager.activeEngine).toEqual(manifest.themeEngine);
      await manager.setSafeMode(true);
      expect(manager.activeEngine).toBeNull();
      await manager.setSafeMode(false);
      await manager.setEnabled(id, false);
      expect(manager.activeEngine).toBeNull();
      manager.dispose();
      const data = JSON.parse(saved.get('ypm.extensions.v1'));
      data.packages[id].enabled = true;
      const current = data.packages[id].manifest;
      current.permissions = current.permissions.filter(
        p => p !== 'ui.layout.replace'
      );
      saved.set('ypm.extensions.v1', JSON.stringify(data));
      manager = new ExtensionManager();
      await init();
      expect(manager.getPlugin(id).runnable).toBe(false);
      expect(manager.activeEngine).toBeNull();
    } finally {
      manager.dispose();
    }
  });
});
