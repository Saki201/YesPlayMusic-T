import { buildStoredPluginZip } from '@/extensions/contract';

export const policy = {
  manifestVersion: 1,
  id: 'org.example.session-probe',
  name: '播放会话联调',
  version: '1.0.0',
  publisher: 'Example Studio',
  sdk: { min: 1, max: 1 },
  targets: ['windows'],
  entry: { worker: 'scripts/probe.js' },
  contributes: [
    { slot: 'policy.next' },
    ...['cover', 'lyrics', 'progress', 'queue'].map(name => ({
      slot: 'player.' + name,
      platform: 'desktop',
      view: 'views/' + name + '.json',
    })),
  ],
  permissions: ['ui.player.replace', 'playback.read', 'policy.next', 'queue.read', 'lyrics.read'],
  config: { schemaVersion: 1, defaults: {} },
};

export function buildProbe() {
  return buildStoredPluginZip({
    'manifest.json': policy,
    'views/cover.json': { type: 'Cover' },
    'views/lyrics.json': { type: 'LyricsView' },
    'views/progress.json': { type: 'ProgressBar' },
    'views/queue.json': { type: 'QueuePreview' },
    'scripts/probe.js': `
      __ypmRegister({
        onAction(_, sdk) {
          sdk.queue.getPage({ offset: 0, limit: 3 });
          sdk.lyrics.getDocument({ offset: 0, limit: 1 });
        },
        onQueuePage(page, sdk) {
          sdk.state.set({ target: page.entries[2].entryId });
        },
        onLyricsDocument(doc, sdk) {
          sdk.state.set({ line: doc.lines[0].content });
        },
        onProposeNext(request, sdk) {
          return { selectedEntryId: sdk.state.get('target') };
        }
      });
    `,
  });
}
