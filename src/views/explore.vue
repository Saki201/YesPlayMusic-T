<template>
  <div class="explore-page">
    <InterfaceLayout
      name="page.explore"
      :values="{
        category: activeCategory,
        expanded: showCatOptions,
        loading: loadingMore,
        hasMore,
      }"
      :actions="{ toggleFilters: () => (showCatOptions = !showCatOptions) }"
    >
      <template #heading>
        <h1>{{ $t('explore.explore') }}</h1>
      </template>
      <template #categories>
        <div class="buttons">
          <InterfaceLayout name="page.exploreCategories">
            <template #links>
              <div
                v-for="category in settings.enabledPlaylistCategories"
                :key="category"
                class="button"
                :class="{
                  active: category === activeCategory && !showCatOptions,
                }"
                @click="goToCategory(category)"
              >
                {{ category }}
              </div>
            </template>
            <template #more>
              <div
                class="button more"
                :class="{ active: showCatOptions }"
                @click="showCatOptions = !showCatOptions"
              >
                <svg-icon icon-class="more"></svg-icon>
              </div>
            </template>
          </InterfaceLayout>
        </div>
      </template>
      <template #filters>
        <div v-show="showCatOptions" class="panel">
          <div v-for="bigCat in allBigCats" :key="bigCat" class="big-cat">
            <div class="name">{{ bigCat }}</div>
            <div class="cats">
              <div
                v-for="cat in getCatsByBigCat(bigCat)"
                :key="cat.name"
                class="cat"
                :class="{
                  active: settings.enabledPlaylistCategories.includes(cat.name),
                }"
                @click="toggleCat(cat.name)"
                ><span>{{ cat.name }}</span></div
              >
            </div>
          </div>
        </div>
      </template>
      <template #playlists>
        <div class="playlists">
          <CoverRow
            type="playlist"
            :items="playlists"
            :sub-text="subText"
            :show-play-button="true"
            :show-play-count="activeCategory !== '排行榜' ? true : false"
            :image-size="activeCategory !== '排行榜' ? 512 : 1024"
          />
        </div>
      </template>
      <template #loadMore>
        <div
          v-show="['推荐歌单', '排行榜'].includes(activeCategory) === false"
          class="load-more"
        >
          <ButtonTwoTone
            v-show="showLoadMoreButton && hasMore"
            color="grey"
            :loading="loadingMore"
            @click="getPlaylist"
            >{{ $t('explore.loadMore') }}</ButtonTwoTone
          >
        </div>
      </template>
    </InterfaceLayout>
  </div>
</template>

<script>
import InterfaceLayout from '@/extensions/interface/InterfaceLayout.vue';
import { mapState, mapMutations } from 'vuex';
import NProgress from 'nprogress';
import { topPlaylist, highQualityPlaylist, toplists } from '@/api/playlist';
import { playlistCategories } from '@/utils/staticData';
import { getRecommendPlayList } from '@/utils/playList';

import ButtonTwoTone from '@/components/ButtonTwoTone.vue';
import CoverRow from '@/components/CoverRow.vue';
import SvgIcon from '@/components/SvgIcon.vue';

export default {
  name: 'Explore',
  components: { InterfaceLayout, CoverRow, ButtonTwoTone, SvgIcon },
  props: {
    active: { type: Boolean, default: true },
  },
  data() {
    return {
      show: false,
      playlists: [],
      activeCategory: '全部',
      loadingMore: false,
      showLoadMoreButton: false,
      hasMore: true,
      allBigCats: ['语种', '风格', '场景', '情感', '主题'],
      showCatOptions: false,
      lastLoadedCategory: null,
    };
  },
  computed: {
    ...mapState(['settings']),
    subText() {
      if (this.activeCategory === '排行榜') return 'updateFrequency';
      if (this.activeCategory === '推荐歌单') return 'copywriter';
      return 'none';
    },
  },
  watch: {
    active(val) {
      if (val) this.onActivate();
    },
    '$route.query.category'() {
      if (this.active) this.onActivate();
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
    ...mapMutations(['togglePlaylistCategory']),
    onActivate() {
      this.$nextTick(() => {
        this.$root?.$refs?.scrollbar?.restorePosition();
      });
      const targetCategory = this.$route.query.category || '全部';
      if (
        this.playlists.length > 0 &&
        this.lastLoadedCategory === targetCategory
      ) {
        this.show = true;
        NProgress.done();
        return;
      }
      this.showLoadMoreButton = false;
      this.hasMore = true;
      this.playlists = [];
      this.loadData();
    },
    loadData() {
      if (this._progressTimer) clearTimeout(this._progressTimer);
      this._progressTimer = setTimeout(() => {
        this._progressTimer = null;
        if (!this.show) NProgress.start();
      }, 1000);
      const queryCategory = this.$route.query.category;
      if (queryCategory === undefined) {
        this.playlists = [];
        this.activeCategory = '全部';
      } else {
        this.activeCategory = queryCategory;
      }
      this.lastLoadedCategory = this.activeCategory;
      this.getPlaylist();
    },
    goToCategory(Category) {
      this.showCatOptions = false;
      this.$router.push({ name: 'explore', query: { category: Category } });
    },
    updatePlaylist(playlists) {
      this.playlists.push(...playlists);
      this.loadingMore = false;
      this.showLoadMoreButton = true;
      if (this._progressTimer) {
        clearTimeout(this._progressTimer);
        this._progressTimer = null;
      }
      NProgress.done();
      this.show = true;
    },
    getPlaylist() {
      this.loadingMore = true;
      if (this.activeCategory === '推荐歌单') {
        return this.getRecommendPlayList();
      }
      if (this.activeCategory === '精品歌单') {
        return this.getHighQualityPlaylist();
      }
      if (this.activeCategory === '排行榜') {
        return this.getTopLists();
      }
      return this.getTopPlayList();
    },
    getRecommendPlayList() {
      getRecommendPlayList(100, true).then(list => {
        this.playlists = [];
        this.updatePlaylist(list);
      });
    },
    getHighQualityPlaylist() {
      let playlists = this.playlists;
      let before =
        playlists.length !== 0 ? playlists[playlists.length - 1].updateTime : 0;
      highQualityPlaylist({ limit: 50, before }).then(data => {
        this.updatePlaylist(data.playlists);
        this.hasMore = data.more;
      });
    },
    getTopLists() {
      toplists().then(data => {
        this.playlists = [];
        this.updatePlaylist(data.list);
      });
    },
    getTopPlayList() {
      topPlaylist({
        cat: this.activeCategory,
        offset: this.playlists.length,
      }).then(data => {
        this.updatePlaylist(data.playlists);
        this.hasMore = data.more;
      });
    },
    getCatsByBigCat(name) {
      return playlistCategories.filter(c => c.bigCat === name);
    },
    toggleCat(name) {
      this.togglePlaylistCategory(name);
    },
  },
};
</script>

<style lang="scss" scoped>
h1 {
  color: var(--color-text);
  font-size: 56px;
}
.buttons {
  display: flex;
  flex-wrap: wrap;
}
.button {
  user-select: none;
  cursor: pointer;
  padding: 8px 16px;
  margin: 10px 16px 6px 0;
  display: flex;
  justify-content: center;
  align-items: center;
  font-weight: 600;
  font-size: 18px;
  border-radius: 10px;
  background-color: var(--color-secondary-bg);
  color: var(--color-secondary);
  transition:
    background-color 0.18s ease,
    color 0.18s ease;

  &:hover {
    background-color: var(--color-primary-bg);
    color: var(--color-primary);
  }
}
.button.active {
  background-color: var(--color-primary-bg);
  color: var(--color-primary);
}
.panel {
  margin-top: 10px;
  background: var(--color-secondary-bg);
  border-radius: 10px;
  padding: 8px;
  color: var(--color-text);

  .big-cat {
    display: flex;
    margin-bottom: 32px;
  }

  .name {
    font-size: 24px;
    font-weight: 700;
    opacity: 0.68;
    margin-left: 24px;
    min-width: 54px;
    height: 26px;
    margin-top: 8px;
  }
  .cats {
    margin-left: 24px;
    display: flex;
    flex-wrap: wrap;
  }
  .cat {
    user-select: none;
    margin: 4px 0px 0 0;
    display: flex;
    // justify-content: center;
    align-items: center;
    font-weight: 500;
    font-size: 16px;
    transition:
      color 0.18s ease,
      opacity 0.18s ease;
    min-width: 98px;

    span {
      display: flex;
      justify-content: center;
      align-items: center;
      cursor: pointer;
      padding: 6px 12px;
      height: 26px;
      border-radius: 10px;
      opacity: 0.88;
      &:hover {
        opacity: 1;
        background-color: var(--color-primary-bg);
        color: var(--color-primary);
      }
    }
  }
  .cat.active {
    color: var(--color-primary);
  }
}

.playlists {
  margin-top: 24px;
}

.load-more {
  display: flex;
  justify-content: center;
  margin-top: 32px;
}

.button.more {
  .svg-icon {
    height: 24px;
    width: 24px;
  }
}
</style>
