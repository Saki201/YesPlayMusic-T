import { describe, expect, it } from 'vitest';
import { compileLayoutV2 } from '@/extensions/layoutV2';
import { themeRoot } from '@/extensions/clientTheme';
import schema from '../../contracts/plugins/theme.v2.json';

const root = themeRoot('desktop');
const compile = (layout: unknown) => compileLayoutV2(root, layout, false);

describe('主题引擎 2.0 桌面布局', () => {
  it('保留未指定布局的默认样式，移动端不生成桌面布局', () => {
    expect(compile(undefined)).toBe('');
    expect(compile({})).toBe('');
    expect(
      compileLayoutV2(
        themeRoot('mobile'),
        { titleHeight: 74, barWidth: 580, coverGap: 12 },
        true
      )
    ).toBe('');
    expect(compile(Object.create({ titleHeight: '1px; position:fixed' }))).toBe(
      ''
    );
  });

  it('拒绝协议之外的 CSS、非整数尺寸和越界值', () => {
    for (const layout of [
      [],
      null,
      { css: 'html{}' },
      { titleHeight: 50 },
      { barWidth: 1024.2 },
      { dockWidth: '220px' },
      { coverGap: NaN },
      { collapseAt: 1049 },
      { searchPosition: 'dock;}body{' },
      { trackOrder: 'title-title-cover' },
    ])
      expect(() => compile(layout)).toThrow('INVALID_MANIFEST');
  });

  it('标题栏、搜索和内容区共用顶部尺寸，侧栏可居右、手动收起和自动收起', () => {
    const css = compile({
      titleHeight: 74,
      titleStyle: 'floating',
      searchWidth: 310,
      searchPosition: 'dock',
      dockWidth: 238,
      collapseAt: 1240,
    });
    expect(css).toContain(root + ' #app > main.main-stage { top:82px');
    expect(css).toContain('.win-controls { height:73px');
    expect(css).toContain('--dock-space:262px');
    expect(css).toContain('.theme-dock { top:144px');
    expect(css).toContain('.dock-right');
    expect(css).toContain('.dock-compact { --dock-space:88px');
    expect(css).toContain('(min-width:1050px) and (width < 1240px)');
    expect(css).toContain('width:310px !important');
    expect(css).toContain('prefers-reduced-motion:no-preference');
    expect(css).not.toContain('display:none !important');
  });

  it('默认沿用导航区的搜索位置，显式位置覆盖布局默认值', () => {
    expect(compile({ dockWidth: 220 })).toContain('.dock-search');
    expect(compile({ searchPosition: 'center' })).toContain(
      'translate(-50%,-50%)'
    );
    expect(compile({ searchPosition: 'end' })).toContain(
      'inset:auto !important'
    );
    expect(compile({ titleStyle: 'solid' })).toContain(
      'background:var(--color-solid-bg)'
    );
    expect(compile({ collapseAt: 1050 })).not.toContain('.dock-toggle');
  });

  it('播放栏锚定到内容区，支持窗口断点和栏内断点', () => {
    for (const [barAlign, margin] of Object.entries({
      start: '0 auto',
      center: 'auto',
      end: 'auto 0',
    })) {
      const css = compile({
        barAlign,
        barWidth: 480,
        barHeight: 56,
        barInset: 8,
        compactAt: 800,
      });
      expect(css).toContain('margin-inline:' + margin + ';');
      expect(css).toContain('max-width:480px');
      expect(css).toContain('min-height:56px');
      expect(css).toContain('padding-bottom:88px');
      expect(css).toContain('var(--dock-left,0px)');
      expect(css).toContain('var(--dock-right,0px)');
      expect(css).toContain('@media (width < 800px)');
      expect(css).toContain('@container ypm-bar');
    }
  });

  it.each(schema.layout.trackOrder)(
    '歌曲行 %s 保留选择列、序号、时长及虚拟行高',
    trackOrder => {
      const css = compile({ trackOrder });
      const selectors = {
        cover: '.cover-box',
        title: ':is(.title-and-artist,.album)',
        actions: '.actions',
      };
      for (const [key, selector] of Object.entries(selectors)) {
        expect(css).toContain(
          selector + ' { order:' + trackOrder.split('-').indexOf(key)
        );
      }
      expect(css).toContain('.select-col { order:-2');
      expect(css).toContain('.no { order:-1');
      expect(css).toContain(':is(.time,.count) { order:3');
      expect(css).not.toContain('height:');
    }
  );

  it.each(schema.layout.coverPosition)(
    '封面位于 %s，文字保留点击，歌手卡片保持原样',
    coverPosition => {
      const css = compile({ coverPosition, coverGap: 0 });
      const reversed = ['end', 'bottom'].includes(coverPosition);
      expect(css).toContain('gap:0px !important');
      expect(css).toContain(
        '.item:not(.artist) > .cover { width:100%; order:' + Number(reversed)
      );
      expect(css).toContain('pointer-events:auto');
      expect(css.includes('min(40%,88px)')).toBe(
        ['start', 'end'].includes(coverPosition)
      );
      expect(css.includes('linear-gradient')).toBe(coverPosition === 'overlay');
    }
  );
});
