import { describe, expect, it, vi } from 'vitest';
import {
  buildStoredPluginZip,
  capabilitySupportsManifest,
  filterSupportedPermissions,
  getHostCapabilities,
  validateManifest,
  validatePluginArchive,
} from '@/extensions/contract';
import { ExtensionManager } from '@/extensions/manager';
import ExtensionManagerPanel from '@/extensions/ExtensionManagerPanel.vue';

vi.mock('@/utils/auth', () => ({
  isLoggedIn: () => true,
}));

vi.mock('@/utils/mobile', () => ({
  mobileState: { isMobile: false },
}));

function manifest(overrides: Record<string, unknown> = {}) {
  return {
    manifestVersion: 1,
    id: 'org.example.capability-test',
    name: 'Capability Test',
    version: '1.0.0',
    publisher: 'Example',
    sdk: { min: 1, max: 1 },
    targets: ['windows', 'android', 'web'],
    contributes: [
      { slot: 'player.page', platform: 'desktop', view: 'views/player.json' },
    ],
    permissions: ['ui.player.replace'],
    optionalPermissions: [],
    ...overrides,
  };
}

function archive(pluginManifest: ReturnType<typeof manifest>) {
  return buildStoredPluginZip({
    'manifest.json': pluginManifest,
    'views/player.json': { type: 'Column', children: [{ type: 'TrackInfo' }] },
    'scripts/worker.js': 'function onEvent() {}',
  });
}

describe('插件宿主能力注册表', () => {
  it.each(['player.cover', 'player.lyrics', 'player.progress', 'player.queue'])(
    '桌面独立槽位 %s 支持局部主题，拒绝移动端并在异常时回退',
    async slot => {
      const manager = new ExtensionManager();
      const view = 'views/player.json';
      const tokens = 'themes/local.json';
      const entry = manifest({
        permissions: ['ui.player.replace', 'ui.contribute'],
        contributes: [
          { slot, view },
          { slot: 'theme.tokens', scope: slot, tokens },
        ],
      });
      const localTokens = { '--ypm-plugin-accent': '#336699' };
      const parsed = await validatePluginArchive(
        buildStoredPluginZip({
          'manifest.json': entry,
          [view]: { type: 'SlotEmbed', slot },
          [tokens]: localTokens,
        })
      );
      manager._hydrateNativeSnapshot({
        selections: { desktop: { [slot]: entry.id }, mobile: {} },
        packages: [
          {
            ...entry,
            enabled: true,
            generation: 1,
            views: parsed.views,
            themes: parsed.themes,
            grantedPermissions: entry.permissions,
          },
        ],
      });
      expect(manager.resolveSlot('desktop', slot)).toMatchObject({
        mode: 'plugin',
        localTokens,
        view: { type: 'SlotEmbed', slot },
      });
      expect(manager.getSlotCandidates('mobile', slot)).toEqual([]);
      await expect(manager.selectSlot('mobile', slot, entry.id)).rejects.toThrow(
        'UNSUPPORTED_CAPABILITY'
      );
      expect(() =>
        validateManifest(manifest({ contributes: [{ slot, view, platform: 'mobile' }] }))
      ).toThrow('目标平台不匹配');
      manager._runtimeProxy._instance(entry.id);
      await manager._runtimeProxy.stopUnused();
      expect(manager.getResourceStats().runtimes).toBe(1);
      manager.reportSlotFailure('desktop', slot, entry.id, new Error('渲染异常'));
      expect(manager.getResourceStats().runtimes).toBe(0);
      expect(manager.resolveSlot('desktop', slot)).toMatchObject({
        mode: 'builtin',
        reason: 'runtime-error',
      });
    }
  );

  it('查询当前可用能力及运行时门控状态', () => {
    const capabilities = getHostCapabilities(false);
    expect(capabilities.slots['player.page'].status).toBe('implemented');
    expect(capabilities.slots['player.background'].status).toBe('planned');
    expect(capabilities.slots['policy.next'].status).toBe('unavailable');
    expect(capabilities.permissions['queue.read'].surfaces).toEqual([
      'declarative-view',
      'script',
    ]);
    expect(capabilities.permissions['network.fetch'].status).toBe('planned');
  });

  it('拒绝必需的不支持权限与无宿主挂点的槽位', () => {
    expect(() =>
      validateManifest(
        manifest({ permissions: ['ui.player.replace', 'queue.write'] })
      )
    ).toThrow('UNSUPPORTED_CAPABILITY');

    expect(() =>
      validateManifest(
        manifest({
          contributes: [{ slot: 'player.background', view: 'views/player.json' }],
        })
      )
    ).toThrow('UNSUPPORTED_CAPABILITY');
  });

  it('将可选不支持权限标为降级并从实际授权集合中剔除', async () => {
    const packageManifest = manifest({
      entry: { worker: 'scripts/worker.js' },
      optionalPermissions: ['storage.own', 'visualization.read'],
    });
    const parsed = await validatePluginArchive(archive(packageManifest));

    expect(parsed.unsupportedOptionalPermissions).toEqual([
      'visualization.read',
    ]);
    expect(
      filterSupportedPermissions(packageManifest, [
        'ui.player.replace',
        'storage.own',
        'visualization.read',
      ])
    ).toEqual(['ui.player.replace', 'storage.own']);
  });

  it('声明式视图和脚本可声明队列与歌词读取权限，纯主题不具备读取入口', () => {
    const viewManifest = manifest({
      permissions: ['ui.player.replace', 'queue.read', 'lyrics.read'],
    });
    const workerOnly = {
      ...viewManifest,
      contributes: [{ slot: 'policy.next' }],
      entry: { worker: 'scripts/worker.js' },
    };

    expect(
      capabilitySupportsManifest('permissions', 'queue.read', viewManifest)
    ).toBe(true);
    expect(
      capabilitySupportsManifest('permissions', 'lyrics.read', viewManifest)
    ).toBe(true);
    const themeOnly = manifest({
      contributes: [{ slot: 'theme.tokens', tokens: 'themes/local.json' }],
    });
    expect(
      capabilitySupportsManifest('permissions', 'queue.read', themeOnly)
    ).toBe(false);
    expect(
      capabilitySupportsManifest('permissions', 'queue.read', workerOnly, true)
    ).toBe(true);
  });

  it('授权面板与宿主使用相同的视图和脚本授权条件', () => {
    const panel = {
      ...ExtensionManagerPanel.methods,
      extState: { runtimeCapabilities: { available: true } },
    };
    const view = manifest({
      optionalPermissions: ['lyrics.read', 'storage.own', 'policy.next'],
    });
    const permissions = [...view.permissions, ...view.optionalPermissions];
    panel.openPermModal({ ...view, grantedPermissions: permissions });
    expect(panel.editingGrants).toEqual(['ui.player.replace', 'lyrics.read']);
    expect(panel.editingGrants).toEqual(
      filterSupportedPermissions(view, permissions, true)
    );

    const worker = manifest({
      entry: { worker: 'scripts/worker.js' },
      contributes: [{ slot: 'policy.next' }],
      permissions: ['policy.next'],
    });
    expect(panel.permissionSupported(worker, 'lyrics.read')).toBe(true);
    expect(panel.permissionSupported(worker, 'policy.next')).toBe(true);
    panel.extState.runtimeCapabilities.available = false;
    expect(panel.permissionSupported(worker, 'policy.next')).toBe(false);
  });

  it('兼容读取旧安装记录并阻止不可运行插件启用或贡献', async () => {
    const manager = new ExtensionManager();
    manager.state.profile = 'guest';
    manager.state.selections.desktop['player.page'] = 'org.example.legacy';
    manager._webStore = {
      version: 1,
      safeMode: false,
      scriptsEnabled: true,
      quarantined: [],
      selections: {
        desktop: { 'player.page': 'org.example.legacy' },
        mobile: {},
      },
      builtinEnabled: {},
      packages: {
        'org.example.legacy': {
          id: 'org.example.legacy',
          version: '1.0.0',
          sha256: 'legacy',
          manifest: manifest({
            id: 'org.example.legacy',
            contributes: [
              {
                slot: 'player.page',
                platform: 'desktop',
                view: 'views/player.json',
              },
              { slot: 'player.background', view: 'views/player.json' },
            ],
          }),
          views: {
            'views/player.json': { type: 'Column' },
          },
          themes: {},
          scripts: {},
          enabled: true,
          generation: 1,
          source: 'local-file',
        },
      },
      permissions: {
        guest: {
          'org.example.legacy': {
            publisher: 'Example',
            granted: ['ui.player.replace'],
            revoked: [],
          },
        },
      },
      configs: {},
    };

    manager._syncFromWeb();
    const plugin = manager.getPlugin('org.example.legacy');
    expect(plugin?.runnable).toBe(false);
    expect(plugin?.enabled).toBe(false);
    expect(plugin?.unsupportedCapabilities).toContain('slot:player.background');
    expect(manager.getSlotCandidates('desktop', 'player.page')).not.toContain(
      plugin
    );
    expect(manager.resolveSlot('desktop', 'player.page').mode).toBe('builtin');
    await expect(
      manager.setEnabled('org.example.legacy', true)
    ).rejects.toThrow('UNSUPPORTED_CAPABILITY');
  });

  it('依据原生运行时探测结果更新策略能力的可运行状态', () => {
    const manager = new ExtensionManager();
    manager._hydrateNativeSnapshot({
      safeMode: false,
      scriptsEnabled: true,
      quarantined: [],
      selections: { desktop: {}, mobile: {} },
      packages: [
        {
          ...manifest({
            id: 'org.example.policy',
            entry: { worker: 'scripts/worker.js' },
            contributes: [
              {
                slot: 'player.page',
                platform: 'desktop',
                view: 'views/player.json',
              },
              { slot: 'policy.next' },
            ],
            permissions: ['ui.player.replace', 'policy.next'],
          }),
          enabled: true,
          generation: 1,
          views: { 'views/player.json': { type: 'Column' } },
          themes: {},
          builtin: false,
        },
      ],
    });

    expect(manager.getPlugin('org.example.policy')?.runnable).toBe(false);
    expect(manager.getPlugin('org.example.policy')?.enabled).toBe(false);

    manager.state.runtimeCapabilities.available = true;
    manager._reconcileCapabilityAvailability();
    expect(manager.getPlugin('org.example.policy')?.runnable).toBe(true);
    expect(manager.getPlugin('org.example.policy')?.enabled).toBe(true);
  });
});
