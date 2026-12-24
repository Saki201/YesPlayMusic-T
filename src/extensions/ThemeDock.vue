<template>
  <aside
    class="theme-dock"
    aria-label="主导航"
    :class="{ 'uses-lens': motion?.selectionLens }"
  >
    <div
      v-if="motion?.selectionLens"
      ref="lens"
      class="selection-lens"
      aria-hidden="true"
    ></div>
    <RegionLayout v-slot="{ region }" :node="layout">
      <section
        v-if="region.name === 'playlists' && playlists.length"
        class="collections"
      >
        <h3>我的歌单</h3>
        <router-link
          v-for="list in playlists"
          :key="list.id"
          :to="'/playlist/' + list.id"
          :title="list.name"
        >
          <img
            :src="$filters.resizeImage(list.coverImgUrl, 80)"
            loading="lazy"
            alt=""
          />
          <span>{{ list.name }}</span>
        </router-link>
      </section>
      <router-link
        v-else-if="links[region.name]"
        :to="links[region.name].path"
        :title="links[region.name].text"
      >
        <svg-icon :icon-class="links[region.name].icon" />
        <span>{{ links[region.name].text }}</span>
      </router-link>
    </RegionLayout>
  </aside>
</template>

<script>
import RegionLayout from './RegionLayout.vue';
import { createSelectionLens } from './themeSpring';
export default {
  name: 'ThemeDock',
  components: { RegionLayout },
  props: {
    layout: { type: Object, required: true },
    motion: { type: Object, default: null },
  },
  computed: {
    playlists() {
      return this.$store.state.liked.playlists.slice(0, 60);
    },
    links() {
      return {
        home: { path: '/', text: this.$t('nav.home'), icon: 'fm' },
        explore: {
          path: '/explore',
          text: this.$t('nav.explore'),
          icon: 'search',
        },
        library: {
          path: '/library',
          text: this.$t('nav.library'),
          icon: 'list',
        },
        settings: {
          path: '/settings',
          text: this.$t('library.userProfileMenu.settings'),
          icon: 'settings',
        },
        albums: {
          path: '/new-album',
          text: this.$t('home.newAlbum'),
          icon: 'plus',
        },
        daily: { path: '/daily/songs', text: '每日推荐', icon: 'play' },
        liked: {
          path: '/library/liked-songs',
          text: this.$t('library.likedSongs'),
          icon: 'heart',
        },
      };
    },
  },
  mounted() {
    this.$watch(
      () => this.motion?.selectionLens,
      enabled => {
        this.selection?.dispose();
        this.selection = enabled
          ? createSelectionLens(
              this.$el,
              this.$refs.lens,
              () => this.motion?.spring
            )
          : null;
      },
      { immediate: true, flush: 'post' }
    );
    this.$watch(
      () => this.$route?.fullPath,
      () => this.selection?.sync(),
      { flush: 'post' }
    );
  },
  updated() {
    this.selection?.sync();
  },
  beforeUnmount() {
    this.selection?.dispose();
  },
};
</script>

<style scoped lang="scss">
.theme-dock {
  --region-min: 78px;
  position: fixed;
  top: 78px;
  bottom: 18px;
  width: calc(var(--dock-space) - 24px);
  padding: 12px;
  box-sizing: border-box;
  z-index: 10;
  overflow: hidden auto;
  scrollbar-width: none;
  overscroll-behavior: contain;
  &::-webkit-scrollbar {
    display: none;
  }
  border-radius: var(--ypm-plugin-radius, 18px);
  border: 1px solid var(--ypm-plugin-border, var(--color-popup-border));
  background: var(--ypm-plugin-surface, var(--color-navbar-bg));
  backdrop-filter: blur(var(--ypm-plugin-blur, 18px));
  .selection-lens {
    position: absolute;
    top: 0;
    left: 0;
    visibility: hidden;
    z-index: -1;
    pointer-events: none;
    background:
      linear-gradient(132deg, #fff3, transparent 65%), var(--color-primary-bg);
    box-shadow:
      inset 0 1px 0 #ffffff48,
      0 3px 9px #00000009;
    outline: 1px solid var(--ypm-plugin-border, var(--color-popup-border));
    outline-offset: -1px;
  }
  &.uses-lens:has(.selection-lens[data-active]) a.router-link-exact-active {
    background: transparent !important;
    outline: none !important;
    box-shadow: none !important;
  }
  &.uses-lens:has(.selection-lens[data-active])
    a.router-link-exact-active:focus-visible {
    outline: 2px solid var(--color-primary) !important;
  }
  a {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 12px;
    border-radius: 12px;
    font-size: 14px;
    font-weight: 600;
    color: var(--color-text);
    &:hover {
      background: var(--color-secondary-bg);
    }
    &.router-link-exact-active {
      color: var(--color-primary);
      background: var(--color-primary-bg);
    }
  }
  span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .svg-icon {
    width: 16px;
    height: 16px;
    flex-shrink: 0;
  }
  h3 {
    margin: 12px 10px;
    font-size: 12px;
    color: var(--color-secondary);
  }
  .collections a {
    padding: 6px;
    font-size: 13px;
  }
  img {
    width: 34px;
    height: 34px;
    border-radius: 8px;
  }
}
</style>
