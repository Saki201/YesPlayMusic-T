import { describe, expect, it, vi } from 'vitest';
import { createSSRApp } from 'vue';
import { renderToString } from 'vue/server-renderer';
import { compileClientTheme } from '@/extensions/clientTheme';
import { validateThemeTokens, validateViewTree } from '@/extensions/contract';
import DeclarativeView from '@/extensions/DeclarativeView.vue';

vi.mock('@/api/track', () => ({
  getLyric: vi.fn(),
  peekLyricCache: vi.fn(),
}));

describe('主题动效与资源透明度', () => {
  it('页面和悬浮共用时长与曲线，歌词可覆盖曲线，并遵守减少动态效果偏好', () => {
    const css = compileClientTheme('desktop', {
      'motion.page': 'slide',
      'motion.hover': 'scale',
      'motion.lyrics': 'focus',
      'motion.duration': '320ms',
      'motion.curve': '0.1,0,0.3,1',
      'motion.lyricCurve': '0.25, 0.5, 0.75, 1',
    }).replace(/\s/g, '');

    expect(css).toMatch(/^@media\(prefers-reduced-motion:no-preference\)\{/);
    expect(css).toContain('.primary-tab-pane.is-active');
    expect(css).toContain('.secondary-route-pane.is-active');
    expect(css).toContain('ypm-enter-slide320mscubic-bezier(0.1,0,0.3,1)');
    expect(css).toContain('.ext-lyric-line.is-active');
    expect(css).toContain('.lyrics-container.line.highlight');
    expect(css).toContain('ypm-enter-focus320mscubic-bezier(0.25,0.5,0.75,1)');
    expect(css).toContain('@media(hover:hover)');
    expect(css).toContain('scale320mscubic-bezier(0.1,0,0.3,1)');
    expect(css).toContain(':hover{scale:1.025}');
  });

  it('关闭悬浮效果时不叠加旧版抬升动画', () => {
    const css = compileClientTheme('desktop', {
      'layout.motion': 'lift',
      'motion.hover': 'none',
    });
    expect(css).toMatch(/transition:\s*none/);
    expect(css).not.toContain('translateY(-4px)');
  });

  it.each(['desktop', 'mobile'])('%s 的深色覆盖只作用于本平台', platform => {
    const tokens = {
      'asset.backgroundOpacity': '0',
      'asset.textureOpacity': '0.125',
      'motion.page': 'fade',
      'motion.duration': '10ms',
      'dark.asset.backgroundOpacity': '1',
      'dark.motion.page': 'zoom',
      'dark.motion.duration': '999ms',
    };
    const css = compileClientTheme(platform, tokens);
    const root =
      platform === 'desktop' ? "data-mobile='false'" : "data-mobile='true'";
    const other =
      platform === 'desktop' ? "data-mobile='true'" : "data-mobile='false'";
    expect(css).toContain(root);
    expect(css).not.toContain(other);
    for (const [selector, opacity, animation] of [
      ["body:not([data-theme='dark'])", '0', 'ypm-enter-fade 10ms'],
      ["body[data-theme='dark']", '1', 'ypm-enter-zoom 999ms'],
    ]) {
      const rules = css.split('}').filter(rule => rule.includes(selector));
      const scoped = rules.join('}');
      expect(scoped).toContain('--theme-background-opacity: ' + opacity);
      expect(scoped).toContain('--theme-texture-opacity: 0.125');
      expect(scoped).toContain(animation);
    }
  });

  it.each([
    ['motion.page', 'spin'],
    ['motion.hover', 'fade'],
    ['motion.lyrics', 'zoom'],
    ['motion.duration', '9ms'],
    ['motion.duration', '1000ms'],
    ['motion.duration', '2s'],
    ['motion.curve', '0.3,0,1'],
    ['motion.curve', '0,-0.1,0.2,1'],
    ['motion.lyricCurve', '0,0,1.001,1'],
    ['dark.motion.curve', '0,0,1,1);color:red'],
    ['asset.backgroundOpacity', '-1'],
    ['dark.asset.textureOpacity', '1.01'],
    ['asset.textureOpacity', '0.0001'],
  ])('拒绝非法配置 %s = %s', (key, value) => {
    expect(() => validateThemeTokens({ [key]: value })).toThrow(
      'INVALID_MANIFEST'
    );
  });
});

function renderVisualizer(
  variant: string,
  positionMs: number,
  permissions: string[],
  { visible = true, playing = true, durationMs = 120000 } = {}
) {
  const view = { type: 'Column', children: [{ type: 'Visualizer', variant }] };
  expect(validateViewTree(view)).toBe(true);
  const app = createSSRApp(DeclarativeView, {
    view,
    plugin: { id: 'org.example.motion', grantedPermissions: permissions },
    manager: { getPluginViewState: () => ({}) },
    platform: 'desktop',
    slotName: 'player.bar',
    visible,
  });
  const session = {
    getSnapshot: () => ({ playing, positionMs, durationMs }),
  };
  app.config.globalProperties.$store = { state: { player: { session } } };
  app.component('SvgIcon', { render: () => null });
  return renderToString(app);
}

describe('声明式播放可视化', () => {
  it('单独嵌入可视化时按播放读取权限启用和释放进度时钟', () => {
    const vm = {
      view: { type: 'Row', children: [{ type: 'Visualizer' }] },
      grantedSet: new Set(['playback.read']),
      lyricsTrackId: null,
    };
    const needsPosition = () => DeclarativeView.computed.needsPosition.call(vm);
    expect(needsPosition()).toBe(true);
    vm.grantedSet.clear();
    expect(needsPosition()).toBe(false);
  });

  it.each(['bars', 'ring', 'wave'])(
    '授予播放读取权限后渲染 %s 并随进度变化',
    async variant => {
      const permissions = ['playback.read'];
      const start = await renderVisualizer(variant, 0, permissions);
      const halfway = await renderVisualizer(variant, 60000, permissions);
      expect(start).toMatch(/--played:\s*0%/);
      expect(halfway).toContain('theme-visualizer ' + variant);
      expect(halfway).toContain('running');
      expect(halfway).toMatch(/--played:\s*50%/);
      const filled = halfway.match(/class="elapsed"/g) || [];
      expect(filled).toHaveLength(variant === 'ring' ? 0 : 16);
    }
  );

  it('暂停或隐藏时停止律动，未知时长和越界进度保持有效百分比', async () => {
    const permissions = ['playback.read'];
    const hidden = await renderVisualizer('wave', 150000, permissions, {
      visible: false,
    });
    const paused = await renderVisualizer('bars', 60000, permissions, {
      playing: false,
      durationMs: 0,
    });
    expect(hidden).not.toContain('running');
    expect(hidden).toMatch(/--played:\s*100%/);
    expect(paused).not.toContain('running');
    expect(paused).toMatch(/--played:\s*0%/);
  });

  it('仅有播放控制权限时隐藏可视化节点与播放进度', async () => {
    const permissions = ['playback.control'];
    const start = await renderVisualizer('bars', 0, permissions);
    expect(start).not.toContain('theme-visualizer');
    expect(await renderVisualizer('bars', 60000, permissions)).toBe(start);
  });
});
