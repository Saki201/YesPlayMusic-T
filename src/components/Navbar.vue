<template>
  <div>
    <nav
      ref="titlebar"
      :class="{
        'has-win-controls': showWin32Controls,
      }"
      data-tauri-drag-region
      @dblclick="onNavDblClick"
    >
      <InterfaceLayout
        name="navigation.bar"
        :values="{ hasDock, dockCollapsed, isFullscreen, showWin32Controls }"
        :actions="{ settings: toSettings, focusSearch }"
      >
        <template #fullscreen>
          <button-icon
            class="fullscreen-button"
            :title="isFullscreen ? '退出全屏 (F11)' : '全屏 (F11)'"
            @click.stop="toggleFullscreen"
            @dblclick.stop.prevent
          >
            <svg-icon
              :icon-class="isFullscreen ? 'fullscreen-exit' : 'fullscreen'"
            />
          </button-icon>
        </template>
        <template #history>
          <div class="navigation-buttons" data-tauri-drag-region>
            <InterfaceLayout
              name="navigation.history"
              :values="{ hasDock, dockCollapsed }"
              :actions="{
                back: () => go('back'),
                forward: () => go('forward'),
              }"
            >
              <template #dock>
                <button-icon
                  v-if="hasDock"
                  class="dock-toggle"
                  :title="dockCollapsed ? '展开侧栏' : '收起侧栏'"
                  :aria-expanded="!dockCollapsed"
                  @click="$emit('toggle-dock')"
                  ><svg-icon icon-class="list"
                /></button-icon>
              </template>
              <template #back>
                <button-icon class="nav-back-btn" @click="go('back')"
                  ><svg-icon icon-class="arrow-left"
                /></button-icon>
              </template>
              <template #forward>
                <button-icon class="nav-forward-btn" @click="go('forward')"
                  ><svg-icon icon-class="arrow-right"
                /></button-icon>
              </template>
            </InterfaceLayout>
          </div>
        </template>
        <template #links>
          <div
            class="navigation-links"
            :class="{ 'dock-active': hasDock && !dockCollapsed }"
          >
            <InterfaceLayout
              name="navigation.links"
              :values="{ route: $route.name }"
              :actions="{
                home: () => navigatePrimary('/'),
                explore: () => navigatePrimary('/explore'),
                library: () => navigatePrimary('/library'),
              }"
            >
              <template #home>
                <router-link
                  to="/"
                  :class="{ active: $route.name === 'home' }"
                  @mousedown.left.prevent.stop="navigatePrimary('/')"
                  @click.prevent="navigatePrimary('/')"
                  >{{ $t('nav.home') }}</router-link
                >
              </template>
              <template #explore>
                <router-link
                  to="/explore"
                  :class="{ active: $route.name === 'explore' }"
                  @mousedown.left.prevent.stop="navigatePrimary('/explore')"
                  @click.prevent="navigatePrimary('/explore')"
                  >{{ $t('nav.explore') }}</router-link
                >
              </template>
              <template #library>
                <router-link
                  to="/library"
                  :class="{ active: $route.name === 'library' }"
                  @mousedown.left.prevent.stop="navigatePrimary('/library')"
                  @click.prevent="navigatePrimary('/library')"
                  >{{ $t('nav.library') }}</router-link
                >
              </template>
            </InterfaceLayout>
          </div>
        </template>
        <template #tools>
          <div class="right-part" data-tauri-drag-region>
            <InterfaceLayout
              name="navigation.tools"
              :values="{
                isTauri,
                downloadActiveCount,
                showDownloadDrawer,
                showWin32Controls,
              }"
              :actions="{ focusSearch, settings: toSettings }"
            >
              <template #search>
                <div class="search-box">
                  <div class="container" :class="{ active: inputFocus }">
                    <InterfaceLayout
                      name="navigation.search"
                      :values="{ inputFocus, suggestLoading }"
                      :actions="{ focusSearch, closeSuggestions }"
                    >
                      <template #icon>
                        <svg-icon icon-class="search" />
                      </template>
                      <template #input>
                        <div class="input">
                          <input
                            ref="searchInput"
                            v-model="keywords"
                            type="search"
                            :placeholder="inputFocus ? '' : $t('nav.search')"
                            @input="onSearchInput"
                            @keydown.down.prevent="moveSuggestCursor(1)"
                            @keydown.up.prevent="moveSuggestCursor(-1)"
                            @keydown.enter.prevent="onSearchEnter"
                            @keydown.esc="closeSuggestions"
                            @focus="onSearchFocus"
                            @blur="onSearchBlur"
                          />
                        </div>
                      </template>
                    </InterfaceLayout>
                  </div>
                  <transition
                    name="suggest-fade"
                    @enter="onSuggestEnter"
                    @before-leave="onSuggestBeforeLeave"
                  >
                    <div
                      v-if="showSuggestPanel"
                      ref="suggestPanel"
                      class="search-suggest-panel"
                      @mousedown.prevent
                    >
                      <InterfaceLayout
                        name="navigation.suggestions"
                        :values="{ suggestLoading }"
                      >
                        <template #searchAll>
                          <div
                            class="suggest-search-all"
                            :class="{ highlighted: suggestActiveIdx === -1 }"
                            @mouseenter="suggestActiveIdx = -1"
                            @click="doSearch"
                          >
                            <svg-icon icon-class="search" />
                            <span class="suggest-label"
                              >搜索「<strong>{{ keywords.trim() }}</strong
                              >」的全部结果</span
                            >
                          </div>
                        </template>
                        <template #results>
                          <div
                            v-for="group in suggestGroups"
                            :key="group.key"
                            class="suggest-group"
                          >
                            <div class="suggest-group-title">{{
                              group.label
                            }}</div>
                            <div
                              v-for="item in group.items"
                              :key="`${group.key}-${item.id}`"
                              class="suggest-item"
                              :class="{
                                highlighted:
                                  suggestActiveIdx === item.flatIndex,
                              }"
                              @mouseenter="suggestActiveIdx = item.flatIndex"
                              @click="selectSuggestion(item)"
                            >
                              <img
                                v-if="item.cover"
                                :src="item.cover"
                                class="suggest-thumb"
                                :class="{ round: item.kind === 'artist' }"
                                loading="lazy"
                              />
                              <div class="suggest-meta">
                                <div class="suggest-name">{{ item.title }}</div>
                                <div v-if="item.subtitle" class="suggest-sub">
                                  {{ item.subtitle }}
                                </div>
                              </div>
                              <span
                                v-if="item.kind === 'song'"
                                class="suggest-badge"
                                >播放</span
                              >
                            </div>
                          </div>
                        </template>
                        <template #loading>
                          <div
                            v-if="suggestLoading && suggestGroups.length === 0"
                            class="suggest-empty"
                          >
                            搜索联想中…
                          </div>
                        </template>
                      </InterfaceLayout>
                    </div>
                  </transition>
                </div>
              </template>
              <template #downloads>
                <button
                  v-if="isTauri"
                  class="download-nav-btn"
                  :class="{
                    active: showDownloadDrawer,
                    'has-active': downloadActiveCount > 0,
                  }"
                  :title="
                    downloadActiveCount > 0
                      ? `下载管理（${downloadActiveCount} 首进行中）`
                      : '下载管理'
                  "
                  @click="toggleDownloadDrawer"
                >
                  <svg-icon icon-class="arrow-down" />
                  <span v-if="downloadActiveCount > 0" class="dl-badge">{{
                    downloadActiveCount > 99 ? '99+' : downloadActiveCount
                  }}</span>
                </button>
              </template>
              <template #preferences>
                <button
                  v-if="surface?.preferences"
                  type="button"
                  class="panel-settings"
                  title="设置"
                  aria-label="设置"
                  @click="$emit('preferences')"
                >
                  <svg-icon icon-class="settings" />
                </button>
              </template>
              <template #profile>
                <img
                  class="avatar"
                  :src="avatarUrl"
                  loading="lazy"
                  @click="showUserProfileMenu"
                />
              </template>
              <template #windowControls>
                <!-- Win11 融合标题栏控制按钮：释放原 32px 顶栏高度，并上报最大化按钮矩形支持 Snap Layouts -->
                <div
                  v-if="showWin32Controls"
                  class="win-controls"
                  @mousedown.stop
                >
                  <InterfaceLayout
                    name="window.controls"
                    :values="{ isMaximized, isFullscreen }"
                  >
                    <template #minimize>
                      <div
                        class="win-btn minimize"
                        title="最小化"
                        @click="windowMinimize"
                      >
                        <svg
                          width="10"
                          height="10"
                          viewBox="0 0 10 10"
                          aria-hidden="true"
                        >
                          <path
                            d="M0 5h10"
                            stroke="currentColor"
                            stroke-width="1"
                          />
                        </svg>
                      </div>
                    </template>
                    <template #maximize>
                      <div
                        ref="maxBtn"
                        class="win-btn max-restore"
                        :title="isMaximized ? '向下还原' : '最大化'"
                        @click="windowMaxRestore"
                      >
                        <svg
                          v-if="isMaximized"
                          width="10"
                          height="10"
                          viewBox="0 0 10 10"
                          aria-hidden="true"
                        >
                          <path
                            d="M2.5 2.5v-2h7v7h-2M0.5 2.5h7v7h-7z"
                            fill="none"
                            stroke="currentColor"
                            stroke-width="1"
                          />
                        </svg>
                        <svg
                          v-else
                          width="10"
                          height="10"
                          viewBox="0 0 10 10"
                          aria-hidden="true"
                        >
                          <rect
                            x="0.5"
                            y="0.5"
                            width="9"
                            height="9"
                            fill="none"
                            stroke="currentColor"
                            stroke-width="1"
                          />
                        </svg>
                      </div>
                    </template>
                    <template #close>
                      <div
                        class="win-btn close"
                        title="关闭"
                        @click="windowClose"
                      >
                        <svg
                          width="10"
                          height="10"
                          viewBox="0 0 10 10"
                          aria-hidden="true"
                        >
                          <path
                            d="M0.5 0.5l9 9M9.5 0.5l-9 9"
                            stroke="currentColor"
                            stroke-width="1"
                          />
                        </svg>
                      </div>
                    </template>
                  </InterfaceLayout>
                </div>
              </template>
            </InterfaceLayout>
          </div>
        </template>
      </InterfaceLayout>
    </nav>

    <ContextMenu ref="userProfileMenu">
      <InterfaceLayout
        name="navigation.profileMenu"
        :actions="{ settings: toSettings }"
      >
        <template #explore>
          <div
            v-if="surface?.menuLinks"
            class="item"
            @click="$router.push('/explore')"
          >
            <svg-icon icon-class="search" />发现
          </div>
        </template>
        <template #library>
          <div
            v-if="surface?.menuLinks"
            class="item"
            @click="$router.push('/library')"
          >
            <svg-icon icon-class="list" />音乐库
          </div>
        </template>
        <template #settings>
          <div class="item" @click="toSettings">
            <svg-icon icon-class="settings" />
            {{ $t('library.userProfileMenu.settings') }}
          </div>
        </template>
        <template #login>
          <div v-if="!isLooseLoggedIn" class="item" @click="toLogin">
            <svg-icon icon-class="login" />
            {{ $t('login.login') }}
          </div>
        </template>
        <template #logout>
          <div v-if="isLooseLoggedIn" class="item" @click="logout">
            <svg-icon icon-class="logout" />
            {{ $t('library.userProfileMenu.logout') }}
          </div>
        </template>
        <template #divider>
          <hr />
        </template>
        <template #github>
          <div class="item" @click="toGitHub">
            <svg-icon icon-class="github" />
            {{ $t('nav.github') }}
          </div>
        </template>
      </InterfaceLayout>
    </ContextMenu>
  </div>
</template>

<script>
import InterfaceLayout from '@/extensions/interface/InterfaceLayout.vue';
import { markRaw } from 'vue';
import { mapState } from 'vuex';
import { isLooseLoggedIn, doLogout } from '@/utils/auth';
import { searchSuggest } from '@/api/others';
import {
  observeBackdropCutout,
  unobserveBackdropCutout,
} from '@/utils/backdropMask';
import {
  fullscreenState,
  initFullscreenSync,
  toggleFullscreen as toggleAppFullscreen,
} from '@/utils/fullscreen';
import { mobileState, isAndroidEnv } from '@/utils/mobile';
import { getPlatformAdapter } from '@/utils/platformAdapter';

import ContextMenu from '@/components/ContextMenu.vue';
import ButtonIcon from '@/components/ButtonIcon.vue';

const platformAdapter = getPlatformAdapter();
const getIpc = () =>
  platformAdapter.capabilities.hasIpc ? platformAdapter.ipc : null;

export default {
  name: 'Navbar',
  components: {
    InterfaceLayout,
    ButtonIcon,
    ContextMenu,
  },
  props: {
    hasDock: Boolean,
    dockCollapsed: Boolean,
    surface: { type: Object, default: null },
  },
  emits: ['toggle-dock', 'preferences'],
  data() {
    return {
      inputFocus: false,
      keywords: '',
      enableWin32Titlebar: false,
      isMaximized: false,
      suggestOpen: false,
      suggestLoading: false,
      suggestResult: null,
      suggestActiveIdx: -1,
      suggestTimer: null,
      suggestSeq: 0,
      suggestCache: markRaw(new Map()),
      maxRectRaf: 0,
      maxRectTimer: null,
      cachedMaxRect: null,
      maxRectDirty: true,
    };
  },
  computed: {
    ...mapState([
      'settings',
      'data',
      'showLyrics',
      'lyricsOverlayActive',
      'player',
      'showDownloadDrawer',
      'downloadState',
    ]),
    isTauri() {
      return process.env.IS_TAURI === true;
    },
    downloadActiveCount() {
      return this.downloadState?.summary?.active || 0;
    },
    suggestGroups() {
      const res = this.suggestResult;
      if (!res) return [];
      const groups = [];
      let flatIndex = 0;
      const pushGroup = (key, label, items) => {
        if (!items.length) return;
        const mapped = items.map(it => ({ ...it, flatIndex: flatIndex++ }));
        groups.push({ key, label, items: mapped });
      };
      const songs = (res.songs || []).slice(0, 5).map(s => ({
        kind: 'song',
        id: s.id,
        title: s.name || '',
        subtitle: (s.artists || s.ar || []).map(a => a.name).join(' / '),
        cover: '',
      }));
      const artists = (res.artists || []).slice(0, 3).map(a => ({
        kind: 'artist',
        id: a.id,
        title: a.name || '',
        subtitle: a.alias?.[0] || '',
        cover: a.img1v1Url
          ? `${String(a.img1v1Url).replace(/^http:/, 'https:')}?param=64y64`
          : '',
      }));
      const albums = (res.albums || []).slice(0, 3).map(al => ({
        kind: 'album',
        id: al.id,
        title: al.name || '',
        subtitle: al.artist?.name || '',
        cover: al.picUrl
          ? `${String(al.picUrl).replace(/^http:/, 'https:')}?param=64y64`
          : '',
      }));
      const playlists = (res.playlists || []).slice(0, 3).map(p => ({
        kind: 'playlist',
        id: p.id,
        title: p.name || '',
        subtitle: p.trackCount ? `${p.trackCount} 首歌曲` : '',
        cover: p.coverImgUrl
          ? `${String(p.coverImgUrl).replace(/^http:/, 'https:')}?param=64y64`
          : '',
      }));
      pushGroup('songs', '单曲', songs);
      pushGroup('artists', '歌手', artists);
      pushGroup('albums', '专辑', albums);
      pushGroup('playlists', '歌单', playlists);
      return groups;
    },
    flatSuggestions() {
      return this.suggestGroups.flatMap(g => g.items);
    },
    showSuggestPanel() {
      return (
        this.inputFocus &&
        this.suggestOpen &&
        Boolean(String(this.keywords || '').trim())
      );
    },
    isFullscreen() {
      return fullscreenState.active;
    },
    isMobile() {
      return mobileState.isMobile;
    },
    showWin32Controls() {
      return this.enableWin32Titlebar && !this.isMobile && !isAndroidEnv();
    },
    isLooseLoggedIn() {
      void this.data?.loginMode;
      return isLooseLoggedIn();
    },
    avatarUrl() {
      return this.data?.user?.avatarUrl && this.isLooseLoggedIn
        ? `${this.data?.user?.avatarUrl.replace(/^http:/, 'https:')}?param=80y80`
        : 'https://s4.music.126.net/style/web2/img/default/default_avatar.jpg?param=80y80';
    },
  },
  watch: {
    lyricsOverlayActive(active) {
      if (this.maxRectTimer) {
        clearTimeout(this.maxRectTimer);
        this.maxRectTimer = null;
      }
      if (active) {
        // 打开歌词页时直接清零最大化热区，无需触发布局测量
        this.syncMaxButtonRect();
      } else if (
        this.enableWin32Titlebar &&
        getIpc() &&
        !this.maxRectDirty &&
        this.cachedMaxRect &&
        !this.showLyrics &&
        !document.fullscreenElement &&
        !this.isFullscreen
      ) {
        // 窗口未改变尺寸时直接复用缓存热区，免除 getBoundingClientRect 重排
        getIpc().send('setMaxButtonRect', ...this.cachedMaxRect);
      } else {
        // 歌词页完全收起后再按需测按钮矩形，动画期间零布局查询
        requestAnimationFrame(() => this.syncMaxButtonRect());
      }
    },
    isFullscreen() {
      this.maxRectDirty = true;
      requestAnimationFrame(() => this.syncMaxButtonRect());
    },
  },
  created() {
    initFullscreenSync();
    if (process.platform === 'win32' && !isAndroidEnv()) {
      this.enableWin32Titlebar = true;
      this._unlistenMaximized = getIpc()?.on('isMaximized', (_, value) => {
        this.isMaximized = value;
        this.maxRectDirty = true;
        this.$nextTick(() => this.syncMaxButtonRect());
      });
    }
  },
  mounted() {
    if (this.enableWin32Titlebar) {
      this.$nextTick(() => this.syncMaxButtonRect());
      // 热切换主题会改变标题栏的高度或外边距，但不会触发窗口 resize。
      if (typeof ResizeObserver !== 'undefined') {
        this._titlebarObserver = new ResizeObserver(
          this.scheduleSyncMaxButtonRect
        );
        this._titlebarObserver.observe(this.$refs.titlebar);
        if (this.$refs.maxBtn)
          this._titlebarObserver.observe(this.$refs.maxBtn);
      }
      // 原生贴靠热区跟随模板排序。只换位置时标题栏尺寸可能没有变化。
      if (typeof MutationObserver !== 'undefined') {
        this._controlsObserver = new MutationObserver(records => {
          if (records.every(record => record.target.closest?.('.search-box')))
            return;
          this.scheduleSyncMaxButtonRect();
        });
        this._controlsObserver.observe(this.$refs.titlebar, {
          childList: true,
          subtree: true,
        });
      }
      window.addEventListener('resize', this.scheduleSyncMaxButtonRect, {
        passive: true,
      });
      document.addEventListener(
        'fullscreenchange',
        this.scheduleSyncMaxButtonRect
      );
    }
  },
  beforeUnmount() {
    this._controlsObserver?.disconnect();
    this._titlebarObserver?.disconnect();
    this._unlistenMaximized?.();
    this._unlistenMaximized = null;
    window.removeEventListener('resize', this.scheduleSyncMaxButtonRect);
    document.removeEventListener(
      'fullscreenchange',
      this.scheduleSyncMaxButtonRect
    );
    if (this.maxRectRaf) {
      cancelAnimationFrame(this.maxRectRaf);
      this.maxRectRaf = 0;
    }
    if (this.maxRectTimer) {
      clearTimeout(this.maxRectTimer);
      this.maxRectTimer = null;
    }
    if (this.suggestTimer) {
      clearTimeout(this.suggestTimer);
      this.suggestTimer = null;
    }
    unobserveBackdropCutout('search-suggest');
  },
  methods: {
    scheduleSyncMaxButtonRect() {
      this.maxRectDirty = true;
      if (
        document.hidden ||
        window.innerWidth <= 0 ||
        window.innerHeight <= 0
      ) {
        return;
      }
      if (this.maxRectRaf) return;
      this.maxRectRaf = requestAnimationFrame(() => {
        this.maxRectRaf = 0;
        this.syncMaxButtonRect();
      });
    },
    syncMaxButtonRect() {
      const ipc = getIpc();
      if (!this.enableWin32Titlebar || !ipc) return;
      if (
        document.hidden ||
        window.innerWidth <= 0 ||
        window.innerHeight <= 0
      ) {
        return;
      }
      const btn = this.$refs.maxBtn;
      if (
        !btn ||
        this.showLyrics ||
        document.fullscreenElement ||
        this.isFullscreen
      ) {
        if (!btn) this.cachedMaxRect = null;
        ipc.send('setMaxButtonRect', 0, 0, 0, 0);
        return;
      }
      const r = btn.getBoundingClientRect();
      const dpr = window.devicePixelRatio || 1;
      const rect = [
        Math.round(r.left * dpr),
        Math.round(r.top * dpr),
        Math.round(r.width * dpr),
        Math.round(r.height * dpr),
      ];
      this.cachedMaxRect = rect;
      this.maxRectDirty = false;
      ipc.send('setMaxButtonRect', ...rect);
    },
    onNavDblClick(e) {
      if (!this.enableWin32Titlebar) return;
      if (e.target.closest('button, a, input, .avatar, .win-controls')) return;
      this.windowMaxRestore();
    },
    toggleFullscreen() {
      toggleAppFullscreen();
    },
    windowMinimize() {
      getIpc()?.send('minimize');
    },
    windowMaxRestore() {
      if (this.isFullscreen) {
        toggleAppFullscreen();
        return;
      }
      getIpc()?.send('maximizeOrUnmaximize');
    },
    windowClose() {
      getIpc()?.send('close');
    },
    navigatePrimary(path) {
      if (this.$route.path === path && !Object.keys(this.$route.query).length) {
        return;
      }
      this.$router.push(path);
    },
    focusSearch() {
      this.$refs.searchInput?.focus();
    },
    go(where) {
      if (where === 'back') this.$router.go(-1);
      else this.$router.go(1);
    },
    onSearchFocus() {
      this.inputFocus = true;
      const kw = String(this.keywords || '').trim();
      if (kw) {
        this.suggestOpen = true;
        if (!this.suggestResult) {
          this.scheduleSuggestFetch(kw);
        }
      }
    },
    onSearchBlur() {
      this.inputFocus = false;
      this.suggestOpen = false;
      this.suggestActiveIdx = -1;
    },
    onSearchInput() {
      const kw = String(this.keywords || '').trim();
      this.suggestActiveIdx = -1;
      if (!kw) {
        this.suggestOpen = false;
        this.suggestResult = null;
        this.suggestLoading = false;
        if (this.suggestTimer) {
          clearTimeout(this.suggestTimer);
          this.suggestTimer = null;
        }
        return;
      }
      this.inputFocus = true;
      this.suggestOpen = true;
      this.scheduleSuggestFetch(kw);
    },
    scheduleSuggestFetch(kw) {
      if (this.suggestTimer) {
        clearTimeout(this.suggestTimer);
        this.suggestTimer = null;
      }
      if (this.suggestCache.has(kw)) {
        this.suggestResult = this.suggestCache.get(kw);
        this.suggestLoading = false;
        return;
      }
      this.suggestLoading = true;
      this.suggestTimer = setTimeout(() => {
        this.suggestTimer = null;
        const seq = ++this.suggestSeq;
        searchSuggest(kw)
          .then(res => {
            if (seq !== this.suggestSeq) return;
            const result = res?.result || null;
            this.suggestResult = result;
            this.suggestLoading = false;
            if (result) {
              if (this.suggestCache.size >= 24) {
                const firstKey = this.suggestCache.keys().next().value;
                this.suggestCache.delete(firstKey);
              }
              this.suggestCache.set(kw, result);
            }
          })
          .catch(() => {
            if (seq !== this.suggestSeq) return;
            this.suggestLoading = false;
          });
      }, 220);
    },
    moveSuggestCursor(delta) {
      if (!this.showSuggestPanel) return;
      const total = this.flatSuggestions.length;
      if (total === 0) {
        this.suggestActiveIdx = -1;
        return;
      }
      let next = this.suggestActiveIdx + delta;
      if (next < -1) next = total - 1;
      else if (next >= total) next = -1;
      this.suggestActiveIdx = next;
    },
    closeSuggestions() {
      this.suggestOpen = false;
      this.suggestActiveIdx = -1;
      this.$refs.searchInput?.blur();
    },
    onSuggestEnter(el) {
      observeBackdropCutout('search-suggest', el, 12);
    },
    onSuggestBeforeLeave() {
      unobserveBackdropCutout('search-suggest');
    },
    onSearchEnter() {
      if (
        this.showSuggestPanel &&
        this.suggestActiveIdx >= 0 &&
        this.flatSuggestions[this.suggestActiveIdx]
      ) {
        this.selectSuggestion(this.flatSuggestions[this.suggestActiveIdx]);
        return;
      }
      this.doSearch();
    },
    selectSuggestion(item) {
      if (!item) return;
      this.suggestOpen = false;
      this.suggestActiveIdx = -1;
      this.$refs.searchInput?.blur();
      if (item.kind === 'song') {
        this.player?.addTrackToPlayNext(item.id, true);
      } else if (item.kind === 'artist') {
        this.$router.push(`/artist/${item.id}`);
      } else if (item.kind === 'album') {
        this.$router.push(`/album/${item.id}`);
      } else if (item.kind === 'playlist') {
        this.$router.push(`/playlist/${item.id}`);
      }
    },
    doSearch() {
      const kw = String(this.keywords || '').trim();
      if (!kw) return;
      this.suggestOpen = false;
      this.suggestActiveIdx = -1;
      if (this.$route.name === 'search' && this.$route.params.keywords === kw) {
        return;
      }
      this.$router.push({
        name: 'search',
        params: { keywords: kw },
      });
    },
    toggleDownloadDrawer() {
      this.$store.commit('toggleDownloadDrawer');
    },
    showUserProfileMenu(e) {
      const rect = e.currentTarget?.getBoundingClientRect?.();
      if (rect) {
        this.$refs.userProfileMenu.openMenu({
          x: Math.round(rect.left),
          y: Math.round(rect.bottom + 8),
          preventDefault() {},
        });
      } else {
        this.$refs.userProfileMenu.openMenu(e);
      }
    },
    logout() {
      if (!confirm('确定要退出登录吗？')) return;
      doLogout();
      this.$router.push({ name: 'home' });
    },
    toSettings() {
      this.$router.push({ name: 'settings' });
    },
    toGitHub() {
      window.open('https://github.com/Saki201/YesPlayMusic-T');
    },
    toLogin() {
      if (process.env.IS_ELECTRON === true) {
        this.$router.push({ name: 'loginAccount' });
      } else {
        this.$router.push({ name: 'login' });
      }
    },
  },
};
</script>

<style lang="scss" scoped>
nav {
  position: fixed;
  top: 0;
  right: 0;
  left: 0;
  display: grid;
  grid-template-columns: 1fr auto 1fr;
  align-items: center;
  height: 64px;
  padding: 0;
  background-color: var(--color-navbar-bg);
  border-bottom: 1px solid rgba(128, 128, 128, 0.08);
  z-index: 100;
  -webkit-app-region: drag;
}

nav.has-win-controls .right-part {
  padding-right: 0;
}

.win-controls {
  display: flex;
  align-items: center;
  height: 64px;
  margin-left: 14px;
  -webkit-app-region: no-drag;
  --hover: rgba(128, 128, 128, 0.16);
  --active: rgba(128, 128, 128, 0.28);

  .win-btn {
    width: 46px;
    height: 100%;
    display: flex;
    align-items: center;
    justify-content: center;
    font-size: 14px;
    color: var(--color-text);
    transition: background 0.12s;
    user-select: none;

    &:hover {
      background: var(--hover);
    }
    &:active {
      background: var(--active);
    }
    &.close {
      &:hover {
        background: #c42b1c;
        color: #ffffff;
      }
      &:active {
        background: #a52417;
        color: #ffffff;
      }
    }
  }
}

.fullscreen-button {
  position: absolute;
  left: 18px;
  top: 50%;
  transform: translateY(-50%);
  -webkit-app-region: no-drag;
  .svg-icon {
    height: 20px;
    width: 20px;
    pointer-events: none;
  }
}

.navigation-buttons {
  justify-self: start;
  display: flex;
  align-items: center;
  padding-left: 10vw;
  .svg-icon {
    height: 24px;
    width: 24px;
  }
  button {
    -webkit-app-region: no-drag;
  }
}
@media (max-width: 1336px) {
  .navigation-buttons {
    padding-left: max(5vw, 68px);
  }
}

@media (max-width: 1049px) {
  .navigation-buttons .dock-toggle {
    display: none;
  }
}
@media (min-width: 1050px) {
  nav:has(.dock-toggle) {
    .navigation-buttons {
      padding-left: 64px;
    }
    .navigation-links.dock-active {
      visibility: hidden;
      pointer-events: none;
    }
    .right-part {
      padding-right: 20px;
    }
    &.has-win-controls .right-part {
      padding-right: 0;
    }
  }
}
.navigation-links {
  justify-self: center;
  display: flex;
  justify-content: center;
  text-transform: uppercase;
  user-select: none;
  a {
    -webkit-app-region: no-drag;
    font-size: 18px;
    font-weight: 700;
    text-decoration: none;
    outline: none;
    border-radius: 6px;
    padding: 6px 10px;
    color: var(--color-text);
    -webkit-user-drag: none;
    margin: {
      right: 12px;
      left: 12px;
    }
    &:hover {
      background: var(--color-secondary-bg-for-transparent);
    }
    &:focus-visible {
      box-shadow: 0 0 0 2px var(--color-primary-bg-for-transparent);
    }
    &:active {
      opacity: 0.78;
    }
  }
  a.active {
    color: var(--color-primary);
  }
}

.search {
  .svg-icon {
    height: 18px;
    width: 18px;
  }
}

.search-box {
  position: relative;
  display: flex;
  justify-content: flex-end;
  -webkit-app-region: no-drag;

  .container {
    display: flex;
    align-items: center;
    height: 32px;
    background: var(--color-secondary-bg-for-transparent);
    border-radius: 8px;
    width: clamp(140px, 14vw, 200px);
  }

  .search-suggest-panel {
    position: absolute;
    top: calc(100% + 8px);
    right: 0;
    width: 320px;
    max-height: 440px;
    overflow-y: auto;
    padding: 6px;
    border-radius: 12px;
    background: var(--color-popup-bg, var(--color-drawer-bg));
    border: 1px solid var(--color-popup-border, rgba(128, 128, 128, 0.16));
    box-shadow:
      inset 0 1px 0 var(--color-popup-highlight, rgba(255, 255, 255, 0.45)),
      var(--color-popup-shadow, 0 12px 32px rgba(0, 0, 0, 0.18));
    backdrop-filter: var(--popup-backdrop-filter, blur(20px) saturate(165%));
    z-index: 300;
    color: var(--color-text);
    text-align: left;

    &::-webkit-scrollbar {
      width: 5px;
    }
    &::-webkit-scrollbar-track {
      background: transparent;
      border: none;
    }
    &::-webkit-scrollbar-thumb {
      border-radius: 999px;
      background: rgba(128, 128, 128, 0.3);
    }
  }

  .suggest-search-all {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 8px 10px;
    border-radius: 8px;
    font-size: 13px;
    cursor: pointer;
    .svg-icon {
      margin: 0;
      opacity: 0.6;
      flex-shrink: 0;
    }
    .suggest-label {
      overflow: hidden;
      text-overflow: ellipsis;
      white-space: nowrap;
    }
    &.highlighted {
      background: var(--color-primary-bg-for-transparent);
      color: var(--color-primary);
    }
  }

  .suggest-group {
    margin-top: 4px;
    padding-top: 4px;
    border-top: 1px solid rgba(128, 128, 128, 0.1);
  }

  .suggest-group-title {
    padding: 4px 10px 2px;
    font-size: 11px;
    font-weight: 700;
    opacity: 0.55;
    letter-spacing: 0.04em;
  }

  .suggest-item {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 7px 10px;
    border-radius: 8px;
    cursor: pointer;
    transition: background-color 0.12s;
    &.highlighted {
      background: var(--color-primary-bg-for-transparent);
      .suggest-name {
        color: var(--color-primary);
      }
      .suggest-badge {
        opacity: 1;
      }
    }
  }

  .suggest-thumb {
    width: 30px;
    height: 30px;
    border-radius: 5px;
    object-fit: cover;
    flex-shrink: 0;
    &.round {
      border-radius: 50%;
    }
  }

  .suggest-meta {
    flex: 1;
    min-width: 0;
  }

  .suggest-name {
    font-size: 13px;
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .suggest-sub {
    font-size: 11px;
    opacity: 0.62;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .suggest-badge {
    font-size: 11px;
    font-weight: 600;
    padding: 2px 7px;
    border-radius: 999px;
    background: var(--color-primary-bg-for-transparent);
    color: var(--color-primary);
    opacity: 0.65;
    flex-shrink: 0;
  }

  .suggest-empty {
    padding: 12px;
    text-align: center;
    font-size: 12px;
    opacity: 0.55;
  }

  .suggest-fade-enter-active,
  .suggest-fade-leave-active {
    transition: opacity 0.12s ease;
  }
  .suggest-fade-enter-from,
  .suggest-fade-leave-to {
    opacity: 0;
  }

  .svg-icon {
    height: 15px;
    width: 15px;
    color: var(--color-text);
    opacity: 0.28;
    margin: {
      left: 8px;
      right: 4px;
    }
  }

  input {
    font-size: 16px;
    border: none;
    background: transparent;
    width: 96%;
    font-weight: 600;
    margin-top: -1px;
    color: var(--color-text);
  }

  .active {
    background: var(--color-primary-bg-for-transparent);
    input,
    .svg-icon {
      opacity: 1;
      color: var(--color-primary);
    }
  }
}

[data-theme='dark'] {
  .search-box {
    .active {
      input,
      .svg-icon {
        color: var(--color-text);
      }
    }
  }
}

.right-part {
  justify-self: end;
  display: flex;
  align-items: center;
  justify-content: flex-end;
  padding-right: 10vw;
  .download-nav-btn {
    position: relative;
    width: 32px;
    height: 32px;
    margin-left: 10px;
    border-radius: 8px;
    background: transparent;
    color: var(--color-text);
    display: inline-flex;
    align-items: center;
    justify-content: center;
    cursor: pointer;
    -webkit-app-region: no-drag;
    opacity: 0.72;
    transition:
      background 0.16s,
      color 0.16s,
      opacity 0.16s;
    .svg-icon {
      width: 16px;
      height: 16px;
    }
    &:hover,
    &.active {
      opacity: 1;
      background: var(--color-secondary-bg-for-transparent);
      color: var(--color-primary);
    }
    &.has-active {
      opacity: 1;
      color: var(--color-primary);
    }
    .dl-badge {
      position: absolute;
      top: 1px;
      right: 0;
      min-width: 15px;
      height: 15px;
      padding: 0 4px;
      border-radius: 999px;
      background: var(--color-primary);
      color: #fff;
      font-size: 9px;
      font-weight: 700;
      line-height: 15px;
      text-align: center;
      box-shadow: 0 1px 4px rgba(0, 0, 0, 0.25);
    }
  }
  .avatar {
    user-select: none;
    height: 30px;
    margin-left: 12px;
    vertical-align: -7px;
    border-radius: 50%;
    cursor: pointer;
    -webkit-app-region: no-drag;
    -webkit-user-drag: none;
    &:hover {
      filter: brightness(80%);
    }
  }
  .search-button {
    display: none;
    -webkit-app-region: no-drag;
  }
}
@media (max-width: 1336px) {
  .right-part {
    padding-right: 5vw;
  }
}
</style>
