<template>
  <div
    class="mobile-home"
    :class="{ 'animations-paused': pauseHomeAnimations }"
  >
    <!-- 无边框柔底轻快捷入口 -->
    <section class="quiet-shortcuts">
      <button class="shortcut-item" @click="goLiked">
        <svg
          class="sc-ico accent"
          viewBox="0 0 24 24"
          fill="currentColor"
          aria-hidden="true"
        >
          <path
            d="M12 20.6c-.34 0-.68-.12-.96-.35C7.18 17.04 3.5 13.78 3.5 9.35 3.5 6.46 5.74 4.3 8.5 4.3c1.54 0 2.98.72 3.5 1.85.52-1.13 1.96-1.85 3.5-1.85 2.76 0 5 2.16 5 5.05 0 4.43-3.68 7.69-7.54 10.9-.28.23-.62.35-.96.35z"
          />
        </svg>
        <span>我喜欢的</span>
        <em v-if="liked?.songs?.length" class="sc-count">{{
          liked.songs.length
        }}</em>
      </button>
      <button class="shortcut-item" @click="goExploreCategory('排行榜')">
        <svg
          class="sc-ico"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          stroke-width="2"
          stroke-linecap="round"
        >
          <path d="M18 20V10M12 20V4M6 20v-6" />
        </svg>
        <span>排行榜</span>
      </button>
      <button class="shortcut-item" @click="goNewAlbums">
        <svg
          class="sc-ico"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          stroke-width="1.9"
          stroke-linecap="round"
        >
          <circle cx="12" cy="12" r="9" />
          <circle cx="12" cy="12" r="2.5" />
        </svg>
        <span>新专速递</span>
      </button>
      <button class="shortcut-item" @click="goLocal">
        <svg
          class="sc-ico"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          stroke-width="1.9"
          stroke-linecap="round"
          stroke-linejoin="round"
        >
          <path
            d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"
          />
        </svg>
        <span>本地音乐</span>
      </button>
    </section>

    <!-- 私人 FM · 无界半遮黑胶液态玻璃舞台（左侧液态玻璃面板 + 右侧半露旋转黑胶封面） -->
    <section class="shelf fm-shelf">
      <div class="shelf-head">
        <h2>私人 FM</h2>
        <button class="see-all-btn" @click="handleNextFM">换一首</button>
      </div>

      <div
        class="fm-stage"
        @touchstart.passive="onFmTouchStart"
        @touchend="onFmTouchEnd"
      >
        <!-- 封面取色漫反射氛围光晕（无卡片边界，直接漫散在画布上） -->
        <div
          class="fm-aura"
          :style="{ background: fmAuraGradient }"
          aria-hidden="true"
        ></div>

        <!-- 下一首黑胶微露（右后方轻叠，点击即切台） -->
        <div
          v-if="fmNextCover"
          class="fm-vinyl-peek"
          role="button"
          aria-label="切换下一首私人 FM"
          @click="handleNextFM"
        >
          <img decoding="async" :src="fmNextCover" loading="lazy" alt="" />
        </div>

        <!-- 主黑胶圆盘（圆心恰好落在液态玻璃右缘：左半穿透玻璃折射柔化、右半清晰外露并随播放旋转） -->
        <div
          class="fm-vinyl-disc"
          :class="{ spinning: isFmActivelyPlaying }"
          @click="handleFmToggle"
        >
          <img
            v-if="fmCoverUrl"
            decoding="async"
            :src="fmCoverUrl"
            loading="eager"
            alt=""
          />
          <div v-else class="vinyl-fallback">♪</div>
        </div>

        <!-- 左侧悬浮液态玻璃信息与播控面板 -->
        <div class="fm-glass-panel" @click="handleFmToggle">
          <div class="fm-glass-top">
            <span class="fm-badge">PERSONAL FM</span>
            <span
              v-if="isFmActivelyPlaying"
              class="m-eq-bars fm-eq"
              aria-hidden="true"
              ><i></i><i></i><i></i
            ></span>
          </div>

          <div class="fm-glass-body">
            <div class="fm-track-name">
              <MobileMarquee
                :text="fmTrackTitle"
                :speed="26"
                :active="active"
              />
            </div>
            <div class="fm-track-artist">{{ fmTrackArtist }}</div>
          </div>

          <div class="fm-glass-foot" @click.stop>
            <button
              class="fm-ctrl-btn play"
              :aria-label="isFmActivelyPlaying ? '暂停私人 FM' : '播放私人 FM'"
              @click="handleFmToggle"
            >
              <svg
                v-if="isFmActivelyPlaying"
                viewBox="0 0 24 24"
                fill="currentColor"
                class="fm-ico"
              >
                <rect x="6" y="4.5" width="4.4" height="15" rx="2.2" />
                <rect x="13.6" y="4.5" width="4.4" height="15" rx="2.2" />
              </svg>
              <svg
                v-else
                viewBox="0 0 24 24"
                fill="currentColor"
                class="fm-ico is-play"
              >
                <path
                  d="M7.4 5.1c0-1.15 1.24-1.88 2.24-1.29l10.8 6.28c.98.57.98 2.01 0 2.58l-10.8 6.28c-1 .59-2.24-.14-2.24-1.29V5.1z"
                />
              </svg>
            </button>

            <button
              class="fm-ctrl-btn next"
              aria-label="下一首私人 FM"
              @click="handleNextFM"
            >
              <svg viewBox="0 0 24 24" fill="currentColor" class="fm-ico">
                <rect x="17.2" y="5.8" width="2.3" height="12.4" rx="1.15" />
                <path
                  d="M5.2 6.7c0-1.08 1.18-1.76 2.12-1.2l8.1 4.9c.88.53.88 1.82 0 2.35l-8.1 4.9c-.94.56-2.12-.12-2.12-1.2V6.7z"
                />
              </svg>
            </button>
          </div>
        </div>
      </div>
    </section>

    <!-- 每日推荐 · 首页直出横向分页多列歌曲架（每列 4 首，轻触即播，点标题进全量日推） -->
    <section class="shelf daily-shelf">
      <div class="shelf-head">
        <button class="head-link" @click="goDaily">
          <h2>每日推荐</h2>
          <span class="head-date">{{ monthDayLabel }}</span>
          <span class="head-chevron" aria-hidden="true">›</span>
        </button>
        <button
          v-if="dailyTracks.length"
          class="see-all-btn"
          @click="playAllDaily"
        >
          播放全部
        </button>
      </div>

      <div v-if="dailySongColumns.length" class="daily-columns-rail">
        <div v-for="(col, ci) in dailySongColumns" :key="ci" class="daily-col">
          <div
            v-for="track in col"
            :key="track.id"
            class="daily-song-row"
            :class="{ playing: isPlayingTrack(track.id) }"
            @click="playDailyTrack(track.id)"
          >
            <div class="daily-row-cover">
              <img
                decoding="async"
                :src="trackCoverOf(track)"
                loading="lazy"
                alt=""
              />
              <div v-if="isPlayingTrack(track.id)" class="m-eq-cover-mask">
                <span
                  class="m-eq-bars"
                  :class="{ paused: !player.playing }"
                  aria-hidden="true"
                  ><i></i><i></i><i></i
                ></span>
              </div>
            </div>
            <div class="daily-row-info">
              <div class="daily-row-title">{{ track.name }}</div>
              <div class="daily-row-sub">
                <span v-if="track.reason" class="daily-reason">{{
                  track.reason
                }}</span>
                <span class="daily-sub-text">{{ artistAlbumOf(track) }}</span>
              </div>
            </div>
          </div>
        </div>
      </div>

      <button v-else class="daily-login-row" @click="goDaily">
        <span class="daily-cal">
          <em class="cal-mon">{{ monthLabel }}</em>
          <strong class="cal-day">{{ dayNumLabel }}</strong>
        </span>
        <span class="daily-login-text">
          <span class="dl-title">开启今日专属推荐</span>
          <span class="dl-sub">{{
            loggedIn
              ? '正在获取今日 30 首精选曲目…'
              : '登录网易云账号同步每日推荐'
          }}</span>
        </span>
        <span class="dl-arrow" aria-hidden="true">›</span>
      </button>
    </section>

    <!-- 推荐歌单（纯净无遮挡画廊） -->
    <section v-if="recommendPlaylists.length" class="shelf">
      <div class="shelf-head">
        <h2>推荐歌单</h2>
        <router-link class="see-all" to="/explore?category=推荐歌单"
          >全部 ›</router-link
        >
      </div>
      <div class="h-carousel">
        <div
          v-for="item in recommendPlaylists"
          :key="item.id"
          class="media-card"
          @click="openPlaylist(item.id)"
        >
          <div class="card-cover">
            <img decoding="async" :src="coverOf(item)" loading="lazy" alt="" />
          </div>
          <div class="card-title">{{ item.name }}</div>
          <div class="card-sub">
            {{
              item.copywriter ||
              (item.playCount ? `${formatCount(item.playCount)} 播放` : '')
            }}
          </div>
        </div>
      </div>
    </section>

    <!-- 新专速递 -->
    <section v-if="newAlbumsList.length" class="shelf">
      <div class="shelf-head">
        <h2>新专速递</h2>
        <router-link class="see-all" to="/new-album">全部 ›</router-link>
      </div>
      <div class="h-carousel">
        <div
          v-for="al in newAlbumsList"
          :key="al.id"
          class="media-card"
          @click="openAlbum(al.id)"
        >
          <div class="card-cover">
            <img decoding="async" :src="coverOf(al)" loading="lazy" alt="" />
          </div>
          <div class="card-title">{{ al.name }}</div>
          <div class="card-sub">{{ al.artist?.name || '' }}</div>
        </div>
      </div>
    </section>

    <!-- 热门榜单 -->
    <section v-if="chartsList.length" class="shelf">
      <div class="shelf-head">
        <h2>热门排行榜</h2>
        <router-link class="see-all" to="/explore?category=排行榜"
          >全部 ›</router-link
        >
      </div>
      <div class="h-carousel">
        <div
          v-for="item in chartsList"
          :key="item.id"
          class="media-card"
          @click="openPlaylist(item.id)"
        >
          <div class="card-cover">
            <img decoding="async" :src="coverOf(item)" loading="lazy" alt="" />
          </div>
          <div class="card-title">{{ item.name }}</div>
          <div v-if="item.updateFrequency" class="card-sub">
            {{ item.updateFrequency }}
          </div>
        </div>
      </div>
    </section>

    <!-- 推荐艺人 -->
    <section v-if="recommendArtists.length" class="shelf">
      <div class="shelf-head">
        <h2>推荐艺人</h2>
      </div>
      <div class="h-carousel artists-row">
        <div
          v-for="ar in recommendArtists"
          :key="ar.id"
          class="artist-card"
          @click="openArtist(ar.id)"
        >
          <div class="artist-avatar">
            <img decoding="async" :src="coverOf(ar)" loading="lazy" alt="" />
          </div>
          <div class="artist-name">{{ ar.name }}</div>
        </div>
      </div>
    </section>

    <!-- 精选歌单 · Apple Music -->
    <section
      v-if="
        settings.showPlaylistsByAppleMusic !== false && applePlaylists.length
      "
      class="shelf"
    >
      <div class="shelf-head">
        <h2>精选歌单</h2>
      </div>
      <div class="h-carousel">
        <div
          v-for="item in applePlaylists"
          :key="item.id"
          class="media-card"
          @click="openPlaylist(item.id)"
        >
          <div class="card-cover">
            <img decoding="async" :src="coverOf(item)" loading="lazy" alt="" />
          </div>
          <div class="card-title">{{ item.name }}</div>
          <div class="card-sub">Apple Music 精选</div>
        </div>
      </div>
    </section>
  </div>
</template>

<script>
import { mapState, mapMutations } from 'vuex';
import { dailyRecommendTracks, toplists } from '@/api/playlist';
import { toplistOfArtists } from '@/api/artist';
import { newAlbums } from '@/api/album';
import { byAppleMusic } from '@/utils/staticData';
import { getRecommendPlayList } from '@/utils/playList';
import { isAccountLoggedIn, isLooseLoggedIn } from '@/utils/auth';
import { mobileState, triggerHaptic } from '@/utils/mobile';
import MobileMarquee from '@/components/mobile/MobileMarquee.vue';
import {
  extractCoverPalette,
  getDefaultCoverPalette,
  peekCoverPalette,
} from '@/utils/coverPalette';

const CHART_IDS = [19723756, 180106, 60198, 3812895, 60131];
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

export default {
  name: 'MobileHome',
  components: { MobileMarquee },
  props: {
    active: { type: Boolean, default: true },
  },
  data() {
    return {
      recommendPlaylists: [],
      newAlbumsList: [],
      chartsList: [],
      recommendArtists: [],
      fmPalette: getDefaultCoverPalette(),
      fmSwipeStartX: 0,
      lastLoadedAt: 0,
      isDocumentHidden: document.hidden,
    };
  },
  computed: {
    ...mapState([
      'settings',
      'player',
      'liked',
      'localMusic',
      'dailyTracks',
      'showLyrics',
    ]),
    pauseHomeAnimations() {
      return (
        !mobileState.isMobile ||
        !this.active ||
        this.showLyrics ||
        this.isDocumentHidden
      );
    },
    loggedIn() {
      return isAccountLoggedIn();
    },
    applePlaylists() {
      return byAppleMusic;
    },
    monthLabel() {
      return MONTHS[new Date().getMonth()] || 'DAY';
    },
    dayNumLabel() {
      return String(new Date().getDate()).padStart(2, '0');
    },
    monthDayLabel() {
      return `${this.monthLabel} ${this.dayNumLabel}`;
    },
    dailySongColumns() {
      const list = Array.isArray(this.dailyTracks)
        ? this.dailyTracks.slice(0, 16)
        : [];
      const cols = [];
      for (let i = 0; i < list.length; i += 4) {
        cols.push(list.slice(i, i + 4));
      }
      return cols;
    },
    isFmActivelyPlaying() {
      return Boolean(this.player?.isPersonalFM && this.player?.playing);
    },
    fmDisplayTrack() {
      const fm = this.player?.personalFMTrack;
      if (fm && fm.id) return fm;
      if (this.dailyTracks?.length) return this.dailyTracks[0];
      return null;
    },
    fmTrackTitle() {
      return this.fmDisplayTrack?.name || '开启你的专属漫游';
    },
    fmTrackArtist() {
      const t = this.fmDisplayTrack;
      if (!t) return '轻触播放 · 左滑切台';
      const ar = t.ar || t.artists || [];
      const names = ar
        .map(a => a?.name)
        .filter(Boolean)
        .join(' / ');
      return names || '私人电台';
    },
    fmCoverUrl() {
      const fmPic =
        this.fmDisplayTrack?.album?.picUrl || this.fmDisplayTrack?.al?.picUrl;
      if (fmPic) {
        return fmPic.startsWith('/')
          ? fmPic
          : `${fmPic.replace(/^http:/, 'https:')}?param=320y320`;
      }
      const item = this.newAlbumsList[0] || this.recommendPlaylists[0];
      return item ? this.coverOf(item) : '';
    },
    fmNextCover() {
      const nextPic =
        this.player?.personalFMNextTrack?.album?.picUrl ||
        this.player?.personalFMNextTrack?.al?.picUrl;
      if (nextPic) {
        return nextPic.startsWith('/')
          ? nextPic
          : `${nextPic.replace(/^http:/, 'https:')}?param=240y240`;
      }
      const fallbackTrack = this.dailyTracks?.[1];
      if (fallbackTrack?.al?.picUrl) {
        return this.trackCoverOf(fallbackTrack);
      }
      const item = this.recommendPlaylists[1] || this.newAlbumsList[1];
      return item ? this.coverOf(item) : '';
    },
    fmAuraGradient() {
      const p = this.fmPalette || getDefaultCoverPalette();
      return `radial-gradient(circle at 46% 50%, ${p.c1} 0%, ${p.c2} 42%, transparent 74%)`;
    },
  },
  watch: {
    active(val) {
      if (val) this.onActivate();
    },
    fmCoverUrl: {
      immediate: true,
      handler(url) {
        if (!url) return;
        const cached = peekCoverPalette(url);
        if (cached) {
          this.fmPalette = cached;
          return;
        }
        extractCoverPalette(url, url).then(pal => {
          if (this.fmCoverUrl === url && pal) {
            this.fmPalette = pal;
          }
        });
      },
    },
  },
  mounted() {
    document.addEventListener('visibilitychange', this.onVisibilityChange);
    if (this.active) this.onActivate();
  },
  beforeUnmount() {
    document.removeEventListener('visibilitychange', this.onVisibilityChange);
  },
  methods: {
    onVisibilityChange() {
      this.isDocumentHidden = document.hidden;
    },
    ...mapMutations(['updateDailyTracks']),
    onActivate() {
      if (
        this.recommendPlaylists.length > 0 &&
        Date.now() - this.lastLoadedAt < 180000
      ) {
        return;
      }
      this.lastLoadedAt = Date.now();
      this.loadData();
    },
    loadData() {
      if (isAccountLoggedIn()) {
        dailyRecommendTracks()
          .then(res => {
            const songs = res?.data?.dailySongs || [];
            if (songs.length) this.updateDailyTracks(songs);
          })
          .catch(() => {});
      }

      getRecommendPlayList(10, false)
        .then(items => {
          this.recommendPlaylists = items || [];
        })
        .catch(() => {});

      newAlbums({
        area: this.settings.musicLanguage ?? 'ALL',
        limit: 10,
      })
        .then(data => {
          this.newAlbumsList = data?.albums || [];
        })
        .catch(() => {});

      const areaMap = { all: null, zh: 1, ea: 2, jp: 4, kr: 3 };
      toplistOfArtists(areaMap[this.settings.musicLanguage ?? 'all'])
        .then(data => {
          const all = data?.list?.artists || [];
          this.recommendArtists = all.slice(0, 12);
        })
        .catch(() => {});

      toplists()
        .then(data => {
          const all = data?.list || [];
          this.chartsList = all.filter(item => CHART_IDS.includes(item.id));
        })
        .catch(() => {});
    },
    coverOf(item) {
      const raw = item?.coverImgUrl || item?.picUrl || item?.img1v1Url || '';
      if (!raw) return '';
      if (raw.startsWith('/')) return raw;
      return `${raw.replace(/^http:/, 'https:')}?param=320y320`;
    },
    trackCoverOf(track) {
      const raw = track?.al?.picUrl || track?.album?.picUrl || '';
      if (!raw) return '';
      if (raw.startsWith('/')) return raw;
      return `${raw.replace(/^http:/, 'https:')}?param=140y140`;
    },
    artistAlbumOf(track) {
      const ar = (track?.ar || track?.artists || [])
        .map(a => a?.name)
        .filter(Boolean)
        .join(' / ');
      const al = track?.al?.name || track?.album?.name || '';
      return al ? `${ar} · ${al}` : ar;
    },
    isPlayingTrack(id) {
      return String(this.player?.currentTrack?.id) === String(id);
    },
    formatCount(n) {
      const num = Number(n) || 0;
      if (num >= 100000000) return `${(num / 100000000).toFixed(1)}亿`;
      if (num >= 10000) return `${Math.round(num / 10000)}万`;
      return String(num);
    },
    goDaily() {
      triggerHaptic('light');
      if (!isAccountLoggedIn()) {
        this.$router.push('/login/account');
        return;
      }
      this.$router.push('/daily/songs');
    },
    playAllDaily() {
      const ids = (this.dailyTracks || []).map(t => t.id);
      if (!ids.length) return;
      triggerHaptic('medium');
      this.player.replacePlaylist(ids, '/daily/songs', 'url', ids[0]);
    },
    playDailyTrack(trackId) {
      const ids = (this.dailyTracks || []).map(t => t.id);
      if (!ids.length) return;
      triggerHaptic('light');
      this.player.replacePlaylist(ids, '/daily/songs', 'url', trackId);
    },
    handleFmToggle() {
      triggerHaptic('medium');
      if (this.player?.isPersonalFM) {
        this.player.playOrPause();
      } else {
        this.player.playPersonalFM();
      }
    },
    handleNextFM() {
      triggerHaptic('light');
      if (this.player?.isPersonalFM) {
        this.player.playNextFMTrack();
      } else {
        this.player.playPersonalFM();
      }
    },
    onFmTouchStart(e) {
      if (!e.touches?.length) return;
      this.fmSwipeStartX = e.touches[0].clientX;
    },
    onFmTouchEnd(e) {
      if (!this.fmSwipeStartX || !e.changedTouches?.length) return;
      const dx = e.changedTouches[0].clientX - this.fmSwipeStartX;
      this.fmSwipeStartX = 0;
      if (dx <= -48) {
        this.handleNextFM();
      }
    },
    goLiked() {
      triggerHaptic('light');
      if (!isLooseLoggedIn()) {
        this.$router.push('/login/account');
        return;
      }
      this.$router.push('/library/liked-songs');
    },
    goExploreCategory(category) {
      triggerHaptic('light');
      this.$router.push({ path: '/explore', query: { category } });
    },
    goNewAlbums() {
      triggerHaptic('light');
      this.$router.push('/new-album');
    },
    goLocal() {
      triggerHaptic('light');
      if (isLooseLoggedIn()) {
        this.$router.push({ path: '/library', query: { tab: 'localMusic' } });
      } else {
        this.$router.push('/settings');
      }
    },
    openPlaylist(id) {
      triggerHaptic('light');
      this.$router.push(`/playlist/${id}`);
    },
    openAlbum(id) {
      triggerHaptic('light');
      this.$router.push(`/album/${id}`);
    },
    openArtist(id) {
      triggerHaptic('light');
      this.$router.push(`/artist/${id}`);
    },
  },
};
</script>

<style lang="scss" scoped>
.mobile-home {
  padding-top: 6px;
  color: var(--m-ink, var(--color-text));
  user-select: none;
  -webkit-tap-highlight-color: transparent;
}

/* ===== 无边框柔底轻快捷入口 ===== */
.quiet-shortcuts {
  display: flex;
  gap: 8px;
  overflow-x: auto;
  margin: 0 -16px 22px;
  padding: 2px 16px;
  scrollbar-width: none;

  &::-webkit-scrollbar {
    display: none;
  }

  .shortcut-item {
    flex-shrink: 0;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-height: 36px;
    padding: 0 14px;
    border-radius: 999px;
    border: none;
    background: var(--m-surface-muted);
    color: var(--m-ink, var(--color-text));
    font-size: 13px;
    font-weight: 500;
    transition:
      transform 0.14s ease,
      background 0.14s ease;

    &:active {
      transform: scale(0.95);
    }

    .sc-ico {
      width: 14px;
      height: 14px;
      color: var(--m-ink-secondary);
      flex-shrink: 0;
      &.accent {
        color: var(--m-accent);
      }
    }

    .sc-count {
      font-style: normal;
      font-size: 11.5px;
      font-weight: 500;
      color: var(--m-ink-secondary);
      font-variant-numeric: tabular-nums;
    }
  }
}

/* ===== 通用板块头 ===== */
.shelf {
  margin-bottom: 26px;
}

.shelf-head {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  margin-bottom: 12px;

  h2 {
    margin: 0;
    font-size: 20px;
    font-weight: 700;
    letter-spacing: -0.025em;
  }

  .head-link {
    display: inline-flex;
    align-items: baseline;
    gap: 6px;
    padding: 0;
    border: none;
    background: transparent;
    color: inherit;

    .head-date {
      font-size: 11px;
      font-weight: 600;
      letter-spacing: 0.08em;
      color: var(--m-ink-secondary);
    }

    .head-chevron {
      font-size: 20px;
      line-height: 1;
      color: var(--m-label-muted);
    }
  }

  .see-all,
  .see-all-btn {
    border: none;
    background: transparent;
    padding: 2px 0;
    font-size: 13px;
    font-weight: 500;
    color: var(--m-accent);
    text-decoration: none;
  }
}

/* ===== 私人 FM · 无界半遮黑胶液态玻璃舞台 ===== */
.fm-shelf {
  margin-bottom: 28px;
}

.fm-stage {
  --fm-glass-w: min(56vw, 210px);
  position: relative;
  height: 156px;
  width: 100%;
  overflow: visible;
}

.fm-aura {
  position: absolute;
  left: 44px;
  top: -14px;
  width: 244px;
  height: 184px;
  border-radius: 50%;
  filter: blur(34px);
  opacity: 0.34;
  pointer-events: none;
  z-index: 0;
  transition: background 0.6s ease;
}

.fm-vinyl-peek {
  position: absolute;
  top: 22px;
  left: calc(var(--fm-glass-w) + 22px);
  width: 112px;
  height: 112px;
  border-radius: 50%;
  overflow: hidden;
  opacity: 0.44;
  z-index: 0;
  box-shadow: var(--m-cover-shadow);
  transition:
    transform 0.2s ease,
    opacity 0.2s ease;

  &:active {
    transform: scale(0.95);
    opacity: 0.7;
  }

  img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }
}

html[data-mobile='true'] .mobile-home.animations-paused {
  .fm-vinyl-disc.spinning,
  .m-eq-bars i {
    animation-play-state: paused;
  }
}

.fm-vinyl-disc {
  position: absolute;
  top: 2px;
  left: calc(var(--fm-glass-w) - 76px);
  width: 152px;
  height: 152px;
  border-radius: 50%;
  overflow: hidden;
  z-index: 1;
  background: var(--m-surface-muted);
  box-shadow:
    0 16px 36px rgba(15, 23, 42, 0.2),
    0 4px 12px rgba(15, 23, 42, 0.08);
  will-change: transform;

  &.spinning {
    animation: fm-vinyl-spin 18s linear infinite;
  }

  img,
  .vinyl-fallback {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }

  .vinyl-fallback {
    display: flex;
    align-items: center;
    justify-content: center;
    font-size: 36px;
    color: var(--m-ink-secondary);
  }

  .vinyl-spindle {
    position: absolute;
    left: 50%;
    top: 50%;
    width: 26px;
    height: 26px;
    transform: translate(-50%, -50%);
    border-radius: 50%;
    background: var(--m-canvas);
    border: 4px solid rgba(255, 255, 255, 0.45);
    box-shadow: inset 0 1px 4px rgba(0, 0, 0, 0.22);
    pointer-events: none;
  }
}

.fm-glass-panel {
  position: absolute;
  left: 0;
  top: 8px;
  width: var(--fm-glass-w);
  height: 140px;
  padding: 13px 14px 11px;
  box-sizing: border-box;
  border-radius: 22px;
  z-index: 2;
  display: flex;
  flex-direction: column;
  justify-content: space-between;
  /* 光学液态玻璃面板：右缘正好覆盖唱片圆盘左半边，产生柔和彩色穿透折射 */
  background: var(--m-glass-bg);
  -webkit-backdrop-filter: saturate(185%) blur(24px);
  backdrop-filter: saturate(185%) blur(24px);
  border: 0.5px solid var(--m-glass-border);
  box-shadow:
    0 14px 32px rgba(15, 23, 42, 0.09),
    0 2px 6px rgba(15, 23, 42, 0.04),
    inset 0 0.5px 0 var(--m-glass-highlight);

  .fm-glass-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }

  .fm-badge {
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.09em;
    color: var(--m-accent);
  }

  .fm-eq {
    color: var(--m-accent);
  }

  .fm-glass-body {
    min-width: 0;
  }

  .fm-track-name {
    font-size: 15.5px;
    font-weight: 600;
    line-height: 1.28;
    letter-spacing: -0.015em;
    color: var(--m-ink, var(--color-text));
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .fm-track-artist {
    margin-top: 2px;
    font-size: 12.5px;
    color: var(--m-ink-secondary);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .fm-glass-foot {
    display: flex;
    align-items: center;
    gap: 6px;
    margin-left: -4px;
    margin-bottom: -4px;
  }

  .fm-ctrl-btn {
    width: 38px;
    height: 38px;
    border: none;
    border-radius: 50%;
    padding: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    transition: transform 0.14s ease;

    &:active {
      transform: scale(0.88);
    }

    &.play {
      background: var(--m-accent);
      color: #ffffff;
      box-shadow: 0 4px 12px rgba(47, 86, 168, 0.3);
      .fm-ico {
        width: 17px;
        height: 17px;
        &.is-play {
          margin-left: 2px;
        }
      }
    }

    &.next {
      background: var(--m-surface-muted);
      color: var(--m-ink, var(--color-text));
      .fm-ico {
        width: 16px;
        height: 16px;
      }
    }
  }
}

@keyframes fm-vinyl-spin {
  to {
    transform: rotate(360deg);
  }
}

@media (prefers-reduced-motion: reduce) {
  .fm-vinyl-disc.spinning {
    animation: none;
  }
}

/* ===== 每日推荐 · 横向分页 4 首一列歌曲架 ===== */
.daily-columns-rail {
  display: flex;
  gap: 14px;
  overflow-x: auto;
  scroll-snap-type: x mandatory;
  margin: 0 -16px;
  padding: 0 16px;
  scrollbar-width: none;

  &::-webkit-scrollbar {
    display: none;
  }
}

.daily-col {
  width: calc(100vw - 54px);
  max-width: 338px;
  flex-shrink: 0;
  scroll-snap-align: start;
  display: flex;
  flex-direction: column;
}

.daily-song-row {
  position: relative;
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 7px 2px;
  transition: opacity 0.14s ease;

  &::after {
    content: '';
    position: absolute;
    left: 60px;
    right: 2px;
    bottom: 0;
    height: 0.5px;
    background: var(--m-hairline);
    pointer-events: none;
  }

  &:last-child::after {
    display: none;
  }

  &:active {
    opacity: 0.68;
  }

  &.playing {
    .daily-row-title {
      color: var(--m-accent);
      font-weight: 600;
    }
  }

  .daily-row-cover {
    position: relative;
    width: 48px;
    height: 48px;
    border-radius: 10px;
    overflow: hidden;
    flex-shrink: 0;
    background: var(--m-surface-muted);
    box-shadow: 0 4px 12px rgba(15, 23, 42, 0.08);

    img {
      width: 100%;
      height: 100%;
      object-fit: cover;
      display: block;
    }
  }

  .daily-row-info {
    flex: 1;
    min-width: 0;
  }

  .daily-row-title {
    font-size: 15px;
    font-weight: 500;
    line-height: 1.3;
    letter-spacing: -0.01em;
    color: var(--m-ink, var(--color-text));
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .daily-row-sub {
    margin-top: 2px;
    display: flex;
    align-items: center;
    gap: 5px;
    font-size: 12.5px;
    color: var(--m-ink-secondary);
    min-width: 0;

    .daily-reason {
      flex-shrink: 0;
      padding: 0.5px 5px;
      border-radius: 4px;
      background: var(--m-accent-soft);
      color: var(--m-accent);
      font-size: 11px;
      font-weight: 500;
    }

    .daily-sub-text {
      white-space: nowrap;
      overflow: hidden;
      text-overflow: ellipsis;
    }
  }
}

.daily-login-row {
  width: 100%;
  display: flex;
  align-items: center;
  gap: 14px;
  padding: 12px 14px;
  border: none;
  border-radius: 16px;
  background: var(--m-surface-muted);
  color: inherit;
  text-align: left;

  .daily-cal {
    width: 48px;
    height: 48px;
    border-radius: 12px;
    background: var(--m-accent);
    color: #ffffff;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;

    .cal-mon {
      font-style: normal;
      font-size: 10px;
      font-weight: 600;
      letter-spacing: 0.08em;
      opacity: 0.86;
      line-height: 1;
    }

    .cal-day {
      font-size: 19px;
      font-weight: 700;
      line-height: 1.15;
      font-variant-numeric: tabular-nums;
    }
  }

  .daily-login-text {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 2px;

    .dl-title {
      font-size: 15px;
      font-weight: 600;
      color: var(--m-ink, var(--color-text));
    }

    .dl-sub {
      font-size: 12.5px;
      color: var(--m-ink-secondary);
    }
  }

  .dl-arrow {
    font-size: 20px;
    color: var(--m-label-muted);
  }
}

/* ===== 纯净无遮挡专辑画廊 ===== */
.h-carousel {
  display: flex;
  gap: 14px;
  overflow-x: auto;
  scroll-snap-type: x proximity;
  margin: 0 -16px;
  padding: 2px 16px 14px;
  scrollbar-width: none;

  &::-webkit-scrollbar {
    display: none;
  }
}

.media-card {
  width: 144px;
  flex-shrink: 0;
  scroll-snap-align: start;
  transition: transform 0.14s ease;

  &:active {
    transform: scale(0.96);
  }

  .card-cover {
    width: 144px;
    height: 144px;
    border-radius: 12px;
    overflow: hidden;
    background: var(--m-surface-muted);
    box-shadow: var(--m-cover-shadow);

    img {
      width: 100%;
      height: 100%;
      object-fit: cover;
      display: block;
    }
  }

  .card-title {
    margin-top: 9px;
    font-size: 14px;
    font-weight: 500;
    line-height: 1.34;
    letter-spacing: -0.01em;
    color: var(--m-ink, var(--color-text));
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    overflow: hidden;
  }

  .card-sub {
    margin-top: 2px;
    font-size: 12px;
    color: var(--m-ink-secondary);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
}

.artist-card {
  width: 86px;
  flex-shrink: 0;
  scroll-snap-align: start;
  display: flex;
  flex-direction: column;
  align-items: center;
  text-align: center;
  transition: transform 0.14s ease;

  &:active {
    transform: scale(0.95);
  }

  .artist-avatar {
    width: 82px;
    height: 82px;
    border-radius: 50%;
    overflow: hidden;
    background: var(--m-surface-muted);
    box-shadow: var(--m-cover-shadow);

    img {
      width: 100%;
      height: 100%;
      object-fit: cover;
      display: block;
    }
  }

  .artist-name {
    margin-top: 9px;
    width: 100%;
    font-size: 13px;
    font-weight: 500;
    color: var(--m-ink, var(--color-text));
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
}
</style>
