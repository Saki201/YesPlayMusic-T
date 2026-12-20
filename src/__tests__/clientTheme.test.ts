import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createSSRApp, h, nextTick } from 'vue';
import { renderToString } from 'vue/server-renderer';
import { readFileSync } from 'node:fs';
import {
  buildStoredPluginZip,
  validateClientLayout,
  validateThemeTokens,
} from '@/extensions/contract';
import { ExtensionManager, extensionManager } from '@/extensions/manager';
import { compileClientTheme } from '@/extensions/clientTheme';
import PageLayout from '@/extensions/PageLayout.vue';
import { assetEntries, encodeThemeAssets } from '@/extensions/themeAssets';

vi.mock('@/utils/auth', () => ({ isLoggedIn: () => false }));
vi.mock('@/utils/mobile', () => ({ mobileState: { isMobile: false } }));

const pluginId = 'org.example.paper';
const permissions = ['ui.contribute', 'ui.player.replace'];
const tokens = {
  '--color-body-bg': '#fafafa',
  'layout.navigation': 'rail',
  'card.radius': '16px',
  'heading.font': 'serif',
  'dark.--color-body-bg': '#141414',
  'dark.card.background': '#333333',
};

function themeArchive() {
  return buildStoredPluginZip({
    'manifest.json': {
      manifestVersion: 1,
      sdk: { min: 1, max: 1 },
      id: pluginId,
      name: '纸张主题',
      version: '1.0.0',
      targets: ['web'],
      permissions,
      contributes: [
        { slot: 'theme.tokens', scope: 'global', tokens: 'themes/app.json' },
        { slot: 'player.page', platform: 'desktop', view: 'views/page.json' },
        { slot: 'player.bar', platform: 'mobile', view: 'views/bar.json' },
      ],
    },
    'themes/app.json': tokens,
    'views/page.json': { type: 'Text', text: '桌面播放页' },
    'views/bar.json': { type: 'Text', text: '移动播放栏' },
  });
}

describe('客户端主题协议', () => {
  it.each([
    ['track', ['actions-first', 'cover-end', 'split']],
    ['cover', ['caption-top', 'overlay', 'side']],
    ['button', ['icon-end', 'stacked', 'leading']],
    ['progress', ['times-below', 'times-above', 'times-end']],
    ['dialog', ['close-start', 'actions-top', 'side']],
  ] as const)('桌面 %s 模板独立生效，移动端使用原有布局', (part, variants) => {
    const key = 'template.' + part;
    const rules = new Set();
    for (const variant of variants) {
      const input = { [key]: variant };
      const css = compileClientTheme('desktop', input);
      expect(css).toContain("data-mobile='false'");
      expect(compileClientTheme('mobile', input)).toBe('');
      rules.add(css);
    }
    expect(rules.size).toBe(variants.length);
    expect(() => validateThemeTokens({ [key]: 'custom' })).toThrow();
  });

  it('主题只编排部分区域时补回设置内容，并剔除搜索空分区', async () => {
    const resolve = vi.spyOn(extensionManager, 'resolveSlot');
    async function render(name, region, inactive = []) {
      resolve.mockReturnValue({
        mode: 'plugin',
        view: { type: 'Region', name: region },
      });
      const app = createSSRApp({
        render: () =>
          h(
            PageLayout,
            { name, inactive },
            {
              default: ({ regions }) =>
                Object.values(regions).map(attrs => h('div', attrs)),
            }
          ),
      });
      return renderToString(app);
    }
    try {
      const settings = await render('client.settings', 'navigation');
      expect(settings).toContain('data-page-region="navigation"');
      expect(settings).toContain('data-page-region="content"');
      const search = await render('client.search', 'videos', [
        'artists',
        'videos',
        'playlists',
        'albums',
      ]);
      expect(search).toContain('data-page-region="tracks"');
      expect(search).not.toContain('data-page-region="videos"');
    } finally {
      resolve.mockRestore();
    }
  });

  it('限制包内资源路径、格式、解码预算和图标名称', () => {
    for (const assets of [
      { background: '../other.png' },
      { texture: 'assets/../outside.png' },
      { font: 'https://example.org/type.woff2' },
      { icons: { play: 'assets/vector.svg' } },
      { icons: { 'close]': 'assets/close.png' } },
      { script: 'assets/plugin.js' },
    ])
      expect(() => assetEntries(assets)).toThrow();
    const path = 'assets/cover.png';
    expect(() => encodeThemeAssets({ background: path }, {})).toThrow();
    expect(() =>
      encodeThemeAssets({ background: path }, { [path]: new Uint8Array(100) })
    ).toThrow();
    const assets = { background: path, icons: { play: path } };
    expect(assetEntries(assets).size).toBe(1);
    expect(assetEntries(assets).get(path).kind).toBe('icon');
  });

  it('页面只接受当前槽位的内置区域，禁止重复、脚本和缺失必要入口', () => {
    const card = { type: 'Region', name: 'featured' };
    const layout = { type: 'Row', children: [card] };
    expect(validateClientLayout('client.home', layout)).toBe(true);
    for (const children of [
      [card, card],
      [{ ...card, action: 'ui.openPlayer' }],
      [{ type: 'Cover' }],
      [{ ...card, name: 'settings' }],
      [],
    ]) {
      expect(() =>
        validateClientLayout('client.home', { ...layout, children })
      ).toThrow();
    }
    expect(() =>
      validateClientLayout('client.navigation', {
        type: 'Region',
        name: 'home',
      })
    ).toThrow();
  });
  it('同一主题文件可以组合已有颜色变量、布局、组件和深色覆盖', () => {
    expect(validateThemeTokens(tokens)).toEqual(tokens);
  });

  it.each([
    ['layout.navigation', 'invalid'],
    ['heading.font', 'url(https://example.org/font)'],
    ['card.radius', '999px'],
    ['unknown.background', '#123456'],
    ['card.position', 'fixed'],
    ['dark.card.background', 'url(https://example.org/bg)'],
    ['dark.--color-body-bg', '#fff; } body { display: none'],
  ])('拒绝非法主题项 %s = %s', (key, value) => {
    expect(() => validateThemeTokens({ [key]: value })).toThrow();
  });
});

describe('客户端主题整包应用', () => {
  let manager: ExtensionManager;
  const styles = new Set<HTMLStyleElement>();
  const store = { state: { data: {} } };

  beforeEach(async () => {
    // Web 无选曲脚本运行时，通过已持久化的选择验证应用主题时不会覆盖策略。
    const saved = new Map([
      [
        'ypm.extensions.v1',
        JSON.stringify({
          version: 1,
          selections: {
            desktop: {
              'player.bar': 'builtin.editorial-studio',
              'policy.next': 'org.example.policy',
            },
            mobile: { 'player.page': 'builtin.editorial-studio' },
          },
        }),
      ],
    ]);
    vi.stubGlobal('localStorage', {
      getItem: (key: string) => saved.get(key) ?? null,
      setItem: (key: string, value: string) => saved.set(key, value),
    });
    vi.stubGlobal('document', {
      head: { appendChild: (el: HTMLStyleElement) => styles.add(el) },
      createElement() {
        return {
          textContent: '',
          setAttribute: vi.fn(),
          remove(this: HTMLStyleElement) {
            styles.delete(this);
          },
        };
      },
      querySelectorAll: () => [...styles],
    });
    manager = new ExtensionManager();
    await manager.init(store, { invoke: null });
    await manager.installPackage({
      bytes: themeArchive(),
      grantedPermissions: permissions,
    });
  });

  afterEach(() => {
    manager.dispose();
    styles.clear();
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  const capeId = 'org.example.cape';
  async function installCape() {
    const bytes = new Uint8Array(
      readFileSync('examples/themes/Cape.ypmplugin')
    );
    const { manifest } = await manager.previewArchiveBytes('Cape', bytes);
    await manager.installPackage({
      bytes,
      grantedPermissions: manifest.permissions,
    });
    await manager.applyTheme('desktop', capeId);
    await nextTick();
  }

  it('海岬应用五页、组件、动效与四个独立资源，重启和撤权清理旧地址', async () => {
    const create = vi.spyOn(URL, 'createObjectURL');
    const revoke = vi.spyOn(URL, 'revokeObjectURL');
    await installCape();
    for (const page of ['playlist', 'album', 'search', 'library', 'settings']) {
      expect(manager.resolveSlot('desktop', 'client.' + page).mode).toBe(
        'plugin'
      );
      expect(manager.resolveSlot('mobile', 'client.' + page).mode).toBe(
        'builtin'
      );
    }
    manager.applyGlobalThemeTokens();
    const css = [...styles].map(el => el.textContent).join(' ');
    for (const fragment of [
      '@font-face',
      'blob:',
      'data-icon="play"',
      'ypm-enter-rise',
      'ypm-enter-slide',
    ])
      expect(css).toContain(fragment);
    expect(create).toHaveBeenCalledTimes(4);
    manager.dispose();
    expect(revoke).toHaveBeenCalledTimes(4);
    manager = new ExtensionManager();
    await manager.init(store, { invoke: null });
    expect(create).toHaveBeenCalledTimes(8);
    await manager.updatePermissions(capeId, [], ['ui.contribute']);
    await nextTick();
    expect(revoke.mock.calls.flat().sort()).toEqual(
      create.mock.results.map(entry => entry.value).sort()
    );
    expect(styles.size).toBe(0);
  });

  it('迟到的原生资源回执不能覆盖切换后的主题', async () => {
    await installCape();
    const pkg = manager.getPlugin(capeId);
    const packed = manager._webStore.packages[capeId].assetData;
    await manager.applyTheme('desktop', pluginId);
    const create = vi.spyOn(URL, 'createObjectURL');
    let deliver;
    manager._invoke = vi.fn(
      () =>
        new Promise(resolve => {
          deliver = resolve;
        })
    );
    const pending = manager._updateThemeAssets('desktop', pkg);
    manager.applyGlobalThemeTokens();
    deliver(packed);
    await pending;
    expect(create).not.toHaveBeenCalled();
  });

  it('余晖主题整包切换桌面结构，撤权和后续普通换肤恢复宿主布局', async () => {
    const bytes = new Uint8Array(
      readFileSync('examples/themes/Ember.ypmplugin')
    );
    const id = 'org.example.ember';
    const grant = [
      ...permissions,
      'ui.layout.replace',
      'lyrics.read',
      'playback.control',
      'playback.read',
      'playback.seek',
    ];
    await manager.installPackage({ bytes, grantedPermissions: grant });
    await manager.applyTheme('desktop', id);
    expect(manager.resolveSlot('desktop', 'client.navigation').mode).toBe(
      'plugin'
    );
    expect(manager.resolveSlot('desktop', 'client.home').mode).toBe('plugin');
    expect(manager.resolveSlot('desktop', 'player.page').view.focusMode).toBe(
      true
    );
    expect(manager.resolveSlot('mobile', 'client.navigation').mode).toBe(
      'builtin'
    );
    await manager.setSafeMode(true);
    expect(manager.resolveSlot('desktop', 'client.home').mode).toBe('builtin');
    await manager.setSafeMode(false);
    await manager.updatePermissions(id, [], ['ui.layout.replace']);
    expect(manager.resolveSlot('desktop', 'client.navigation').mode).toBe(
      'builtin'
    );
    await expect(manager.applyTheme('desktop', id)).rejects.toThrow();
    await manager.applyTheme('desktop', pluginId);
    expect(manager.getSelectedPluginId('desktop', 'client.navigation')).toBe(
      'builtin'
    );
    expect(manager.getSelectedPluginId('desktop', 'client.home')).toBe(
      'builtin'
    );
  });

  it('只接管当前平台的视觉槽位，重启后仍保留选曲策略和另一平台的选择', async () => {
    expect(manager.getPlugin(pluginId)?.enabled).toBe(false);
    expect(styles.size).toBe(0);
    await manager.applyTheme('desktop', pluginId);
    expect(manager.getPlugin(pluginId)?.enabled).toBe(true);
    expect(manager.resolveSlot('desktop', 'player.page').mode).toBe('plugin');
    expect(manager.getSelectedPluginId('desktop', 'player.bar')).toBe(
      'builtin'
    );

    manager.dispose();
    manager = new ExtensionManager();
    await manager.init(store, { invoke: null });
    expect(manager.state.selections.desktop).toMatchObject({
      'theme.tokens': pluginId,
      'player.page': pluginId,
      'policy.next': 'org.example.policy',
    });
    expect(manager.state.selections.mobile).toEqual({
      'player.page': 'builtin.editorial-studio',
    });
    expect(manager.resolveSlot('desktop', 'player.page').mode).toBe('plugin');
  });

  it('桌面样式隔离移动端和深色覆盖，恢复默认后移除样式', async () => {
    await manager.applyTheme('desktop', pluginId);
    await nextTick();
    const css = [...styles].map(el => el.textContent).join(' ');
    expect(css).toMatch(/data-mobile=['"]?false/);
    expect(css).not.toMatch(/data-mobile=['"]?true/);
    expect(css).toContain('#fafafa');
    expect(css).toContain('16px');
    for (const color of ['#141414', '#333333']) {
      const rules = css.split('}').filter(rule => rule.includes(color));
      expect(rules.length).toBeGreaterThan(0);
      for (const rule of rules) expect(rule).toMatch(/data-theme=['"]?dark/);
    }
    await manager.restoreDefaults('desktop');
    await nextTick();
    expect(styles.size).toBe(0);
    expect(manager.resolveSlot('desktop', 'player.page').mode).toBe('builtin');
  });

  it('安全模式拒绝应用，退出后不应出现被拒绝的主题', async () => {
    await manager.setSafeMode(true);
    await expect(manager.applyTheme('desktop', pluginId)).rejects.toThrow();
    await manager.setSafeMode(false);
    expect(manager.getPlugin(pluginId)?.enabled).toBe(false);
    expect(manager.getSelectedPluginId('desktop', 'player.bar')).toBe(
      'builtin.editorial-studio'
    );
    expect(styles.size).toBe(0);
  });

  it('撤权立即回退，再次应用不能绕过授权', async () => {
    await manager.applyTheme('desktop', pluginId);
    await manager.updatePermissions(pluginId, [], ['ui.contribute']);
    await expect(manager.applyTheme('desktop', pluginId)).rejects.toThrow();
    expect(manager.getPlugin(pluginId)?.enabled).toBe(false);
    expect(styles.size).toBe(0);
    expect(manager.resolveSlot('desktop', 'player.page').mode).toBe('builtin');
  });

  it('卸载后移除主题样式和对应槽位选择', async () => {
    await manager.applyTheme('desktop', pluginId);
    await manager.uninstallPackage(pluginId);
    await nextTick();
    expect(styles.size).toBe(0);
    for (const slot of ['theme.tokens', 'player.page']) {
      expect(manager.getSelectedPluginId('desktop', slot)).toBe('builtin');
    }
  });

  it('应用写盘失败时不切换槽位，也不提前启用主题', async () => {
    const write = vi
      .spyOn(localStorage, 'setItem')
      .mockImplementationOnce(() => {
        throw new Error('存储已满');
      });
    await expect(manager.applyTheme('desktop', pluginId)).rejects.toThrow(
      '存储已满'
    );
    write.mockRestore();
    await manager.setSafeMode(false);
    expect(manager.getPlugin(pluginId)?.enabled).toBe(false);
    expect(manager.getSelectedPluginId('desktop', 'player.bar')).toBe(
      'builtin.editorial-studio'
    );
    expect(styles.size).toBe(0);
  });

  it('损坏的桌面主题回退，移动端仍可独立应用', async () => {
    await manager.applyTheme('desktop', pluginId);
    await manager.applyTheme('mobile', pluginId);
    const pkg = manager.getPlugin(pluginId);
    pkg.contributes.push({
      slot: 'theme.tokens',
      platform: 'desktop',
      tokens: 'missing.json',
    });
    manager.applyGlobalThemeTokens();
    expect(manager.state.slotErrors['desktop:theme.tokens'].message).toContain(
      '主题文件'
    );
    expect(styles.size).toBe(1);
    expect([...styles][0].textContent).toContain("data-mobile='true'");
  });
});
