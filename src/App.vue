<template>
  <div
    id="app"
    :class="{
      'user-select-none': userSelectNone,
      'has-player': enablePlayer && showPlayer,
    }"
  >
    <div
      v-if="hasCustomBackground || hasWindowBackdrop"
      class="app-bg-layer"
      aria-hidden="true"
    >
      <div
        v-if="hasCustomBackground"
        class="app-bg-image"
        :class="{ 'is-preblurred': customBgPreblurred }"
        :style="customBgImageStyle"
      ></div>
      <div class="app-bg-veil"></div>
    </div>
    <Scrollbar
      v-if="!isMobile"
      ref="scrollbar"
      :style="
        lyricsOverlayActive
          ? { visibility: 'hidden', pointerEvents: 'none' }
          : null
      "
    />
    <Navbar v-if="!isMobile" v-show="showNavbar" ref="navbar" />
    <MobileTopBar v-if="isMobile" v-show="showNavbar" />
    <MobileSearchOverlay v-if="isMobile" />
    <main
      ref="main"
      class="main-stage"
      :class="{ 'scroll-locked': !enableScrolling }"
    >
      <div
        v-if="visitedTabs.home"
        ref="scrollerHome"
        class="tab-scroller primary-tab-pane"
        :class="[$route.name === 'home' ? 'is-active' : 'is-inactive']"
        :inert="$route.name !== 'home'"
        @scroll="handleScroll"
      >
        <MobileHome v-if="isMobile" :active="$route.name === 'home'" />
        <HomeView v-else :active="$route.name === 'home'" />
      </div>
      <div
        v-if="visitedTabs.explore"
        ref="scrollerExplore"
        class="tab-scroller primary-tab-pane"
        :class="[$route.name === 'explore' ? 'is-active' : 'is-inactive']"
        :inert="$route.name !== 'explore'"
        @scroll="handleScroll"
      >
        <MobileExplore v-if="isMobile" :active="$route.name === 'explore'" />
        <ExploreView v-else :active="$route.name === 'explore'" />
      </div>
      <div
        v-if="visitedTabs.library && isLooseLoggedIn"
        ref="scrollerLibrary"
        class="tab-scroller primary-tab-pane"
        :class="[$route.name === 'library' ? 'is-active' : 'is-inactive']"
        :inert="$route.name !== 'library'"
        @scroll="handleScroll"
      >
        <MobileLibrary v-if="isMobile" :active="$route.name === 'library'" />
        <LibraryView v-else :active="$route.name === 'library'" />
      </div>
      <div
        ref="scrollerSecondary"
        class="tab-scroller secondary-route-pane"
        :class="[!isPrimaryRoute ? 'is-active' : 'is-inactive']"
        @scroll="handleScroll"
      >
        <router-view v-slot="{ Component, route }">
          <keep-alive
            :include="
              isMobile ? mobileKeepAliveComponents : keepAliveComponents
            "
            :max="isMobile ? 1 : 6"
          >
            <component
              :is="resolveSecondaryComponent(Component, route)"
              :key="route.fullPath"
            />
          </keep-alive>
        </router-view>
      </div>
    </main>
    <transition name="slide-up">
      <Player
        v-if="enablePlayer && !isMobile"
        v-show="showPlayer"
        ref="player"
      />
    </transition>
    <transition name="slide-up">
      <MobilePlayerBar
        v-if="enablePlayer && isMobile"
        v-show="showPlayer && !showLyrics"
      />
    </transition>
    <MobileTabBar v-if="isMobile" :show="showNavbar && !showLyrics" />
    <PlayQueueDrawer v-if="enablePlayer" />
    <DownloadDrawer v-if="isTauri" />
    <ModalBatchDownload v-if="isTauri" />
    <Toast />
    <ModalAddTrackToPlaylist v-if="isAccountLoggedIn" />
    <ModalNewPlaylist v-if="isAccountLoggedIn" />
    <transition v-if="enablePlayer && isMobile" name="slide-up">
      <MobileLyrics v-if="lyricsMounted" v-show="showLyrics" />
    </transition>
    <Lyrics v-if="enablePlayer && !isMobile && lyricsMounted" />
  </div>
</template>

<script>
import { defineAsyncComponent } from 'vue';
import ModalAddTrackToPlaylist from './components/ModalAddTrackToPlaylist.vue';
import ModalNewPlaylist from './components/ModalNewPlaylist.vue';
import Scrollbar from './components/Scrollbar.vue';
import Navbar from './components/Navbar.vue';
import MobileTabBar from './components/MobileTabBar.vue';
import MobileTopBar from './components/mobile/MobileTopBar.vue';
import MobileSearchOverlay from './components/mobile/MobileSearchOverlay.vue';
import MobilePlayerBar from './components/mobile/MobilePlayerBar.vue';
import MobileLyrics from './components/mobile/MobileLyrics.vue';
import Player from './components/Player.vue';
import PlayQueueDrawer from './components/PlayQueueDrawer.vue';
import DownloadDrawer from './components/DownloadDrawer.vue';
import ModalBatchDownload from './components/ModalBatchDownload.vue';
import Toast from './components/Toast.vue';
import { initLxAndDownloadBridge } from '@/utils/downloadClient';
import { ipcRenderer } from '@/utils/ipcRenderer';
import { isAccountLoggedIn, isLooseLoggedIn } from '@/utils/auth';
import { setBackdropMaskHost } from '@/utils/backdropMask';
import { getBlurredImage } from '@/utils/blurImage';
import { mobileState, setMobileHeader } from '@/utils/mobile';
import Lyrics from './views/lyrics.vue';
import HomeView from './views/home.vue';
import ExploreView from './views/explore.vue';
import LibraryView from './views/library.vue';
import MobileHome from './views/mobile/MobileHome.vue';
import MobileExplore from './views/mobile/MobileExplore.vue';
import MobileLibrary from './views/mobile/MobileLibrary.vue';
import { mapState } from 'vuex';

const MobileArtist = defineAsyncComponent(
  () => import('./views/mobile/MobileArtist.vue')
);
const MobileAlbum = defineAsyncComponent(
  () => import('./views/mobile/MobileAlbum.vue')
);
const MobilePlaylist = defineAsyncComponent(
  () => import('./views/mobile/MobilePlaylist.vue')
);
const MobileDailyTracks = defineAsyncComponent(
  () => import('./views/mobile/MobileDailyTracks.vue')
);
const MobileSearch = defineAsyncComponent(
  () => import('./views/mobile/MobileSearch.vue')
);
const IMMERSIVE_MOBILE_ROUTES = new Set([
  'artist',
  'album',
  'playlist',
  'likedSongs',
  'dailySongs',
]);

export default {
  name: 'App',
  components: {
    Navbar,
    MobileTabBar,
    MobileTopBar,
    MobileSearchOverlay,
    MobilePlayerBar,
    MobileLyrics,
    Player,
    PlayQueueDrawer,
    DownloadDrawer,
    ModalBatchDownload,
    Toast,
    ModalAddTrackToPlaylist,
    ModalNewPlaylist,
    Lyrics,
    Scrollbar,
    HomeView,
    ExploreView,
    LibraryView,
    MobileHome,
    MobileExplore,
    MobileLibrary,
  },
  data() {
    return {
      isElectron: process.env.IS_ELECTRON, // true || undefined
      userSelectNone: false,
      visitedTabs: {
        home: false,
        explore: false,
        library: false,
      },
      keepAliveComponents: [
        'Playlist',
        'Album',
        'DailyTracks',
        'Artist',
        'ArtistMV',
        'Next',
        'Search',
        'Login',
      ],
      mobileKeepAliveComponents: ['Next', 'Login'],
      lyricsMounted: false,
      lyricsPrewarmTimer: null,
      hiddenTrimTimer: null,
      customBgBlurredUrl: '',
      customBgBlurSeq: 0,
    };
  },
  computed: {
    ...mapState([
      'showLyrics',
      'lyricsOverlayActive',
      'settings',
      'player',
      'enableScrolling',
      'data',
    ]),
    isAccountLoggedIn() {
      return isAccountLoggedIn();
    },
    isLooseLoggedIn() {
      // 依赖 data.loginMode 以便登录/登出时响应式刷新
      void this.data?.loginMode;
      return isLooseLoggedIn();
    },
    isPrimaryRoute() {
      return ['home', 'explore', 'library'].includes(this.$route.name);
    },
    showPlayer() {
      return (
        [
          'mv',
          'loginUsername',
          'login',
          'loginAccount',
          'lastfmCallback',
        ].includes(this.$route.name) === false
      );
    },
    enablePlayer() {
      return this.player.enabled && this.$route.name !== 'lastfmCallback';
    },
    showNavbar() {
      return this.$route.name !== 'lastfmCallback';
    },
    isMobile() {
      return mobileState.isMobile;
    },
    isTauri() {
      return process.env.IS_TAURI === true;
    },
    hasCustomBackground() {
      return Boolean(String(this.settings?.customBackgroundUrl || '').trim());
    },
    hasWindowBackdrop() {
      return ['mica', 'acrylic', 'tabbed'].includes(
        this.settings?.windowBackdrop || 'none'
      );
    },
    customBgKey() {
      const url = String(this.settings?.customBackgroundUrl || '').trim();
      const blur = Math.max(
        0,
        Math.min(40, Number(this.settings?.backgroundBlur ?? 8) || 0)
      );
      return `${url}|${blur}`;
    },
    customBgPreblurred() {
      const blur = Number(this.settings?.backgroundBlur ?? 8) || 0;
      return blur <= 0 || Boolean(this.customBgBlurredUrl);
    },
    customBgImageStyle() {
      const url = String(this.settings?.customBackgroundUrl || '').trim();
      if (!url) return {};
      const effectiveUrl = this.customBgBlurredUrl || url;
      const safeUrl = effectiveUrl.replace(/"/g, '%22');
      return {
        backgroundImage: `url("${safeUrl}")`,
      };
    },
  },
  watch: {
    '$route.name': {
      immediate: true,
      handler(name) {
        if (name === 'home' || name === 'explore' || name === 'library') {
          this.visitedTabs[name] = true;
        }
        if (this.isMobile && !IMMERSIVE_MOBILE_ROUTES.has(name)) {
          setMobileHeader({
            immersive: false,
            lightOnHero: false,
            scrolled: false,
            title: '',
          });
        }
      },
    },
    '$route.fullPath'() {
      if (this.isPrimaryRoute) return;
      if (this.isMobile) {
        mobileState.header.scrolled = false;
        this.$nextTick(() => {
          this.$refs.scrollerSecondary?.scrollTo(0, 0);
        });
      } else if (!this.$route.meta?.savePosition) {
        this.$nextTick(() => {
          this.$refs.scrollerSecondary?.scrollTo(0, 0);
        });
      }
    },
    customBgKey: {
      immediate: true,
      handler() {
        const seq = ++this.customBgBlurSeq;
        const url = String(this.settings?.customBackgroundUrl || '').trim();
        const rawBlur = Math.max(
          0,
          Math.min(40, Number(this.settings?.backgroundBlur ?? 8) || 0)
        );
        if (!url || rawBlur <= 0) {
          this.customBgBlurredUrl = '';
          return;
        }
        const scaledBlur = Math.max(
          1,
          Math.round(
            rawBlur * (640 / Math.max(window.innerWidth || 1440, 1280))
          )
        );
        getBlurredImage(url, {
          size: 640,
          blur: scaledBlur,
          mode: 'wallpaper',
        }).then(dataUrl => {
          if (seq !== this.customBgBlurSeq) return;
          this.customBgBlurredUrl = dataUrl || '';
        });
      },
    },
    showLyrics: {
      immediate: true,
      handler(val) {
        if (val) {
          this.lyricsMounted = true;
          this.$store.commit('setLyricsOverlayActive', true);
        } else if (this.isMobile || !this.lyricsMounted) {
          this.$store.commit('setLyricsOverlayActive', false);
        }
      },
    },
  },
  created() {
    if (this.isElectron) ipcRenderer(this);
    if (this.isTauri) {
      initLxAndDownloadBridge().catch(() => {});
    }
    window.addEventListener('keydown', this.handleKeydown);
    document.addEventListener('visibilitychange', this.handleVisibilityChange);
    this.fetchData();
  },
  mounted() {
    setBackdropMaskHost(this.$refs.main);
    // 桌面端启动空闲期静默预挂载歌词页（保持隐藏态与零定时开销），消除首次点击展开时的冷挂载掉帧
    if (!this.isMobile && !this.lyricsMounted) {
      this.lyricsPrewarmTimer = setTimeout(() => {
        this.lyricsPrewarmTimer = null;
        if (!this.isMobile && this.enablePlayer && !this.lyricsMounted) {
          this.lyricsMounted = true;
        }
      }, 1200);
    }
  },
  beforeUnmount() {
    setBackdropMaskHost(null);
    window.removeEventListener('keydown', this.handleKeydown);
    document.removeEventListener(
      'visibilitychange',
      this.handleVisibilityChange
    );
    if (this.lyricsPrewarmTimer) {
      clearTimeout(this.lyricsPrewarmTimer);
      this.lyricsPrewarmTimer = null;
    }
    if (this.hiddenTrimTimer) {
      clearTimeout(this.hiddenTrimTimer);
      this.hiddenTrimTimer = null;
    }
  },
  methods: {
    handleVisibilityChange() {
      if (this.hiddenTrimTimer) {
        clearTimeout(this.hiddenTrimTimer);
        this.hiddenTrimTimer = null;
      }
      if (!document.hidden) return;
      // 窗口最小化/隐藏至托盘满 3 分钟后，释放未展示的非活跃主标签页与已收起的歌词页 DOM，
      // 前台浏览期间三页仍保持 0ms 秒切不受影响
      this.hiddenTrimTimer = setTimeout(() => {
        this.hiddenTrimTimer = null;
        if (!document.hidden) return;
        const active = this.$route?.name;
        for (const tab of ['home', 'explore', 'library']) {
          if (tab !== active) {
            this.visitedTabs[tab] = false;
          }
        }
        if (!this.showLyrics) {
          this.lyricsMounted = false;
        }
      }, 180000);
    },
    handleKeydown(e) {
      if (e.code === 'Space') {
        const tag = e.target?.tagName;
        if (
          tag === 'INPUT' ||
          tag === 'TEXTAREA' ||
          tag === 'SELECT' ||
          e.target?.isContentEditable
        ) {
          return false;
        }
        if (this.$route.name === 'mv') return false;
        e.preventDefault();
        this.player.playOrPause();
      }
    },
    fetchData() {
      if (!isLooseLoggedIn()) return;
      this.$store.dispatch('fetchLikedSongs');
      this.$store.dispatch('fetchLikedSongsWithDetails');
      this.$store.dispatch('fetchLikedPlaylist');
      if (isAccountLoggedIn()) {
        this.$store.dispatch('fetchLikedAlbums');
        this.$store.dispatch('fetchLikedArtists');
        this.$store.dispatch('fetchLikedMVs');
        this.$store.dispatch('fetchCloudDisk');
      }
    },
    resolveSecondaryComponent(Component, route) {
      if (this.isPrimaryRoute) return null;
      if (!this.isMobile) return Component;
      const name = route?.name;
      if (name === 'artist') return MobileArtist;
      if (name === 'album') return MobileAlbum;
      if (name === 'playlist' || name === 'likedSongs') return MobilePlaylist;
      if (name === 'dailySongs') return MobileDailyTracks;
      if (name === 'search' || name === 'searchType') return MobileSearch;
      return Component;
    },
    getActiveScroller() {
      const name = this.$route?.name;
      if (name === 'home') return this.$refs.scrollerHome;
      if (name === 'explore') return this.$refs.scrollerExplore;
      if (name === 'library') return this.$refs.scrollerLibrary;
      return this.$refs.scrollerSecondary;
    },
    handleScroll(e) {
      if (e?.target && e.target !== this.getActiveScroller()) return;
      if (this.isMobile) {
        const top = e?.target?.scrollTop || 0;
        const nextScrolled = top > 148;
        if (mobileState.header.scrolled !== nextScrolled) {
          mobileState.header.scrolled = nextScrolled;
        }
      }
      this.$refs.scrollbar?.handleScroll();
    },
  },
};
</script>

<style lang="scss">
#app {
  width: 100%;
}

.app-bg-layer {
  position: fixed;
  inset: 0;
  z-index: 0;
  pointer-events: none;
  overflow: hidden;
  contain: strict;

  .app-bg-image {
    position: absolute;
    inset: -48px;
    background-size: cover;
    background-position: center;
    background-repeat: no-repeat;
    filter: blur(var(--custom-bg-blur, 0px));
    transform: translateZ(0);

    &.is-preblurred {
      inset: 0;
      filter: none;
    }
  }

  .app-bg-veil {
    position: absolute;
    inset: 0;
    background-color: var(--color-body-bg);
  }
}

main.main-stage {
  position: fixed;
  top: 0;
  bottom: 0;
  right: 0;
  left: 0;
  z-index: 1;
  overflow: hidden;
  padding: 0;
  box-sizing: border-box;
}

.tab-scroller {
  position: absolute;
  inset: 0;
  overflow-y: auto;
  overflow-x: hidden;
  padding: 64px 10vw 96px 10vw;
  box-sizing: border-box;
  scrollbar-width: none; // firefox
  contain: strict;
  &::-webkit-scrollbar {
    width: 0px;
  }
  &.is-active {
    opacity: 1;
    visibility: visible;
    z-index: 2;
    pointer-events: auto;
  }
  &.is-inactive {
    opacity: 0;
    visibility: hidden;
    z-index: 0;
    pointer-events: none;
  }
}

.secondary-route-pane.is-inactive {
  display: none;
}

main.main-stage.scroll-locked .tab-scroller {
  overflow: hidden;
}

@media (max-width: 1336px) {
  .tab-scroller {
    padding: 64px 5vw 96px 5vw;
  }
}

.slide-up-enter-active,
.slide-up-leave-active {
  transition: transform 0.26s cubic-bezier(0.22, 1, 0.36, 1);
  will-change: transform;
}
.slide-up-enter-from,
.slide-up-leave-to {
  transform: translate3d(0, 100%, 0);
}
</style>
