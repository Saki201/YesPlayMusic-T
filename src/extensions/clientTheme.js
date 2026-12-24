import { validateThemeTokens } from './contract';
import { compileMotion } from './themeMotion';
import { compileComponentTemplates } from './componentTemplates';

// 包只引用语义区域。新增或更换宿主组件时，在这里维护挂点。
const surfaces = {
  canvas: 'body',
  navigation:
    'nav[data-tauri-drag-region], .navigation-links, .theme-dock, .mobile-topbar, .mobile-tabbar',
  navItem:
    '.navigation-links a, .theme-dock a, .mobile-tabbar .tab-btn, .sidebar-nav .nav-item',
  navActive:
    '.navigation-links a.active, .theme-dock a.router-link-exact-active, .theme-dock .selection-lens, .mobile-tabbar .tab-btn.active, .sidebar-nav .nav-item.active',
  searchBox:
    'nav .search-box .container, .toolbar-search, .cloud-search, .search-pill, .inline-search-bar',
  home: '.home, .mobile-home',
  explore: '.explore-page, .mobile-explore',
  library: '.library-page, .mobile-library',
  search: '.search-page, .mobile-search-view, .mobile-search-overlay',
  playlist: '.playlist, .mobile-playlist, .mobile-daily',
  album: '.album-page, .mobile-album',
  artist: '.artist-page, .mobile-artist',
  hero: '.playlist-info, .artist-info, .liked-songs, .pl-hero, .album-hero, .artist-hero, .liked-banner, .daily-hero',
  heading:
    'main h1, main h2, .index-row > .title, .section-title, .playlist-info .title, .artist-info .name, .sidebar-title, .shelf-head, .primary-title, .pl-title, .album-title, .artist-name',
  card: '.cover-row > .item, .explore-grid .grid-card, .mobile-home .shortcut-item, .quick-card, .latest-card',
  cover:
    '.cover-row > .item:not(.artist) .cover-container > :is(img, .shade), .playlist-info .cover-container > img, .track .cover-box, .grid-card .cover-box, .cover-frame, .row-cover:not(.round), .ext-cover',
  toolbar:
    '.playlist-toolbar, .cloud-toolbar, .tabs-row, .lib-tabs, .pl-list-bar, .cat-bar, .explore-page .buttons',
  button:
    '.buttons button, .load-more button, .load-more-btn, .pair-btn, .hero-btn, .action-btn, .ext-action-btn, .tool-btn, .local-actions button',
  track:
    '.track-list .track:not(.playing):not(.selected):not(:hover), .track-row:not(.playing):not(.selected), .song-row, .daily-song-row, .list-row',
  playing:
    '.track-list .track.playing, .track-row.playing, .queue-item.playing',
  settings: '.settings-page',
  sidebar: '.settings-sidebar',
  panel:
    '.settings-section:not(.ext-panel), .ext-slot-row, .ext-pkg-card, .bio-card, .ext-card',
  drawer: '.queue-drawer, .dl-drawer, .bottom-sheet, .cat-sheet',
  menu: '.context-menu .menu, .search-suggest-panel',
  dialog: '.modal',
  toast: '.toast',
  player: '.lyrics-page, .ext-shell-page, .mobile-lyrics-page',
  playerBar: '.player, .ext-shell-bar, .mobile-player-bar',
  lyrics:
    '.lyrics-page .right-side, .ext-lyrics, [data-ext-slot="player.lyrics"]',
  queue: '.queue-item, .dl-item',
  icon: '.svg-icon, .tab-icon',
};

const fonts = {
  system: 'system-ui, sans-serif',
  sans: 'Barlow, "Microsoft YaHei", sans-serif',
  serif: 'Georgia, "Songti SC", SimSun, serif',
  mono: 'Consolas, ui-monospace, monospace',
  rounded: 'ui-rounded, "Microsoft YaHei", sans-serif',
};
const shadows = {
  none: 'none',
  soft: '0 4px 16px rgb(0 0 0 / 9%)',
  high: '0 14px 32px rgb(0 0 0 / 18%)',
  block: '3px 3px 0 var(--color-popup-border)',
};
const tracking = { tight: '-0.035em', normal: 'normal', wide: '0.075em' };

const mobileAliases = {
  '--color-primary': ['--m-accent'],
  '--color-primary-bg': ['--m-accent-soft'],
  '--color-body-bg': ['--m-canvas'],
  '--color-solid-bg': ['--m-surface'],
  '--color-secondary-bg': ['--m-surface-muted'],
  '--color-text': ['--m-ink'],
  '--color-secondary': ['--m-ink-secondary', '--m-label-muted'],
  '--color-popup-border': ['--m-hairline', '--m-cover-rim', '--m-glass-border'],
  '--color-popup-highlight': ['--m-glass-highlight'],
  '--color-navbar-bg': ['--m-glass-bg'],
};

function surfaceStyle(values) {
  const { background, tint, color, outline, radius, shadow, font, weight } =
    values;
  return {
    'background-color': background,
    'background-image':
      tint && 'linear-gradient(130deg, ' + tint + ', transparent 78%)',
    color,
    outline: outline && '1px solid ' + outline,
    'outline-offset': outline && '-1px',
    'border-radius': radius,
    'box-shadow': shadows[shadow],
    'font-family': fonts[font],
    'font-weight': weight,
    'letter-spacing': tracking[values.tracking],
  };
}

// 只调整页面骨架与非虚拟化的封面网格，保留标题栏、触控安全区与列表行高。
function layoutRules(options, mobile, rule) {
  const cards = mobile ? '.mobile-explore .explore-grid' : '.cover-row';
  const item = cards + (mobile ? ' > .grid-card' : ' > .item');
  if (options.cards === 'list') {
    rule(
      cards,
      'grid-template-columns: repeat(auto-fit,minmax(min(100%,290px),1fr)) !important; gap:12px !important'
    );
    rule(
      item,
      'display:grid; grid-template-columns:72px minmax(0,1fr); align-items:center; column-gap:14px; text-align:left; padding:8px; box-sizing:border-box'
    );
    rule(
      item + (mobile ? ' .cover-box' : ' .cover'),
      'grid-row:1 / 3; width:72px; margin:0'
    );
    rule(item + ' .text', 'margin:0; min-width:0; grid-row:1 / 3');
  }
  if (options.motion === 'lift') {
    rule(
      item,
      'transition:transform 180ms ease-out',
      '(hover:hover) and (prefers-reduced-motion:no-preference)'
    );
    rule(
      item + ':hover',
      'transform:translateY(-4px)',
      '(hover:hover) and (prefers-reduced-motion:no-preference)'
    );
  } else if (options.motion === 'still') {
    rule(
      item + ', .cover-container, .navigation-links a, .tab-btn',
      'transition:none !important'
    );
  }
  if (mobile) {
    if (options.tabs === 'floating') {
      rule(
        '.mobile-tabbar',
        'left:12px !important; right:12px !important; width:auto !important; border-radius:22px 22px 0 0'
      );
    }
    return;
  }
  if (options.navigation === 'rail') {
    const wide = '(min-width:1050px)';
    rule(
      '#app:not(.has-dock-layout) nav[data-tauri-drag-region]',
      'grid-template-columns:1fr auto; backdrop-filter:none',
      wide
    );
    rule(
      '#app:not(.has-dock-layout) nav .navigation-links',
      'position:fixed; inset:64px auto 0 0; box-sizing:border-box; width:156px; flex-direction:column; justify-content:flex-start; padding:24px 0; gap:10px; border-right:1px solid var(--color-popup-border); background-color:var(--color-navbar-bg); -webkit-app-region:no-drag',
      wide
    );
    rule(
      '#app.has-player:not(.has-dock-layout) nav .navigation-links',
      'bottom:64px',
      wide
    );
    rule('#app:not(.has-dock-layout) > main.main-stage', 'left:156px', wide);
    rule(
      'main .playlist-info, main .artist-info',
      'max-width:100%; box-sizing:border-box',
      wide
    );
    rule('.navigation-buttons', 'padding-left:68px', wide);
  }
  if (options.content) {
    rule(
      '#app > main > .tab-scroller',
      'padding-inline:' +
        (options.content === 'wide' ? '4vw' : '10vw') +
        ' !important'
    );
  }
  if (options.hero === 'trailing') {
    rule(
      '.playlist-info, .artist-info',
      'flex-direction:row-reverse; gap:32px',
      '(min-width:1050px)'
    );
    rule('.playlist-info .info', 'margin-left:0', '(min-width:1050px)');
  }
  if (options.settings === 'right') {
    rule('.settings-page', 'flex-direction:row-reverse', '(min-width:1050px)');
  }
}

function compileMode(root, mobile, tokens) {
  const rules = [];
  const vars = {};
  const groups = {};
  for (const [key, value] of Object.entries(tokens)) {
    if (key.startsWith('--')) {
      vars[key] = value;
      if (key.startsWith('--ypm-plugin-'))
        vars[key.replace('--ypm-plugin-', '--theme-')] = value;
      if (mobile)
        for (const alias of mobileAliases[key] || []) vars[alias] = value;
    } else {
      const [part, property] = key.split('.');
      groups[part] ||= {};
      groups[part][property] = value;
    }
  }
  function rule(selector, declarations, media) {
    const scoped = selector === 'body' ? root : root + ' :is(' + selector + ')';
    const css = scoped + ' { ' + declarations + ' }';
    rules.push(media ? '@media ' + media + ' { ' + css + ' }' : css);
  }
  function declare(selector, values) {
    const declarations = Object.entries(values)
      .filter(([, value]) => value !== undefined)
      .map(([name, value]) => name + ': ' + value + ' !important;');
    if (declarations.length) rule(selector, declarations.join(' '));
  }
  if (groups.canvas?.font)
    vars['--app-font-family'] = fonts[groups.canvas.font];
  if (vars['--color-solid-bg'] && vars['--color-primary'])
    vars['--theme-on-accent'] = vars['--color-solid-bg'];
  declare('body', vars);
  if (mobile && vars['--m-canvas'])
    declare('body', { 'background-color': vars['--m-canvas'] });
  if (mobile && groups.navigation?.background) {
    rules.push(root + ' .mobile-tabbar::before { background:none !important }');
  }
  const layout = { ...groups.layout };
  if (groups.motion?.hover) delete layout.motion;
  layoutRules(layout, mobile, rule);
  if (!mobile && groups.template)
    rules.push(compileComponentTemplates(tokens, root));
  rules.push(compileMotion(root, groups.motion));
  if (groups.asset) {
    declare('body', {
      '--theme-background-opacity': groups.asset.backgroundOpacity,
      '--theme-texture-opacity': groups.asset.textureOpacity,
    });
  }
  for (const [name, selector] of Object.entries(surfaces)) {
    if (!groups[name]) continue;
    const style = surfaceStyle(groups[name]);
    declare(selector, style);
    if (name === 'canvas' && mobile) declare('#app', style);
  }
  return rules.join(String.fromCharCode(10));
}

export function themeRoot(platform) {
  return platform === 'mobile'
    ? "html[data-mobile='true'] body"
    : ":is(html[data-mobile='false'], html:not([data-mobile])) body";
}

export function compileClientTheme(platform, raw) {
  const tokens = validateThemeTokens(raw);
  const base = {};
  const dark = {};
  for (const [name, value] of Object.entries(tokens)) {
    if (name.startsWith('dark.')) dark[name.slice(5)] = value;
    else base[name] = value;
  }
  const mobile = platform === 'mobile';
  const root = themeRoot(platform);
  if (!Object.keys(dark).length) return compileMode(root, mobile, base);
  return (
    compileMode(root + ":not([data-theme='dark'])", mobile, base) +
    compileMode(root + "[data-theme='dark']", mobile, { ...base, ...dark })
  );
}
