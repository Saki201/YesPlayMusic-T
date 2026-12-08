<template>
  <div class="mobile-explore">
    <!-- 克制下划线分类标签栏 -->
    <div class="cat-bar">
      <div class="cat-strip">
        <button
          v-for="cat in settings.enabledPlaylistCategories"
          :key="cat"
          class="cat-tab"
          :class="{ active: cat === activeCategory }"
          @click="selectCategory(cat)"
        >
          {{ cat }}
        </button>
      </div>
      <button
        class="cat-manage-btn"
        aria-label="管理分类"
        @click="openCatSheet"
      >
        分类
      </button>
    </div>

    <!-- 纯净无遮挡三列画廊网格 -->
    <div class="explore-grid">
      <div
        v-for="item in playlists"
        :key="item.id"
        class="grid-card"
        @click="openPlaylist(item.id)"
      >
        <div class="cover-box">
          <img decoding="async" :src="coverOf(item)" loading="lazy" alt="" />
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
        class="load-more-btn"
        :disabled="loadingMore"
        @click="getPlaylist"
      >
        {{ loadingMore ? '加载中…' : '加载更多歌单' }}
      </button>
    </div>

    <!-- 分类管理底部抽屉 -->
    <teleport to="body">
      <transition name="cat-sheet-up">
        <div
          v-if="showCatSheet"
          class="cat-sheet-mask"
          @click.self="closeCatSheet"
        >
          <div class="cat-sheet">
            <div class="sheet-bar"></div>
            <div class="sheet-top">
              <span>管理发现分类</span>
              <button @click="closeCatSheet">完成</button>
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
    </teleport>
  </div>
</template>

<script>
import { mapState, mapMutations } from 'vuex';
import { topPlaylist, highQualityPlaylist, toplists } from '@/api/playlist';
import { playlistCategories } from '@/utils/staticData';
import { getRecommendPlayList } from '@/utils/playList';
import { mobileState, triggerHaptic } from '@/utils/mobile';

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
  beforeUnmount() {
    if (mobileState.closeTopOverlay === this.closeCatSheet) {
      mobileState.closeTopOverlay = null;
    }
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
    openCatSheet() {
      triggerHaptic('light');
      this.showCatSheet = true;
      mobileState.closeTopOverlay = this.closeCatSheet;
    },
    closeCatSheet() {
      const wasOpen = this.showCatSheet;
      this.showCatSheet = false;
      if (mobileState.closeTopOverlay === this.closeCatSheet) {
        mobileState.closeTopOverlay = null;
      }
      return wasOpen;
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
      if (item.playCount) return `${this.formatCount(item.playCount)} 播放`;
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
  padding-top: 2px;
  color: var(--color-text);
  user-select: none;
  -webkit-tap-highlight-color: transparent;
}

.cat-bar {
  display: flex;
  align-items: center;
  margin: 0 -16px 18px;
  padding: 0 16px;
  border-bottom: 0.5px solid var(--m-hairline);
}

.cat-strip {
  flex: 1;
  min-width: 0;
  display: flex;
  gap: 20px;
  overflow-x: auto;
  scrollbar-width: none;

  &::-webkit-scrollbar {
    display: none;
  }

  .cat-tab {
    position: relative;
    flex-shrink: 0;
    border: none;
    background: transparent;
    padding: 8px 0 10px;
    font-size: 14.5px;
    font-weight: 600;
    color: var(--color-text);
    opacity: 0.46;
    transition:
      opacity 0.16s ease,
      color 0.16s ease;

    &.active {
      opacity: 1;
      font-weight: 700;
      color: var(--m-accent);

      &::after {
        content: '';
        position: absolute;
        left: 0;
        right: 0;
        bottom: 0;
        height: 2px;
        border-radius: 999px;
        background: var(--m-accent);
      }
    }
  }
}

.cat-manage-btn {
  flex-shrink: 0;
  margin-left: 12px;
  margin-bottom: 3px;
  border: 0.5px solid var(--m-hairline);
  border-radius: 999px;
  padding: 4px 11px;
  font-size: 12px;
  font-weight: 600;
  background: var(--m-surface);
  color: var(--color-text);
  opacity: 0.78;

  &:active {
    transform: scale(0.94);
  }
}

.explore-grid {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 18px 11px;
}

.grid-card {
  transition: transform 0.14s ease;

  &:active {
    transform: scale(0.96);
  }

  .cover-box {
    width: 100%;
    aspect-ratio: 1;
    border-radius: 10px;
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

  .name {
    margin-top: 7px;
    font-size: 12.5px;
    font-weight: 600;
    line-height: 1.32;
    letter-spacing: -0.01em;
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    overflow: hidden;
  }

  .sub {
    margin-top: 2px;
    font-size: 11px;
    opacity: 0.48;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
}

.load-more-wrap {
  margin-top: 22px;
  display: flex;
  justify-content: center;

  .load-more-btn {
    width: 100%;
    border: 0.5px solid var(--m-hairline);
    border-radius: 12px;
    padding: 11px;
    background: var(--m-surface);
    color: var(--color-text);
    font-size: 13.5px;
    font-weight: 600;
  }
}

.cat-sheet-mask {
  position: fixed;
  inset: 0;
  z-index: 280;
  background: rgba(8, 10, 16, 0.45);
  display: flex;
  align-items: flex-end;
}

.cat-sheet {
  width: 100%;
  max-height: 74vh;
  background: var(--m-surface);
  border-radius: 22px 22px 0 0;
  border-top: 0.5px solid var(--m-hairline);
  display: flex;
  flex-direction: column;
  padding-bottom: var(--safe-bottom, 0px);

  .sheet-bar {
    width: 36px;
    height: 4px;
    border-radius: 999px;
    background: rgba(128, 128, 128, 0.3);
    margin: 10px auto 4px;
  }

  .sheet-top {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 8px 20px 12px;
    font-size: 16px;
    font-weight: 800;
    border-bottom: 0.5px solid var(--m-hairline);

    button {
      border: none;
      background: transparent;
      color: var(--m-accent);
      font-size: 15px;
      font-weight: 700;
    }
  }

  .sheet-body {
    flex: 1;
    overflow-y: auto;
    padding: 16px 20px 24px;
  }

  .cat-group {
    margin-bottom: 20px;
    .group-name {
      font-size: 12px;
      font-weight: 700;
      letter-spacing: 0.04em;
      opacity: 0.48;
      margin-bottom: 10px;
    }
    .group-chips {
      display: flex;
      flex-wrap: wrap;
      gap: 8px;
    }
    .choice-chip {
      border: 0.5px solid var(--m-hairline);
      border-radius: 999px;
      padding: 6px 14px;
      font-size: 13px;
      font-weight: 600;
      background: var(--m-canvas);
      color: var(--color-text);
      &.selected {
        border-color: transparent;
        background: var(--m-accent-soft);
        color: var(--m-accent);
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
