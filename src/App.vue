<template>
  <div
    id="app"
    data-theme-surface
    :style="themeSurface ? surfaceOptions?.style : null"
    :class="{
      'user-select-none': userSelectNone,
      'has-player': enablePlayer && showPlayer,
      'has-theme-dock': showDock,
      'has-surface': !!themeSurface,
      'dock-compact': showDock && dockCollapsed,
      'has-dock-layout': !!dockLayout,
      'dock-right': dockLayout?.edge === 'right',
      'dock-search': dockLayout?.search === 'dock',
    }"
  >
    <AmbientSurface
      v-if="ambientCover"
      :src="ambientCover"
      :options="engine.ambient"
    />
    <div v-else-if="themeCover" class="app-bg-layer" aria-hidden="true">
      <img class="theme-cover" :src="themeCover" alt="" />
    </div>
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
    <InterfaceLayout name="shell.navigation"
      ><template #scrollbar
        ><Scrollbar
          v-if="!isMobile"
          ref="scrollbar"
          :style="
            lyricsOverlayActive
              ? { visibility: 'hidden', pointerEvents: 'none' }
              : null
          "
        />
      </template>
      <template #navbar
        ><Navbar
          v-if="!isMobile"
          v-show="showNavbar"
          ref="navbar"
          :surface="themeSurface"
          :has-dock="Boolean(dockLayout)"
          :dock-collapsed="dockCollapsed"
          @toggle-dock="dockCollapsed = !dockCollapsed"
          @preferences="$refs.surfaceNav?.openPreferences()"
        />
      </template>
      <template #dock
        ><SurfaceNav
          v-if="themeSurface"
          ref="surfaceNav"
          :key="surfaceKey"
          :plugin-id="dockSelection.plugin.id"
          :layout="dockLayout"
          :engine="engine"
          :collapsed="dockCollapsed"
          @options="surfaceOptions = $event"
          @toggle="dockCollapsed = !dockCollapsed"
          @profile="$refs.navbar.showUserProfileMenu($event)"
          @search="$refs.navbar.focusSearch()"
        />
        <ThemeDock
          v-else-if="showDock"
          :layout="dockLayout"
          :motion="engine?.motion"
        /> </template
    ></InterfaceLayout>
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
        <HomeView
          v-else
          :active="$route.name === 'home'"
          :presentation="themeSurface?.home"
        />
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
    <!-- 只对 v-show 的显隐执行动画，切换或撤权时立即卸载旧槽位。 -->
    <transition name="slide-up" persisted>
      <PluginSlot
        v-if="enablePlayer && !isMobile"
        name="player.bar"
        platform="desktop"
        :visible="showPlayer"
      >
        <Player v-show="showPlayer" ref="player" />
      </PluginSlot>
    </transition>
    <transition name="slide-up" persisted>
      <PluginSlot
        v-if="enablePlayer && isMobile"
        name="player.bar"
        platform="mobile"
        :visible="showPlayer && !showLyrics"
      >
        <MobilePlayerBar v-show="showPlayer && !showLyrics" />
      </PluginSlot>
    </transition>
    <MobileTabBar v-if="isMobile" :show="showNavbar && !showLyrics" />
    <InterfaceLayout name="shell.overlays"
      ><template #queue
        ><PlayQueueDrawer v-if="enablePlayer && mountedOverlays.queue" />
      </template>
      <template #download
        ><DownloadDrawer v-if="isTauri && mountedOverlays.download" />
      </template>
      <template #batch
        ><ModalBatchDownload v-if="isTauri && mountedOverlays.batchDownload" />
      </template>
      <template #toast><Toast /> </template>
      <template #addTrack
        ><ModalAddTrackToPlaylist
          v-if="isAccountLoggedIn && mountedOverlays.addTrack"
        />
      </template>
      <template #newPlaylist
        ><ModalNewPlaylist
          v-if="isAccountLoggedIn && mountedOverlays.newPlaylist"
        /> </template
    ></InterfaceLayout>
    <transition v-if="enablePlayer && isMobile" name="slide-up" persisted>
      <PluginSlot
        v-if="lyricsMounted"
        name="player.page"
        platform="mobile"
        :visible="showLyrics"
      >
        <MobileLyrics v-show="showLyrics" />
      </PluginSlot>
    </transition>
    <PluginSlot
      v-if="enablePlayer && !isMobile && lyricsMounted"
      name="player.page"
      platform="desktop"
      :visible="showLyrics"
    >
      <Lyrics />
    </PluginSlot>
  </div>
</template>

<script>
import { computed, defineAsyncComponent } from 'vue';
import Toast from './components/Toast.vue';
import InterfaceLayout from '@/extensions/interface/InterfaceLayout.vue';
import PluginSlot from '@/extensions/PluginSlot.vue';
import { extensionManager } from '@/extensions/manager';
import { initLxAndDownloadBridge } from '@/utils/downloadClient';
import { ipcRenderer } from '@/utils/ipcRenderer';
import { isAccountLoggedIn, isLooseLoggedIn } from '@/utils/auth';
import { setBackdropMaskHost } from '@/utils/backdropMask';
import { getBlurredImage } from '@/utils/blurImage';
import { mobileState, setMobileHeader } from '@/utils/mobile';
import { mapState } from 'vuex';

import {
  Scrollbar,
  Navbar,
  Player,
  Lyrics,
  HomeView,
  ExploreView,
  LibraryView,
  MobileTabBar,
  MobileTopBar,
  MobileSearchOverlay,
  MobilePlayerBar,
  MobileLyrics,
  MobileHome,
  MobileExplore,
  MobileLibrary,
} from '@/shells/activeShell';

// 默认关闭的抽屉与弹窗改为首次打开时再按需异步加载，避免启动期编译/挂载冗余组件
const ThemeDock = defineAsyncComponent(
  () => import('@/extensions/ThemeDock.vue')
);
const AmbientSurface = defineAsyncComponent(
  () => import('@/extensions/AmbientSurface.vue')
);
const SurfaceNav = defineAsyncComponent(
  () => import('@/extensions/SurfaceNav.vue')
);
const PlayQueueDrawer = defineAsyncComponent(
  () => import('./components/PlayQueueDrawer.vue')
);
const DownloadDrawer = defineAsyncComponent(
  () => import('./components/DownloadDrawer.vue')
);
const ModalBatchDownload = defineAsyncComponent(
  () => import('./components/ModalBatchDownload.vue')
);
const ModalAddTrackToPlaylist = defineAsyncComponent(
  () => import('./components/ModalAddTrackToPlaylist.vue')
);
const ModalNewPlaylist = defineAsyncComponent(
  () => import('./components/ModalNewPlaylist.vue')
);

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
    ThemeDock,
    AmbientSurface,
    SurfaceNav,
    MobileTabBar,
    MobileTopBar,
    MobileSearchOverlay,
    MobilePlayerBar,
    MobileLyrics,
    Player,
    PlayQueueDrawer,
    InterfaceLayout,
    PluginSlot,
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
  provide() {
    return { themeSurface: computed(() => this.themeSurface) };
  },
  data() {
    return {
      isElectron: process.env.IS_ELECTRON, // true || undefined
      userSelectNone: false,
      dockCollapsed: false,
      surfaceOptions: null,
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
        'Search',
        'Login',
      ],
      mobileKeepAliveComponents: ['Login'],
      lyricsMounted: false,
      mountedOverlays: {
        queue: false,
        download: false,
        batchDownload: false,
        addTrack: false,
        newPlaylist: false,
      },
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
      'showQueueDrawer',
      'showDownloadDrawer',
      'batchDownloadModal',
      'modals',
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
    dockSelection() {
      if (this.isMobile || !this.showNavbar) return null;
      return extensionManager.resolveSlot('desktop', 'client.navigation');
    },
    dockLayout() {
      return this.dockSelection?.view;
    },
    engine() {
      return extensionManager.activeEngine;
    },
    surfaceKey() {
      const p = this.dockSelection?.plugin;
      return [
        extensionManager.state.profile,
        p?.id,
        p?.version,
        p?.generation,
      ].join(':');
    },
    themeSurface() {
      if (
        !this.engine ||
        !this.dockLayout?.surface ||
        this.dockSelection.plugin.id !==
          extensionManager.getSelectedPluginId('desktop', 'theme.tokens')
      )
        return null;
      return this.dockLayout.surface;
    },
    showDock() {
      return Boolean(
        this.dockLayout &&
        (!this.dockCollapsed ||
          this.engine?.layout?.collapseAt ||
          this.themeSurface)
      );
    },
    ambientCover() {
      if (
        (this.themeSurface && this.surfaceOptions?.ambient === false) ||
        !this.engine?.ambient?.enabled ||
        !this.enablePlayer ||
        !this.showPlayer ||
        this.hasCustomBackground ||
        this.hasWindowBackdrop
      )
        return '';
      const platform = extensionManager.currentPlatform;
      const pkg = extensionManager.getPlugin(
        extensionManager.getSelectedPluginId(platform, 'theme.tokens')
      );
      if (!pkg?.grantedPermissions.includes('playback.read')) return '';
      return this.coverForTheme;
    },
    themeCover() {
      if (
        this.dockLayout?.backdrop !== 'cover' ||
        !this.enablePlayer ||
        !this.showPlayer ||
        this.hasCustomBackground ||
        this.hasWindowBackdrop ||
        !this.dockSelection.plugin.grantedPermissions.includes('playback.read')
      )
        return '';
      return this.coverForTheme;
    },
    coverForTheme() {
      const track = this.player.currentTrack;
      const pic = track?.al?.picUrl || track?.album?.picUrl;
      if (!pic || pic.startsWith('/') || pic.startsWith('data:'))
        return pic || '';
      return this.$filters.resizeImage(pic, 512);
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
    dockLayout() {
      this.dockCollapsed = false;
    },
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
    showQueueDrawer: {
      immediate: true,
      handler(val) {
        if (
          val &&
          this.themeSurface?.exclusiveDrawers &&
          this.showDownloadDrawer
        ) {
          this.$store.commit('setShowDownloadDrawer', false);
        }
        if (val) this.mountedOverlays.queue = true;
      },
    },
    showDownloadDrawer: {
      immediate: true,
      handler(val) {
        if (
          val &&
          this.themeSurface?.exclusiveDrawers &&
          this.showQueueDrawer
        ) {
          this.$store.commit('setShowQueueDrawer', false);
        }
        if (val) this.mountedOverlays.download = true;
      },
    },
    'batchDownloadModal.show': {
      immediate: true,
      handler(val) {
        if (val) this.mountedOverlays.batchDownload = true;
      },
    },
    'modals.addTrackToPlaylistModal.show': {
      immediate: true,
      handler(val) {
        if (val) this.mountedOverlays.addTrack = true;
      },
    },
    'modals.newPlaylistModal.show': {
      immediate: true,
      handler(val) {
        if (val) this.mountedOverlays.newPlaylist = true;
      },
    },
    showLyrics: {
      immediate: true,
      handler(val) {
        if (val) {
          if (this.themeSurface?.exclusiveDrawers) {
            if (this.showQueueDrawer)
              this.$store.commit('setShowQueueDrawer', false);
            if (this.showDownloadDrawer)
              this.$store.commit('setShowDownloadDrawer', false);
          }
          this.lyricsMounted = true;
          this.$store.commit('setLyricsOverlayActive', true);
        } else if (
          this.isMobile ||
          !this.lyricsMounted ||
          extensionManager.hasCustomPlayerPage('desktop')
        ) {
          this.$store.commit('setLyricsOverlayActive', false);
        }
      },
    },
  },
  created() {
    if (this.isElectron) this.stopIpc = ipcRenderer(this);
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
    this.stopIpc?.();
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
      if (!document.hidden) {
        this.player.reconcileAndroidNativeSession();
        return;
      }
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
      if (
        (this.themeSurface || extensionManager.activeInterface) &&
        e.ctrlKey &&
        e.shiftKey &&
        e.code === 'F8' &&
        !e.repeat
      ) {
        e.preventDefault();
        void extensionManager
          .setSafeMode(true)
          .catch(() => this.$store.dispatch('showToast', '安全模式仅本次生效'));
        return;
      }
      if (e.code === 'Space' && !e.repeat && !e.defaultPrevented) {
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
      this.$store.dispatch('fetchLikedPlaylist');
    },
    resolveSecondaryComponent(Component, route) {
      if (this.isPrimaryRoute) return null;
      if (!this.isMobile) return Component;
      if (Component?.name?.startsWith('Mobile')) return Component;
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

  .theme-cover {
    width: 100%;
    height: 100%;
    object-fit: cover;
    filter: blur(80px) saturate(1.6);
    transform: scale(1.25);
    opacity: 0.21;
  }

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

.theme-dock {
  display: none;
}
@media (min-width: 1050px) {
  #app.has-theme-dock {
    --dock-space: clamp(224px, 18vw, 284px);
    --dock-left: var(--dock-space);
    --dock-right: 0px;
    &.dock-right {
      --dock-left: 0px;
      --dock-right: var(--dock-space);
    }
    .theme-dock {
      display: block;
      left: 16px;
    }
    &.dock-right .theme-dock {
      left: auto;
      right: 16px;
    }
    &.dock-search {
      .theme-dock {
        top: 126px;
      }
      nav .search-box {
        position: fixed;
        left: 16px;
        top: 78px;
        width: calc(var(--dock-space) - 24px);
        .container {
          width: 100%;
          height: 38px;
          background: var(--ypm-plugin-surface, var(--color-navbar-bg));
        }
        .search-suggest-panel {
          left: 0;
          right: auto;
          max-height: min(440px, 65dvh);
        }
      }
      &.dock-right nav .search-box {
        left: auto;
        right: 16px;
        .search-suggest-panel {
          left: auto;
          right: 0;
        }
      }
    }
    > main.main-stage {
      left: var(--dock-left) !important;
      right: var(--dock-right);
    }
    > main > .tab-scroller {
      padding-inline: 3vw !important;
    }
    &.has-player:not(:has(.ext-shell-bar.is-capsule)) .theme-dock {
      bottom: 98px;
    }
  }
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
