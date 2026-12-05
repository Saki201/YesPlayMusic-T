<template>
  <div class="mobile-explore">
    <!-- 横向胶囊分类栏 -->
    <div class="cat-strip">
      <button
        v-for="cat in settings.enabledPlaylistCategories"
        :key="cat"
        class="cat-pill"
        :class="{ active: cat === activeCategory }"
        @click="selectCategory(cat)"
      >
        {{ cat }}
      </button>
      <button
        class="cat-pill manage"
        aria-label="管理分类"
        @click="showCatSheet = true"
      >
        + 分类
      </button>
    </div>

    <!-- 紧凑三列歌单画廊 -->
    <div class="explore-grid">
      <div
        v-for="item in playlists"
        :key="item.id"
        class="grid-card"
        @click="openPlaylist(item.id)"
      >
        <div class="cover-box">
          <img :src="coverOf(item)" loading="lazy" alt="" />
          <span
            v-if="item.playCount && activeCategory !== '排行榜'"
            class="count-badge"
          >
            ▶ {{ formatCount(item.playCount) }}
          </span>
        </div>
        <div class="name">{{ item.name }}</div>
        <div v-if="subTextOf(item)" class="sub">{{ subTextOf(item) }}</div>
      </div>
    </div>

    <div
      v-if="hasMore && !['推荐歌单', '排行榜'].includes(activeCategory)"
      class="load-more-wrap"
    >
      <button
        class="load-more-pill"
        :disabled="loadingMore"
        @click="getPlaylist"
      >
        {{ loadingMore ? '加载中…' : '加载更多歌单' }}
      </button>
    </div>

    <!-- 分类管理底部抽屉 -->
    <transition name="cat-sheet-up">
      <div
        v-if="showCatSheet"
        class="cat-sheet-mask"
        @click.self="showCatSheet = false"
      >
        <div class="cat-sheet">
          <div class="sheet-bar"></div>
          <div class="sheet-top">
            <span>管理发现分类</span>
            <button @click="showCatSheet = false">完成</button>
          </div>
          <div class="sheet-body">
            <div v-for="bigCat in allBigCats" :key="bigCat" class="cat-group">
              <div class="group-name">{{ bigCat }}</div>
              <div class="group-chips">
                <button
                  v-for="c in getCatsByBigCat(bigCat)"
                  :key="c.name"
                  class="choice-chip"
                  :class="{
                    selected: settings.enabledPlaylistCategories.includes(
                      c.name
                    ),
                  }"
                  @click="toggleCat(c.name)"
                >
                  {{ c.name }}
                </button>
              </div>
            </div>
          </div>
        </div>
      </div>
    </transition>
  </div>
</template>

<script>
import { mapState, mapMutations } from 'vuex';
import { topPlaylist, highQualityPlaylist, toplists } from '@/api/playlist';
import { playlistCategories } from '@/utils/staticData';
import { getRecommendPlayList } from '@/utils/playList';
import { triggerHaptic } from '@/utils/mobile';

export default {
  name: 'MobileExplore',
  props: {
    active: { type: Boolean, default: true },
  },
  data() {
    return {
      playlists: [],
      activeCategory: '全部',
      loadingMore: false,
      hasMore: true,
      lastLoadedCategory: null,
      showCatSheet: false,
      allBigCats: ['语种', '风格', '场景', '情感', '主题'],
    };
  },
  computed: {
    ...mapState(['settings']),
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
  methods: {
    ...mapMutations(['togglePlaylistCategory']),
    onActivate() {
      const target = this.$route.query.category || '全部';
      if (this.playlists.length > 0 && this.lastLoadedCategory === target) {
        return;
      }
      this.activeCategory = target;
      this.lastLoadedCategory = target;
      this.playlists = [];
      this.hasMore = true;
      this.getPlaylist();
    },
    selectCategory(cat) {
      triggerHaptic('light');
      if (cat === this.activeCategory) return;
      this.$router.push({ name: 'explore', query: { category: cat } });
    },
    getPlaylist() {
      if (this.loadingMore) return;
      this.loadingMore = true;
      if (this.activeCategory === '推荐歌单') {
        getRecommendPlayList(60, true)
          .then(list => {
            this.playlists = list || [];
            this.hasMore = false;
          })
          .finally(() => {
            this.loadingMore = false;
          });
        return;
      }
      if (this.activeCategory === '排行榜') {
        toplists()
          .then(data => {
            this.playlists = data?.list || [];
            this.hasMore = false;
          })
          .finally(() => {
            this.loadingMore = false;
          });
        return;
      }
      if (this.activeCategory === '精品歌单') {
        const last = this.playlists[this.playlists.length - 1];
        highQualityPlaylist({ limit: 30, before: last?.updateTime || 0 })
          .then(data => {
            this.playlists.push(...(data?.playlists || []));
            this.hasMore = Boolean(data?.more);
          })
          .finally(() => {
            this.loadingMore = false;
          });
        return;
      }
      topPlaylist({
        cat: this.activeCategory,
        offset: this.playlists.length,
        limit: 30,
      })
        .then(data => {
          this.playlists.push(...(data?.playlists || []));
          this.hasMore = Boolean(data?.more);
        })
        .finally(() => {
          this.loadingMore = false;
        });
    },
    getCatsByBigCat(bigCat) {
      return playlistCategories.filter(c => c.bigCat === bigCat);
    },
    toggleCat(name) {
      triggerHaptic('light');
      this.togglePlaylistCategory(name);
    },
    coverOf(item) {
      const raw = item?.coverImgUrl || item?.picUrl || '';
      if (!raw) return '';
      if (raw.startsWith('/')) return raw;
      return `${raw.replace(/^http:/, 'https:')}?param=280y280`;
    },
    formatCount(n) {
      const num = Number(n) || 0;
      if (num >= 100000000) return `${(num / 100000000).toFixed(1)}亿`;
      if (num >= 10000) return `${Math.round(num / 10000)}万`;
      return String(num);
    },
    subTextOf(item) {
      if (this.activeCategory === '排行榜') return item.updateFrequency || '';
      return '';
    },
    openPlaylist(id) {
      triggerHaptic('light');
      this.$router.push(`/playlist/${id}`);
    },
  },
};
</script>

<style lang="scss" scoped>
.mobile-explore {
  padding-top: 6px;
  color: var(--color-text);
  user-select: none;
  -webkit-tap-highlight-color: transparent;
}

.cat-strip {
  display: flex;
  gap: 8px;
  overflow-x: auto;
  margin: 0 -14px 16px;
  padding: 2px 14px 4px;
  scrollbar-width: none;

  &::-webkit-scrollbar {
    display: none;
  }

  .cat-pill {
    flex-shrink: 0;
    border: none;
    border-radius: 999px;
    padding: 7px 14px;
    font-size: 13.5px;
    font-weight: 600;
    background: var(--color-secondary-bg);
    color: var(--color-text);
    opacity: 0.76;
    transition:
      background 0.15s ease,
      color 0.15s ease,
      transform 0.12s ease;

    &.active {
      opacity: 1;
      background: var(--color-primary);
      color: #fff;
    }

    &.manage {
      opacity: 0.9;
      color: var(--color-primary);
      background: var(--color-primary-bg-for-transparent);
    }

    &:active {
      transform: scale(0.95);
    }
  }
}

.explore-grid {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 16px 10px;
}

.grid-card {
  transition: transform 0.14s ease;

  &:active {
    transform: scale(0.96);
  }

  .cover-box {
    position: relative;
    width: 100%;
    aspect-ratio: 1;
    border-radius: 11px;
    overflow: hidden;
    background: var(--color-secondary-bg);

    img {
      width: 100%;
      height: 100%;
      object-fit: cover;
      display: block;
    }

    .count-badge {
      position: absolute;
      top: 5px;
      right: 5px;
      padding: 1.5px 5.5px;
      border-radius: 999px;
      background: rgba(0, 0, 0, 0.48);
      backdrop-filter: blur(6px);
      color: #fff;
      font-size: 9.5px;
      font-weight: 700;
    }
  }

  .name {
    margin-top: 6px;
    font-size: 12.5px;
    font-weight: 600;
    line-height: 1.32;
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    overflow: hidden;
  }

  .sub {
    margin-top: 2px;
    font-size: 11px;
    opacity: 0.52;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
}

.load-more-wrap {
  margin-top: 20px;
  display: flex;
  justify-content: center;

  .load-more-pill {
    width: 100%;
    border: none;
    border-radius: 12px;
    padding: 11px;
    background: var(--color-secondary-bg);
    color: var(--color-text);
    font-size: 14px;
    font-weight: 600;
  }
}

.cat-sheet-mask {
  position: fixed;
  inset: 0;
  z-index: 280;
  background: rgba(0, 0, 0, 0.42);
  display: flex;
  align-items: flex-end;
}

.cat-sheet {
  width: 100%;
  max-height: 72vh;
  background: var(--color-body-bg);
  border-radius: 20px 20px 0 0;
  display: flex;
  flex-direction: column;
  padding-bottom: var(--safe-bottom, 0px);

  .sheet-bar {
    width: 36px;
    height: 4px;
    border-radius: 999px;
    background: rgba(128, 128, 128, 0.35);
    margin: 10px auto 4px;
  }

  .sheet-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 8px 18px 12px;
    font-size: 16px;
    font-weight: 800;
    border-bottom: 0.5px solid rgba(128, 128, 128, 0.14);

    button {
      border: none;
      background: transparent;
      color: var(--color-primary);
      font-size: 15px;
      font-weight: 700;
    }
  }

  .sheet-body {
    flex: 1;
    overflow-y: auto;
    padding: 14px 18px 20px;
  }

  .cat-group {
    margin-bottom: 18px;
    .group-name {
      font-size: 13px;
      font-weight: 700;
      opacity: 0.55;
      margin-bottom: 10px;
    }
    .group-chips {
      display: flex;
      flex-wrap: wrap;
      gap: 8px;
    }
    .choice-chip {
      border: none;
      border-radius: 999px;
      padding: 7px 14px;
      font-size: 13px;
      font-weight: 600;
      background: var(--color-secondary-bg);
      color: var(--color-text);
      &.selected {
        background: var(--color-primary-bg-for-transparent);
        color: var(--color-primary);
      }
    }
  }
}

.cat-sheet-up-enter-active,
.cat-sheet-up-leave-active {
  transition: opacity 0.18s ease;
  .cat-sheet {
    transition: transform 0.24s cubic-bezier(0.22, 1, 0.36, 1);
  }
}
.cat-sheet-up-enter-from,
.cat-sheet-up-leave-to {
  opacity: 0;
  .cat-sheet {
    transform: translateY(100%);
  }
}
</style>
