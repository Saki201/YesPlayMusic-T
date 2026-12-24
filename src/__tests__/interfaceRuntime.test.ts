import { afterEach, describe, expect, it, vi } from 'vitest';
import { readFileSync } from 'node:fs';
import {
  buildStoredPluginZip,
  validatePluginArchive,
} from '@/extensions/contract';
import { ExtensionManager } from '@/extensions/manager';
import { defaultFiles } from '../../scripts/build-default-theme.mjs';
import {
  allowedAction,
  allowedValues,
  defaultInterface,
  pathValue,
  validateInterfaceView,
} from '@/extensions/interface/runtime';
import { timeline } from '@/extensions/interface/timeline';

vi.mock('@/api/track', () => ({ getLyric: vi.fn(), peekLyricCache: vi.fn() }));
vi.mock('@/utils/auth', () => ({ isLoggedIn: () => false }));
vi.mock('@/utils/mobile', () => ({ mobileState: { isMobile: false } }));

const files = defaultFiles();
const manifest = files['manifest.json'];
const key = 'client.interface';
const base = defaultInterface.templates['page.home'];
const check = (tree, options = {}) =>
  validateInterfaceView(
    { type: 'Interface', templates: { 'page.home': tree }, ...options },
    manifest
  );
afterEach(() => vi.unstubAllGlobals());

describe('桌面默认界面可由外部包提供', () => {
  it('发布的安装包与五份公共模板逐项一致，未依赖内置插件 ID', async () => {
    const bytes = new Uint8Array(
      readFileSync('examples/themes/Default.ypmplugin')
    );
    expect(bytes).toEqual(buildStoredPluginZip(files));
    const pkg = await validatePluginArchive(bytes.buffer);
    expect(pkg.views['interface.json']).toEqual(defaultInterface);
    expect(pkg.manifest.id.startsWith('builtin.')).toBe(false);
  });
  it('作者文档的示例包和队列模板可直接通过安装校验', async () => {
    const doc = readFileSync('docs/THEME-INTERFACE.md', 'utf8');
    const [meta, tokens, view, header] = Array.from(
      doc.matchAll(/```json\r?\n([\s\S]+?)```/g),
      block => JSON.parse(block[1])
    );
    const pack = () =>
      validatePluginArchive(
        buildStoredPluginZip({
          'manifest.json': meta,
          'theme.json': tokens,
          'interface.json': view,
        }).buffer
      );
    expect((await pack()).views['interface.json']).toEqual(view);
    meta.permissions.push('ui.player.replace', 'queue.read');
    view.templates['queue.header'] = header;
    expect((await pack()).views['interface.json']).toEqual(view);
  });
  it('改用第三方 ID 安装整套界面，重启、撤权和卸载正常回退', async () => {
    const saved = new Map();
    vi.stubGlobal('localStorage', {
      getItem: k => saved.get(k) ?? null,
      setItem: (k, v) => saved.set(k, v),
    });
    const id = 'org.example.independent';
    const clone = {
      ...files,
      'manifest.json': { ...manifest, id, publisher: '独立作者' },
    };
    const bytes = buildStoredPluginZip(clone);
    let manager = new ExtensionManager();
    const init = () => manager.init({ state: { data: {} } }, { invoke: null });
    try {
      await init();
      expect(manager.activeInterface).toBeNull();
      await manager.installPackage({
        bytes,
        grantedPermissions: manifest.permissions,
      });
      await manager.applyTheme('desktop', id);
      expect(manager.activeInterface.view).toEqual(defaultInterface);
      expect(manager.resolveSlot('mobile', key).mode).toBe('builtin');
      manager.dispose();
      manager = new ExtensionManager();
      await init();
      expect(manager.activeInterface.plugin.id).toBe(id);
      await manager.setSafeMode(true);
      expect(manager.activeInterface).toBeNull();
      await manager.setSafeMode(false);
      expect(manager.activeInterface.view).toEqual(defaultInterface);
      await manager.updatePermissions(id, [], ['ui.layout.replace']);
      expect(manager.activeInterface).toBeNull();
      await manager.uninstallPackage(id, true);
      expect(manager.getPlugin(id)).toBeNull();
    } finally {
      manager.dispose();
    }
  });
  it('可重排、嵌套、循环和插入局部交互', () => {
    expect(
      check([
        {
          type: 'Glass',
          children: [...base].reverse(),
          frames: [{ x: -20 }, { x: 0 }],
        },
        { type: 'Button', toggle: 'shown', label: '更多' },
        {
          type: 'When',
          bind: 'state.shown',
          children: [
            {
              type: 'Each',
              bind: 'recommendations',
              children: [{ type: 'Text', bind: 'item' }],
            },
          ],
        },
      ])
    ).toBe(true);
  });
  it.each([
    { type: 'Part', name: 'artists' },
    { type: 'Omit', name: 'unknown' },
    { type: 'Text', html: 'value' },
    { type: 'Button', action: 'window.close()' },
    { type: 'Box', children: [] },
    { type: 'When', bind: 'open', children: [{ type: 'Row', children: base }] },
    {
      type: 'Each',
      bind: 'items',
      children: [{ type: 'Each', bind: 'items', children: [{ type: 'Text' }] }],
    },
    { type: 'Text', frames: [{ x: -400 }, {}] },
    { type: 'Text', frames: [{ style: 'foo' }, {}] },
    { type: 'Text', curve: 'arbitrary-code' },
  ])('拒绝越权或无效节点 %j', node => {
    expect(() => check([...base, node])).toThrow();
  });
  it('校验原生窗口样式、桌面歌词和播放界面权限', () => {
    expect(() =>
      check(base, { rules: [{ selector: 'body', style: 'display:none' }] })
    ).toThrow();
    expect(() => check(base, { osd: { sizePercent: 999 } })).toThrow();
    expect(() =>
      validateInterfaceView(defaultInterface, {
        ...manifest,
        permissions: ['ui.layout.replace'],
      })
    ).toThrow();
  });
  it('运行时按实际授权校验播放模板，即使清单中仍申请了权限', () => {
    expect(() =>
      validateInterfaceView(defaultInterface, {
        ...manifest,
        grantedPermissions: ['ui.contribute', 'ui.layout.replace'],
      })
    ).toThrow(/ui.player.replace/);
    expect(() =>
      validateInterfaceView(defaultInterface, {
        ...manifest,
        permissions: ['ui.contribute', 'ui.layout.replace'],
        grantedPermissions: manifest.permissions,
      })
    ).toThrow(/ui.player.replace/);
  });
  it('阻止跨权限读取、原型访问和动态脚本调用', () => {
    expect(pathValue({ title: '安全' }, 'title.constructor')).toBeUndefined();
    expect(pathValue({ nested: { title: '安全' } }, 'nested.title')).toBe(
      '安全'
    );
    for (const name of [
      'page.loginAccount',
      'page.settings',
      'player.track',
      'queue.row',
      'lyrics.line',
    ])
      expect(allowedValues(name, [], { title: '私有' })).toEqual({});
    const fn = vi.fn();
    expect(
      allowedAction('player.bar', [], { toggle: fn }, 'toggle')
    ).toBeUndefined();
    expect(
      allowedAction(
        'player.bar',
        ['playback.control'],
        { toggle: fn },
        'toggle'
      )
    ).toBe(fn);
    expect(allowedAction('track.row', [], {}, 'toString')).toBeUndefined();
  });
  it('关键帧在卸载时取消并遵循减少动态效果设置', () => {
    const cancel = vi.fn(),
      animate = vi.fn(() => ({ cancel }));
    const hooks = timeline({ frames: [{ opacity: 0 }, { scale: 100 }] });
    const el = { animate };
    hooks.onVnodeMounted({ el });
    expect(animate).toHaveBeenCalledOnce();
    hooks.onVnodeBeforeUnmount({ el });
    expect(cancel).toHaveBeenCalledOnce();
    vi.stubGlobal('matchMedia', () => ({ matches: true }));
    hooks.onVnodeMounted({ el });
    expect(animate).toHaveBeenCalledOnce();
  });
});
