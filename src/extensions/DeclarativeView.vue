<template>
  <div
    class="ext-host-shell"
    :class="[
      {
        'ext-shell-page': slotName === 'player.page',
        'ext-shell-bar': slotName === 'player.bar',
        'is-capsule':
          slotName === 'player.bar' && rootNode.variant === 'capsule',
        'is-ambient': ambient,
        'ext-shell-component':
          slotName !== 'player.page' && slotName !== 'player.bar',
      },
      platform === 'mobile' ? 'is-mobile' : 'is-desktop',
    ]"
    :style="localTokenStyle"
    :data-ext-plugin="plugin.id"
    :data-ext-slot="slotName"
  >
    <GlassLens v-if="lens" :material="lens" />
    <img
      v-if="ambient && currentTrackMeta.coverUrl"
      :src="currentTrackMeta.coverUrl"
      alt=""
      class="ambient-cover"
    />
    <!-- 宿主常驻退出与恢复栏：第三方全屏布局永远无法劫持返回或恢复入口 -->
    <header v-if="slotName === 'player.page'" class="ext-host-bar">
      <button
        type="button"
        class="ext-host-pill"
        aria-label="关闭播放页"
        @click="runAction('ui.closePlayer')"
      >
        <svg-icon icon-class="arrow-down" />
        <span>返回</span>
      </button>
      <button
        v-if="rootNode.focusMode === true"
        class="ext-host-pill"
        type="button"
        :aria-pressed="focused"
        @click="focused = !focused"
      >
        {{ focused ? '显示歌词' : '纯享封面' }}
      </button>
      <div v-else class="ext-host-meta">
        <span class="ext-host-dot" />
        <span class="ext-host-name">{{ plugin.name }}</span>
        <span class="ext-host-ver">v{{ plugin.version }}</span>
      </div>
      <button
        type="button"
        class="ext-host-pill ext-host-restore"
        @click="runAction('ui.restoreDefault')"
      >
        恢复默认播放页
      </button>
    </header>

    <div class="ext-shell-body">
      <DeclarativeNode :node="rootNode" :ctx="renderContext" />
    </div>
  </div>
</template>

<script>
import { nextRepeatMode } from '@/playback/contract';
import { LyricsReader } from '@/playback/client/lyrics';
import { activeLyricIndex } from '@/utils/lyrics';
import {
  isPluginCustomAction,
  PLUGIN_CONTRACT,
  resolveViewNode,
} from '@/extensions/contract';
import DeclarativeNode from '@/extensions/DeclarativeNode.vue';
import GlassLens from './GlassLens.vue';
import { glassQuality } from './glassMaterial';

const EMPTY_PLAYBACK_SNAPSHOT = Object.freeze({});
const EMPTY_LYRICS = Object.freeze({
  lines: Object.freeze([]),
  mode: 'translation',
  activeIndex: -1,
});

function snapshotForPermissions(snapshot, permissions) {
  return permissions.includes('playback.read')
    ? snapshot
    : EMPTY_PLAYBACK_SNAPSHOT;
}

function hasNode(node, type) {
  return (
    resolveViewNode(node).type === type ||
    Boolean(node.children?.some(child => hasNode(child, type)))
  );
}

export default {
  name: 'DeclarativeView',
  components: { DeclarativeNode, GlassLens },
  props: {
    plugin: { type: Object, required: true },
    view: { type: Object, required: true },
    localTokens: { type: Object, default: () => ({}) },
    slotName: { type: String, required: true },
    platform: { type: String, required: true },
    visible: { type: Boolean, default: true },
    manager: { type: Object, required: true },
  },
  data() {
    const session = this.$store.state.player.session;
    const grantedPermissions = this.plugin.grantedPermissions || [];
    const snapshot = session.getSnapshot();
    const canReadPlayback = grantedPermissions.includes('playback.read');
    return {
      snapshot: snapshotForPermissions(snapshot, grantedPermissions),
      positionMs: canReadPlayback ? snapshot.positionMs || 0 : 0,
      lyricsReader: new LyricsReader(),
      tickTimer: null,
      unsubscribe: null,
      keydownBound: null,
      lastVolumeBeforeMute: 0.8,
      focused: false,
    };
  },
  computed: {
    activityVisible() {
      return (
        this.visible &&
        !(this.slotName === 'player.bar' && this.$store.state.showLyrics)
      );
    },
    lens() {
      if (this.slotName !== 'player.bar' || !this.activityVisible) return null;
      const material = this.manager.activeEngine?.material;
      return glassQuality(
        material,
        this.manager.state?.glassQuality,
        this.platform
      ) === 'high'
        ? material
        : null;
    },
    player() {
      return this.$store.state.player;
    },
    grantedSet() {
      return new Set(this.plugin.grantedPermissions || []);
    },
    workerSnapshot() {
      if (
        !this.plugin.entry?.worker ||
        !this.grantedSet.has('playback.read') ||
        !this.manager.canDispatchScript(this.plugin.id)
      )
        return null;
      return this.snapshot;
    },
    rootNode() {
      return resolveViewNode(this.view);
    },
    ambient() {
      return (
        this.slotName === 'player.page' && this.rootNode.backdrop === 'cover'
      );
    },
    lyricsTrackId() {
      return this.grantedSet.has('lyrics.read') &&
        hasNode(this.view, 'LyricsView')
        ? this.player.currentTrackID
        : null;
    },
    needsPosition() {
      return (
        this.grantedSet.has('playback.read') &&
        (this.lyricsTrackId != null ||
          hasNode(this.view, 'ProgressBar') ||
          hasNode(this.view, 'Visualizer'))
      );
    },
    localTokenStyle() {
      return { ...(this.localTokens || {}) };
    },
    currentTrackMeta() {
      if (!this.grantedSet.has('playback.read')) {
        return {
          name: '受限视图',
          artist: '',
          album: '',
          coverUrl: '',
          liked: false,
        };
      }
      const track = this.player.currentTrack || {};
      const pic = track.al?.picUrl || track.album?.picUrl || '';
      const coverUrl = pic
        ? pic.startsWith('/') || pic.startsWith('data:')
          ? pic
          : `${pic.split('?')[0].replace(/^http:/, 'https:')}?param=512y512`
        : '';
      const artists = (track.ar || track.artists || [])
        .map(a => a?.name)
        .filter(Boolean)
        .join(' / ');
      return {
        id: track.id,
        name: track.name || '',
        artist: artists,
        album: track.al?.name || track.album?.name || '',
        coverUrl,
        liked: Boolean(this.player.isCurrentTrackLiked),
      };
    },
    activeLyricIndex() {
      return activeLyricIndex(this.lyricsReader.lines, this.positionMs / 1000);
    },
    lyricsContext() {
      if (!this.grantedSet.has('lyrics.read')) return EMPTY_LYRICS;
      return {
        lines: this.lyricsReader.lines,
        mode: this.lyricsReader.mode,
        activeIndex: this.grantedSet.has('playback.read')
          ? this.activeLyricIndex
          : -1,
      };
    },
    renderContext() {
      const canReadPlayback = this.grantedSet.has('playback.read');
      const canReadQueue = this.grantedSet.has('queue.read');
      const queueTotal = canReadQueue ? this.player.entries.length : null;
      const queueIndex = canReadQueue ? this.player.current : null;
      return {
        snapshot: canReadPlayback ? this.snapshot : EMPTY_PLAYBACK_SNAPSHOT,
        positionMs: canReadPlayback ? this.positionMs : 0,
        track: this.currentTrackMeta,
        focused: this.view.focusMode === true ? this.focused : null,
        visible: this.activityVisible,
        pluginState: this.manager.getPluginViewState(this.plugin.id),
        rangeLoop: canReadPlayback ? this.snapshot.rangeLoop || null : null,
        canReadPlayback,
        motion: this.plugin.themeEngine?.motion,
        readPositionMs: canReadPlayback ? this.readPositionMs : null,
        canReadSpectrum:
          canReadPlayback &&
          this.plugin.manifestVersion >= 2 &&
          this.grantedSet.has('visualization.read'),
        canReadQueue,
        canSeek: this.grantedSet.has('playback.seek'),
        canReadLyrics: this.grantedSet.has('lyrics.read'),
        lyrics: this.lyricsContext,
        queueTotal,
        queueIndex:
          queueIndex >= 0 && queueIndex < queueTotal ? queueIndex : null,
        canPerform: this.canPerform,
        runAction: this.runAction,
        cyclePlayMode: this.cyclePlayMode,
        seekToMs: this.seekToMs,
        setVolume: this.setVolume,
        toggleMute: this.toggleMute,
      };
    },
  },
  watch: {
    lyricsTrackId: {
      immediate: true,
      handler(trackId) {
        if (trackId) void this.lyricsReader.load(this.player.currentTrack);
        else this.lyricsReader.dispose();
      },
    },
    activityVisible(val) {
      if (!val) this.focused = false;
      this.syncTicker();
      if (val) this.refreshSnapshot();
    },
    workerSnapshot: {
      immediate: true,
      handler(snapshot) {
        if (snapshot)
          void this.manager.notifyPluginSnapshot(this.plugin.id, snapshot);
      },
    },
    grantedSet() {
      this.refreshSnapshot();
    },
    'snapshot.playing'() {
      this.syncTicker();
    },
    needsPosition: 'syncTicker',
  },
  mounted() {
    const session = this.player.session;
    this.unsubscribe = session.subscribe(event => {
      const canReadPlayback = this.grantedSet.has('playback.read');
      this.snapshot = snapshotForPermissions(
        event.payload,
        this.plugin.grantedPermissions || []
      );
      this.positionMs = canReadPlayback ? event.payload.positionMs || 0 : 0;
    });
    this.manager.trackResource('subscriptions', 1);
    this.manager.trackResource('slotMounts', 1);
    globalThis.document?.addEventListener('visibilitychange', this.syncTicker);
    this.syncTicker();

    if (this.slotName === 'player.page' && this.platform === 'desktop') {
      this.keydownBound = e => {
        if (
          e.key === 'Escape' &&
          this.visible &&
          this.$store.state.showLyrics
        ) {
          e.preventDefault();
          if (this.focused) this.focused = false;
          else this.runAction('ui.closePlayer');
        }
      };
      window.addEventListener('keydown', this.keydownBound);
    }
  },
  beforeUnmount() {
    globalThis.document?.removeEventListener(
      'visibilitychange',
      this.syncTicker
    );
    this.stopTicker();
    if (this.unsubscribe) {
      this.unsubscribe();
      this.unsubscribe = null;
      this.manager.trackResource('subscriptions', -1);
    }
    if (this.keydownBound) {
      window.removeEventListener('keydown', this.keydownBound);
      this.keydownBound = null;
    }
    this.lyricsReader.dispose();
    this.manager.trackResource('slotMounts', -1);
  },
  methods: {
    refreshSnapshot() {
      const snap = this.player.session.getSnapshot();
      const canReadPlayback = this.grantedSet.has('playback.read');
      this.snapshot = snapshotForPermissions(
        snap,
        this.plugin.grantedPermissions || []
      );
      this.positionMs = canReadPlayback ? snap.positionMs || 0 : 0;
    },
    refreshPosition() {
      this.positionMs = Math.round(this.player.seek() * 1000);
    },
    readPositionMs() {
      return this.player.seek() * 1000;
    },
    syncTicker() {
      const shouldRun =
        this.needsPosition &&
        this.activityVisible &&
        this.snapshot.playing &&
        !globalThis.document?.hidden;
      if (shouldRun && !this.tickTimer) {
        this.refreshPosition();
        this.tickTimer = setInterval(this.refreshPosition, 250);
        this.manager.trackResource('timers', 1);
      } else if (!shouldRun && this.tickTimer) {
        this.stopTicker();
      }
    },
    stopTicker() {
      if (this.tickTimer) {
        clearInterval(this.tickTimer);
        this.tickTimer = null;
        this.manager.trackResource('timers', -1);
      }
    },
    canPerform(action) {
      if (isPluginCustomAction(action)) {
        return this.manager.canDispatchScript(this.plugin.id);
      }
      if (!Object.hasOwn(PLUGIN_CONTRACT.actions, action)) {
        return this.grantedSet.has(action);
      }
      const req = PLUGIN_CONTRACT.actions[action];
      return !req || this.grantedSet.has(req);
    },
    cyclePlayMode() {
      if (
        !this.grantedSet.has('playback.read') ||
        !this.grantedSet.has('playback.control')
      )
        return;
      const { shuffle, repeatMode } = this.snapshot;
      // 只发送一次队列命令，避免切换时经过不需要的随机或循环状态。
      this.player.session.send('setQueueMode', {
        shuffle: !shuffle && repeatMode === 'one',
        repeatMode: shuffle ? 'off' : nextRepeatMode(repeatMode),
      });
    },
    runAction(action) {
      if (!this.canPerform(action)) return;
      if (isPluginCustomAction(action)) {
        const command = action.slice('plugin.'.length);
        const snapshot = this.grantedSet.has('playback.read')
          ? {
              ...this.snapshot,
              positionMs: Math.round(this.player.seek() * 1000),
            }
          : EMPTY_PLAYBACK_SNAPSHOT;
        void this.manager.dispatchPluginAction(
          this.plugin.id,
          command,
          snapshot
        );
        return;
      }
      const session = this.player.session;
      switch (action) {
        case 'playback.toggle':
          session.send('setPlaying', {
            playing: !(this.grantedSet.has('playback.read')
              ? this.snapshot.playWhenReady
              : session.getSnapshot().playWhenReady),
          });
          break;
        case 'playback.play':
          session.send('setPlaying', { playing: true });
          break;
        case 'playback.pause':
          session.send('setPlaying', { playing: false });
          break;
        case 'playback.next':
          session.send('next');
          break;
        case 'playback.previous':
          session.send('previous');
          break;
        case 'playback.like':
          if (this.player.currentTrackID) {
            this.$store.dispatch('likeATrack', this.player.currentTrackID);
          }
          break;
        case 'playback.cycleRepeat':
          session.send('setQueueMode', {
            repeatMode: nextRepeatMode(this.player.repeatMode),
          });
          break;
        case 'playback.toggleShuffle':
          session.send('setQueueMode', { shuffle: !this.snapshot.shuffle });
          break;
        case 'ui.toggleFocus':
          if (
            this.slotName === 'player.page' &&
            this.rootNode.focusMode === true
          )
            this.focused = !this.focused;
          break;
        case 'ui.closePlayer':
          if (this.$store.state.showLyrics) this.$store.commit('toggleLyrics');
          this.$store.commit('setLyricsOverlayActive', false);
          break;
        case 'ui.openPlayer':
          if (!this.$store.state.showLyrics) this.$store.commit('toggleLyrics');
          break;
        case 'ui.toggleQueue':
          this.$store.commit('toggleQueueDrawer');
          break;
        case 'ui.restoreDefault':
          void this.manager.selectSlot(this.platform, this.slotName, 'builtin');
          break;
        case 'lyrics.toggleSubline':
          if (this.lyricsReader.switchable) this.lyricsReader.toggle();
          break;
        default:
          break;
      }
    },
    seekToMs(ms) {
      if (!this.grantedSet.has('playback.seek')) return;
      if (!Number.isFinite(ms) || ms < 0) return;
      this.positionMs = ms;
      this.player.session.send('seekTo', { positionMs: Math.round(ms) });
    },
    setVolume(ratio) {
      if (!this.grantedSet.has('playback.control')) return;
      if (ratio > 0) this.lastVolumeBeforeMute = ratio;
      this.player.session.send('setVolume', { volume: ratio });
    },
    toggleMute() {
      if (!this.grantedSet.has('playback.control')) return;
      const muted = this.snapshot.muted;
      this.player.session.send('setVolume', {
        volume: muted ? this.lastVolumeBeforeMute || 0.8 : 0,
      });
    },
  },
};
</script>

<style lang="scss" scoped>
.ext-shell-page.is-ambient {
  isolation: isolate;
  background: var(--ypm-plugin-bg, #121520);
  .ambient-cover {
    position: absolute;
    pointer-events: none;
    inset: -10%;
    width: 120%;
    height: 120%;
    object-fit: cover;
    filter: blur(64px) saturate(1.35);
    opacity: 0.36;
    z-index: -1;
  }
  .ext-host-bar {
    border: none;
    margin: 0;
  }
  .ext-host-pill {
    color: inherit;
  }
}
.ext-shell-bar.is-desktop.is-capsule {
  left: var(--dock-left, 0px);
  right: var(--dock-right, 0px);
  margin-inline: auto;
  max-width: 920px;
  padding: 10px 20px;
  margin-bottom: 6px;
  width: calc(100% - var(--dock-left, 0px) - var(--dock-right, 0px) - 48px);
  border-radius: 48px;
  overflow: hidden;
}
.ext-shell-page {
  position: fixed;
  inset: 0;
  z-index: 200;
  display: flex;
  flex-direction: column;
  background: var(--ypm-plugin-bg, var(--color-solid-bg));
  color: var(--ypm-plugin-text, var(--color-text));
  padding: 20px 32px 28px;
  box-sizing: border-box;
  overflow: hidden;
  &.is-mobile {
    height: 100dvh;
    padding: calc(10px + var(--safe-top, 0px)) 16px
      calc(14px + var(--safe-bottom, 0px));
    overflow: hidden;
    scrollbar-width: none;
    &::-webkit-scrollbar {
      display: none;
    }
  }
}

.ext-host-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding-bottom: 14px;
  margin-bottom: 10px;
  border-bottom: 1px solid var(--ypm-plugin-border, rgba(128, 128, 128, 0.14));
  flex-shrink: 0;
}
.ext-host-meta {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  font-size: 12px;
  font-weight: 600;
  color: var(--ypm-plugin-muted, var(--color-secondary));
  min-width: 0;
}
.ext-host-dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: var(--ypm-plugin-accent, var(--color-primary));
  flex-shrink: 0;
}
.ext-host-name {
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.ext-host-ver {
  opacity: 0.7;
}
.ext-host-pill {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 6px 12px;
  border-radius: 999px;
  border: 1px solid var(--ypm-plugin-border, rgba(128, 128, 128, 0.22));
  background: var(--ypm-plugin-surface, rgba(128, 128, 128, 0.08));
  color: var(--ypm-plugin-text, var(--color-text));
  font-size: 12px;
  font-weight: 600;
  cursor: pointer;
  flex-shrink: 0;
  :deep(.svg-icon) {
    width: 14px;
    height: 14px;
  }
  &:hover {
    border-color: var(--ypm-plugin-accent, var(--color-primary));
    color: var(--ypm-plugin-accent, var(--color-primary));
  }
}

.ext-shell-body {
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
}

.ext-shell-component {
  display: flex;
  flex-direction: column;
  width: 100%;
  min-width: 0;
  min-height: 0;
  overflow: auto;
  box-sizing: border-box;
  color: var(--ypm-plugin-text, var(--color-text));

  &[data-ext-slot='player.queue'] {
    flex: 1;
  }
  &[data-ext-slot='player.lyrics'] {
    height: 100%;
  }
  &[data-ext-slot='player.cover'] {
    width: 54vh;
    height: 54vh;
  }
  &[data-ext-slot='player.progress'] {
    max-height: 12vh;
  }
}

.ext-shell-bar {
  position: fixed;
  left: 16px;
  right: 16px;
  bottom: 12px;
  z-index: 100;
  padding: 12px 20px;
  box-sizing: border-box;
  border-radius: var(--ypm-plugin-radius, 18px);
  background: var(--ypm-plugin-surface, var(--color-navbar-bg));
  border: 1px solid var(--ypm-plugin-border, var(--color-popup-border));
  box-shadow: var(--color-popup-shadow);
  backdrop-filter: blur(22px) saturate(165%);
  &.is-mobile {
    left: 12px;
    right: 12px;
    bottom: calc(64px + var(--safe-bottom, 0px));
    z-index: 125;
    padding: 8px 12px;
    border-radius: 16px;
    overflow: hidden;
  }
}

[data-theme='dark'] {
  .ext-shell-page {
    --ypm-plugin-bg: var(--theme-bg, #141519);
    --ypm-plugin-surface: var(--theme-surface, rgba(34, 36, 44, 0.82));
    --ypm-plugin-surface-alt: var(
      --theme-surface-alt,
      rgba(255, 255, 255, 0.08)
    );
    --ypm-plugin-border: var(--theme-border, rgba(255, 255, 255, 0.12));
    --ypm-plugin-text: var(--theme-text, #eef1f6);
    --ypm-plugin-muted: var(--theme-muted, rgba(238, 241, 246, 0.72));
  }
  .ext-shell-bar {
    --ypm-plugin-surface: var(--theme-surface, rgba(26, 28, 34, 0.94));
    --ypm-plugin-border: var(--theme-border, rgba(255, 255, 255, 0.14));
    --ypm-plugin-text: var(--theme-text, #eef1f6);
    --ypm-plugin-muted: var(--theme-muted, rgba(238, 241, 246, 0.74));
  }
}
</style>
