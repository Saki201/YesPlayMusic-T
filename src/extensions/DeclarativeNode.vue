<template>
  <div
    v-if="
      node.type === 'Stack' || node.type === 'Column' || node.type === 'Row'
    "
    class="ext-container"
    :class="[
      `ext-dir-${node.type.toLowerCase()}`,
      node.variant ? `ext-var-${safeClass(node.variant)}` : '',
      {
        'has-shared-cover':
          depth === 1 && ctx.motion?.sharedCover && ctx.focused != null,
      },
    ]"
    :style="containerStyle"
  >
    <DeclarativeNode
      v-for="(child, idx) in children"
      :key="child.type + ':' + idx"
      :node="child"
      :ctx="ctx"
      :depth="depth + 1"
    />
  </div>

  <div
    v-else-if="node.type === 'Card' || node.type === 'Glass'"
    class="ext-card"
    :class="{ 'ext-glass': node.type === 'Glass' }"
    :style="cardStyle"
  >
    <DeclarativeNode
      v-for="(child, idx) in children"
      :key="child.type + ':' + idx"
      :node="child"
      :ctx="ctx"
      :depth="depth + 1"
    />
  </div>

  <ThemeVisualizer
    v-else-if="node.type === 'Visualizer' && ctx.canReadPlayback"
    :node="node"
    :ctx="ctx"
  />
  <div v-else-if="node.type === 'Spacer'" class="ext-spacer" />

  <div v-else-if="node.type === 'Divider'" class="ext-divider" />

  <div v-else-if="node.type === 'Badge'" class="ext-badge">
    {{ resolvedText }}
  </div>

  <div
    v-else-if="node.type === 'Text'"
    class="ext-text"
    :class="node.role ? `ext-role-${safeClass(node.role)}` : ''"
  >
    {{ resolvedText }}
  </div>

  <button
    v-else-if="node.type === 'Cover'"
    type="button"
    class="ext-cover"
    :class="{ 'is-clickable': Boolean(node.clickable) }"
    :style="coverStyle"
    :aria-label="coverLabel"
    @click="
      node.clickable &&
      ctx.runAction(
        node.action === 'ui.toggleFocus' ? node.action : 'ui.openPlayer'
      )
    "
  >
    <img
      v-if="ctx.track.coverUrl"
      :src="ctx.track.coverUrl"
      :alt="ctx.track.name || '封面'"
      class="ext-cover-img"
      loading="eager"
    />
    <div v-else class="ext-cover-placeholder">♪</div>
  </button>

  <div
    v-else-if="node.type === 'TrackInfo'"
    class="ext-track-info"
    :class="[
      node.compact ? 'is-compact' : '',
      node.align ? `ext-align-${safeClass(node.align)}` : '',
    ]"
  >
    <div class="ext-track-title" :title="ctx.track.name">
      {{ ctx.track.name || '未在播放' }}
    </div>
    <div class="ext-track-artist" :title="ctx.track.artist">
      {{ ctx.track.artist || '选择一首歌曲开始播放' }}
      <span v-if="!node.compact && ctx.track.album" class="ext-track-album">
        · {{ ctx.track.album }}
      </span>
    </div>
  </div>

  <div
    v-else-if="node.type === 'PlaybackControls'"
    class="ext-controls"
    :class="{
      'is-compact': Boolean(node.compact),
      'is-mini': Boolean(node.mini),
    }"
  >
    <button
      v-if="modeButton && ctx.canReadPlayback"
      type="button"
      class="ext-icon-btn ext-play-mode"
      :title="playMode.label"
      :aria-label="playMode.label + '，切换播放模式'"
      :disabled="!ctx.canPerform('playback.control')"
      @click="ctx.cyclePlayMode()"
    >
      <svg-icon :icon-class="playMode.icon" />
    </button>
    <button
      v-else-if="node.showExtras && ctx.canReadPlayback"
      type="button"
      class="ext-icon-btn"
      :class="{ 'is-active': ctx.snapshot.shuffle }"
      :disabled="!ctx.canPerform('playback.toggleShuffle')"
      aria-label="切换随机播放"
      @click="ctx.runAction('playback.toggleShuffle')"
    >
      <svg-icon icon-class="shuffle" />
    </button>
    <button
      v-if="!node.mini"
      type="button"
      class="ext-icon-btn"
      :disabled="!ctx.canPerform('playback.previous')"
      aria-label="上一首"
      @click="ctx.runAction('playback.previous')"
    >
      <svg-icon icon-class="previous" />
    </button>
    <button
      type="button"
      class="ext-play-btn"
      :disabled="!ctx.canPerform('playback.toggle')"
      :aria-label="
        ctx.canReadPlayback
          ? ctx.snapshot.playing
            ? '暂停'
            : '播放'
          : '播放或暂停'
      "
      @click="ctx.runAction('playback.toggle')"
    >
      <svg-icon
        :icon-class="
          ctx.canReadPlayback && ctx.snapshot.playing ? 'pause' : 'play'
        "
      />
    </button>
    <button
      type="button"
      class="ext-icon-btn"
      :disabled="!ctx.canPerform('playback.next')"
      aria-label="下一首"
      @click="ctx.runAction('playback.next')"
    >
      <svg-icon icon-class="next" />
    </button>
    <button
      v-if="!modeButton && node.showExtras && ctx.canReadPlayback"
      type="button"
      class="ext-icon-btn"
      :class="{ 'is-active': ctx.snapshot.repeatMode !== 'off' }"
      :disabled="!ctx.canPerform('playback.cycleRepeat')"
      aria-label="切换循环模式"
      @click="ctx.runAction('playback.cycleRepeat')"
    >
      <svg-icon
        :icon-class="ctx.snapshot.repeatMode === 'one' ? 'repeat-1' : 'repeat'"
      />
    </button>
    <button
      v-if="node.showExtras && ctx.canReadPlayback"
      type="button"
      class="ext-icon-btn"
      :class="{ 'is-liked': ctx.track.liked }"
      :disabled="!ctx.canPerform('playback.like')"
      aria-label="喜欢当前曲目"
      @click="ctx.runAction('playback.like')"
    >
      <svg-icon :icon-class="ctx.track.liked ? 'heart-solid' : 'heart'" />
    </button>
  </div>

  <div
    v-else-if="node.type === 'ProgressBar' && ctx.canReadPlayback"
    class="ext-progress"
    :class="{ 'is-compact': Boolean(node.compact) }"
  >
    <span v-if="!node.compact" class="ext-time">{{ formatMs(displayMs) }}</span>
    <div class="ext-slider-wrap">
      <div
        v-if="loopRangeStyle"
        class="ext-loop-range"
        :style="loopRangeStyle"
        aria-hidden="true"
      />
      <input
        type="range"
        class="ext-slider"
        :style="{
          '--filled':
            Math.min(100, (displayMs * 100) / (ctx.snapshot.durationMs || 1)) +
            '%',
        }"
        :min="0"
        :max="Math.max(1000, ctx.snapshot.durationMs || 0)"
        :value="displayMs"
        :disabled="!ctx.canSeek || !ctx.snapshot.durationMs"
        aria-label="播放进度"
        @input="onSeekInput"
        @change="onSeekCommit"
      />
    </div>
    <span v-if="!node.compact" class="ext-time">
      {{ formatMs(ctx.snapshot.durationMs || 0) }}
    </span>
  </div>

  <div
    v-else-if="node.type === 'VolumeControl' && ctx.canReadPlayback"
    class="ext-volume"
    :class="{ 'is-compact': Boolean(node.compact) }"
  >
    <button
      type="button"
      class="ext-icon-btn ext-vol-btn"
      :disabled="!ctx.canPerform('playback.control')"
      aria-label="静音切换"
      @click="ctx.toggleMute()"
    >
      <svg-icon :icon-class="ctx.snapshot.muted ? 'volume-mute' : 'volume'" />
    </button>
    <input
      type="range"
      class="ext-slider ext-vol-slider"
      :style="{
        '--filled':
          (ctx.snapshot.muted ? 0 : (ctx.snapshot.volume ?? 1) * 100) + '%',
      }"
      min="0"
      max="100"
      :value="Math.round((ctx.snapshot.volume ?? 1) * 100)"
      :disabled="!ctx.canPerform('playback.control')"
      aria-label="音量"
      @input="onVolumeInput"
    />
    <svg-icon
      v-if="node.variant === 'scale'"
      class="ext-volume-max"
      icon-class="volume"
      aria-hidden="true"
    />
  </div>

  <div
    v-else-if="node.type === 'LyricsView'"
    ref="lyricsViewport"
    class="ext-lyrics"
    :class="{
      'is-compact': Boolean(node.compact),
      'uses-spring': ctx.motion?.spring,
    }"
  >
    <div v-if="!ctx.canReadLyrics" class="ext-lyrics-empty">
      未授予 lyrics.read 权限，已隐藏歌词内容
    </div>
    <div v-else-if="visibleLyrics.length === 0" class="ext-lyrics-empty">
      暂无同步歌词
    </div>
    <div v-else class="ext-lyrics-list">
      <button
        v-for="item in visibleLyrics"
        :id="linePrefix ? linePrefix + item.idx : undefined"
        :key="item.idx"
        type="button"
        class="ext-lyric-line"
        :class="{
          'is-active': item.idx === activeIndex,
          'is-past': item.idx < activeIndex,
        }"
        :disabled="!ctx.canSeek"
        @click="ctx.seekToMs(Math.round(item.line.time * 1000))"
      >
        <span
          v-if="
            wordHighlight &&
            !reducedMotion &&
            item.idx === activeIndex &&
            item.line.words?.length &&
            item.line.words.length <= 256
          "
          class="ext-lyric-main"
        >
          <span
            v-for="(word, index) in item.line.words"
            :key="index"
            class="yrc-word"
            >{{ word.txt }}</span
          >
        </span>
        <span v-else class="ext-lyric-main">{{ item.line.content }}</span>
        <span v-if="item.subline" class="ext-lyric-sub">
          {{ item.subline }}
        </span>
      </button>
    </div>
  </div>

  <div
    v-else-if="node.type === 'QueuePreview' && ctx.canReadQueue"
    class="ext-queue-preview"
  >
    <div class="ext-queue-summary">
      队列共 {{ ctx.queueTotal }} 首<template v-if="ctx.queueIndex !== null">
        · 当前第 {{ ctx.queueIndex + 1 }} 首</template
      >
    </div>
  </div>

  <button
    v-else-if="node.type === 'ActionButton'"
    type="button"
    class="ext-action-btn"
    :data-action="node.action"
    :class="{
      'is-liked': node.action === 'playback.like' && ctx.track.liked,
      'is-active':
        node.action === 'playback.toggleShuffle' &&
        ctx.canReadPlayback &&
        ctx.snapshot.shuffle,
    }"
    :disabled="Boolean(node.action) && !ctx.canPerform(node.action)"
    :aria-label="node.label || node.action || '操作'"
    @click="node.action && ctx.runAction(node.action)"
  >
    <svg-icon
      v-if="safeIcon"
      :icon-class="
        node.action === 'playback.like' && ctx.track.liked
          ? 'heart-solid'
          : safeIcon
      "
      class="ext-action-icon"
    />
    <span>{{ node.label || '' }}</span>
  </button>
</template>

<script>
import { PLUGIN_CONTRACT, resolveViewNode } from '@/extensions/contract';
import ThemeVisualizer from './ThemeVisualizer.vue';
import { flyCover } from './themeSpring';
import { lyricPrefix, watchThemeLyrics } from './themeLyrics';

const SAFE_ICONS = new Set([
  'list',
  'play',
  'pause',
  'next',
  'previous',
  'heart',
  'heart-solid',
  'shuffle',
  'repeat',
  'repeat-1',
  'volume',
  'volume-mute',
  'arrow-up',
  'arrow-down',
  'expand',
  'x',
]);

function safeCssLen(raw) {
  if (typeof raw !== 'string') return undefined;
  const s = raw.trim();
  return /^(0|\d+(?:\.\d+)?(px|rem|em|%))$/.test(s) ? s : undefined;
}

export default {
  name: 'DeclarativeNode',
  components: { ThemeVisualizer },
  inject: { themeSurface: { default: null } },
  props: {
    node: { type: Object, required: true },
    ctx: { type: Object, required: true },
    depth: { type: Number, default: 1 },
  },
  data() {
    return {
      draggingMs: null,
      ...(this.node.type === 'LyricsView' && {
        linePrefix: this.ctx.motion?.wordHighlight ? lyricPrefix() : '',
        wordIndex: null,
        reducedMotion: false,
      }),
    };
  },
  computed: {
    modeButton() {
      return this.node.variant === 'mode';
    },
    playMode() {
      const { shuffle, repeatMode } = this.ctx.snapshot;
      if (shuffle) return { label: '随机播放', icon: 'shuffle' };
      if (repeatMode === 'one') return { label: '单曲循环', icon: 'repeat-1' };
      return {
        label: repeatMode === 'all' ? '列表循环' : '顺序播放',
        icon: 'repeat',
      };
    },
    children() {
      if (this.depth >= PLUGIN_CONTRACT.limits.maxTreeDepth) return [];
      const mode = this.ctx.focused ? 'focus' : 'lyrics';
      return (
        this.node.children
          ?.filter(
            child =>
              this.ctx.focused == null || !child.when || child.when === mode
          )
          .map(resolveViewNode) || []
      );
    },
    coverLabel() {
      if (!this.node.clickable) return '专辑封面';
      if (this.node.action === 'ui.toggleFocus')
        return this.ctx.focused ? '返回歌词' : '放大封面';
      return '打开全屏播放页';
    },
    containerStyle() {
      const style = {};
      const gap = safeCssLen(this.node.gap);
      const width = safeCssLen(this.node.width);
      const padding = safeCssLen(this.node.padding);
      if (gap) style.gap = gap;
      if (width) style.width = width;
      if (padding) style.padding = padding;
      if (this.node.grow === true) style.flex = '1 1 0';
      if (this.node.align === 'center') style.alignItems = 'center';
      else if (this.node.align === 'end') style.alignItems = 'flex-end';
      else if (this.node.align === 'start') style.alignItems = 'flex-start';
      if (this.node.justify === 'between')
        style.justifyContent = 'space-between';
      else if (this.node.justify === 'center') style.justifyContent = 'center';
      else if (this.node.justify === 'end') style.justifyContent = 'flex-end';
      return style;
    },
    cardStyle() {
      const style = {};
      const width = safeCssLen(this.node.width);
      const padding = safeCssLen(this.node.padding);
      if (width) style.width = width;
      if (padding) style.padding = padding;
      return style;
    },
    coverStyle() {
      const style = {};
      const size = safeCssLen(this.node.size);
      const radius = safeCssLen(this.node.radius);
      if (size) {
        style.width = size;
        style.height = size;
      }
      if (this.node.size === 'adaptive' || this.node.size === 'focus') {
        const dimension =
          this.node.size === 'focus' ? 'min(54dvh, 72vw)' : 'min(42dvh, 32vw)';
        style.width = dimension;
        style.height = dimension;
      }
      if (radius) style.borderRadius = radius;
      return style;
    },
    resolvedText() {
      const pState = this.ctx.pluginState || {};
      const loop = this.ctx.rangeLoop;
      const loopLabel = loop
        ? `A–B ${this.formatMs(loop.startMs)} → ${this.formatMs(loop.endMs)}`
        : '未启用区间循环';
      const raw = String(this.node.text || '');
      return raw
        .replace(/\{\{track\.name\}\}/g, this.ctx.track.name || '')
        .replace(/\{\{track\.artist\}\}/g, this.ctx.track.artist || '')
        .replace(/\{\{track\.album\}\}/g, this.ctx.track.album || '')
        .replace(/\{\{rangeLoop\.label\}\}/g, loopLabel)
        .replace(/\{\{state\.([a-zA-Z0-9_-]+)\}\}/g, (_, key) =>
          pState[key] !== undefined && pState[key] !== null
            ? String(pState[key])
            : String(this.node.fallback || '')
        );
    },
    loopRangeStyle() {
      const loop = this.ctx.rangeLoop;
      const dur = this.ctx.snapshot.durationMs || 0;
      if (!loop || dur <= 0) return null;
      const left = Math.max(0, Math.min(100, (loop.startMs / dur) * 100));
      const right = Math.max(left, Math.min(100, (loop.endMs / dur) * 100));
      return {
        left: `${left.toFixed(2)}%`,
        width: `${Math.max(1.5, right - left).toFixed(2)}%`,
      };
    },
    safeIcon() {
      if (this.node.icon === 'expand') return 'arrow-up';
      return SAFE_ICONS.has(this.node.icon) ? this.node.icon : '';
    },
    displayMs() {
      return this.draggingMs !== null
        ? this.draggingMs
        : this.ctx.positionMs || 0;
    },
    wordHighlight() {
      if (
        !this.ctx.motion?.wordHighlight ||
        !this.ctx.canReadLyrics ||
        !this.ctx.canReadPlayback
      )
        return false;
      const length =
        this.ctx.lyrics.lines[this.ctx.lyrics.activeIndex]?.words?.length;
      return Boolean(length && length <= 256);
    },
    activeIndex() {
      return this.wordHighlight && !this.reducedMotion && this.wordIndex != null
        ? this.wordIndex
        : this.ctx.lyrics.activeIndex;
    },
    visibleLyrics() {
      const lines = this.ctx.lyrics.lines || [];
      if (!lines.length) return [];
      const limit = Math.max(3, Math.min(24, Number(this.node.maxLines || 12)));
      const active = Math.max(0, this.activeIndex || 0);
      const half = Math.floor(limit / 2);
      const start = Math.max(0, Math.min(lines.length - limit, active - half));
      const end = Math.min(lines.length, start + limit);
      const mode = this.ctx.lyrics.mode;
      const out = [];
      for (let i = start; i < end; i++) {
        const line = lines[i];
        const subline =
          mode === 'romanization'
            ? line.romanization || line.translation || ''
            : line.translation || line.romanization || '';
        out.push({ idx: i, line, subline });
      }
      return out;
    },
  },
  mounted() {
    if (
      this.depth === 1 &&
      this.ctx.motion?.sharedCover &&
      this.ctx.focused != null
    ) {
      const preference = window.matchMedia?.(
        '(prefers-reduced-motion: reduce)'
      );
      let flight;
      let revision = 0;
      const stop = () => {
        revision++;
        flight?.cancel();
      };
      this.$watch(
        () => this.ctx.focused,
        () => {
          const from = this.$el
            .querySelector?.('.ext-cover')
            ?.getBoundingClientRect();
          stop();
          if (preference?.matches || !from || !this.ctx.visible) return;
          const current = revision;
          this.$nextTick(() => {
            if (current === revision && this.ctx.visible) {
              flight = flyCover(this.$el.querySelector?.('.ext-cover'), from);
            }
          });
        }
      );
      preference?.addEventListener('change', stop);
      this.stopCover = () => {
        preference?.removeEventListener('change', stop);
        stop();
      };
    }
    if (this.node.type !== 'LyricsView') return;
    if (
      this.ctx.motion?.spring ||
      this.ctx.motion?.wordHighlight ||
      this.ctx.motion?.lyricAnchor != null
    ) {
      this.stopLyrics = watchThemeLyrics(
        this,
        window.matchMedia?.('(prefers-reduced-motion: reduce)')
      );
      return;
    }
    this.$watch(
      () =>
        this.node.follow === true &&
        this.ctx.visible &&
        this.ctx.lyrics.activeIndex,
      this.centerLyric,
      { immediate: true, flush: 'post' }
    );
  },
  beforeUnmount() {
    this.stopCover?.();
    this.stopLyrics?.();
  },
  methods: {
    centerLyric(index) {
      const viewport = this.$refs.lyricsViewport;
      if (
        index === false ||
        index < 0 ||
        !viewport ||
        viewport.scrollHeight <= viewport.clientHeight
      )
        return;
      const line = viewport.querySelector('.is-active');
      if (line)
        viewport.scrollTop =
          line.offsetTop - (viewport.clientHeight - line.offsetHeight) / 2;
    },
    safeClass(val) {
      return String(val || '').replace(/[^a-z0-9-]/gi, '');
    },
    formatMs(ms) {
      const total = Math.max(0, Math.floor(Number(ms || 0) / 1000));
      const m = Math.floor(total / 60);
      const s = total % 60;
      return `${this.themeSurface?.padMinutes ? String(m).padStart(2, '0') : m}:${String(s).padStart(2, '0')}`;
    },
    onSeekInput(e) {
      this.draggingMs = Number(e.target.value);
    },
    onSeekCommit(e) {
      const target = Number(e.target.value);
      this.draggingMs = null;
      this.ctx.seekToMs(target);
    },
    onVolumeInput(e) {
      const ratio = Math.max(0, Math.min(1, Number(e.target.value) / 100));
      this.ctx.setVolume(ratio);
    },
  },
};
</script>

<style lang="scss" scoped>
.ext-container {
  display: flex;
  gap: var(--ypm-plugin-gap, 0);
  min-width: 0;
  box-sizing: border-box;
}
.ext-dir-row {
  flex-direction: row;
  align-items: center;
}
.ext-dir-column,
.ext-dir-stack {
  flex-direction: column;
}
.ext-var-stage {
  flex: 1;
  min-height: 0;
  overflow: auto;
  scrollbar-width: thin;
}
.has-shared-cover > :is(.ext-var-duet, .ext-var-focus) {
  animation: none !important;
}
.ext-var-duet {
  width: 100%;
  max-width: 1180px;
  margin: auto;
  height: 100%;
  min-height: 420px;
  > .ext-container,
  > .ext-lyrics {
    flex: 1 1 0;
    min-width: 0;
  }
  > .ext-lyrics {
    max-height: 76dvh;
    mask-image: linear-gradient(transparent, black 10%, black 90%, transparent);
    :deep(.ext-lyrics-list) {
      padding: 7dvh 0;
    }
  }
  .ext-lyric-line.is-active {
    background: none;
  }
  .ext-lyric-line.is-active .ext-lyric-main {
    color: inherit;
  }
}
.ext-var-focus {
  margin: auto;
  width: min(460px, 80vw);
}
.ext-var-capsule {
  width: 100%;
  > .ext-controls,
  > .ext-action-btn,
  > .ext-volume {
    flex-shrink: 0;
  }
  @media (max-width: 840px) {
    > .ext-volume {
      display: none;
    }
  }
}
.ext-var-editorial-split {
  width: 100%;
  max-width: 1180px;
  height: 100%;
  align-items: stretch;
  margin: 0 auto;
  > .ext-card {
    flex: 1 1 0;
    min-width: 0;
    max-height: 100%;
  }
}
.ext-var-editorial-left {
  max-width: 396px;
  margin: 0 auto;
  justify-content: center;
}
.ext-var-mobile-editorial {
  width: 100%;
  height: 100%;
  flex: 1 1 auto;
  min-height: 0;
  align-items: center;
  justify-content: space-between;
  > .ext-card {
    width: 100%;
    flex: 1 1 0;
    min-height: 92px;
    max-height: 210px;
  }
}
.ext-var-floating-bar,
.ext-var-mobile-floating-bar {
  width: 100%;
}
.ext-var-mobile-floating-bar {
  > .ext-container:first-child {
    flex: 1 1 0;
    min-width: 0;
    overflow: hidden;
  }
  > .ext-container:last-child {
    flex-shrink: 0;
  }
  .ext-action-btn {
    padding: 5px 9px;
    gap: 4px;
    font-size: 11.5px;
  }
}

.ext-card {
  display: flex;
  flex-direction: column;
  gap: var(--ypm-plugin-gap, 12px);
  min-width: 0;
  box-sizing: border-box;
  border-radius: var(--ypm-plugin-radius, 20px);
  background: var(--ypm-plugin-surface, rgba(255, 255, 255, 0.72));
  border: 1px solid var(--ypm-plugin-border, rgba(0, 0, 0, 0.08));
  background: color-mix(
    in srgb,
    var(--ypm-plugin-surface, rgba(255, 255, 255, 0.72))
      calc(clamp(0, var(--ypm-plugin-surface-opacity, 1), 1) * 100%),
    transparent
  );
  backdrop-filter: blur(min(var(--ypm-plugin-blur, 18px), 40px)) saturate(140%);
  box-shadow: 0 12px 32px rgba(0, 0, 0, 0.08);
  overflow: hidden;
}

.ext-spacer {
  flex: 1 1 auto;
}
.ext-divider {
  width: 100%;
  height: 1px;
  background: var(--ypm-plugin-border, rgba(0, 0, 0, 0.08));
}
.ext-badge {
  display: inline-flex;
  align-items: center;
  padding: 4px 10px;
  border-radius: 999px;
  font-size: 11px;
  font-weight: 700;
  letter-spacing: 0.06em;
  color: var(--ypm-plugin-accent, var(--color-primary));
  background: var(--ypm-plugin-accent-soft, var(--color-primary-bg));
}
.ext-text {
  color: var(--ypm-plugin-text, var(--color-text));
  font-size: calc(14px * var(--ypm-plugin-font-scale, 1));
}
.ext-role-eyebrow {
  font-size: 12px;
  font-weight: 700;
  letter-spacing: 0.08em;
  text-transform: uppercase;
  color: var(--ypm-plugin-muted, var(--color-secondary));
}

.ext-cover {
  position: relative;
  width: 240px;
  height: 240px;
  padding: 0;
  border: none;
  border-radius: var(--ypm-plugin-cover-radius, 20px);
  overflow: hidden;
  background: var(--color-secondary-bg);
  box-shadow: 0 18px 42px rgba(0, 0, 0, 0.22);
  flex-shrink: 0;
  cursor: default;
  &.is-clickable {
    cursor: pointer;
    box-shadow: 0 4px 12px rgba(0, 0, 0, 0.16);
  }
}
.ext-cover-img {
  width: 100%;
  height: 100%;
  object-fit: cover;
  display: block;
}
.ext-cover-placeholder {
  width: 100%;
  height: 100%;
  display: flex;
  align-items: center;
  justify-content: center;
  font-size: 42px;
  color: var(--ypm-plugin-muted, var(--color-secondary));
}

.ext-track-info {
  width: 100%;
  min-width: 0;
  display: flex;
  flex-direction: column;
  gap: 4px;
  &.ext-align-center {
    text-align: center;
    align-items: center;
  }
  &.is-compact {
    gap: 2px;
    .ext-track-title {
      font-size: 14px;
    }
    .ext-track-artist {
      font-size: 12px;
    }
  }
}
.ext-track-title {
  font-size: calc(22px * var(--ypm-plugin-font-scale, 1));
  font-weight: 700;
  color: var(--ypm-plugin-text, var(--color-text));
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  max-width: 100%;
}
.ext-track-artist {
  font-size: 14px;
  color: var(--ypm-plugin-muted, var(--color-secondary));
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  max-width: 100%;
}

.ext-controls {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 14px;
  &.is-compact {
    gap: 10px;
    .ext-play-btn {
      width: 34px;
      height: 34px;
    }
  }
  &.is-mini {
    gap: 6px;
    .ext-play-btn {
      width: 34px;
      height: 34px;
    }
  }
}
.ext-icon-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 34px;
  height: 34px;
  border: none;
  border-radius: 999px;
  background: transparent;
  color: var(--ypm-plugin-text, var(--color-text));
  opacity: 0.78;
  cursor: pointer;
  transition:
    opacity 0.16s,
    background 0.16s;
  &:hover:not(:disabled) {
    opacity: 1;
    background: var(--ypm-plugin-accent-soft, var(--color-secondary-bg));
  }
  &:disabled {
    opacity: 0.3;
    cursor: not-allowed;
  }
  &.is-active,
  &.is-liked {
    color: var(--ypm-plugin-accent, var(--color-primary));
    opacity: 1;
  }
  :deep(.svg-icon) {
    width: 16px;
    height: 16px;
  }
}
.ext-play-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: 48px;
  height: 48px;
  border: none;
  border-radius: 999px;
  background: var(--ypm-plugin-accent, var(--color-primary));
  color: var(--theme-on-accent, #ffffff);
  cursor: pointer;
  box-shadow: 0 8px 20px rgba(0, 0, 0, 0.18);
  transition: transform 0.15s;
  &:hover:not(:disabled) {
    transform: scale(1.04);
  }
  &:disabled {
    opacity: 0.4;
    cursor: not-allowed;
  }
  :deep(.svg-icon) {
    width: 18px;
    height: 18px;
  }
}

.ext-progress {
  width: 100%;
  display: flex;
  align-items: center;
  gap: 10px;
}
.ext-time {
  font-size: 11px;
  font-variant-numeric: tabular-nums;
  color: var(--ypm-plugin-muted, var(--color-secondary));
  min-width: 34px;
  text-align: center;
}
.ext-slider-wrap {
  position: relative;
  flex: 1;
  min-width: 0;
  display: flex;
  align-items: center;
}
.ext-loop-range {
  position: absolute;
  top: 50%;
  transform: translateY(-50%);
  height: 10px;
  border-radius: 3px;
  background: color-mix(
    in srgb,
    var(--ypm-plugin-accent, var(--color-primary)) 28%,
    transparent
  );
  border-left: 2px solid var(--ypm-plugin-accent, var(--color-primary));
  border-right: 2px solid var(--ypm-plugin-accent, var(--color-primary));
  box-sizing: border-box;
  pointer-events: none;
}
.ext-slider {
  position: relative;
  z-index: 1;
  flex: 1;
  width: 100%;
  min-width: 0;
  height: 4px;
  accent-color: var(--ypm-plugin-accent, var(--color-primary));
  cursor: pointer;
}
.ext-volume {
  width: 100%;
  max-width: 240px;
  display: flex;
  align-items: center;
  gap: 8px;
  &.is-compact {
    max-width: 120px;
  }
}
.ext-vol-slider {
  max-width: 160px;
}

.ext-lyrics {
  position: relative;
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  width: 100%;
  scrollbar-width: none;
  &::-webkit-scrollbar {
    display: none;
  }
}
.ext-lyrics-list {
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.ext-lyrics.uses-spring {
  overflow-anchor: none;
  overflow-x: hidden;
}
@supports (background-clip: text) or (-webkit-background-clip: text) {
  .ext-lyric-main .yrc-word {
    background: linear-gradient(
      90deg,
      var(--ypm-plugin-accent, var(--color-primary)) var(--wp, 0%),
      color-mix(
          in srgb,
          var(--ypm-plugin-text, var(--color-text)) 52%,
          transparent
        )
        var(--wp, 0%)
    );
    -webkit-background-clip: text;
    background-clip: text;
    color: transparent;
    white-space: pre-wrap;
  }
}
.ext-lyric-line {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  gap: 3px;
  width: 100%;
  padding: 6px 10px;
  border: none;
  border-radius: 10px;
  background: transparent;
  text-align: left;
  cursor: pointer;
  color: var(--ypm-plugin-text, var(--color-text));
  opacity: 0.54;
  transition:
    opacity 0.18s,
    background 0.18s;
  &:hover:not(:disabled) {
    opacity: 0.85;
    background: var(--ypm-plugin-accent-soft, rgba(128, 128, 128, 0.08));
  }
  &.is-active {
    opacity: 1;
    background: var(--ypm-plugin-accent-soft, rgba(51, 94, 234, 0.1));
    .ext-lyric-main {
      color: var(--ypm-plugin-accent, var(--color-primary));
      font-weight: 700;
    }
  }
}
.ext-lyric-main {
  font-size: var(--ypm-plugin-lyric-size, 18px);
  line-height: 1.45;
}
.ext-lyrics.is-compact .ext-lyric-main {
  font-size: 14px;
}
.ext-lyric-sub {
  font-size: 13px;
  opacity: 0.78;
}
.ext-lyrics-empty {
  padding: 24px 0;
  text-align: center;
  font-size: 13px;
  color: var(--ypm-plugin-muted, var(--color-secondary));
}

.ext-action-btn {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 6px 12px;
  border-radius: 999px;
  border: 1px solid var(--ypm-plugin-border, rgba(128, 128, 128, 0.22));
  background: var(--ypm-plugin-surface-alt, rgba(128, 128, 128, 0.08));
  color: var(--ypm-plugin-text, var(--color-text));
  font-size: 12px;
  font-weight: 600;
  cursor: pointer;
  white-space: nowrap;
  &:hover:not(:disabled) {
    border-color: var(--ypm-plugin-accent, var(--color-primary));
    color: var(--ypm-plugin-accent, var(--color-primary));
  }
  &:disabled {
    opacity: 0.35;
    cursor: not-allowed;
  }
}
.ext-volume-max {
  width: 15px;
  height: 15px;
}
.ext-action-icon {
  width: 14px;
  height: 14px;
}

@media (prefers-reduced-motion: reduce) {
  .ext-icon-btn,
  .ext-play-btn,
  .ext-lyric-line {
    transition: none;
  }
}
</style>
