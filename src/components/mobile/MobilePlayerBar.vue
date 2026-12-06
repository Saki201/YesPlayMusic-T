<template>
  <div
    class="mobile-player-bar"
    :class="{ 'is-dragging': swipeDragging }"
    :style="barTransformStyle"
    @touchstart.passive="onTouchStart"
    @touchmove="onTouchMove"
    @touchend="onTouchEnd"
    @touchcancel="onTouchCancel"
    @click="openFullPlayer"
  >
    <div class="cover-wrap">
      <img
        v-if="coverSrc"
        :key="coverSrc"
        :src="coverSrc"
        alt=""
        loading="eager"
      />
      <div v-else class="cover-fallback">♪</div>
      <div v-if="player.loading" class="loading-mask">
        <span class="spinner"></span>
      </div>
    </div>

    <div class="track-meta">
      <div class="title-line">
        <MobileMarquee
          :text="fullTitleText"
          :speed="28"
          :active="!showLyrics"
        />
      </div>
      <div class="artist-line">{{ artistText }}</div>
    </div>

    <div class="actions" @click.stop>
      <button
        class="glyph-btn play-btn"
        :aria-label="player.playing ? '暂停' : '播放'"
        @click="handlePlayOrPause"
      >
        <svg-icon
          class="play-ico"
          :class="{ 'is-play': !player.playing }"
          :icon-class="player.playing ? 'pause' : 'play'"
        />
      </button>

      <button
        class="glyph-btn queue-btn"
        :class="{ disabled: player.isPersonalFM }"
        aria-label="播放队列"
        @click="openQueue"
      >
        <svg-icon icon-class="list" />
      </button>
    </div>

    <div class="mini-progress-rail" aria-hidden="true">
      <div
        class="mini-progress-fill"
        :style="{ width: `${progressPct}%` }"
      ></div>
    </div>

    <div v-if="swipeHint" class="swipe-hint-pill">{{ swipeHint }}</div>
  </div>
</template>

<script>
import { mapState, mapMutations } from 'vuex';
import { getTrackSubTitle } from '@/utils/common';
import { triggerHaptic } from '@/utils/mobile';
import MobileMarquee from '@/components/mobile/MobileMarquee.vue';

export default {
  name: 'MobilePlayerBar',
  components: { MobileMarquee },
  data() {
    return {
      touchStartX: 0,
      touchStartY: 0,
      touchAxis: '',
      swipeOffsetX: 0,
      swipeDragging: false,
      suppressTapUntil: 0,
    };
  },
  computed: {
    ...mapState(['player', 'settings', 'showLyrics']),
    currentTrack() {
      return this.player.currentTrack || {};
    },
    trackSubTitle() {
      return getTrackSubTitle(
        this.currentTrack,
        Boolean(this.settings?.subTitleDefault)
      );
    },
    fullTitleText() {
      const name = this.currentTrack.name || 'YesPlayMusic-T';
      return this.trackSubTitle ? `${name} (${this.trackSubTitle})` : name;
    },
    artistText() {
      const ar = this.currentTrack?.ar || this.currentTrack?.artists || [];
      return (
        ar
          .map(a => a?.name)
          .filter(Boolean)
          .join(' / ') || '左滑切歌 · 轻触展开'
      );
    },
    coverSrc() {
      const pic = this.currentTrack?.al?.picUrl || '';
      if (!pic) return '';
      if (pic.startsWith('/')) return pic;
      return `${pic.replace(/^http:/, 'https:')}?param=180y180`;
    },
    progressPct() {
      const dur = Number(this.player.currentTrackDuration) || 0;
      const cur = Number(this.player.progress) || 0;
      if (dur <= 0) return 0;
      return Math.max(0, Math.min(100, (cur / dur) * 100));
    },
    barTransformStyle() {
      if (!this.swipeOffsetX) return {};
      return {
        transform: `translate3d(${this.swipeOffsetX}px, 0, 0)`,
      };
    },
    swipeHint() {
      if (this.swipeOffsetX <= -48) return '松手切下一首';
      if (this.swipeOffsetX >= 48 && !this.player.isPersonalFM) {
        return '松手切上一首';
      }
      return '';
    },
  },
  methods: {
    ...mapMutations(['toggleLyrics']),
    openFullPlayer() {
      if (Date.now() < this.suppressTapUntil) return;
      triggerHaptic('light');
      this.toggleLyrics();
    },
    handlePlayOrPause() {
      triggerHaptic('medium');
      this.player.playOrPause();
    },
    openQueue() {
      if (this.player.isPersonalFM) return;
      triggerHaptic('light');
      this.$store.commit('toggleQueueDrawer');
    },
    onTouchStart(e) {
      if (!e.touches?.length) return;
      if (e.target?.closest?.('button')) return;
      this.touchStartX = e.touches[0].clientX;
      this.touchStartY = e.touches[0].clientY;
      this.touchAxis = '';
      this.swipeOffsetX = 0;
      this.swipeDragging = false;
    },
    onTouchMove(e) {
      if (!e.touches?.length || !this.touchStartX) return;
      const dx = e.touches[0].clientX - this.touchStartX;
      const dy = e.touches[0].clientY - this.touchStartY;
      if (!this.touchAxis) {
        if (Math.abs(dx) < 8 && Math.abs(dy) < 8) return;
        this.touchAxis = Math.abs(dx) >= Math.abs(dy) ? 'x' : 'y';
      }
      if (this.touchAxis === 'x') {
        e.preventDefault();
        this.swipeDragging = true;
        this.swipeOffsetX = Math.max(-72, Math.min(72, dx * 0.55));
      } else if (this.touchAxis === 'y' && dy < -36) {
        this.suppressTapUntil = Date.now() + 360;
        this.touchStartX = 0;
        this.touchAxis = '';
        triggerHaptic('light');
        this.toggleLyrics();
      }
    },
    onTouchEnd() {
      const dx = this.swipeOffsetX;
      const wasDragging = this.swipeDragging;
      this.swipeDragging = false;
      this.swipeOffsetX = 0;
      this.touchStartX = 0;
      this.touchAxis = '';
      if (!wasDragging) return;
      this.suppressTapUntil = Date.now() + 260;
      if (dx <= -48) {
        triggerHaptic('medium');
        if (this.player.isPersonalFM) this.player.playNextFMTrack();
        else this.player.playNextTrack();
      } else if (dx >= 48 && !this.player.isPersonalFM) {
        triggerHaptic('medium');
        this.player.playPrevTrack();
      }
    },
    onTouchCancel() {
      this.swipeDragging = false;
      this.swipeOffsetX = 0;
      this.touchStartX = 0;
      this.touchAxis = '';
    },
  },
};
</script>

<style lang="scss" scoped>
.mobile-player-bar {
  position: fixed;
  left: 12px;
  right: 12px;
  bottom: calc(
    var(--mobile-tabbar-height, 54px) + var(--safe-bottom, 0px) + 8px
  );
  height: var(--mobile-player-height, 56px);
  padding: 0 8px 0 8px;
  box-sizing: border-box;
  border-radius: 14px;
  display: flex;
  align-items: center;
  gap: 11px;
  background: var(--m-glass-bg, rgba(250, 251, 253, 0.8));
  backdrop-filter: saturate(190%) blur(28px);
  border: 0.5px solid var(--m-glass-border, rgba(15, 23, 42, 0.09));
  box-shadow:
    0 10px 28px rgba(15, 23, 42, 0.1),
    0 2px 6px rgba(15, 23, 42, 0.04),
    inset 0 0.5px 0 var(--m-glass-highlight, rgba(255, 255, 255, 0.7));
  z-index: 125;
  color: var(--color-text);
  user-select: none;
  -webkit-tap-highlight-color: transparent;
  overflow: visible;
  transition: transform 0.24s cubic-bezier(0.22, 1, 0.36, 1);

  &.is-dragging {
    transition: none;
  }
}

.cover-wrap {
  position: relative;
  width: 40px;
  height: 40px;
  border-radius: 8px;
  overflow: hidden;
  flex-shrink: 0;
  background: var(--m-surface-muted);
  border: 0.5px solid var(--m-cover-rim);
  box-shadow: 0 2px 8px rgba(15, 23, 42, 0.1);

  img,
  .cover-fallback {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }

  .cover-fallback {
    display: flex;
    align-items: center;
    justify-content: center;
    font-size: 16px;
    opacity: 0.45;
  }

  .loading-mask {
    position: absolute;
    inset: 0;
    background: rgba(0, 0, 0, 0.42);
    display: flex;
    align-items: center;
    justify-content: center;
  }

  .spinner {
    width: 16px;
    height: 16px;
    border-radius: 50%;
    border: 2px solid rgba(255, 255, 255, 0.28);
    border-top-color: #fff;
    animation: mpb-spin 0.72s linear infinite;
  }
}

.track-meta {
  flex: 1;
  min-width: 0;
  display: flex;
  flex-direction: column;
  justify-content: center;

  .title-line {
    font-size: 14px;
    font-weight: 600;
    letter-spacing: -0.01em;
    line-height: 1.28;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;

    .sub {
      font-weight: 500;
      opacity: 0.52;
      margin-left: 4px;
    }
  }

  .artist-line {
    font-size: 11.5px;
    opacity: 0.54;
    margin-top: 1.5px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
}

.actions {
  display: flex;
  align-items: center;
  gap: 2px;
  flex-shrink: 0;
}

.glyph-btn {
  width: 38px;
  height: 38px;
  border: none;
  border-radius: 50%;
  background: transparent;
  color: var(--color-text);
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 0;
  transition:
    transform 0.14s ease,
    background 0.14s ease,
    opacity 0.14s ease;

  &:active {
    transform: scale(0.88);
    background: var(--m-surface-muted);
  }
}

.play-btn {
  .play-ico {
    width: 18px;
    height: 18px;
    &.is-play {
      margin-left: 2px;
    }
  }
}

.queue-btn {
  opacity: 0.72;

  .svg-icon {
    width: 17px;
    height: 17px;
  }

  &.disabled {
    opacity: 0.26;
  }
}

.mini-progress-rail {
  position: absolute;
  left: 12px;
  right: 12px;
  bottom: 0;
  height: 2px;
  border-radius: 999px;
  background: var(--m-hairline);
  overflow: hidden;
  pointer-events: none;

  .mini-progress-fill {
    height: 100%;
    border-radius: 999px;
    background: var(--m-accent, var(--color-primary));
    transition: width 0.28s linear;
  }
}

.swipe-hint-pill {
  position: absolute;
  top: -32px;
  left: 50%;
  transform: translateX(-50%);
  padding: 4px 12px;
  border-radius: 999px;
  background: rgba(16, 18, 24, 0.88);
  color: #fff;
  font-size: 11.5px;
  font-weight: 600;
  white-space: nowrap;
  pointer-events: none;
}

@keyframes mpb-spin {
  to {
    transform: rotate(360deg);
  }
}
</style>
