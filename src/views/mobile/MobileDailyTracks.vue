<template>
  <div class="mobile-daily">
    <!-- 全出血日期画报头图 -->
    <header class="daily-hero">
      <div
        v-if="heroBackdrop"
        class="hero-bg"
        :style="{ backgroundImage: `url(${heroBackdrop})` }"
        aria-hidden="true"
      ></div>
      <div class="hero-scrim" aria-hidden="true"></div>

      <div class="hero-overlay">
        <div class="date-lockup">
          <span class="date-day">{{ dayStr }}</span>
          <div class="date-side">
            <span class="date-mon">{{ monthStr }}</span>
            <span class="date-week">{{ weekdayStr }}</span>
          </div>
        </div>
        <h1 class="daily-title">每日歌曲推荐</h1>
        <div class="daily-sub">根据你的听歌品味生成 · 每日 6:00 更新</div>

        <div class="action-pair">
          <button
            class="pair-btn primary"
            :disabled="!dailyTracks.length"
            @click="playAll(false)"
          >
            <svg-icon icon-class="play" />
            <span>播放全部</span>
          </button>
          <button
            class="pair-btn secondary"
            :disabled="!dailyTracks.length"
            @click="playAll(true)"
          >
            <svg-icon icon-class="shuffle" />
            <span>随机播放</span>
          </button>
        </div>
      </div>
    </header>

    <div class="daily-body">
      <div v-if="loading && !dailyTracks.length" class="loading-state">
        正在为你挑选今日曲目…
      </div>

      <div v-else-if="dailyTracks.length" class="track-rows">
        <div
          v-for="track in dailyTracks"
          :key="track.id"
          class="track-row"
          :class="{ playing: isPlayingTrack(track.id) }"
          @click="playTrack(track.id)"
        >
          <div class="row-cover">
            <img :src="trackCoverOf(track)" loading="lazy" alt="" />
            <div v-if="isPlayingTrack(track.id)" class="playing-dot"></div>
          </div>
          <div class="row-info">
            <div class="row-title">
              {{ track.name }}
              <span v-if="subtitleOf(track)" class="row-sub-tag"
                >({{ subtitleOf(track) }})</span
              >
            </div>
            <div class="row-sub">
              <span v-if="track.reason" class="reason-pill">{{
                track.reason
              }}</span>
              <span>{{ artistAlbumOf(track) }}</span>
            </div>
          </div>
          <button
            class="row-more-btn"
            aria-label="歌曲操作"
            @click.stop="openTrackSheet(track)"
          >
            <svg viewBox="0 0 24 24" fill="currentColor">
              <circle cx="12" cy="5.5" r="1.6" />
              <circle cx="12" cy="12" r="1.6" />
              <circle cx="12" cy="18.5" r="1.6" />
            </svg>
          </button>
        </div>
      </div>

      <div v-else class="empty-state">今日暂无推荐曲目，请稍后再试</div>
    </div>

    <!-- 歌曲操作底部抽屉 -->
    <teleport to="body">
      <transition name="sheet-fade">
        <div
          v-if="activeTrackMenu"
          class="bottom-sheet-mask"
          @click.self="closeTrackSheet"
        >
          <div class="bottom-sheet action-sheet">
            <div class="sheet-grab" @click="closeTrackSheet"></div>
            <div class="action-track-head">
              <img :src="trackCoverOf(activeTrackMenu)" alt="" />
              <div class="at-meta">
                <div class="at-name">{{ activeTrackMenu.name }}</div>
                <div class="at-sub">{{ artistAlbumOf(activeTrackMenu) }}</div>
              </div>
            </div>
            <div class="action-list">
              <button
                class="action-item"
                @click="playNextTrack(activeTrackMenu)"
              >
                <span>下一首播放</span>
              </button>
              <button
                class="action-item"
                @click="toggleLikeTrack(activeTrackMenu)"
              >
                <span>{{
                  isTrackLiked(activeTrackMenu.id) ? '取消喜欢' : '添加到我喜欢'
                }}</span>
              </button>
              <button
                class="action-item"
                @click="addTrackToPlaylist(activeTrackMenu)"
              >
                <span>收藏到歌单</span>
              </button>
              <button
                v-if="activeTrackMenu.ar?.[0]?.id"
                class="action-item"
                @click="goArtistFromSheet(activeTrackMenu.ar[0].id)"
              >
                <span>查看艺人：{{ activeTrackMenu.ar[0].name }}</span>
              </button>
              <button
                v-if="activeTrackMenu.al?.id"
                class="action-item"
                @click="goAlbumFromSheet(activeTrackMenu.al.id)"
              >
                <span>查看专辑：{{ activeTrackMenu.al.name }}</span>
              </button>
            </div>
          </div>
        </div>
      </transition>
    </teleport>
  </div>
</template>

<script>
import { mapState, mapMutations, mapActions } from 'vuex';
import { dailyRecommendTracks } from '@/api/playlist';
import { getTrackSubTitle } from '@/utils/common';
import { isAccountLoggedIn } from '@/utils/auth';
import { mobileState, setMobileHeader, triggerHaptic } from '@/utils/mobile';
import locale from '@/locale';

const MONTHS = [
  'JAN',
  'FEB',
  'MAR',
  'APR',
  'MAY',
  'JUN',
  'JUL',
  'AUG',
  'SEP',
  'OCT',
  'NOV',
  'DEC',
];
const WEEKDAYS = ['周日', '周一', '周二', '周三', '周四', '周五', '周六'];

export default {
  name: 'MobileDailyTracks',
  data() {
    return {
      loading: false,
      activeTrackMenu: null,
    };
  },
  computed: {
    ...mapState(['player', 'dailyTracks', 'liked', 'settings']),
    nowDate() {
      return new Date();
    },
    dayStr() {
      return String(this.nowDate.getDate()).padStart(2, '0');
    },
    monthStr() {
      return MONTHS[this.nowDate.getMonth()] || 'DAY';
    },
    weekdayStr() {
      return WEEKDAYS[this.nowDate.getDay()] || '';
    },
    heroBackdrop() {
      const pic = this.dailyTracks?.[0]?.al?.picUrl || '';
      if (!pic) return '';
      if (pic.startsWith('/')) return pic;
      return `${pic.replace(/^http:/, 'https:')}?param=512y512`;
    },
  },
  created() {
    if (!this.dailyTracks.length) {
      this.loadDaily();
    }
  },
  mounted() {
    setMobileHeader({
      immersive: true,
      lightOnHero: true,
      scrolled: false,
      title: '每日推荐',
    });
  },
  beforeUnmount() {
    if (mobileState.closeTopOverlay === this.closeTrackSheet) {
      mobileState.closeTopOverlay = null;
    }
    setMobileHeader({
      immersive: false,
      lightOnHero: false,
      scrolled: false,
      title: '',
    });
  },
  methods: {
    ...mapMutations(['updateDailyTracks', 'updateModal']),
    ...mapActions(['showToast', 'likeATrack']),
    loadDaily() {
      this.loading = true;
      dailyRecommendTracks()
        .then(res => {
          const songs = res?.data?.dailySongs || [];
          if (songs.length) this.updateDailyTracks(songs);
        })
        .catch(() => {})
        .finally(() => {
          this.loading = false;
        });
    },
    trackCoverOf(track) {
      const raw = track?.al?.picUrl || '';
      if (!raw) return '';
      if (raw.startsWith('/')) return raw;
      return `${raw.replace(/^http:/, 'https:')}?param=120y120`;
    },
    subtitleOf(track) {
      return getTrackSubTitle(track, Boolean(this.settings?.subTitleDefault));
    },
    artistAlbumOf(track) {
      const ar = (track?.ar || [])
        .map(a => a?.name)
        .filter(Boolean)
        .join(' / ');
      const al = track?.al?.name || '';
      return al ? `${ar} · ${al}` : ar;
    },
    isPlayingTrack(id) {
      return String(this.player?.currentTrack?.id) === String(id);
    },
    isTrackLiked(id) {
      return (this.liked?.songs || []).includes(id);
    },
    playAll(shuffleMode) {
      const ids = this.dailyTracks.map(t => t.id);
      if (!ids.length) return;
      triggerHaptic('medium');
      this.player.shuffle = Boolean(shuffleMode);
      this.player.replacePlaylist(
        ids,
        '/daily/songs',
        'url',
        shuffleMode ? 'first' : ids[0]
      );
    },
    playTrack(trackId) {
      const ids = this.dailyTracks.map(t => t.id);
      if (!ids.length) return;
      triggerHaptic('light');
      this.player.replacePlaylist(ids, '/daily/songs', 'url', trackId);
    },
    openTrackSheet(track) {
      triggerHaptic('light');
      this.activeTrackMenu = track;
      mobileState.closeTopOverlay = this.closeTrackSheet;
    },
    closeTrackSheet() {
      const wasOpen = Boolean(this.activeTrackMenu);
      this.activeTrackMenu = null;
      if (mobileState.closeTopOverlay === this.closeTrackSheet) {
        mobileState.closeTopOverlay = null;
      }
      return wasOpen;
    },
    playNextTrack(track) {
      this.player.addTrackToPlayNext(track.id);
      this.showToast('已添加到下一首播放');
      this.closeTrackSheet();
    },
    toggleLikeTrack(track) {
      this.likeATrack(track.id);
      this.closeTrackSheet();
    },
    addTrackToPlaylist(track) {
      this.closeTrackSheet();
      if (!isAccountLoggedIn()) {
        this.showToast(locale.t('toast.needToLogin'));
        return;
      }
      this.$store.dispatch('fetchLikedPlaylist');
      this.updateModal({
        modalName: 'addTrackToPlaylistModal',
        key: 'show',
        value: true,
      });
      this.updateModal({
        modalName: 'addTrackToPlaylistModal',
        key: 'selectedTrackID',
        value: track.id,
      });
    },
    goArtistFromSheet(id) {
      this.closeTrackSheet();
      this.$router.push(`/artist/${id}`);
    },
    goAlbumFromSheet(id) {
      this.closeTrackSheet();
      this.$router.push(`/album/${id}`);
    },
  },
};
</script>

<style lang="scss" scoped>
.mobile-daily {
  color: var(--color-text);
  user-select: none;
  -webkit-tap-highlight-color: transparent;
}

.daily-hero {
  position: relative;
  min-height: 296px;
  padding: calc(var(--safe-top, 0px) + 74px) 20px 20px;
  box-sizing: border-box;
  overflow: hidden;
  display: flex;
  align-items: flex-end;
  background: linear-gradient(135deg, #21304b 0%, #111622 100%);

  .hero-bg {
    position: absolute;
    inset: -12%;
    background-size: cover;
    background-position: center;
    filter: blur(22px) saturate(135%) brightness(0.72);
    transform: scale(1.06);
    -webkit-mask-image: linear-gradient(
      180deg,
      #000 0%,
      #000 50%,
      transparent 100%
    );
    mask-image: linear-gradient(180deg, #000 0%, #000 50%, transparent 100%);
  }

  .hero-scrim {
    position: absolute;
    inset: 0;
    background: linear-gradient(
      180deg,
      rgba(12, 16, 26, 0.24) 0%,
      rgba(12, 16, 26, 0.52) 58%,
      var(--m-canvas) 100%
    );
  }

  .hero-overlay {
    position: relative;
    z-index: 1;
    width: 100%;
  }

  .date-lockup {
    display: inline-flex;
    align-items: center;
    gap: 10px;
    color: #ffffff;
    margin-bottom: 6px;

    .date-day {
      font-size: 46px;
      font-weight: 800;
      line-height: 0.92;
      letter-spacing: -0.04em;
      font-variant-numeric: tabular-nums;
    }

    .date-side {
      display: flex;
      flex-direction: column;
      gap: 2px;
      font-size: 11.5px;
      font-weight: 700;
      letter-spacing: 0.1em;
      opacity: 0.8;
    }
  }

  .daily-title {
    margin: 4px 0 0;
    font-size: 25px;
    font-weight: 800;
    letter-spacing: -0.02em;
    color: #ffffff;
    text-shadow: 0 2px 14px rgba(0, 0, 0, 0.24);
  }

  .daily-sub {
    margin-top: 4px;
    font-size: 12.5px;
    color: rgba(255, 255, 255, 0.76);
  }
}

.action-pair {
  margin-top: 18px;
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 11px;

  .pair-btn {
    height: 44px;
    border-radius: 12px;
    border: none;
    font-size: 14.5px;
    font-weight: 700;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
    transition: transform 0.14s ease;

    &:active {
      transform: scale(0.96);
    }

    .svg-icon {
      width: 15px;
      height: 15px;
    }

    &.primary {
      background: var(--m-accent);
      color: #ffffff;
    }

    &.secondary {
      background: var(--m-surface);
      color: var(--m-accent);
      border: 0.5px solid var(--m-hairline);
    }
  }
}

.daily-body {
  padding: 6px 16px 16px;
}

.loading-state,
.empty-state {
  padding: 48px 16px;
  text-align: center;
  font-size: 13.5px;
  opacity: 0.48;
}

.track-rows {
  display: flex;
  flex-direction: column;
}

.track-row {
  position: relative;
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 8px 4px;
  border-radius: 10px;

  &::after {
    content: '';
    position: absolute;
    left: 60px;
    right: 4px;
    bottom: 0;
    height: 0.5px;
    background: var(--m-hairline);
    pointer-events: none;
  }

  &:last-child::after,
  &.playing::after {
    display: none;
  }

  &.playing {
    background: var(--m-accent-soft);
    .row-title {
      color: var(--m-accent);
    }
  }

  &:active {
    opacity: 0.68;
  }

  .row-cover {
    position: relative;
    width: 44px;
    height: 44px;
    border-radius: 8px;
    overflow: hidden;
    flex-shrink: 0;
    background: var(--m-surface-muted);
    border: 0.5px solid var(--m-cover-rim);

    img {
      width: 100%;
      height: 100%;
      object-fit: cover;
      display: block;
    }

    .playing-dot {
      position: absolute;
      right: 4px;
      bottom: 4px;
      width: 8px;
      height: 8px;
      border-radius: 50%;
      background: var(--m-accent);
      box-shadow: 0 0 0 2px rgba(255, 255, 255, 0.9);
    }
  }

  .row-info {
    flex: 1;
    min-width: 0;
  }

  .row-title {
    font-size: 15px;
    font-weight: 600;
    letter-spacing: -0.01em;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;

    .row-sub-tag {
      font-weight: 500;
      opacity: 0.52;
      margin-left: 4px;
    }
  }

  .row-sub {
    margin-top: 2px;
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    opacity: 0.56;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;

    .reason-pill {
      flex-shrink: 0;
      padding: 1px 6px;
      border-radius: 4px;
      background: var(--m-accent-soft);
      color: var(--m-accent);
      font-size: 10px;
      font-weight: 700;
      opacity: 1;
    }
  }

  .row-more-btn {
    width: 34px;
    height: 34px;
    border: none;
    border-radius: 50%;
    background: transparent;
    color: var(--color-text);
    opacity: 0.44;
    display: flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;

    svg {
      width: 18px;
      height: 18px;
    }
  }
}

.bottom-sheet-mask {
  position: fixed;
  inset: 0;
  z-index: 300;
  background: rgba(8, 10, 16, 0.48);
  display: flex;
  align-items: flex-end;
}

.bottom-sheet {
  width: 100%;
  background: var(--m-surface);
  color: var(--color-text);
  border-radius: 22px 22px 0 0;
  border-top: 0.5px solid var(--m-hairline);
  padding-bottom: calc(var(--safe-bottom, 0px) + 12px);
  overflow: hidden;

  .sheet-grab {
    width: 36px;
    height: 4px;
    border-radius: 999px;
    background: rgba(128, 128, 128, 0.3);
    margin: 10px auto 6px;
  }

  .action-track-head {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 8px 20px 14px;
    border-bottom: 0.5px solid var(--m-hairline);

    img {
      width: 44px;
      height: 44px;
      border-radius: 8px;
      object-fit: cover;
      border: 0.5px solid var(--m-cover-rim);
      flex-shrink: 0;
    }

    .at-meta {
      min-width: 0;
      flex: 1;
    }

    .at-name {
      font-size: 15px;
      font-weight: 700;
      white-space: nowrap;
      overflow: hidden;
      text-overflow: ellipsis;
    }

    .at-sub {
      font-size: 12px;
      opacity: 0.54;
      margin-top: 2px;
      white-space: nowrap;
      overflow: hidden;
      text-overflow: ellipsis;
    }
  }

  .action-list {
    padding: 6px 12px;
    display: flex;
    flex-direction: column;
  }

  .action-item {
    border: none;
    background: transparent;
    color: var(--color-text);
    text-align: left;
    padding: 13px 12px;
    border-radius: 10px;
    font-size: 15px;
    font-weight: 600;

    &:active {
      background: var(--m-surface-muted);
    }
  }
}

.sheet-fade-enter-active,
.sheet-fade-leave-active {
  transition: opacity 0.2s ease;
  .bottom-sheet {
    transition: transform 0.26s cubic-bezier(0.22, 1, 0.36, 1);
  }
}
.sheet-fade-enter-from,
.sheet-fade-leave-to {
  opacity: 0;
  .bottom-sheet {
    transform: translateY(100%);
  }
}
</style>
