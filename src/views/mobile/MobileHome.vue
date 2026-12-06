<template>
  <div class="mobile-home">
    <!-- 顶部原创画报级双焦点卡片（真实封面 + 极简排版，拒绝高饱和塑料色块） -->
    <section class="editorial-rail">
      <div class="spotlight-card daily-card" @click="goDaily">
        <div
          v-if="dailyBackdrop"
          class="spot-bg"
          :style="{ backgroundImage: `url(${dailyBackdrop})` }"
        ></div>
        <div class="spot-veil"></div>
        <div class="spot-top">
          <span class="spot-kicker">TODAY · {{ monthDayLabel }}</span>
        </div>
        <div class="spot-bottom">
          <div class="spot-text">
            <div class="spot-title">每日推荐</div>
            <div class="spot-sub">根据你的听歌品味定制</div>
          </div>
          <span class="spot-play-glass" aria-hidden="true">
            <svg-icon icon-class="play" />
          </span>
        </div>
      </div>

      <div class="spotlight-card fm-card" @click="playFM">
        <div
          v-if="fmBackdrop"
          class="spot-bg"
          :style="{ backgroundImage: `url(${fmBackdrop})` }"
        ></div>
        <div class="spot-veil fm-veil"></div>
        <div class="spot-top">
          <span class="spot-kicker">PERSONAL RADIO</span>
        </div>
        <div class="spot-bottom">
          <div class="spot-text">
            <div class="spot-title">私人 FM</div>
            <div class="spot-sub">
              {{
                player.isPersonalFM && player.playing
                  ? '正在为你漫游'
                  : '轻触开启无尽漫游'
              }}
            </div>
          </div>
          <span class="spot-play-glass" aria-hidden="true">
            <svg-icon
              :icon-class="
                player.isPersonalFM && player.playing ? 'pause' : 'play'
              "
            />
          </span>
        </div>
      </div>
    </section>

    <!-- 克制发丝线快捷胶囊条 -->
    <section class="quiet-shortcuts">
      <button class="shortcut-item" @click="goLiked">
        <svg-icon class="sc-ico accent" icon-class="heart-solid" />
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
            <img :src="coverOf(item)" loading="lazy" alt="" />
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
            <img :src="coverOf(al)" loading="lazy" alt="" />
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
            <img :src="coverOf(item)" loading="lazy" alt="" />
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
            <img :src="coverOf(ar)" loading="lazy" alt="" />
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
            <img :src="coverOf(item)" loading="lazy" alt="" />
          </div>
          <div class="card-title">{{ item.name }}</div>
          <div class="card-sub">Apple Music 精选</div>
        </div>
      </div>
    </section>
  </div>
</template>

<script>
import { mapState } from 'vuex';
import { toplists } from '@/api/playlist';
import { toplistOfArtists } from '@/api/artist';
import { newAlbums } from '@/api/album';
import { byAppleMusic } from '@/utils/staticData';
import { getRecommendPlayList } from '@/utils/playList';
import { isAccountLoggedIn, isLooseLoggedIn } from '@/utils/auth';
import { triggerHaptic } from '@/utils/mobile';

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
  props: {
    active: { type: Boolean, default: true },
  },
  data() {
    return {
      recommendPlaylists: [],
      newAlbumsList: [],
      chartsList: [],
      recommendArtists: [],
      lastLoadedAt: 0,
    };
  },
  computed: {
    ...mapState(['settings', 'player', 'liked', 'localMusic']),
    applePlaylists() {
      return byAppleMusic;
    },
    monthDayLabel() {
      const now = new Date();
      const mon = MONTHS[now.getMonth()] || 'DAY';
      const day = String(now.getDate()).padStart(2, '0');
      return `${mon} ${day}`;
    },
    dailyBackdrop() {
      const item = this.recommendPlaylists[0] || this.newAlbumsList[0];
      return item ? this.coverOf(item) : '';
    },
    fmBackdrop() {
      const fmPic = this.player?.personalFMTrack?.album?.picUrl;
      if (fmPic) {
        return fmPic.startsWith('/')
          ? fmPic
          : `${fmPic.replace(/^http:/, 'https:')}?param=320y320`;
      }
      const item = this.newAlbumsList[0] || this.recommendPlaylists[1];
      return item ? this.coverOf(item) : '';
    },
  },
  watch: {
    active(val) {
      if (val) this.onActivate();
    },
  },
  mounted() {
    if (this.active) this.onActivate();
  },
  methods: {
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
    playFM() {
      triggerHaptic('medium');
      this.player.playPersonalFM();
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
  padding-top: 8px;
  color: var(--color-text);
  user-select: none;
  -webkit-tap-highlight-color: transparent;
}

/* ===== 顶部原创画报焦点卡片 ===== */
.editorial-rail {
  display: flex;
  gap: 12px;
  overflow-x: auto;
  scroll-snap-type: x mandatory;
  margin: 0 -16px 14px;
  padding: 2px 16px 6px;
  scrollbar-width: none;

  &::-webkit-scrollbar {
    display: none;
  }
}

.spotlight-card {
  position: relative;
  width: min(76vw, 292px);
  height: 158px;
  flex-shrink: 0;
  scroll-snap-align: start;
  border-radius: 16px;
  overflow: hidden;
  padding: 16px 16px 15px;
  box-sizing: border-box;
  display: flex;
  flex-direction: column;
  justify-content: space-between;
  background: linear-gradient(135deg, #25344f 0%, #151c2c 100%);
  border: 0.5px solid var(--m-cover-rim);
  box-shadow: 0 10px 26px rgba(15, 23, 42, 0.12);
  color: #ffffff;
  transition: transform 0.16s ease;

  &.fm-card {
    background: linear-gradient(135deg, #1d2d44 0%, #111827 100%);
  }

  &:active {
    transform: scale(0.97);
  }

  .spot-bg {
    position: absolute;
    inset: -12%;
    background-size: cover;
    background-position: center;
    filter: blur(16px) saturate(135%) brightness(0.76);
    transform: scale(1.1);
  }

  .spot-veil {
    position: absolute;
    inset: 0;
    background: linear-gradient(
      180deg,
      rgba(15, 20, 32, 0.16) 0%,
      rgba(12, 16, 26, 0.34) 48%,
      rgba(10, 14, 24, 0.78) 100%
    );

    &.fm-veil {
      background: linear-gradient(
        180deg,
        rgba(24, 42, 74, 0.24) 0%,
        rgba(14, 22, 38, 0.42) 50%,
        rgba(10, 14, 24, 0.82) 100%
      );
    }
  }

  .spot-top,
  .spot-bottom {
    position: relative;
    z-index: 1;
  }

  .spot-kicker {
    display: inline-block;
    font-size: 10.5px;
    font-weight: 700;
    letter-spacing: 0.12em;
    color: rgba(255, 255, 255, 0.78);
  }

  .spot-bottom {
    display: flex;
    align-items: flex-end;
    justify-content: space-between;
    gap: 10px;
  }

  .spot-text {
    min-width: 0;
    flex: 1;
  }

  .spot-title {
    font-size: 21px;
    font-weight: 800;
    letter-spacing: -0.02em;
    line-height: 1.2;
  }

  .spot-sub {
    margin-top: 3px;
    font-size: 12px;
    font-weight: 500;
    color: rgba(255, 255, 255, 0.74);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .spot-play-glass {
    width: 34px;
    height: 34px;
    border-radius: 50%;
    flex-shrink: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    background: rgba(255, 255, 255, 0.2);
    backdrop-filter: blur(12px);
    border: 0.5px solid rgba(255, 255, 255, 0.28);
    color: #ffffff;

    .svg-icon {
      width: 13px;
      height: 13px;
      margin-left: 1px;
    }
  }
}

/* ===== 克制发丝线快捷入口 ===== */
.quiet-shortcuts {
  display: flex;
  gap: 8px;
  overflow-x: auto;
  margin: 0 -16px 26px;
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
    padding: 8px 13px;
    border-radius: 999px;
    border: 0.5px solid var(--m-hairline);
    background: var(--m-surface);
    color: var(--color-text);
    font-size: 13px;
    font-weight: 600;
    transition: transform 0.14s ease;

    &:active {
      transform: scale(0.95);
    }

    .sc-ico {
      width: 14px;
      height: 14px;
      opacity: 0.66;
      flex-shrink: 0;
      &.accent {
        color: var(--m-accent);
        opacity: 1;
      }
    }

    .sc-count {
      font-style: normal;
      font-size: 11px;
      font-weight: 600;
      opacity: 0.48;
      font-variant-numeric: tabular-nums;
    }
  }
}

/* ===== 纯净无遮挡专辑画廊 ===== */
.shelf {
  margin-bottom: 28px;
}

.shelf-head {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  margin-bottom: 12px;

  h2 {
    margin: 0;
    font-size: 19px;
    font-weight: 800;
    letter-spacing: -0.025em;
  }

  .see-all {
    font-size: 13px;
    font-weight: 600;
    color: var(--m-accent);
    opacity: 0.85;
    text-decoration: none;
  }
}

.h-carousel {
  display: flex;
  gap: 13px;
  overflow-x: auto;
  scroll-snap-type: x proximity;
  margin: 0 -16px;
  padding: 0 16px 4px;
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
    border-radius: 10px;
    overflow: hidden;
    background: var(--m-surface-muted);
    border: 0.5px solid var(--m-cover-rim);
    box-shadow: 0 4px 14px rgba(15, 23, 42, 0.06);

    img {
      width: 100%;
      height: 100%;
      object-fit: cover;
      display: block;
    }
  }

  .card-title {
    margin-top: 8px;
    font-size: 13.5px;
    font-weight: 600;
    line-height: 1.32;
    letter-spacing: -0.01em;
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    overflow: hidden;
  }

  .card-sub {
    margin-top: 2px;
    font-size: 11.5px;
    opacity: 0.5;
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
    border: 0.5px solid var(--m-cover-rim);

    img {
      width: 100%;
      height: 100%;
      object-fit: cover;
      display: block;
    }
  }

  .artist-name {
    margin-top: 8px;
    width: 100%;
    font-size: 12.5px;
    font-weight: 600;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
}
</style>
