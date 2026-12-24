<template>
  <div v-if="layout" class="home theme-home">
    <RegionLayout v-slot="{ region }" :node="layout">
      <div
        v-if="region.name === 'greeting' && presentation?.calendar"
        class="daily-heading"
      >
        <span>{{ dateLabel }}</span>
        <h1
          >{{ greeting
          }}<template v-if="userName">，{{ userName }}</template></h1
        >
      </div>
      <h1 v-else-if="region.name === 'greeting'"
        >{{ region.title || $t('nav.home')
        }}<span v-if="userName">，{{ userName }}</span></h1
      >
      <router-link
        v-else-if="region.name === 'featured' && featured"
        class="spotlight"
        :to="'/playlist/' + featured.id"
      >
        <img
          :src="
            $filters.resizeImage(featured.picUrl || featured.coverImgUrl, 512)
          "
          alt=""
        />
        <div>
          <strong>{{ region.title || $t('home.recommendPlaylist') }}</strong>
          <h2>{{ featured.name }}</h2>
          <span>打开歌单 <svg-icon icon-class="arrow-right" /></span>
        </div>
      </router-link>
      <DailyTracksCard
        v-else-if="region.name === 'daily'"
        :active="active"
        :banner="!!presentation?.banner"
        :date="today"
      />
      <FMCard v-else-if="region.name === 'fm'" />
      <ThemeShelf
        v-else-if="feeds[region.name]"
        :region="region"
        :feed="feeds[region.name]"
        :counts="!!presentation?.counts"
        @refresh="refreshCurated"
      />
    </RegionLayout>
  </div>
  <div v-else v-show="show" class="home">
    <InterfaceLayout
      name="page.home"
      :values="{
        date: dateLabel,
        recommendations: recommendationTitles,
        greeting,
        active,
        showEditorial: settings.showPlaylistsByAppleMusic !== false,
      }"
    >
      <template #editorial>
        <div
          v-if="settings.showPlaylistsByAppleMusic !== false"
          class="index-row first-row"
        >
          <div class="title"> by Apple Music </div>
          <CoverRow
            :type="'playlist'"
            :items="byAppleMusic"
            sub-text="appleMusic"
            :image-size="512"
          />
        </div>
      </template>
      <template #playlists>
        <div class="index-row">
          <div class="title">
            {{ $t('home.recommendPlaylist') }}
            <router-link to="/explore?category=推荐歌单">{{
              $t('home.seeMore')
            }}</router-link>
          </div>
          <CoverRow
            :type="'playlist'"
            :items="recommendPlaylist.items"
            sub-text="copywriter"
          />
        </div>
      </template>
      <template #forYou>
        <div class="index-row">
          <div class="title"> For You </div>
          <div class="for-you-row">
            <InterfaceLayout name="page.forYou">
              <template #daily>
                <DailyTracksCard ref="DailyTracksCard" :active="active" />
              </template>
              <template #fm>
                <FMCard />
              </template>
            </InterfaceLayout>
          </div>
        </div>
      </template>
      <template #artists>
        <div class="index-row">
          <div class="title">{{ $t('home.recommendArtist') }}</div>
          <CoverRow
            type="artist"
            :column-number="6"
            :items="recommendArtists.items"
          />
        </div>
      </template>
      <template #albums>
        <div class="index-row">
          <div class="title">
            {{ $t('home.newAlbum') }}
            <router-link to="/new-album">{{ $t('home.seeMore') }}</router-link>
          </div>
          <CoverRow
            type="album"
            :items="newReleasesAlbum.items"
            sub-text="artist"
          />
        </div>
      </template>
      <template #charts>
        <div class="index-row">
          <div class="title">
            {{ $t('home.charts') }}
            <router-link to="/explore?category=排行榜">{{
              $t('home.seeMore')
            }}</router-link>
          </div>
          <CoverRow
            type="playlist"
            :items="topList.items"
            sub-text="updateFrequency"
            :image-size="512"
          />
        </div>
      </template>
    </InterfaceLayout>
  </div>
</template>

<script>
import InterfaceLayout from '@/extensions/interface/InterfaceLayout.vue';
import { toplists, highQualityPlaylist } from '@/api/playlist';
import { toplistOfArtists } from '@/api/artist';
import { newAlbums } from '@/api/album';
import { byAppleMusic } from '@/utils/staticData';
import { getRecommendPlayList } from '@/utils/playList';
import NProgress from 'nprogress';
import { mapState } from 'vuex';
import CoverRow from '@/components/CoverRow.vue';
import FMCard from '@/components/FMCard.vue';
import DailyTracksCard from '@/components/DailyTracksCard.vue';
import RegionLayout from '@/extensions/RegionLayout.vue';
import ThemeShelf from '@/extensions/ThemeShelf.vue';
import { extensionManager } from '@/extensions/manager';

export default {
  name: 'Home',
  components: {
    InterfaceLayout,
    CoverRow,
    FMCard,
    DailyTracksCard,
    RegionLayout,
    ThemeShelf,
  },
  props: {
    presentation: { type: Object, default: null },
    active: { type: Boolean, default: true },
  },
  data() {
    return {
      show: false,
      today: new Date(),
      curated: [],
      refreshing: false,
      recommendPlaylist: { items: [] },
      newReleasesAlbum: { items: [] },
      topList: {
        items: [],
        ids: [19723756, 180106, 60198, 3812895, 60131],
      },
      recommendArtists: {
        items: [],
        indexs: [],
      },
      lastLoadedAt: 0,
    };
  },
  computed: {
    ...mapState(['settings']),
    layout() {
      return extensionManager.resolveSlot('desktop', 'client.home').view;
    },
    useCurated() {
      return this.layout && this.presentation?.curated;
    },
    recommendationTitles() {
      return (this.recommendPlaylist.items || [])
        .slice(0, 32)
        .map(item => item.name);
    },
    dateLabel() {
      return this.today.toLocaleDateString('zh-CN', {
        month: 'long',
        day: 'numeric',
        weekday: 'long',
      });
    },
    greeting() {
      const h = this.today.getHours();
      return h < 6
        ? '夜深了'
        : h < 11
          ? '早上好'
          : h < 14
            ? '中午好'
            : h < 18
              ? '下午好'
              : '晚上好';
    },
    userName() {
      return this.$store.state.data.user?.nickname;
    },
    featured() {
      return this.recommendPlaylist.items?.[0];
    },
    feeds() {
      return {
        playlists: {
          title: this.$t('home.recommendPlaylist'),
          type: 'playlist',
          items: this.recommendPlaylist.items,
        },
        albums: {
          title: this.$t('home.newAlbum'),
          type: 'album',
          items: this.newReleasesAlbum.items,
          subtitle: 'artist',
        },
        charts: {
          title: this.$t('home.charts'),
          type: 'playlist',
          items: this.topList.items,
          subtitle: 'updateFrequency',
        },
        artists: {
          title: this.$t('home.recommendArtist'),
          type: 'artist',
          items: this.recommendArtists.items,
        },
        editorial: this.useCurated
          ? {
              title: '精选好歌单',
              type: 'playlist',
              items: this.curated,
              refreshable: true,
            }
          : {
              title: 'Apple Music',
              type: 'playlist',
              items:
                this.settings.showPlaylistsByAppleMusic === false
                  ? []
                  : this.byAppleMusic,
              subtitle: 'appleMusic',
            },
      };
    },
    byAppleMusic() {
      return byAppleMusic;
    },
  },
  watch: {
    useCurated(enabled) {
      if (enabled && this.active && !this.curated.length) this.refreshCurated();
    },
    active(val) {
      if (val) this.onActivate();
    },
  },
  mounted() {
    if (this.active) this.onActivate();
  },
  activated() {
    this.onActivate();
  },
  beforeUnmount() {
    if (this._progressTimer) {
      clearTimeout(this._progressTimer);
      this._progressTimer = null;
    }
  },
  methods: {
    async refreshCurated() {
      if (!this.useCurated || this.refreshing) return;
      this.refreshing = true;
      try {
        const before = this.curated.at(-1)?.updateTime;
        const result = await highQualityPlaylist({
          limit: 12,
          ...(before ? { before } : {}),
        });
        if (result?.playlists?.length) this.curated = result.playlists;
        else if (this.curated.length)
          this.curated = [
            ...this.curated.slice(4),
            ...this.curated.slice(0, 4),
          ];
      } catch {
        if (this.curated.length)
          this.$store.dispatch('showToast', '暂时无法刷新歌单');
      } finally {
        this.refreshing = false;
      }
    },
    onActivate() {
      this.today = new Date();
      if (this.useCurated && !this.curated.length) this.refreshCurated();
      this.$nextTick(() => {
        this.$root?.$refs?.scrollbar?.restorePosition();
      });
      // 3 分钟内切回首页直接复用缓存视图，消除切页闪烁与重复请求
      if (
        this.show &&
        this.recommendPlaylist.items.length > 0 &&
        Date.now() - this.lastLoadedAt < 180000
      ) {
        return;
      }
      this.lastLoadedAt = Date.now();
      this.loadData();
    },
    loadData() {
      if (this._progressTimer) clearTimeout(this._progressTimer);
      this._progressTimer = setTimeout(() => {
        this._progressTimer = null;
        if (!this.show) NProgress.start();
      }, 1000);
      getRecommendPlayList(10, false)
        .then(items => {
          this.recommendPlaylist.items = items;
        })
        .catch(() => {})
        .finally(() => {
          if (this._progressTimer) {
            clearTimeout(this._progressTimer);
            this._progressTimer = null;
          }
          NProgress.done();
          this.show = true;
        });
      newAlbums({
        area: this.settings.musicLanguage ?? 'ALL',
        limit: 10,
      }).then(data => {
        this.newReleasesAlbum.items = data.albums;
      });

      const toplistOfArtistsAreaTable = {
        all: null,
        zh: 1,
        ea: 2,
        jp: 4,
        kr: 3,
      };
      toplistOfArtists(
        toplistOfArtistsAreaTable[this.settings.musicLanguage ?? 'all']
      ).then(data => {
        let indexs = [];
        while (indexs.length < 6) {
          let tmp = ~~(Math.random() * 100);
          if (!indexs.includes(tmp)) indexs.push(tmp);
        }
        this.recommendArtists.indexs = indexs;
        this.recommendArtists.items = data.list.artists.filter((l, index) =>
          indexs.includes(index)
        );
      });
      toplists().then(data => {
        this.topList.items = data.list.filter(l =>
          this.topList.ids.includes(l.id)
        );
      });
      if (!this.$store.state.dailyTracks?.length) {
        this.$refs.DailyTracksCard?.loadDailyTracks();
      }
    },
  },
};
</script>

<style lang="scss" scoped>
.theme-home {
  padding: 24px 0 36px;
  color: var(--color-text);
  .daily-recommend-card {
    flex: 1;
    min-height: 198px;
    border-radius: var(--ypm-plugin-radius, 18px);
    :deep(.container) {
      height: 100%;
      width: 100%;
      background: linear-gradient(100deg, #15111d80, #15111d0d);
    }
    :deep(img) {
      min-height: 100%;
      object-fit: cover;
    }
  }
  h1 {
    font-size: 28px;
    margin: 0;
    overflow-wrap: anywhere;
  }
  .spotlight {
    display: flex;
    flex: 1;
    align-items: center;
    gap: 22px;
    padding: 20px;
    border-radius: var(--ypm-plugin-radius, 18px);
    background: linear-gradient(
      110deg,
      var(--color-primary-bg),
      var(--ypm-plugin-surface, var(--color-secondary-bg))
    );
    img {
      width: min(38%, 158px);
      aspect-ratio: 1;
      border-radius: 14px;
      box-shadow: 0 10px 22px #0002;
    }
    div {
      min-width: 0;
    }
    strong {
      font-size: 13px;
      color: var(--color-primary);
      overflow-wrap: anywhere;
    }
    h2 {
      font-size: clamp(18px, 2vw, 30px);
      margin: 12px 0 20px;
      overflow-wrap: anywhere;
    }
    span {
      font-size: 13px;
      display: inline-flex;
      align-items: center;
      gap: 6px;
    }
    .svg-icon {
      width: 14px;
      height: 14px;
    }
  }
}
.index-row {
  margin-top: 54px;
}
.index-row.first-row {
  margin-top: 32px;
}
.playlists {
  display: flex;
  flex-wrap: wrap;
  margin: {
    right: -12px;
    left: -12px;
  }
  .index-playlist {
    margin: 12px 12px 24px 12px;
  }
}

.title {
  display: flex;
  justify-content: space-between;
  align-items: flex-end;
  margin-bottom: 20px;
  font-size: 28px;
  font-weight: 700;
  color: var(--color-text);
  a {
    font-size: 13px;
    font-weight: 600;
    opacity: 0.68;
  }
}

footer {
  display: flex;
  justify-content: center;
  margin-top: 48px;
}

.for-you-row {
  display: grid;
  grid-template-columns: repeat(2, 1fr);
  gap: 24px;
  margin-bottom: 78px;
}
</style>
