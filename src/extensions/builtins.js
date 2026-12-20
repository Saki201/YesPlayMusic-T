// 内置声明式验证预设：与第三方 `.ypmplugin` 使用同一套清单、视图节点与主题变量契约，
// 默认处于停用与未选中状态，确保开箱桌面端与移动端零视觉变化。

export const BUILTIN_DEFAULT_ID = 'builtin';

export const BUILTIN_SLOTS = Object.freeze([
  {
    id: 'client.playlist',
    label: '歌单详情',
    desc: '使用主题包提供的页面布局',
  },
  { id: 'client.album', label: '专辑详情', desc: '使用主题包提供的页面布局' },
  { id: 'client.search', label: '搜索结果', desc: '使用主题包提供的页面布局' },
  { id: 'client.library', label: '音乐库', desc: '使用主题包提供的页面布局' },
  { id: 'client.settings', label: '设置页', desc: '使用主题包提供的页面布局' },
  {
    id: 'client.navigation',
    label: '桌面导航',
    desc: '自定义侧栏位置、菜单和个人歌单分组',
  },
  {
    id: 'client.home',
    label: '桌面首页',
    desc: '重组首页分区、推荐内容和封面展示方式',
  },
  {
    id: 'player.page',
    label: '全屏播放页',
    desc: '替换整张全屏歌词与播放页面，保留宿主安全退出与恢复入口',
  },
  {
    id: 'player.bar',
    label: '底部播放栏',
    desc: '替换桌面端底部播放控制栏或移动端悬浮迷你栏',
  },
  {
    id: 'player.cover',
    label: '专辑封面',
    desc: '替换桌面内置播放页的封面区域',
  },
  {
    id: 'player.lyrics',
    label: '歌词面板',
    desc: '替换桌面内置播放页的歌词区域，保留评论切换',
  },
  {
    id: 'player.progress',
    label: '播放进度条',
    desc: '替换桌面内置播放页的进度与时间控件',
  },
  {
    id: 'player.queue',
    label: '播放队列',
    desc: '替换桌面队列抽屉的列表，保留清空与关闭入口',
  },
  {
    id: 'theme.tokens',
    label: '全局主题与布局',
    desc: '只切换页面样式和布局，保留播放组件的选择',
  },
  {
    id: 'policy.next',
    label: '自动选曲策略',
    desc: '同一会话仅允许一个选曲策略在合法候选集中建议下一首，超时或异常立即回退内置排序',
  },
]);

export const BUILTIN_PRESETS = Object.freeze([
  {
    manifestVersion: 1,
    id: 'builtin.editorial-studio',
    name: '画廊编排播放台（内置验证预设）',
    version: '1.0.0',
    sdk: { min: 1, max: 1 },
    publisher: 'YesPlayMusic-T Built-in',
    description:
      '使用公开声明式布局与主题变量协议构建的双端播放页、精简播放栏与琥珀暖调配色，用于热切换与恢复验证。',
    license: 'MIT',
    sha256: 'builtin',
    builtin: true,
    source: 'builtin',
    targets: ['windows', 'android', 'web'],
    permissions: [
      'ui.player.replace',
      'ui.contribute',
      'playback.read',
      'lyrics.read',
      'playback.control',
      'playback.seek',
    ],
    optionalPermissions: [],
    grantedPermissions: [
      'ui.player.replace',
      'ui.contribute',
      'playback.read',
      'lyrics.read',
      'playback.control',
      'playback.seek',
    ],
    revokedPermissions: [],
    contributes: [
      {
        slot: 'player.page',
        platform: 'desktop',
        view: 'views/desktop-page.json',
        label: '画廊分栏播放页（桌面）',
      },
      {
        slot: 'player.page',
        platform: 'mobile',
        view: 'views/mobile-page.json',
        label: '画廊留白播放页（移动）',
      },
      {
        slot: 'player.bar',
        platform: 'desktop',
        view: 'views/desktop-bar.json',
        label: '胶囊精简播放栏（桌面）',
      },
      {
        slot: 'player.bar',
        platform: 'mobile',
        view: 'views/mobile-bar.json',
        label: '胶囊精简播放栏（移动）',
      },
      {
        slot: 'theme.tokens',
        scope: 'global',
        tokens: 'themes/editorial-global.json',
        label: '琥珀墨韵主题',
      },
      {
        slot: 'theme.tokens',
        scope: 'player.page',
        tokens: 'themes/editorial-page.json',
        label: '画廊播放页局部变量',
      },
    ],
    views: {
      'views/desktop-page.json': {
        type: 'Row',
        variant: 'editorial-split',
        gap: '40px',
        children: [
          {
            type: 'Column',
            width: '44%',
            variant: 'editorial-left',
            align: 'center',
            gap: '18px',
            children: [
              {
                type: 'Row',
                justify: 'between',
                width: '100%',
                children: [
                  { type: 'Badge', text: 'EDITORIAL STUDIO · 声明式播放页' },
                  {
                    type: 'ActionButton',
                    label: '队列',
                    icon: 'list',
                    action: 'ui.toggleQueue',
                  },
                ],
              },
              { type: 'Cover', size: '320px', radius: '22px' },
              { type: 'TrackInfo', align: 'left' },
              { type: 'ProgressBar' },
              { type: 'PlaybackControls', showExtras: true },
              { type: 'VolumeControl' },
            ],
          },
          {
            type: 'Card',
            width: '56%',
            padding: '28px',
            children: [
              {
                type: 'Row',
                justify: 'between',
                children: [
                  { type: 'Text', text: '同步歌词', role: 'eyebrow' },
                  {
                    type: 'ActionButton',
                    label: '译 / 音',
                    action: 'lyrics.toggleSubline',
                  },
                ],
              },
              { type: 'Divider' },
              { type: 'LyricsView', maxLines: 14 },
            ],
          },
        ],
      },
      'views/mobile-page.json': {
        type: 'Column',
        variant: 'mobile-editorial',
        gap: '12px',
        children: [
          {
            type: 'Row',
            justify: 'between',
            width: '100%',
            children: [
              { type: 'Badge', text: 'EDITORIAL · 声明式' },
              {
                type: 'ActionButton',
                label: '队列',
                icon: 'list',
                action: 'ui.toggleQueue',
              },
            ],
          },
          { type: 'Cover', size: '184px', radius: '18px' },
          { type: 'TrackInfo', align: 'center' },
          {
            type: 'Card',
            width: '100%',
            padding: '12px',
            children: [{ type: 'LyricsView', compact: true, maxLines: 3 }],
          },
          { type: 'ProgressBar' },
          { type: 'PlaybackControls', showExtras: true },
        ],
      },
      'views/desktop-bar.json': {
        type: 'Row',
        variant: 'floating-bar',
        justify: 'between',
        align: 'center',
        gap: '18px',
        children: [
          {
            type: 'Row',
            align: 'center',
            gap: '12px',
            width: '30%',
            children: [
              { type: 'Cover', size: '44px', radius: '10px', clickable: true },
              { type: 'TrackInfo', compact: true },
            ],
          },
          {
            type: 'Column',
            width: '42%',
            align: 'center',
            gap: '6px',
            children: [
              { type: 'PlaybackControls', compact: true },
              { type: 'ProgressBar', compact: true },
            ],
          },
          {
            type: 'Row',
            align: 'center',
            justify: 'end',
            gap: '10px',
            width: '28%',
            children: [
              { type: 'VolumeControl', compact: true },
              {
                type: 'ActionButton',
                label: '队列',
                icon: 'list',
                action: 'ui.toggleQueue',
              },
              {
                type: 'ActionButton',
                label: '播放页',
                icon: 'expand',
                action: 'ui.openPlayer',
              },
            ],
          },
        ],
      },
      'views/mobile-bar.json': {
        type: 'Row',
        variant: 'mobile-floating-bar',
        justify: 'between',
        align: 'center',
        gap: '10px',
        children: [
          {
            type: 'Row',
            align: 'center',
            gap: '10px',
            children: [
              { type: 'Cover', size: '40px', radius: '10px', clickable: true },
              { type: 'TrackInfo', compact: true },
            ],
          },
          {
            type: 'Row',
            align: 'center',
            gap: '6px',
            children: [
              { type: 'PlaybackControls', mini: true },
              {
                type: 'ActionButton',
                label: '展开',
                icon: 'expand',
                action: 'ui.openPlayer',
              },
            ],
          },
        ],
      },
    },
    themes: {
      'themes/editorial-global.json': {
        '--color-primary': '#c96f2d',
        '--color-primary-bg': 'rgba(201, 111, 45, 0.14)',
        '--color-primary-bg-for-transparent': 'rgba(201, 111, 45, 0.16)',
        '--ypm-plugin-accent': '#c96f2d',
        '--ypm-plugin-accent-soft': 'rgba(201, 111, 45, 0.16)',
        '--ypm-plugin-radius': '20px',
        '--ypm-plugin-cover-radius': '22px',
      },
      'themes/editorial-page.json': {
        '--ypm-plugin-accent': '#d97736',
        '--ypm-plugin-accent-soft': 'rgba(217, 119, 54, 0.18)',
        '--ypm-plugin-radius': '24px',
        '--ypm-plugin-lyric-size': '22px',
      },
    },
    config: { schemaVersion: 1, values: {} },
  },
]);
