import { describe, expect, it, vi } from 'vitest';
import { createSSRApp } from 'vue';
import { renderToString } from 'vue/server-renderer';
import { getLyric, peekLyricCache } from '@/api/track';
import { validateViewTree } from '@/extensions/contract';
import DeclarativeView from '@/extensions/DeclarativeView.vue';

vi.mock('@/api/track', () => ({
  getLyric: vi.fn(),
  peekLyricCache: vi.fn(),
}));

const snapshot = {
  currentEntryId: 'entry-7',
  playing: true,
  playWhenReady: true,
  positionMs: 42000,
  durationMs: 180000,
  volume: 0.35,
  muted: false,
  shuffle: true,
  repeatMode: 'all',
  rangeLoop: { startMs: 1000, endMs: 9000 },
};

function createView(grantedPermissions) {
  let publish;
  const session = {
    getSnapshot: vi.fn(() => snapshot),
    subscribe: vi.fn(listener => {
      publish = listener;
      return vi.fn();
    }),
    send: vi.fn(),
  };
  const player = {
    session,
    currentTrack: {
      id: 'track-7',
      name: 'Private Track',
      ar: [{ name: 'Private Artist' }],
      al: { name: 'Private Album', picUrl: 'https://image.invalid/cover.jpg' },
    },
    currentTrackID: 'track-7',
    isCurrentTrackLiked: true,
    entries: [{}, {}, {}],
    current: 2,
    repeatMode: 'all',
    seek: vi.fn(() => 42),
  };
  const plugin = {
    id: 'permission-test',
    grantedPermissions,
    entry: { worker: true },
  };
  const manager = {
    getPluginViewState: vi.fn(() => ({})),
    trackResource: vi.fn(),
    notifyPluginSnapshot: vi.fn(),
    canDispatchScript: vi.fn(() => true),
    dispatchPluginAction: vi.fn(),
  };
  const vm = {
    $store: {
      state: { player, showLyrics: false },
      commit: vi.fn(),
      dispatch: vi.fn(),
    },
    plugin,
    view: { type: 'Stack', children: [] },
    slotName: 'player.bar',
    platform: 'mobile',
    visible: true,
    manager,
  };

  Object.assign(vm, DeclarativeView.data.call(vm));
  Object.assign(vm, DeclarativeView.methods);
  Object.defineProperties(vm, {
    player: { get: () => vm.$store.state.player },
    grantedSet: { get: () => new Set(vm.plugin.grantedPermissions) },
    currentTrackMeta: {
      get: () => DeclarativeView.computed.currentTrackMeta.call(vm),
    },
    activeLyricIndex: {
      get: () => DeclarativeView.computed.activeLyricIndex.call(vm),
    },
    lyricsContext: {
      get: () => DeclarativeView.computed.lyricsContext.call(vm),
    },
  });
  return { vm, player, plugin, manager, publish: event => publish(event) };
}

describe('DeclarativeView permission filtering', () => {
  it.each(['player.cover', 'player.lyrics', 'player.progress', 'player.queue'])(
    '独立槽位 %s 仅占用宿主组件区域，只有进度控件启动时钟',
    async slotName => {
      const { vm, manager, plugin } = createView(['playback.read', 'queue.read']);
      const view = { type: 'SlotEmbed', slot: slotName };
      const app = createSSRApp(DeclarativeView, {
        manager, plugin, view, slotName, platform: 'desktop',
      });
      app.config.globalProperties.$store = vm.$store;
      app.component('SvgIcon', { render: () => null });
      const html = await renderToString(app);
      expect(html).toContain('ext-shell-component');
      expect(html).not.toContain('ext-shell-bar');
      expect(html).not.toContain('ext-host-bar');
      vm.view = view;
      expect(DeclarativeView.computed.needsPosition.call(vm)).toBe(
        slotName === 'player.progress'
      );
    }
  );

  it('撤销歌词权限立即隐藏已缓存歌词，并使迟到响应失效', async () => {
    const { vm, plugin } = createView(['lyrics.read', 'playback.read']);
    vm.view = { type: 'Column', children: [{ type: 'SlotEmbed', slot: 'player.lyrics' }] };
    const trackId = () => DeclarativeView.computed.lyricsTrackId.call(vm);
    const context = () => DeclarativeView.computed.renderContext.call(vm);
    expect(trackId()).toBe('track-7');
    const cached = { lrc: { lyric: '[00:01.00]缓存歌词' } };
    vi.mocked(peekLyricCache).mockReturnValueOnce(cached);
    let finish;
    vi.mocked(getLyric).mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
    const loading = vm.lyricsReader.load(vm.player.currentTrack);
    expect(context().lyrics.lines[0].content).toBe('缓存歌词');
    plugin.grantedPermissions = ['playback.read'];
    expect(context().lyrics).toMatchObject({ lines: [], activeIndex: -1 });
    expect(trackId()).toBeNull();
    DeclarativeView.watch.lyricsTrackId.handler.call(vm, trackId());
    finish({ lrc: { lyric: '[00:01.00]迟到歌词' } });
    expect(await loading).toBe(false);
    expect(vm.lyricsReader.document).toBeNull();
    expect(vm.lyricsReader.loading).toBe(false);
  });

  it('内嵌子槽使用实际宿主组件并遵守父视图权限', async () => {
    const { vm, plugin, manager } = createView(['playback.read', 'queue.read']);
    const view = {
      type: 'Column',
      children: ['player.cover', 'player.progress', 'player.lyrics', 'player.queue']
        .map(slot => ({ type: 'SlotEmbed', slot })),
    };
    const render = async layout => {
      const app = createSSRApp(DeclarativeView, {
        plugin, manager, view: layout, slotName: 'player.page', platform: 'desktop',
      });
      app.config.globalProperties.$store = vm.$store;
      app.component('SvgIcon', { render: () => null });
      return renderToString(app);
    };
    expect(validateViewTree(view)).toBe(true);
    const html = await render(view);
    expect(html).toContain('ext-cover-img');
    expect(html).toContain('ext-progress');
    expect(html).toContain('未授予 lyrics.read');
    expect(html).toContain('队列共 3 首');
    plugin.grantedPermissions = [];
    expect(await render(view.children[3])).not.toContain('队列共');
    expect(await render(view.children[0])).toContain('ext-cover-placeholder');
    for (const node of [
      { type: 'SlotEmbed' },
      { type: 'SlotEmbed', slot: 'player.page' },
      { type: 'SlotEmbed', slot: 'player.cover', children: [view] },
    ]) {
      expect(() => validateViewTree(node)).toThrow('INVALID_MANIFEST');
    }
  });

  it('does not expose playback or queue state without the matching read permissions', () => {
    const { vm } = createView([]);
    const context = DeclarativeView.computed.renderContext.call(vm);

    expect(Object.keys(context.snapshot)).toEqual([]);
    expect(context.positionMs).toBe(0);
    expect(context.track).toEqual({
      name: '受限视图',
      artist: '',
      album: '',
      coverUrl: '',
      liked: false,
    });
    expect(context.rangeLoop).toBeNull();
    expect(context.queueTotal).toBeNull();
    expect(context.queueIndex).toBeNull();
    expect(context.lyrics.activeIndex).toBe(-1);
  });

  it('grants queue metadata independently from playback state', () => {
    const { vm } = createView(['queue.read']);
    const context = DeclarativeView.computed.renderContext.call(vm);

    expect(context.queueTotal).toBe(3);
    expect(context.queueIndex).toBe(2);
    expect(context.canReadQueue).toBe(true);
    expect(context.canReadPlayback).toBe(false);
    expect(Object.keys(context.snapshot)).toEqual([]);
    expect(context.positionMs).toBe(0);
  });

  it('插播和空队列均不显示虚假的首曲位置', () => {
    const { vm, player } = createView(['queue.read']);
    player.current = -1;
    const context = () => DeclarativeView.computed.renderContext.call(vm);
    expect(context().queueIndex).toBeNull();
    player.entries = [];
    player.current = 0;
    expect(context()).toMatchObject({ queueTotal: 0, queueIndex: null });
  });

  it('歌词在首句前保持无高亮，按宿主时间切换到对应行', () => {
    const { vm } = createView(['lyrics.read', 'playback.read']);
    vm.lyricsReader.document = { lines: [{ time: 1 }, { time: 2 }] };
    vm.positionMs = 999;
    expect(vm.lyricsContext.activeIndex).toBe(-1);
    vm.positionMs = 1999;
    expect(vm.lyricsContext.activeIndex).toBe(0);
    vm.positionMs = 2000;
    expect(vm.lyricsContext.activeIndex).toBe(1);
  });

  it('grants playback state independently from queue metadata', () => {
    const { vm } = createView(['playback.read']);
    const context = DeclarativeView.computed.renderContext.call(vm);

    expect(context.snapshot).toEqual(snapshot);
    expect(context.positionMs).toBe(42000);
    expect(context.rangeLoop).toEqual(snapshot.rangeLoop);
    expect(context.queueTotal).toBeNull();
    expect(context.queueIndex).toBeNull();
  });

  it('filters subscribed events and worker action snapshots without playback.read', () => {
    const { vm, manager, publish } = createView([]);
    DeclarativeView.mounted.call(vm);

    expect(manager.notifyPluginSnapshot).not.toHaveBeenCalled();
    publish({ payload: snapshot });
    expect(Object.keys(vm.snapshot)).toEqual([]);
    expect(vm.positionMs).toBe(0);

    DeclarativeView.methods.runAction.call(vm, 'plugin.test');
    expect(manager.dispatchPluginAction.mock.calls[0][2]).toEqual({});
  });
});
