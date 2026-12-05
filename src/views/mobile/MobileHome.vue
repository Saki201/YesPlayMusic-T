<template>
  <div class="mobile-home">
    <!-- 2x2 原生快捷入口卡片 -->
    <section class="quick-hub">
      <button class="hub-card daily" @click="goDaily">
        <div class="hub-icon-box">
          <span class="day-num">{{ todayDate }}</span>
        </div>
        <div class="hub-meta">
          <div class="hub-title">每日推荐</div>
          <div class="hub-sub">按口味精选</div>
        </div>
      </button>

      <button class="hub-card fm" @click="playFM">
        <div class="hub-icon-box">
          <svg-icon icon-class="fm" />
        </div>
        <div class="hub-meta">
          <div class="hub-title">私人 FM</div>
          <div class="hub-sub">
            {{
              player.isPersonalFM && player.playing ? '正在漫游' : '点开即听'
            }}
          </div>
        </div>
      </button>

      <button class="hub-card liked" @click="goLiked">
        <div class="hub-icon-box">
          <svg-icon icon-class="heart-solid" />
        </div>
        <div class="hub-meta">
          <div class="hub-title">我喜欢的</div>
          <div class="hub-sub">
            {{
              liked?.songs?.length ? `${liked.songs.length} 首收藏` : '心仪红心'
            }}
          </div>
        </div>
      </button>

      <button class="hub-card local" @click="goLocal">
        <div class="hub-icon-box">
          <svg viewBox="0 0 24 24" fill="currentColor">
            <path
              d="M10 4H4a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2h16a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-8l-2-2z"
            />
          </svg>
        </div>
        <div class="hub-meta">
          <div class="hub-title">本地音乐</div>
          <div class="hub-sub">
            {{
              localMusic?.tracks?.length
                ? `${localMusic.tracks.length} 首本地`
                : '扫描手机音频'
            }}
          </div>
        </div>
      </button>
    </section>

    <!-- 推荐歌单（横向滑动画廊） -->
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
            <span v-if="item.playCount" class="play-badge">
              ▶ {{ formatCount(item.playCount) }}
            </span>
            <button
              class="card-play-fab"
              aria-label="播放歌单"
              @click.stop="playPlaylist(item.id)"
            >
              <svg-icon icon-class="play" />
            </button>
          </div>
          <div class="card-title">{{ item.name }}</div>
          <div v-if="item.copywriter" class="card-sub">{{
            item.copywriter
          }}</div>
        </div>
      </div>
    </section>

    <!-- 新专速递（横向滑动画廊） -->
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
            <button
              class="card-play-fab"
              aria-label="播放专辑"
              @click.stop="playAlbum(al.id)"
            >
              <svg-icon icon-class="play" />
            </button>
          </div>
          <div class="card-title">{{ al.name }}</div>
          <div class="card-sub">{{ al.artist?.name || '' }}</div>
        </div>
      </div>
    </section>

    <!-- 热门排行榜（横向滑动画廊） -->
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
            <button
              class="card-play-fab"
              aria-label="播放榜单"
              @click.stop="playPlaylist(item.id)"
            >
              <svg-icon icon-class="play" />
            </button>
          </div>
          <div class="card-title">{{ item.name }}</div>
          <div v-if="item.updateFrequency" class="card-sub">
            {{ item.updateFrequency }}
          </div>
        </div>
      </div>
    </section>

    <!-- 推荐艺人（圆形头像横向滚动） -->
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

    <!-- by Apple Music（可选展示） -->
    <section
      v-if="
        settings.showPlaylistsByAppleMusic !== false && applePlaylists.length
      "
      class="shelf"
    >
      <div class="shelf-head">
        <h2>精选歌单 · Apple Music</h2>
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
            <button
              class="card-play-fab"
              aria-label="播放歌单"
              @click.stop="playPlaylist(item.id)"
            >
              <svg-icon icon-class="play" />
            </button>
          </div>
          <div class="card-title">{{ item.name }}</div>
          <div class="card-sub">by Apple Music</div>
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
    todayDate() {
      return new Date().getDate();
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
    playPlaylist(id) {
      triggerHaptic('medium');
      this.player.playPlaylistByID(id);
    },
    openAlbum(id) {
      triggerHaptic('light');
      this.$router.push(`/album/${id}`);
    },
    playAlbum(id) {
      triggerHaptic('medium');
      this.player.playAlbumByID(id);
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
  padding-top: 10px;
  color: var(--color-text);
  user-select: none;
  -webkit-tap-highlight-color: transparent;
}

.quick-hub {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 10px;
  margin-bottom: 24px;
}

.hub-card {
  display: flex;
  align-items: center;
  gap: 11px;
  padding: 11px 12px;
  border: none;
  border-radius: 15px;
  text-align: left;
  color: var(--color-text);
  background: var(--color-secondary-bg);
  transition:
    transform 0.14s ease,
    opacity 0.14s ease;

  &:active {
    transform: scale(0.96);
    opacity: 0.85;
  }

  .hub-icon-box {
    width: 40px;
    height: 40px;
    border-radius: 11px;
    display: flex;
    align-items: center;
    justify-content: center;
    color: #fff;
    flex-shrink: 0;
    font-weight: 800;

    svg,
    .svg-icon {
      width: 20px;
      height: 20px;
    }

    .day-num {
      font-size: 18px;
      line-height: 1;
    }
  }

  &.daily .hub-icon-box {
    background: linear-gradient(135deg, #3b63f6, #6366f1);
  }
  &.fm .hub-icon-box {
    background: linear-gradient(135deg, #0ea5e9, #2563eb);
  }
  &.liked .hub-icon-box {
    background: linear-gradient(135deg, #f43f5e, #fb7185);
  }
  &.local .hub-icon-box {
    background: linear-gradient(135deg, #10b981, #0d9488);
  }

  .hub-meta {
    min-width: 0;
    flex: 1;
  }

  .hub-title {
    font-size: 14.5px;
    font-weight: 700;
    line-height: 1.25;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .hub-sub {
    font-size: 11.5px;
    opacity: 0.56;
    margin-top: 2px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
}

.shelf {
  margin-bottom: 24px;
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
    letter-spacing: -0.02em;
  }

  .see-all {
    font-size: 13px;
    font-weight: 600;
    color: var(--color-text);
    opacity: 0.56;
    text-decoration: none;
  }
}

.h-carousel {
  display: flex;
  gap: 12px;
  overflow-x: auto;
  scroll-snap-type: x proximity;
  margin: 0 -14px;
  padding: 0 14px 4px;
  scrollbar-width: none;

  &::-webkit-scrollbar {
    display: none;
  }
}

.media-card {
  width: 142px;
  flex-shrink: 0;
  scroll-snap-align: start;
  transition: transform 0.14s ease;

  &:active {
    transform: scale(0.96);
  }

  .card-cover {
    position: relative;
    width: 142px;
    height: 142px;
    border-radius: 13px;
    overflow: hidden;
    background: var(--color-secondary-bg);
    box-shadow: 0 6px 18px rgba(0, 0, 0, 0.1);

    img {
      width: 100%;
      height: 100%;
      object-fit: cover;
      display: block;
    }

    .play-badge {
      position: absolute;
      top: 7px;
      right: 7px;
      padding: 2px 7px;
      border-radius: 999px;
      background: rgba(0, 0, 0, 0.46);
      backdrop-filter: blur(8px);
      color: #fff;
      font-size: 10px;
      font-weight: 700;
    }

    .card-play-fab {
      position: absolute;
      right: 8px;
      bottom: 8px;
      width: 30px;
      height: 30px;
      border: none;
      border-radius: 50%;
      background: rgba(255, 255, 255, 0.88);
      color: #14161e;
      display: flex;
      align-items: center;
      justify-content: center;
      padding: 0;
      box-shadow: 0 4px 12px rgba(0, 0, 0, 0.22);

      .svg-icon {
        width: 12px;
        height: 12px;
        margin-left: 1.5px;
      }
    }
  }

  .card-title {
    margin-top: 7px;
    font-size: 13.5px;
    font-weight: 700;
    line-height: 1.3;
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    overflow: hidden;
  }

  .card-sub {
    margin-top: 2px;
    font-size: 11.5px;
    opacity: 0.54;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
}

.artist-card {
  width: 88px;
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
    background: var(--color-secondary-bg);
    box-shadow: 0 5px 14px rgba(0, 0, 0, 0.12);

    img {
      width: 100%;
      height: 100%;
      object-fit: cover;
      display: block;
    }
  }

  .artist-name {
    margin-top: 7px;
    width: 100%;
    font-size: 12.5px;
    font-weight: 600;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
}
</style>
