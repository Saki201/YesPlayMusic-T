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
        decoding="async"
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
        <svg
          v-if="player.playing"
          viewBox="0 0 24 24"
          fill="currentColor"
          class="play-ico"
        >
          <rect x="6" y="4.5" width="4.4" height="15" rx="2.2" />
          <rect x="13.6" y="4.5" width="4.4" height="15" rx="2.2" />
        </svg>
        <svg
          v-else
          viewBox="0 0 24 24"
          fill="currentColor"
          class="play-ico is-play"
        >
          <path
            d="M7.4 5.1c0-1.15 1.24-1.88 2.24-1.29l10.8 6.28c.98.57.98 2.01 0 2.58l-10.8 6.28c-1 .59-2.24-.14-2.24-1.29V5.1z"
          />
        </svg>
      </button>

      <button
        class="glyph-btn queue-btn"
        :class="{ disabled: player.isPersonalFM }"
        aria-label="播放队列"
        @click="openQueue"
      >
        <svg
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          stroke-width="1.95"
          stroke-linecap="round"
          stroke-linejoin="round"
          class="queue-ico"
        >
          <path d="M4 6h12" />
          <path d="M4 11h12" />
          <path d="M4 16h8" />
          <path d="M17 14v5" />
          <circle cx="15.5" cy="19" r="1.5" fill="currentColor" stroke="none" />
          <path d="M17 14l3-1" />
        </svg>
      </button>
    </div>

    <div class="mini-progress-rail" aria-hidden="true">
      <div
        class="mini-progress-fill"
        :style="{ transform: `scaleX(${progressPct / 100})` }"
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
    var(--mobile-tabbar-height, 54px) + var(--safe-bottom, 0px) + 6px
  );
  height: var(--mobile-player-height, 56px);
  padding: 0 6px 0 8px;
  box-sizing: border-box;
  border-radius: 18px;
  display: flex;
  align-items: center;
  gap: 11px;
  /* 底部唯一主角液态玻璃悬浮胶囊：顶部镜面微高光 + 柔光漫反射浮影 */
  background: var(--m-glass-bg, rgba(250, 251, 254, 0.8));
  -webkit-backdrop-filter: saturate(190%) blur(26px);
  backdrop-filter: saturate(190%) blur(26px);
  border: 0.5px solid var(--m-glass-border, rgba(17, 20, 26, 0.08));
  box-shadow:
    0 12px 30px rgba(15, 23, 42, 0.11),
    0 2px 8px rgba(15, 23, 42, 0.05),
    inset 0 0.5px 0 var(--m-glass-highlight, rgba(255, 255, 255, 0.88));
  z-index: 125;
  color: var(--m-ink, var(--color-text));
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
  border-radius: 10px;
  overflow: hidden;
  flex-shrink: 0;
  background: var(--m-surface-muted);
  box-shadow: 0 4px 12px rgba(15, 23, 42, 0.14);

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
    font-size: 14.5px;
    font-weight: 500;
    letter-spacing: -0.01em;
    line-height: 1.28;
    color: var(--m-ink, var(--color-text));
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;

    .sub {
      font-weight: 400;
      color: var(--m-ink-secondary);
      margin-left: 4px;
    }
  }

  .artist-line {
    font-size: 12px;
    color: var(--m-ink-secondary, #59606e);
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
  width: 44px;
  height: 44px;
  border: none;
  border-radius: 50%;
  background: transparent;
  color: var(--m-ink, var(--color-text));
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
    width: 21px;
    height: 21px;
    &.is-play {
      margin-left: 2px;
    }
  }
}

.queue-btn {
  color: var(--m-label-muted, #525968);

  .queue-ico {
    width: 20px;
    height: 20px;
  }

  &.disabled {
    opacity: 0.28;
  }
}

.mini-progress-rail {
  position: absolute;
  left: 16px;
  right: 16px;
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
    transform-origin: left;
    transition: transform 0.28s linear;
  }
}

html[data-mobile='true'] .mini-progress-fill {
  width: 100%;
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
