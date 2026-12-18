// ARCHITECTURE.md 第 8 节独立验证插件：练习模式（org.example.practice-mode）
//
// 纯外部 `.ypmplugin` ZIP 包生成器：仅通过公开声明式组件、主题变量、受控脚本入口与权限代理运行，
// 宿主内零插件 ID 识别或练习模式专用逻辑。

import { buildStoredPluginZip } from '@/extensions/contract';
import PRACTICE_WORKER_SCRIPT from './practiceWorker.js?raw';

export { PRACTICE_WORKER_SCRIPT };
export const PRACTICE_PLUGIN_ID = 'org.example.practice-mode';

export const PRACTICE_MANIFEST = Object.freeze({
  manifestVersion: 1,
  id: PRACTICE_PLUGIN_ID,
  name: '练习模式',
  version: '0.1.0',
  publisher: 'Example Studio',
  description:
    '独立安装的全屏精听与 A–B 区间循环练习台：组合声明式视图、受校验局部配色、同步歌词与受控脚本规则。',
  license: 'MIT',
  sdk: { min: 1, max: 1 },
  targets: ['windows', 'android', 'web'],
  entry: { worker: 'scripts/practice.js' },
  contributes: [
    {
      slot: 'player.page',
      platform: 'desktop',
      view: 'views/player-desktop.json',
    },
    {
      slot: 'player.page',
      platform: 'mobile',
      view: 'views/player-mobile.json',
    },
    {
      slot: 'theme.tokens',
      scope: 'player.page',
      tokens: 'themes/practice.json',
    },
  ],
  permissions: [
    'ui.player.replace',
    'ui.contribute',
    'playback.read',
    'lyrics.read',
    'playback.control',
    'playback.seek',
    'playback.rangeLoop',
  ],
  optionalPermissions: ['storage.own'],
  config: {
    schemaVersion: 1,
    defaults: { showTranslation: true },
  },
});

export const PRACTICE_THEME_TOKENS = Object.freeze({
  '--ypm-plugin-accent': '#0d9488',
  '--ypm-plugin-accent-soft': 'rgba(13, 148, 136, 0.14)',
  '--ypm-plugin-radius': '18px',
  '--ypm-plugin-cover-radius': '20px',
});

export const PRACTICE_VIEW_DESKTOP = Object.freeze({
  type: 'Row',
  variant: 'editorial-split',
  gap: '36px',
  children: [
    {
      type: 'Column',
      variant: 'editorial-left',
      width: '44%',
      gap: '16px',
      align: 'center',
      children: [
        {
          type: 'Badge',
          text: '{{state.loopStatus}}',
          fallback: '未启用区间循环',
        },
        { type: 'Cover', size: '240px', radius: '20px' },
        { type: 'TrackInfo', align: 'center' },
        { type: 'ProgressBar' },
        {
          type: 'Row',
          gap: '8px',
          justify: 'center',
          children: [
            { type: 'ActionButton', label: '设 A 点', action: 'plugin.setA' },
            { type: 'ActionButton', label: '设 B 点', action: 'plugin.setB' },
            {
              type: 'ActionButton',
              label: '跳回 A 点',
              action: 'plugin.jumpA',
            },
            {
              type: 'ActionButton',
              label: '清除循环',
              action: 'plugin.clearLoop',
            },
          ],
        },
        { type: 'PlaybackControls', showExtras: true },
        {
          type: 'Row',
          gap: '12px',
          justify: 'between',
          align: 'center',
          children: [
            { type: 'VolumeControl' },
            {
              type: 'ActionButton',
              label: '队列',
              icon: 'list',
              action: 'ui.toggleQueue',
            },
          ],
        },
      ],
    },
    {
      type: 'Card',
      variant: 'editorial-lyrics-card',
      width: '56%',
      padding: '24px',
      children: [
        {
          type: 'Row',
          gap: '12px',
          justify: 'between',
          align: 'center',
          children: [
            {
              type: 'Text',
              role: 'eyebrow',
              text: '精听跟读 · {{rangeLoop.label}}',
            },
            {
              type: 'ActionButton',
              label: '切换译文',
              action: 'lyrics.toggleSubline',
            },
          ],
        },
        { type: 'Divider' },
        { type: 'LyricsView', maxLines: 10 },
      ],
    },
  ],
});

export const PRACTICE_VIEW_MOBILE = Object.freeze({
  type: 'Column',
  variant: 'mobile-editorial',
  gap: '12px',
  align: 'center',
  children: [
    {
      type: 'Badge',
      text: '{{state.loopStatus}}',
      fallback: '未启用区间循环',
    },
    { type: 'Cover', size: '164px', radius: '18px' },
    { type: 'TrackInfo', align: 'center', compact: true },
    {
      type: 'Card',
      variant: 'mobile-lyrics-card',
      width: '100%',
      padding: '12px',
      children: [{ type: 'LyricsView', compact: true, maxLines: 3 }],
    },
    { type: 'ProgressBar' },
    {
      type: 'Row',
      gap: '8px',
      justify: 'center',
      children: [
        { type: 'ActionButton', label: '设 A 点', action: 'plugin.setA' },
        { type: 'ActionButton', label: '设 B 点', action: 'plugin.setB' },
        { type: 'ActionButton', label: '清除循环', action: 'plugin.clearLoop' },
      ],
    },
    { type: 'PlaybackControls', showExtras: true },
  ],
});

export function buildPracticePluginZipBytes() {
  return buildStoredPluginZip({
    'manifest.json': PRACTICE_MANIFEST,
    'scripts/practice.js': PRACTICE_WORKER_SCRIPT,
    'views/player-desktop.json': PRACTICE_VIEW_DESKTOP,
    'views/player-mobile.json': PRACTICE_VIEW_MOBILE,
    'themes/practice.json': PRACTICE_THEME_TOKENS,
  });
}
