import { compileComponentTemplates } from './componentTemplates';
import { validateThemeV2 } from './themeV2';

const dock = '.has-theme-dock';
const nav = ' nav[data-tauri-drag-region]';
const bar = ' .ext-shell-bar.is-desktop';
const desktop = '(min-width:1050px)';
const smooth = desktop + ' and (prefers-reduced-motion:no-preference)';
const duration = '320ms cubic-bezier(.24,.8,.28,1)';

function titleBar(layout, rule) {
  const { titleHeight, titleStyle, searchWidth } = layout;
  const floating = titleStyle === 'floating';
  const height = titleHeight ?? 64;
  const inset = floating ? 12 : 0;
  const top = height + (floating ? 8 : 0);

  if (titleHeight || titleStyle) {
    rule(
      nav,
      `height:${height}px; grid-template-rows:100%; box-sizing:border-box`
    );
    rule(nav + ' .win-controls', `height:${height - 1}px`);
    // 系统材质和自定义壁纸会单独裁切主内容，统一从标题栏下沿开始布局。
    rule(' > main.main-stage', `top:${top}px`);
    rule(' > main > .tab-scroller', 'padding-top:12px');
    if (floating) {
      rule(
        nav,
        'inset:8px 12px auto; border-radius:22px; box-shadow:0 5px 18px #10132b16'
      );
      rule(nav + ' .win-btn.close', 'border-radius:0 22px 22px 0');
    } else if (titleStyle === 'solid') {
      rule(nav, 'background:var(--color-solid-bg) !important');
    }
  }

  if (searchWidth) {
    rule(
      nav + ' .search-box .container',
      'width:min(' + searchWidth + 'px,21vw)'
    );
    rule(
      dock + nav + ' .search-box .container',
      'width:' + searchWidth + 'px',
      desktop
    );
  }
  return { top, inset };
}

function navigation(layout, rule) {
  const { top, inset } = titleBar(layout, rule);
  const { searchPosition, dockWidth, collapseAt } = layout;
  const search = nav + ' .search-box';
  const panel = ' .theme-dock';
  const center =
    'position:absolute !important; inset:50% auto auto 50% !important; transform:translate(-50%,-50%); width:auto !important';
  // 优先使用 v2 位置，未指定则继承 client.navigation 的 search 选项。
  const inDock = searchPosition ? dock : dock + ':where(.dock-search)';
  if (dockWidth) rule(dock, `--dock-space:${dockWidth + 24}px`, desktop);
  rule(dock + nav, 'grid-template-columns:minmax(0,1fr) 0 auto', desktop);
  rule(dock + panel, `top:${top + 14}px !important`, desktop);
  if (searchPosition === 'center' || searchPosition === 'end') {
    rule(
      dock + search,
      searchPosition === 'center'
        ? center
        : 'position:relative !important; inset:auto !important; width:auto !important',
      desktop
    );
  } else {
    rule(inDock + panel, `top:${top + 62}px !important`, desktop);
    // 以标题栏为包含块，不因祖先 backdrop-filter 改变 fixed 元素的定位基准。
    rule(
      inDock + search,
      `position:absolute !important; inset:calc(100% + 15px) auto auto ${16 - inset}px !important; width:calc(var(--dock-space) - 24px) !important`,
      desktop
    );
    rule(
      inDock + ':where(.dock-right)' + search,
      `left:auto !important; right:${16 - inset}px !important`,
      desktop
    );
    rule(
      inDock + search + ' .container',
      'width:100% !important; height:38px',
      desktop
    );
    rule(
      inDock + ':not(.dock-right)' + search + ' .search-suggest-panel',
      'left:0; right:auto',
      desktop
    );
  }
  if (searchPosition === 'center')
    rule(
      dock + search + ' .search-suggest-panel',
      'left:50% !important; right:auto !important; translate:-50% 0',
      desktop
    );
  if (!collapseAt) return;
  rule(dock + panel, 'transition:width ' + duration, smooth);
  rule(
    dock + ' > main.main-stage',
    `transition:left ${duration},right ${duration}`,
    smooth
  );
  rule(
    dock + nav + ' .navigation-links',
    'visibility:hidden; pointer-events:none',
    desktop
  );

  function rail(scope, media) {
    // 保留路由链接、焦点和滚动容器；文字仅在视觉上缩起。
    rule(scope, '--dock-space:88px', media);
    rule(
      scope + panel,
      `top:${top + 14}px !important; padding:8px; overflow-x:hidden`,
      media
    );
    rule(
      scope + panel + ' .region-layout',
      'flex-direction:column; flex-basis:auto; padding:0 !important',
      media
    );
    rule(
      scope + panel + ' a',
      'justify-content:center; padding-inline:0; gap:0',
      media
    );
    rule(
      scope + panel + ' :is(a span,h3)',
      'position:absolute; width:1px; height:1px; overflow:hidden; clip-path:inset(50%)',
      media
    );
    if (searchPosition !== 'end' && searchPosition !== 'center') {
      rule(scope + search, center, media);
      rule(
        scope + search + ' .container',
        `width:${layout.searchWidth ?? 220}px !important`,
        media
      );
      rule(
        scope + search + ' .search-suggest-panel',
        'left:50% !important; right:auto !important; translate:-50% 0',
        media
      );
    }
  }
  rail(dock + '.dock-compact', desktop);
  if (collapseAt > 1050) {
    const compact = desktop + ' and (width < ' + collapseAt + 'px)';
    rail(dock, compact);
    rule(dock + nav + ' .dock-toggle', 'display:none', compact);
  }
}

function playerBar(layout, rule) {
  const { barWidth, barHeight, barInset, barAlign, compactAt } = layout;
  if (!barWidth && !barHeight && !barInset && !barAlign && !compactAt) return;
  const inset = barInset ?? 16;
  const width = barWidth ?? 920;
  const height = barHeight ?? 68;
  const left = 'var(--dock-left,0px)';
  const right = 'var(--dock-right,0px)';
  const margins =
    barAlign === 'start' ? '0 auto' : barAlign === 'end' ? 'auto 0' : 'auto';
  // 留白和内容区共用同一侧栏宽度。高度是下限，允许多行内容自然撑开。
  rule(
    bar,
    `left:calc(${left} + ${inset}px); right:calc(${right} + ${inset}px);
    width:calc(100% - ${left} - ${right} - ${2 * inset}px); max-width:${width}px;
    margin-inline:${margins}; margin-bottom:0; bottom:${inset}px; min-height:${height}px;
    display:flex; align-items:center; padding-block:4px; container:ypm-bar / inline-size`
  );
  rule(
    bar + ' .ext-shell-body',
    'min-width:0; overflow-x:auto; scrollbar-width:none'
  );
  const hasBar = '.has-player:has(' + bar + ') > main';
  rule(hasBar, 'bottom:0');
  rule(hasBar + ' > .tab-scroller', `padding-bottom:${height + inset + 24}px`);
  if (layout.collapseAt) {
    rule(
      dock + bar + ':not(.slide-up-enter-active,.slide-up-leave-active)',
      `transition:left ${duration},right ${duration},width ${duration}`,
      smooth
    );
  }
  if (compactAt) {
    const compact = '(width < ' + compactAt + 'px)';
    rule(bar + ' .ext-dir-row > .ext-volume', 'display:none', compact);
    rule(bar, 'padding-inline:12px', compact);
  }
  // 宽屏也可能被指定为很短的播放栏，按组件实际宽度再次收紧。
  rule(
    bar + ' .ext-shell-body > .ext-dir-row',
    'gap:8px !important',
    '@container ypm-bar (max-width:540px)'
  );
  rule(
    bar + ' .ext-dir-row > .ext-volume',
    'display:none',
    '@container ypm-bar (max-width:540px)'
  );
}

function components(layout, rule) {
  if (layout.trackOrder) {
    const track = ' .track-list .track > ';
    const columns = {
      cover: '.cover-box',
      title: ':is(.title-and-artist,.album)',
      actions: '.actions',
    };
    rule(track + '.select-col', 'order:-2');
    rule(track + '.no', 'order:-1');
    layout.trackOrder.split('-').forEach((key, index) => {
      rule(track + columns[key], 'order:' + index + '; min-width:0');
    });
    rule(track + '.cover-box', 'margin:0 12px 0 0');
    rule(track + '.actions', 'margin:0 10px; width:auto');
    rule(track + ':is(.time,.count)', 'order:3');
  }
  const pos = layout.coverPosition;
  const item = ' .cover-row > .item:not(.artist)';
  if (layout.coverGap !== undefined)
    rule(' .cover-row', 'gap:' + layout.coverGap + 'px !important');
  if (!pos) return;
  const side = pos === 'start' || pos === 'end';
  const reverse = pos === 'bottom' || pos === 'end';
  const columns = side
    ? reverse
      ? 'minmax(0,1fr) min(40%,88px)'
      : 'min(40%,88px) minmax(0,1fr)'
    : 'minmax(0,1fr)';
  rule(
    item,
    `display:grid; min-width:0; gap:10px; grid-template-columns:${columns}`
  );
  rule(
    item + ' > .cover',
    `width:100%; order:${reverse ? 1 : 0}; grid-row:auto`
  );
  if (pos === 'overlay') return;
  rule(
    item + ' > .text',
    'order:0; grid-row:auto; align-self:center; position:static; min-width:0; padding:0; margin:0; color:inherit; background:none; pointer-events:auto'
  );
}

// root 由宿主的 themeRoot() 生成。包内所有值按共享协议校验，禁止原始 CSS。
export function compileLayoutV2(root, layout, mobile) {
  if (mobile || layout === undefined) return '';
  validateThemeV2({ layout });
  layout = { ...layout };
  const rules = [];
  function rule(selector, css, media) {
    const block = root + ' #app' + selector + ' { ' + css + ' }';
    rules.push(
      media
        ? (media.startsWith('@') ? media : '@media ' + media) +
            ' { ' +
            block +
            ' }'
        : block
    );
  }
  if (
    layout.titleStyle ||
    layout.titleHeight ||
    layout.searchPosition ||
    layout.searchWidth ||
    layout.dockWidth ||
    layout.collapseAt
  )
    navigation(layout, rule);
  playerBar(layout, rule);
  components(layout, rule);
  if (layout.coverPosition === 'overlay')
    rules.push(
      compileComponentTemplates({ 'template.cover': 'overlay' }, root + ' #app')
    );
  return rules.join('\n');
}
