import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { nextTick } from 'vue';
import {
  PLUGIN_CONTRACT,
  buildStoredPluginZip,
  validateManifest,
  validatePluginArchive,
  validateThemeTokens,
  validateViewTree,
} from '@/extensions/contract';
import { ExtensionManager } from '@/extensions/manager';
import { BUILTIN_PRESETS } from '@/extensions/builtins';

vi.mock('@/utils/auth', () => ({
  isLoggedIn: () => true,
}));

vi.mock('@/utils/mobile', () => ({
  mobileState: { isMobile: false },
}));

function createDomStub() {
  const styles: Array<{
    attrs: Record<string, string>;
    textContent: string;
    setAttribute: (k: string, v: string) => void;
    remove: () => void;
  }> = [];
  const head = {
    appendChild(el: (typeof styles)[number]) {
      styles.push(el);
      return el;
    },
  };
  return {
    styles,
    document: {
      head,
      createElement(tag: string) {
        if (tag !== 'style') throw new Error(`unexpected tag: ${tag}`);
        const el = {
          attrs: {} as Record<string, string>,
          textContent: '',
          setAttribute(k: string, v: string) {
            this.attrs[k] = v;
          },
          remove() {
            const idx = styles.indexOf(el);
            if (idx >= 0) styles.splice(idx, 1);
          },
        };
        return el;
      },
      querySelectorAll(selector: string) {
        if (selector === 'style[data-ypm-ext-theme]') {
          return styles.filter(s =>
            Object.hasOwn(s.attrs, 'data-ypm-ext-theme')
          );
        }
        return [];
      },
    },
  };
}

function createMemoryStorage() {
  const map = new Map<string, string>();
  return {
    map,
    api: {
      getItem: (k: string) => map.get(k) ?? null,
      setItem: (k: string, v: string) => map.set(k, String(v)),
      removeItem: (k: string) => map.delete(k),
      clear: () => map.clear(),
    },
  };
}

function createStore(userId = 1001) {
  return {
    state: {
      data: {
        loginMode: 'account',
        user: { userId },
      },
    },
  };
}

function makePluginZip(
  manifestOverrides: Record<string, unknown> = {},
  extraFiles: Record<string, unknown> = {}
) {
  const manifest = {
    manifestVersion: 1,
    id: 'org.example.focus',
    name: 'Focus Studio',
    version: '1.0.0',
    publisher: 'Example',
    description: 'Declarative focus layout',
    license: 'MIT',
    sdk: { min: 1, max: 1 },
    targets: ['windows', 'android', 'web'],
    contributes: [
      {
        slot: 'player.page',
        platform: 'desktop',
        view: 'views/page.json',
      },
      {
        slot: 'theme.tokens',
        scope: 'global',
        tokens: 'themes/global.json',
      },
      {
        slot: 'theme.tokens',
        scope: 'player.page',
        tokens: 'themes/local.json',
      },
    ],
    permissions: [
      'ui.player.replace',
      'ui.contribute',
      'playback.read',
      'playback.control',
    ],
    optionalPermissions: ['storage.own'],
    config: {
      schemaVersion: 1,
      defaults: { density: 'compact' },
    },
    ...manifestOverrides,
  };
  return buildStoredPluginZip({
    'manifest.json': manifest,
    'views/page.json': {
      type: 'Column',
      gap: '12px',
      children: [
        { type: 'Cover', radius: '20px' },
        { type: 'TrackInfo' },
        { type: 'PlaybackControls' },
        { type: 'ActionButton', label: '返回', action: 'ui.closePlayer' },
      ],
    },
    'themes/global.json': {
      '--color-primary': '#0f766e',
      '--ypm-plugin-accent': '#0f766e',
      '--ypm-plugin-radius': '18px',
    },
    'themes/local.json': {
      '--ypm-plugin-accent': '#14b8a6',
      '--ypm-plugin-lyric-size': '20px',
    },
    ...extraFiles,
  });
}

let domStub: ReturnType<typeof createDomStub>;
let storageStub: ReturnType<typeof createMemoryStorage>;

beforeEach(() => {
  domStub = createDomStub();
  storageStub = createMemoryStorage();
  vi.stubGlobal('document', domStub.document);
  vi.stubGlobal('localStorage', storageStub.api);
});

afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe('E1 插件契约与安全校验', () => {
  it('共享契约 v1.json 合法与非法清单结果一致', () => {
    expect(validateManifest(PLUGIN_CONTRACT.fixtures.validManifest)).toBe(true);
    for (const item of PLUGIN_CONTRACT.fixtures.invalidManifests) {
      expect(() => validateManifest(item.manifest)).toThrow(item.expectedError);
    }
  });

  it('所有内置验证预设均符合声明式视图与主题变量白名单', () => {
    for (const preset of BUILTIN_PRESETS) {
      expect(validateManifest(preset, { allowBuiltin: true })).toBe(true);
      for (const view of Object.values(preset.views)) {
        expect(validateViewTree(view)).toBe(true);
      }
      for (const tokens of Object.values(preset.themes)) {
        expect(validateThemeTokens(tokens)).toEqual(tokens);
      }
    }
  });

  it('拒绝非法组件、超深嵌套、恶意 CSS 注入与损坏压缩包', async () => {
    expect(() =>
      validateViewTree({ type: 'Script', text: 'alert(1)' })
    ).toThrow('INVALID_MANIFEST');
    expect(() =>
      validateViewTree({ type: 'ActionButton', action: 'system.exec' })
    ).toThrow('INVALID_MANIFEST');
    let deep: Record<string, unknown> = { type: 'Text', text: 'leaf' };
    for (let i = 0; i < 10; i++) deep = { type: 'Stack', children: [deep] };
    expect(() => validateViewTree(deep)).toThrow('嵌套层级');

    expect(() =>
      validateThemeTokens({
        '--color-primary': 'red; background: url(https://evil.test/a.png)',
      })
    ).toThrow('非法的颜色值');
    expect(() => validateThemeTokens({ '--unknown-var': '#ffffff' })).toThrow(
      '未允许的主题变量'
    );

    const badZip = makePluginZip();
    // 翻转 manifest.json 正文字节（位于 30B 本地头 + 13B 文件名之后），触发 CRC32 校验失败
    badZip[60] ^= 0xff;
    await expect(validatePluginArchive(badZip)).rejects.toThrow(
      'INVALID_ARCHIVE'
    );

    const traversal = buildStoredPluginZip({ '../escape.json': '{}' });
    await expect(validatePluginArchive(traversal)).rejects.toThrow(
      'INVALID_ARCHIVE'
    );
  });
});

describe('PL-01 声明式槽位热切换、跨端隔离与崩溃回退', () => {
  it('连续 50 轮启停与热切换全屏播放页及主题后，样式与资源计数严格回到基线', async () => {
    const manager = new ExtensionManager();
    const stop = await manager.init(createStore(), { invoke: null });
    const presetId = BUILTIN_PRESETS[0].id;
    const baseline = manager.getResourceStats();
    expect(baseline).toEqual({
      styleTags: 0,
      domStyleTags: 0,
      slotMounts: 0,
      subscriptions: 0,
      timers: 0,
      runtimes: 0,
    });

    for (let round = 0; round < 50; round++) {
      await manager.setEnabled(presetId, true);
      await manager.selectSlot('desktop', 'player.page', presetId);
      await manager.selectSlot('desktop', 'player.bar', presetId);
      await manager.selectSlot('desktop', 'theme.tokens', presetId);
      await nextTick();

      const resolvedPage = manager.resolveSlot('desktop', 'player.page');
      expect(resolvedPage.mode).toBe('plugin');
      expect(resolvedPage.localTokens['--ypm-plugin-accent']).toBe('#d97736');
      // 移动端未选择，绝不受桌面端槽位与主题污染
      expect(manager.resolveSlot('mobile', 'player.page').mode).toBe('builtin');
      expect(domStub.styles).toHaveLength(1);
      expect(domStub.styles[0].textContent).toContain(
        "html[data-mobile='false']"
      );
      expect(domStub.styles[0].textContent).not.toContain(
        "html[data-mobile='true']"
      );

      await manager.selectSlot('desktop', 'player.page', 'builtin');
      await manager.selectSlot('desktop', 'player.bar', 'builtin');
      await manager.selectSlot('desktop', 'theme.tokens', 'builtin');
      await manager.setEnabled(presetId, false);
      await nextTick();
      expect(manager.resolveSlot('desktop', 'player.page').mode).toBe(
        'builtin'
      );
      expect(domStub.styles).toHaveLength(0);
    }

    expect(manager.getResourceStats()).toEqual(baseline);
    stop();
  });

  it('槽位渲染异常立即回退内置默认且保留用户选择偏好', async () => {
    const manager = new ExtensionManager();
    const stop = await manager.init(createStore(), { invoke: null });
    const presetId = BUILTIN_PRESETS[0].id;
    await manager.setEnabled(presetId, true);
    await manager.selectSlot('desktop', 'player.page', presetId);
    expect(manager.resolveSlot('desktop', 'player.page').mode).toBe('plugin');

    manager.reportSlotFailure(
      'desktop',
      'player.page',
      presetId,
      new Error('simulated render crash')
    );
    const fallback = manager.resolveSlot('desktop', 'player.page');
    expect(fallback.mode).toBe('builtin');
    expect(fallback.reason).toBe('runtime-error');
    // 保留用户偏好，便于修复后重新启用
    expect(manager.getSelectedPluginId('desktop', 'player.page')).toBe(
      presetId
    );

    // 重新启用清除故障标记后恢复正常
    await manager.setEnabled(presetId, true);
    expect(manager.resolveSlot('desktop', 'player.page').mode).toBe('plugin');
    stop();
  });
});

describe('原生插件快照与脚本撤权时序', () => {
  const pluginId = 'org.example.delayed';
  const snapshot = {
    selections: { desktop: { 'policy.next': pluginId } },
    packages: [
      {
        id: pluginId,
        targets: ['windows'],
        enabled: true,
        generation: 1,
        entry: { worker: 'worker.js' },
        contributes: [{ slot: 'policy.next' }],
        permissions: ['policy.next'],
        grantedPermissions: ['policy.next'],
      },
    ],
  };

  it.each([
    ['禁用插件', (m: ExtensionManager, close: boolean) => m.setEnabled(pluginId, !close)],
    ['撤销权限', (m: ExtensionManager, close: boolean) =>
      close
        ? m.updatePermissions(pluginId, [], ['policy.next'])
        : m.updatePermissions(pluginId, ['policy.next'])],
    ['安全模式', (m: ExtensionManager, close: boolean) => m.setSafeMode(close)],
    ['关闭脚本', (m: ExtensionManager, close: boolean) => m.setScriptsEnabled(!close)],
  ] as const)('%s在等待及写入失败后均阻止旧快照重开脚本', async (_, change) => {
    const manager = new ExtensionManager();
    let finishSelection!: () => void;
    let rejectChange!: () => void;
    const invoke = vi.fn(async (command: string) => {
      if (command === 'ext_runtime_stats') return { available: true };
      if (command === 'ext_get_state' || command === 'ext_restore_defaults')
        return snapshot;
      if (command === 'ext_mark_healthy') return;
      if (command === 'ext_select_slot')
        return new Promise(resolve => {
          finishSelection = () => resolve(snapshot);
        });
      return new Promise((_, reject) => {
        rejectChange = () => reject(new Error('WRITE_FAILED'));
      });
    });
    await manager.init(createStore(), { invoke });
    expect(manager.canDispatchScript(pluginId)).toBe(true);
    const selection = manager.selectSlot('desktop', 'policy.next', pluginId);
    await Promise.resolve();
    const pending = change(manager, true);
    expect(manager.canDispatchScript(pluginId)).toBe(false);
    finishSelection();
    await selection;
    expect(manager.canDispatchScript(pluginId)).toBe(false);
    rejectChange();
    await expect(pending).rejects.toThrow('WRITE_FAILED');
    await manager.restoreDefaults();
    expect(manager.canDispatchScript(pluginId)).toBe(false);
    invoke.mockResolvedValueOnce(snapshot);
    const reopen = change(manager, false);
    expect(manager.canDispatchScript(pluginId)).toBe(false);
    await reopen;
    expect(manager.canDispatchScript(pluginId)).toBe(true);
    manager.dispose();
  });
});

describe('PL-02 本地导入、更新回滚、权限重确认与安全模式', () => {
  it('首装默认禁用且不抢占槽位；配置迁移失败与新增/撤销权限严格受控', async () => {
    const manager = new ExtensionManager();
    const stop = await manager.init(createStore(2002), { invoke: null });

    const z1 = makePluginZip();
    const preview1 = await manager.previewArchiveBytes(
      'focus-v1.ypmplugin',
      z1
    );
    expect(preview1.isUpdate).toBe(false);
    await manager.installPackage({
      bytes: z1,
      grantedPermissions: preview1.manifest.permissions,
    });

    // 首装必须处于禁用状态且不抢占默认槽位
    const installed = manager.getPlugin('org.example.focus')!;
    expect(installed.enabled).toBe(false);
    expect(manager.getSelectedPluginId('desktop', 'player.page')).toBe(
      'builtin'
    );

    await manager.setEnabled('org.example.focus', true);
    await manager.selectSlot('desktop', 'player.page', 'org.example.focus');
    await manager.selectSlot('desktop', 'theme.tokens', 'org.example.focus');
    await nextTick();
    expect(manager.resolveSlot('desktop', 'player.page').mode).toBe('plugin');
    expect(domStub.styles).toHaveLength(1);

    // 配置迁移失败时保留 v1 包与配置
    const badUpdate = makePluginZip({
      version: '2.0.0',
      config: {
        schemaVersion: 2,
        defaults: { layoutDensity: 'compact' },
        migrations: [{ from: 1, to: 2, requireKeys: ['nonexistent'] }],
      },
    });
    await expect(
      manager.installPackage({
        bytes: badUpdate,
        grantedPermissions: preview1.manifest.permissions,
      })
    ).rejects.toThrow('MIGRATION_FAILED');
    expect(manager.getPlugin('org.example.focus')!.version).toBe('1.0.0');

    // 更新增加必需权限 lyrics.read：预览触发重新确认，未授权前不可启用
    const z2 = makePluginZip({
      version: '2.0.0',
      permissions: [
        'ui.player.replace',
        'ui.contribute',
        'playback.read',
        'playback.control',
        'lyrics.read',
      ],
      config: {
        schemaVersion: 2,
        defaults: { layoutDensity: 'compact' },
        migrations: [{ from: 1, to: 2, rename: { density: 'layoutDensity' } }],
      },
    });
    const preview2 = await manager.previewArchiveBytes(
      'focus-v2.ypmplugin',
      z2
    );
    expect(preview2.isUpdate).toBe(true);
    expect(preview2.requiresReconfirm).toBe(true);
    expect(preview2.addedPermissions).toEqual(['lyrics.read']);

    await manager.installPackage({
      bytes: z2,
      grantedPermissions: preview1.manifest.permissions,
    });
    const upgraded = manager.getPlugin('org.example.focus')!;
    expect(upgraded.version).toBe('2.0.0');
    expect(upgraded.enabled).toBe(false);
    expect(upgraded.pendingPermissionReview).toBe(true);
    expect(upgraded.config.values.layoutDensity).toBe('compact');
    await expect(manager.setEnabled('org.example.focus', true)).rejects.toThrow(
      'PLUGIN_DENIED'
    );

    // 显式授权新增权限后恢复启用，撤销权限后立即停用并持久保留撤销记录
    await manager.setEnabled('org.example.focus', true, ['lyrics.read']);
    expect(manager.getPlugin('org.example.focus')!.enabled).toBe(true);

    await manager.updatePermissions('org.example.focus', [], ['lyrics.read']);
    expect(manager.getPlugin('org.example.focus')!.enabled).toBe(false);
    expect(manager.getPlugin('org.example.focus')!.revokedPermissions).toEqual([
      'lyrics.read',
    ]);
    const rePreview = await manager.previewArchiveBytes(
      'focus-v2.ypmplugin',
      z2
    );
    expect(rePreview.previouslyRevoked).toEqual(['lyrics.read']);

    // 开启安全模式强制全部槽位回退默认并清理全局主题样式
    await manager.setEnabled('org.example.focus', true, ['lyrics.read']);
    await nextTick();
    expect(domStub.styles).toHaveLength(1);
    await manager.setSafeMode(true);
    await nextTick();
    expect(manager.resolveSlot('desktop', 'player.page').mode).toBe('builtin');
    expect(domStub.styles).toHaveLength(0);

    // 模拟上次启动未完成（bootPending = true）-> 冷启动自动触发安全模式并隔离
    const raw = JSON.parse(storageStub.map.get('ypm.extensions.v1')!);
    raw.safeMode = false;
    raw.bootPending = true;
    storageStub.map.set('ypm.extensions.v1', JSON.stringify(raw));
    stop();

    const rebooted = new ExtensionManager();
    const stop2 = await rebooted.init(createStore(2002), { invoke: null });
    expect(rebooted.state.safeMode).toBe(true);
    expect(rebooted.state.quarantined).toContain('org.example.focus');
    expect(rebooted.getPlugin('org.example.focus')!.enabled).toBe(false);
    expect(rebooted.resolveSlot('desktop', 'player.page').mode).toBe('builtin');
    stop2();
  });

  it('PL-03 只在插件声明的平台提供槽位和全局主题', async () => {
    const manager = new ExtensionManager();
    await manager.init(createStore(), { invoke: null });
    const pluginId = 'org.example.android-only';
    const bytes = makePluginZip({
      id: pluginId,
      targets: ['android'],
      contributes: [
        { slot: 'player.page', platform: 'mobile', view: 'views/page.json' },
        { slot: 'theme.tokens', tokens: 'themes/global.json' },
      ],
    });
    await manager.installPackage({
      bytes,
      grantedPermissions: [
        'ui.player.replace',
        'ui.contribute',
        'playback.read',
        'playback.control',
      ],
    });
    await manager.setEnabled(pluginId, true);
    await manager.selectSlot('desktop', 'player.page', pluginId);
    await manager.selectSlot('desktop', 'theme.tokens', pluginId);

    expect(manager.getSlotCandidates('desktop', 'player.page')).not.toContain(
      manager.getPlugin(pluginId)
    );
    expect(manager.resolveSlot('desktop', 'player.page')).toMatchObject({
      mode: 'builtin',
      reason: 'unsupported-target',
    });
    expect(domStub.styles).toHaveLength(0);
    manager.dispose();
  });

  it('同一插件的全局和局部主题均按贡献平台隔离', async () => {
    const manager = new ExtensionManager();
    await manager.init(createStore(), { invoke: null });
    const pluginId = 'org.example.platform-theme';
    const bytes = makePluginZip({
      id: pluginId,
      targets: ['web'],
      contributes: [
        { slot: 'player.page', view: 'views/page.json' },
        { slot: 'theme.tokens', platform: 'mobile', tokens: 'themes/global.json' },
        {
          slot: 'theme.tokens',
          platform: 'mobile',
          scope: 'player.page',
          tokens: 'themes/local.json',
        },
      ],
    });
    const { manifest } = await validatePluginArchive(bytes);
    await manager.installPackage({ bytes, grantedPermissions: manifest.permissions });
    await manager.setEnabled(pluginId, true);
    for (const layout of ['desktop', 'mobile']) {
      await manager.selectSlot(layout, 'player.page', pluginId);
      await manager.selectSlot(layout, 'theme.tokens', pluginId);
    }
    expect(manager.resolveSlot('desktop', 'player.page').localTokens).toEqual({});
    expect(manager.resolveSlot('mobile', 'player.page').localTokens).toMatchObject({
      '--ypm-plugin-accent': '#14b8a6',
    });
    expect(domStub.styles).toHaveLength(1);
    expect(domStub.styles[0].attrs['data-ypm-ext-theme']).toBe('mobile');
    manager.dispose();
  });
});
