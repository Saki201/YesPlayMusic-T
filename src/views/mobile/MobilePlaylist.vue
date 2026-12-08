<template>
  <div class="mobile-playlist">
    <!-- 顶部柔和封面弥散光晕 -->
    <header class="pl-hero">
      <div
        v-if="coverUrl"
        class="hero-aura"
        :style="{ backgroundImage: `url(${coverAuraUrl})` }"
        aria-hidden="true"
      ></div>
      <div class="hero-aura-fade" aria-hidden="true"></div>

      <div class="hero-content">
        <div class="cover-frame">
          <img
            v-if="coverUrl"
            decoding="async"
            :src="coverUrl"
            loading="eager"
            alt=""
          />
          <div v-else class="cover-fallback">♪</div>
        </div>

        <h1 class="pl-title">{{ displayTitle }}</h1>

        <div class="pl-creator">
          <img
            v-if="playlist.creator?.avatarUrl"
            decoding="async"
            :src="avatarUrl"
            class="creator-avatar"
            alt=""
          />
          <span class="creator-name">{{
            playlist.creator?.nickname || (isLikedRoute ? '我的收藏' : '')
          }}</span>
          <span v-if="totalTrackCount" class="pl-count">
            · {{ totalTrackCount }} 首歌曲
          </span>
        </div>

        <p
          v-if="playlist.description"
          class="pl-desc-preview"
          @click="openDescSheet"
        >
          {{ playlist.description }}
        </p>

        <!-- 单行黄金操作区：播放 + 随机 + 圆形无框收藏 -->
        <div class="action-pair" :class="{ 'has-fav': canSubscribe }">
          <button
            class="pair-btn primary"
            :disabled="!tracks.length"
            @click="playAll(false)"
          >
            <svg viewBox="0 0 24 24" fill="currentColor" class="btn-ico">
              <path
                d="M7.4 5.1c0-1.15 1.24-1.88 2.24-1.29l10.8 6.28c.98.57.98 2.01 0 2.58l-10.8 6.28c-1 .59-2.24-.14-2.24-1.29V5.1z"
              />
            </svg>
            <span>播放全部</span>
          </button>
          <button
            class="pair-btn secondary"
            :disabled="!tracks.length"
            @click="playAll(true)"
          >
            <svg
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="2"
              stroke-linecap="round"
              stroke-linejoin="round"
              class="btn-ico"
            >
              <path d="M16 3h5v5" />
              <path d="M4 20 21 3" />
              <path d="M21 16v5h-5" />
              <path d="M15 15 21 21" />
              <path d="M4 4 9 9" />
            </svg>
            <span>随机</span>
          </button>
          <button
            v-if="canSubscribe"
            class="fav-circle-btn"
            :class="{ active: playlist.subscribed }"
            :aria-label="playlist.subscribed ? '取消收藏歌单' : '收藏歌单'"
            @click="toggleSubscribe"
          >
            <svg
              v-if="playlist.subscribed"
              viewBox="0 0 24 24"
              fill="currentColor"
              class="btn-ico"
            >
              <path
                d="M12 20.6c-.34 0-.68-.12-.96-.35C7.18 17.04 3.5 13.78 3.5 9.35 3.5 6.46 5.74 4.3 8.5 4.3c1.54 0 2.98.72 3.5 1.85.52-1.13 1.96-1.85 3.5-1.85 2.76 0 5 2.16 5 5.05 0 4.43-3.68 7.69-7.54 10.9-.28.23-.62.35-.96.35z"
              />
            </svg>
            <svg
              v-else
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="1.95"
              stroke-linecap="round"
              stroke-linejoin="round"
              class="btn-ico"
            >
              <path
                d="M12 20.2c-.3 0-.6-.11-.85-.32C7.42 16.78 4 13.66 4 9.4 4 6.82 6 4.8 8.55 4.8c1.56 0 2.9.8 3.45 2.02.55-1.22 1.89-2.02 3.45-2.02C18 4.8 20 6.82 20 9.4c0 4.26-3.42 7.38-7.15 10.48-.25.21-.55.32-.85.32z"
              />
            </svg>
          </button>
        </div>
      </div>
    </header>

    <div class="pl-body">
      <!-- 列表轻量工具栏（筛选与排序无框收束于列表头右侧，解放首屏留白） -->
      <div v-if="tracks.length" class="pl-list-bar">
        <span class="pl-list-meta">{{ displayedTracks.length }} 首曲目</span>
        <div class="pl-list-tools">
          <button
            v-if="displayedTracks.length"
            class="pl-tool-btn text-tool"
            :class="{ active: selectionMode }"
            aria-label="多选歌曲"
            @click="toggleSelectionMode"
          >
            <span>{{ selectionMode ? '完成' : '多选' }}</span>
          </button>
          <button
            class="pl-tool-btn"
            :class="{ active: showFilterBar }"
            aria-label="歌单内筛选"
            @click="toggleFilterBar"
          >
            <svg
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="1.95"
              stroke-linecap="round"
            >
              <circle cx="11" cy="11" r="7" />
              <path d="m20 20-3.5-3.5" />
            </svg>
          </button>
          <button
            class="pl-tool-btn text-tool"
            :class="{ active: sortMode !== 'default' }"
            aria-label="排序方式"
            @click="openSortSheet"
          >
            <span>{{ currentSortLabel }}</span>
          </button>
        </div>
      </div>

      <!-- 按需展开的歌单内搜索条 -->
      <div v-if="showFilterBar" class="inline-filter-bar">
        <input
          ref="filterInput"
          v-model="filterQuery"
          type="search"
          placeholder="筛选歌单内歌曲、艺人或专辑"
        />
        <button v-if="filterQuery" class="clear-x" @click="filterQuery = ''">
          ✕
        </button>
      </div>

      <div v-if="loading && !tracks.length" class="loading-state">
        正在加载歌单曲目…
      </div>

      <div
        v-else-if="displayedTracks.length"
        ref="trackRows"
        class="track-rows"
        :style="virtualPadding"
      >
        <div
          v-for="(track, idx) in visibleTracks"
          :key="track.id"
          class="track-row"
          :class="{
            playing: isPlayingTrack(track.id),
            selecting: selectionMode,
            selected: selectionMode && isTrackSelected(track),
            'is-last-row': firstTrackIndex + idx === displayedTracks.length - 1,
          }"
          @click="onRowClick(track)"
        >
          <span
            v-if="selectionMode"
            class="m-check"
            :class="{
              checked: isTrackSelected(track),
              disabled: !isTrackSelectable(track),
            }"
          >
            <svg
              v-if="isTrackSelected(track)"
              viewBox="0 0 16 16"
              fill="none"
              stroke="currentColor"
              stroke-width="2.3"
              stroke-linecap="round"
              stroke-linejoin="round"
            >
              <path d="M3.5 8.2 6.6 11.3 12.5 5" />
            </svg>
          </span>
          <div class="row-cover">
            <img
              decoding="async"
              :src="trackCoverOf(track)"
              loading="lazy"
              alt=""
            />
            <div v-if="isPlayingTrack(track.id)" class="m-eq-cover-mask">
              <span
                class="m-eq-bars"
                :class="{ paused: !player.playing }"
                aria-hidden="true"
                ><i></i><i></i><i></i
              ></span>
            </div>
          </div>
          <div class="row-info">
            <div class="row-title">
              {{ track.name }}
              <span v-if="subtitleOf(track)" class="row-sub-tag"
                >({{ subtitleOf(track) }})</span
              >
            </div>
            <div class="row-sub">{{ artistAlbumOf(track) }}</div>
          </div>
          <button
            v-if="!selectionMode"
            class="row-more-btn"
            aria-label="歌曲操作"
            @click.stop="openTrackSheet(track)"
          >
            <svg viewBox="0 0 24 24" fill="currentColor">
              <circle cx="12" cy="5.5" r="1.6" />
              <circle cx="12" cy="12" r="1.6" />
              <circle cx="12" cy="18.5" r="1.6" />
            </svg>
          </button>
        </div>
      </div>

      <div v-else class="empty-state">
        {{ filterQuery ? '没有匹配的歌曲' : '歌单暂无歌曲' }}
      </div>

      <div v-if="hasMoreTracks && !filterQuery" class="load-more-wrap">
        <button
          class="load-more-btn"
          :disabled="loadingMore"
          @click="loadMoreTracks"
        >
          {{
            loadingMore
              ? '加载中…'
              : `加载更多歌曲（已显示 ${tracks.length} / ${totalTrackCount}）`
          }}
        </button>
      </div>
    </div>

    <!-- 歌单简介底部抽屉 -->
    <teleport to="body">
      <transition name="sheet-fade">
        <div
          v-if="showDescSheet"
          class="bottom-sheet-mask"
          @click.self="closeDescSheet"
        >
          <div class="bottom-sheet desc-sheet">
            <div class="sheet-grab" @click="closeDescSheet"></div>
            <div class="sheet-header">
              <div class="sheet-title-group">
                <span class="sheet-kicker">PLAYLIST NOTES</span>
                <h3>{{ displayTitle }}</h3>
              </div>
              <button
                class="sheet-close"
                aria-label="关闭"
                @click="closeDescSheet"
              >
                ✕
              </button>
            </div>
            <div class="desc-sheet-body">
              <p v-for="(para, i) in descParagraphs" :key="i">{{ para }}</p>
            </div>
          </div>
        </div>
      </transition>
    </teleport>

    <!-- 排序底部抽屉 -->
    <teleport to="body">
      <transition name="sheet-fade">
        <div
          v-if="showSortSheet"
          class="bottom-sheet-mask"
          @click.self="closeSortSheet"
        >
          <div class="bottom-sheet action-sheet">
            <div class="sheet-grab" @click="closeSortSheet"></div>
            <div class="sheet-mini-title">排序方式</div>
            <div class="action-list">
              <button
                v-for="opt in sortOptions"
                :key="opt.id"
                class="action-item"
                :class="{ selected: sortMode === opt.id }"
                @click="selectSort(opt.id)"
              >
                <span>{{ opt.label }}</span>
                <span v-if="sortMode === opt.id" class="check-mark">✓</span>
              </button>
            </div>
          </div>
        </div>
      </transition>
    </teleport>

    <!-- 歌曲操作底部抽屉 -->
    <teleport to="body">
      <transition name="sheet-fade">
        <div
          v-if="activeTrackMenu"
          class="bottom-sheet-mask"
          @click.self="closeTrackSheet"
        >
          <div class="bottom-sheet action-sheet">
            <div class="sheet-grab" @click="closeTrackSheet"></div>
            <div class="action-track-head">
              <img
                decoding="async"
                :src="trackCoverOf(activeTrackMenu)"
                alt=""
              />
              <div class="at-meta">
                <div class="at-name">{{ activeTrackMenu.name }}</div>
                <div class="at-sub">{{ artistAlbumOf(activeTrackMenu) }}</div>
              </div>
            </div>
            <div class="action-list">
              <button
                class="action-item"
                @click="playNextTrack(activeTrackMenu)"
              >
                <span>下一首播放</span>
              </button>
              <button
                class="action-item"
                @click="toggleLikeTrack(activeTrackMenu)"
              >
                <span>{{
                  isTrackLiked(activeTrackMenu.id) ? '取消喜欢' : '添加到我喜欢'
                }}</span>
              </button>
              <button
                class="action-item"
                @click="addTrackToPlaylist(activeTrackMenu)"
              >
                <span>收藏到歌单</span>
              </button>
              <button
                v-if="isTauri"
                class="action-item"
                @click="downloadSingleTrack(activeTrackMenu)"
              >
                <span>加入下载队列（按本歌单分目录）</span>
              </button>
              <button
                v-if="activeTrackMenu.ar?.[0]?.id"
                class="action-item"
                @click="goArtistFromSheet(activeTrackMenu.ar[0].id)"
              >
                <span>查看艺人：{{ activeTrackMenu.ar[0].name }}</span>
              </button>
              <button
                v-if="activeTrackMenu.al?.id"
                class="action-item"
                @click="goAlbumFromSheet(activeTrackMenu.al.id)"
              >
                <span>查看专辑：{{ activeTrackMenu.al.name }}</span>
              </button>
            </div>
          </div>
        </div>
      </transition>
    </teleport>

    <MultiSelectBar
      :show="selectionMode"
      :selected-count="selectedTrackObjects.length"
      :total-count="downloadableDisplayedTracks.length"
      :all-selected="allDisplayedSelected"
      :can-download="isTauri"
      :can-add-to-playlist="true"
      :can-remove-from-playlist="canRemoveFromCurrentPlaylist"
      :removing="removingSelected"
      @select-all="selectAllDisplayed"
      @clear="clearSelection"
      @add-to-playlist="addSelectedToPlaylist"
      @remove-from-playlist="removeSelectedFromPlaylist"
      @download="downloadSelectedTracks"
      @cancel="exitSelectionMode"
    />
  </div>
</template>

<script>
import { mapState, mapMutations, mapActions } from 'vuex';
import {
  addOrRemoveTrackFromPlaylist,
  getPlaylistDetail,
  subscribePlaylist,
} from '@/api/playlist';
import { getTrackDetail } from '@/api/track';
import { freezeTracks, getTrackSubTitle, trackCollator } from '@/utils/common';
import { getVirtualRows, virtualRowPadding } from '@/utils/virtualRows';
import { isAccountLoggedIn } from '@/utils/auth';
import { mobileState, setMobileHeader, triggerHaptic } from '@/utils/mobile';
import locale from '@/locale';
import MultiSelectBar from '@/components/MultiSelectBar.vue';
import {
  enqueueDownloadBatch,
  isDownloadableTrack,
  openAddTracksToPlaylistModal,
  openBatchDownloadModal,
} from '@/utils/downloadClient';

const TRACK_ROW_HEIGHT = 60;

export default {
  name: 'MobilePlaylist',
  components: { MultiSelectBar },
  data() {
    return {
      loading: true,
      loadingMore: false,
      playlist: {},
      tracks: [],
      showFilterBar: false,
      filterQuery: '',
      appliedFilterQuery: '',
      virtualStart: 0,
      virtualEnd: 24,
      sortMode: 'default',
      showDescSheet: false,
      showSortSheet: false,
      activeTrackMenu: null,
      loadSeq: 0,
      selectionMode: false,
      selectedTrackIds: [],
      removingSelected: false,
    };
  },
  computed: {
    ...mapState(['player', 'data', 'liked', 'settings']),
    isTauri() {
      return process.env.IS_TAURI === true;
    },
    isLikedRoute() {
      return this.$route.name === 'likedSongs';
    },
    resolvedId() {
      if (this.isLikedRoute) {
        return (
          this.data?.likedSongPlaylistID || this.liked?.playlists?.[0]?.id || ''
        );
      }
      return this.$route.params.id || '';
    },
    displayTitle() {
      if (this.isLikedRoute) return this.playlist?.name || '我喜欢的音乐';
      return this.playlist?.name || '歌单';
    },
    coverUrl() {
      const raw =
        this.playlist?.coverImgUrl || this.tracks[0]?.al?.picUrl || '';
      if (!raw) return '';
      if (raw.startsWith('/')) return raw;
      return `${raw.replace(/^http:/, 'https:')}?param=512y512`;
    },
    coverAuraUrl() {
      return this.coverUrl.replace('?param=512y512', '?param=64y64');
    },
    avatarUrl() {
      const raw = this.playlist?.creator?.avatarUrl || '';
      if (!raw) return '';
      if (raw.startsWith('/')) return raw;
      return `${raw.replace(/^http:/, 'https:')}?param=64y64`;
    },
    totalTrackCount() {
      return (
        this.playlist?.trackIds?.length ||
        this.playlist?.trackCount ||
        this.tracks.length
      );
    },
    hasMoreTracks() {
      const allIds = this.playlist?.trackIds || [];
      return allIds.length > this.tracks.length;
    },
    canSubscribe() {
      if (this.isLikedRoute) return false;
      const uid = this.data?.user?.userId;
      if (uid && this.playlist?.creator?.userId === uid) return false;
      return Boolean(this.playlist?.id);
    },
    canRemoveFromCurrentPlaylist() {
      const uid = this.data?.user?.userId;
      return (
        isAccountLoggedIn() &&
        Boolean(uid) &&
        Boolean(this.playlist?.id) &&
        this.playlist?.creator?.userId === uid
      );
    },
    sortOptions() {
      return [
        { id: 'default', label: '默认排序' },
        { id: 'name', label: '按歌名排序' },
        { id: 'artist', label: '按艺人排序' },
        { id: 'duration', label: '按时长排序' },
      ];
    },
    currentSortLabel() {
      return (
        this.sortOptions.find(s => s.id === this.sortMode)?.label || '排序'
      );
    },
    displayedTracks() {
      const q = this.appliedFilterQuery.trim().toLowerCase();
      let list = this.tracks;
      if (q) {
        list = list.filter(t => {
          const name = String(t?.name || '').toLowerCase();
          const ar = (t?.ar || [])
            .map(a => a?.name || '')
            .join(' ')
            .toLowerCase();
          const al = String(t?.al?.name || '').toLowerCase();
          return name.includes(q) || ar.includes(q) || al.includes(q);
        });
      }
      if (this.sortMode === 'default') return list;
      return list.slice().sort((a, b) => {
        if (this.sortMode === 'name') {
          return trackCollator.compare(a?.name || '', b?.name || '');
        }
        if (this.sortMode === 'artist') {
          return trackCollator.compare(
            a?.ar?.[0]?.name || '',
            b?.ar?.[0]?.name || ''
          );
        }
        return (b?.dt || 0) - (a?.dt || 0);
      });
    },
    virtualRows() {
      return mobileState.isMobile && this.displayedTracks.length > 80;
    },
    visibleTracks() {
      return this.virtualRows
        ? this.displayedTracks.slice(this.virtualStart, this.virtualEnd)
        : this.displayedTracks;
    },
    firstTrackIndex() {
      return this.virtualRows ? this.virtualStart : 0;
    },
    virtualPadding() {
      if (!this.virtualRows) return undefined;
      const count = this.displayedTracks.length;
      return virtualRowPadding(
        Math.min(this.virtualStart, count),
        Math.min(this.virtualEnd, count),
        count,
        TRACK_ROW_HEIGHT
      );
    },
    descParagraphs() {
      const raw = String(this.playlist?.description || '').trim();
      if (!raw) return ['暂无歌单简介'];
      return raw
        .split(/\n+/)
        .map(s => s.trim())
        .filter(Boolean);
    },
    selectedIdSet() {
      return new Set((this.selectedTrackIds || []).map(String));
    },
    downloadableDisplayedTracks() {
      return this.displayedTracks.filter(isDownloadableTrack);
    },
    selectedTrackObjects() {
      if (!this.selectedIdSet.size) return [];
      return this.tracks.filter(
        t => isDownloadableTrack(t) && this.selectedIdSet.has(String(t.id))
      );
    },
    allDisplayedSelected() {
      if (!this.downloadableDisplayedTracks.length) return false;
      return this.downloadableDisplayedTracks.every(t =>
        this.selectedIdSet.has(String(t.id))
      );
    },
  },
  watch: {
    filterQuery(query) {
      clearTimeout(this.filterTimer);
      if (!query) {
        this.applyTrackFilter(query);
        return;
      }
      this.filterTimer = setTimeout(() => this.applyTrackFilter(query), 160);
    },
    displayedTracks() {
      this.$nextTick(this.updateTrackWindow);
    },
    sortMode() {
      this.resetTrackScroll();
    },
    resolvedId: {
      immediate: true,
      handler(id) {
        if (id) this.loadPlaylist(id);
      },
    },
  },
  mounted() {
    this.attachTrackScroller();
    setMobileHeader({
      immersive: true,
      lightOnHero: false,
      scrolled: false,
      title: this.displayTitle,
    });
  },
  activated() {
    this.attachTrackScroller();
  },
  deactivated() {
    this.detachTrackScroller();
  },
  beforeUnmount() {
    this.detachTrackScroller();
    clearTimeout(this.filterTimer);
    this.exitSelectionMode();
    this.clearOverlayRegistration();
    setMobileHeader({
      immersive: false,
      lightOnHero: false,
      scrolled: false,
      title: '',
    });
  },
  methods: {
    ...mapMutations(['updateModal']),
    ...mapActions(['showToast', 'likeATrack']),
    attachTrackScroller() {
      const host = this.$el.closest('.tab-scroller');
      if (!host || host === this.trackScrollHost) return;
      this.trackScrollHost = host;
      host.addEventListener('scroll', this.scheduleTrackWindow, {
        passive: true,
      });
      window.addEventListener('resize', this.scheduleTrackWindow);
      this.updateTrackWindow();
    },
    detachTrackScroller() {
      this.trackScrollHost?.removeEventListener(
        'scroll',
        this.scheduleTrackWindow
      );
      window.removeEventListener('resize', this.scheduleTrackWindow);
      this.trackScrollHost = null;
      cancelAnimationFrame(this.trackWindowFrame);
      this.trackWindowFrame = 0;
    },
    scheduleTrackWindow() {
      if (!this.virtualRows || this.trackWindowFrame) return;
      this.trackWindowFrame = requestAnimationFrame(() => {
        this.trackWindowFrame = 0;
        this.updateTrackWindow();
      });
    },
    updateTrackWindow() {
      const host = this.trackScrollHost;
      const rows = this.$refs.trackRows;
      if (!this.virtualRows || !host || !rows) return;
      const top =
        host.getBoundingClientRect().top - rows.getBoundingClientRect().top;
      const { start, end } = getVirtualRows(
        this.displayedTracks.length,
        TRACK_ROW_HEIGHT,
        host.clientHeight,
        top
      );
      this.virtualStart = start;
      this.virtualEnd = end;
    },
    resetTrackScroll() {
      const host = this.trackScrollHost;
      const rows = this.$refs.trackRows;
      if (!host || !rows) return;
      const offset =
        rows.getBoundingClientRect().top - host.getBoundingClientRect().top;
      if (offset < 0) host.scrollTop += offset;
    },
    applyTrackFilter(query) {
      if (query === this.appliedFilterQuery) return;
      this.resetTrackScroll();
      this.appliedFilterQuery = query;
    },
    clearOverlayRegistration() {
      if (
        mobileState.closeTopOverlay === this.closeDescSheet ||
        mobileState.closeTopOverlay === this.closeSortSheet ||
        mobileState.closeTopOverlay === this.closeTrackSheet ||
        mobileState.closeTopOverlay === this.exitSelectionMode
      ) {
        mobileState.closeTopOverlay = null;
      }
    },
    loadPlaylist(id) {
      const seq = ++this.loadSeq;
      this.loading = true;
      this.exitSelectionMode();
      this.showFilterBar = false;
      this.filterQuery = '';
      this.sortMode = 'default';
      this.closeDescSheet();
      this.closeSortSheet();
      this.closeTrackSheet();

      setMobileHeader({
        immersive: true,
        lightOnHero: false,
        scrolled: false,
        title: '',
      });

      getPlaylistDetail(id, this.isLikedRoute)
        .then(data => {
          if (seq !== this.loadSeq) return;
          this.playlist = data?.playlist || {};
          this.tracks = freezeTracks(data?.playlist?.tracks);
          setMobileHeader({
            immersive: true,
            lightOnHero: false,
            title: this.displayTitle,
          });
        })
        .catch(() => {})
        .finally(() => {
          if (seq === this.loadSeq) this.loading = false;
        });
    },
    loadMoreTracks() {
      if (this.loadingMore || !this.hasMoreTracks) return;
      const allIds = (this.playlist?.trackIds || []).map(x => x.id);
      const nextSlice = allIds.slice(
        this.tracks.length,
        this.tracks.length + 100
      );
      if (!nextSlice.length) return;
      this.loadingMore = true;
      getTrackDetail(nextSlice.join(','))
        .then(res => {
          const extra = res?.songs || [];
          if (extra.length) {
            this.tracks = Object.freeze(
              this.tracks.concat(freezeTracks(extra))
            );
          }
        })
        .catch(() => {
          this.showToast('加载更多歌曲失败');
        })
        .finally(() => {
          this.loadingMore = false;
        });
    },
    trackCoverOf(track) {
      const raw = track?.al?.picUrl || '';
      if (!raw) return '';
      if (raw.startsWith('/')) return raw;
      return `${raw.replace(/^http:/, 'https:')}?param=120y120`;
    },
    subtitleOf(track) {
      return getTrackSubTitle(track, Boolean(this.settings?.subTitleDefault));
    },
    artistAlbumOf(track) {
      const ar = (track?.ar || [])
        .map(a => a?.name)
        .filter(Boolean)
        .join(' / ');
      const al = track?.al?.name || '';
      return al ? `${ar} · ${al}` : ar;
    },
    isPlayingTrack(id) {
      return String(this.player?.currentTrack?.id) === String(id);
    },
    isTrackLiked(id) {
      return (this.liked?.songs || []).includes(id);
    },
    playAll(shuffleMode) {
      const allIds =
        this.sortMode === 'default' &&
        !this.appliedFilterQuery &&
        this.playlist?.trackIds?.length
          ? this.playlist.trackIds.map(t => t.id)
          : this.displayedTracks.map(t => t.id);
      if (!allIds.length) return;
      triggerHaptic('medium');
      this.player.shuffle = Boolean(shuffleMode);
      this.player.replacePlaylist(
        allIds,
        this.playlist.id || this.resolvedId,
        'playlist',
        shuffleMode ? 'first' : allIds[0]
      );
    },
    playTrack(trackId) {
      const ids =
        this.sortMode === 'default' &&
        !this.appliedFilterQuery &&
        this.playlist?.trackIds?.length
          ? this.playlist.trackIds.map(t => t.id)
          : this.displayedTracks.map(t => t.id);
      if (!ids.length) return;
      triggerHaptic('light');
      this.player.replacePlaylist(
        ids,
        this.playlist.id || this.resolvedId,
        'playlist',
        trackId
      );
    },
    toggleSubscribe() {
      if (!isAccountLoggedIn()) {
        this.showToast(locale.t('toast.needToLogin'));
        return;
      }
      triggerHaptic('light');
      const next = !this.playlist.subscribed;
      subscribePlaylist({ id: this.playlist.id, t: next ? 1 : 2 })
        .then(res => {
          if (res?.code === 200) {
            this.playlist = { ...this.playlist, subscribed: next };
            this.showToast(next ? '已收藏歌单' : '已取消收藏');
          }
        })
        .catch(() => {
          this.showToast('操作失败');
        });
    },
    toggleFilterBar() {
      triggerHaptic('light');
      this.showFilterBar = !this.showFilterBar;
      if (this.showFilterBar) {
        this.$nextTick(() => this.$refs.filterInput?.focus());
      } else {
        this.filterQuery = '';
      }
    },
    openDescSheet() {
      triggerHaptic('light');
      this.showDescSheet = true;
      mobileState.closeTopOverlay = this.closeDescSheet;
    },
    closeDescSheet() {
      const wasOpen = this.showDescSheet;
      this.showDescSheet = false;
      if (mobileState.closeTopOverlay === this.closeDescSheet) {
        mobileState.closeTopOverlay = null;
      }
      return wasOpen;
    },
    openSortSheet() {
      triggerHaptic('light');
      this.showSortSheet = true;
      mobileState.closeTopOverlay = this.closeSortSheet;
    },
    closeSortSheet() {
      const wasOpen = this.showSortSheet;
      this.showSortSheet = false;
      if (mobileState.closeTopOverlay === this.closeSortSheet) {
        mobileState.closeTopOverlay = null;
      }
      return wasOpen;
    },
    selectSort(id) {
      triggerHaptic('light');
      this.sortMode = id;
      this.closeSortSheet();
    },
    openTrackSheet(track) {
      triggerHaptic('light');
      this.activeTrackMenu = track;
      mobileState.closeTopOverlay = this.closeTrackSheet;
    },
    closeTrackSheet() {
      const wasOpen = Boolean(this.activeTrackMenu);
      this.activeTrackMenu = null;
      if (mobileState.closeTopOverlay === this.closeTrackSheet) {
        mobileState.closeTopOverlay = null;
      }
      return wasOpen;
    },
    playNextTrack(track) {
      this.player.addTrackToPlayNext(track.id);
      this.showToast('已添加到下一首播放');
      this.closeTrackSheet();
    },
    isTrackSelectable(track) {
      return isDownloadableTrack(track);
    },
    isTrackSelected(track) {
      return Boolean(
        track?.id != null && this.selectedIdSet.has(String(track.id))
      );
    },
    toggleSelectionMode() {
      triggerHaptic('light');
      if (this.selectionMode) {
        this.exitSelectionMode();
      } else {
        this.selectionMode = true;
        mobileState.closeTopOverlay = this.exitSelectionMode;
      }
    },
    exitSelectionMode() {
      const wasActive = this.selectionMode;
      this.selectionMode = false;
      this.selectedTrackIds = [];
      if (mobileState.closeTopOverlay === this.exitSelectionMode) {
        mobileState.closeTopOverlay = null;
      }
      return wasActive;
    },
    onRowClick(track) {
      if (!this.selectionMode) {
        this.playTrack(track.id);
        return;
      }
      if (!this.isTrackSelectable(track)) {
        this.showToast('本地曲目不支持此批量操作');
        return;
      }
      triggerHaptic('light');
      const key = String(track.id);
      const next = new Set(this.selectedIdSet);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      this.selectedTrackIds = Array.from(next);
    },
    selectAllDisplayed() {
      triggerHaptic('light');
      const next = new Set(this.selectedIdSet);
      for (const t of this.downloadableDisplayedTracks) {
        next.add(String(t.id));
      }
      this.selectedTrackIds = Array.from(next);
    },
    clearSelection() {
      triggerHaptic('light');
      this.selectedTrackIds = [];
    },
    addSelectedToPlaylist() {
      if (!isAccountLoggedIn()) {
        this.showToast(locale.t('toast.needToLogin'));
        return;
      }
      if (!this.selectedTrackObjects.length) {
        this.showToast('请先勾选至少一首歌曲');
        return;
      }
      triggerHaptic('light');
      openAddTracksToPlaylistModal(
        this.selectedTrackObjects.map(t => t.id),
        { onSuccess: () => this.exitSelectionMode() }
      );
    },
    async removeSelectedFromPlaylist() {
      if (this.removingSelected) return;
      if (!isAccountLoggedIn()) {
        this.showToast(locale.t('toast.needToLogin'));
        return;
      }
      if (!this.canRemoveFromCurrentPlaylist) {
        this.showToast('只能从自己创建的歌单移除歌曲');
        return;
      }
      const targets = this.selectedTrackObjects;
      if (!targets.length) {
        this.showToast('请先勾选至少一首歌曲');
        return;
      }
      if (!confirm(`确定要从当前歌单移除已选的 ${targets.length} 首歌曲？`)) {
        return;
      }
      const ids = targets.map(t => String(t.id));
      const idSet = new Set(ids);
      this.removingSelected = true;
      try {
        const res = await addOrRemoveTrackFromPlaylist({
          op: 'del',
          pid: this.playlist.id,
          tracks: ids.join(','),
        });
        const code = res?.body?.code ?? res?.code;
        if (code !== 200) {
          this.showToast(
            res?.body?.message || res?.message || '移出当前歌单失败'
          );
          return;
        }
        this.tracks = this.tracks.filter(t => !idSet.has(String(t.id)));
        if (Array.isArray(this.playlist.trackIds)) {
          this.playlist.trackIds = this.playlist.trackIds.filter(
            x => !idSet.has(String(x.id))
          );
        }
        if (typeof this.playlist.trackCount === 'number') {
          this.playlist.trackCount = Math.max(
            0,
            this.playlist.trackCount - ids.length
          );
        }
        this.$store.dispatch('fetchLikedPlaylist');
        if (this.playlist.id === this.data?.likedSongPlaylistID) {
          this.$store.dispatch('fetchLikedSongs');
        }
        triggerHaptic('medium');
        this.showToast(`已从当前歌单移除 ${ids.length} 首歌曲`);
        this.exitSelectionMode();
      } catch (err) {
        this.showToast(
          err?.response?.data?.message || err?.message || '移出当前歌单失败'
        );
      } finally {
        this.removingSelected = false;
      }
    },
    downloadSelectedTracks() {
      if (!this.selectedTrackObjects.length) {
        this.showToast('请先勾选至少一首歌曲');
        return;
      }
      triggerHaptic('medium');
      openBatchDownloadModal(
        this.selectedTrackObjects,
        this.displayTitle || '歌单下载',
        { onSuccess: () => this.exitSelectionMode() }
      );
    },
    async downloadSingleTrack(track) {
      triggerHaptic('light');
      this.closeTrackSheet();
      const res = await enqueueDownloadBatch({
        tracks: [track],
        listName: this.displayTitle || '歌单下载',
      }).catch(err => {
        this.showToast(`加入下载队列失败：${err}`);
        return null;
      });
      if (res?.added > 0) this.showToast(`已加入下载队列：${track.name}`);
      else if (res?.skipped > 0)
        this.showToast(`已在下载队列中：${track.name}`);
    },
    toggleLikeTrack(track) {
      this.likeATrack(track.id);
      this.closeTrackSheet();
    },
    addTrackToPlaylist(track) {
      this.closeTrackSheet();
      if (!isAccountLoggedIn()) {
        this.showToast(locale.t('toast.needToLogin'));
        return;
      }
      openAddTracksToPlaylistModal([track.id]);
    },
    goArtistFromSheet(id) {
      this.closeTrackSheet();
      this.$router.push(`/artist/${id}`);
    },
    goAlbumFromSheet(id) {
      this.closeTrackSheet();
      this.$router.push(`/album/${id}`);
    },
  },
};
</script>

<style lang="scss" scoped>
.mobile-playlist {
  color: var(--color-text);
  user-select: none;
  -webkit-tap-highlight-color: transparent;
}

.pl-hero {
  position: relative;
  padding: calc(var(--safe-top, 0px) + 64px) 20px 16px;
  overflow: hidden;

  .hero-aura {
    position: absolute;
    top: -40px;
    left: -18%;
    right: -18%;
    height: 330px;
    background-size: cover;
    background-position: center;
    filter: blur(52px) saturate(145%);
    opacity: 0.3;
    -webkit-mask-image: linear-gradient(
      180deg,
      #000 0%,
      #000 42%,
      transparent 100%
    );
    mask-image: linear-gradient(180deg, #000 0%, #000 42%, transparent 100%);
    pointer-events: none;
  }

  .hero-aura-fade {
    position: absolute;
    inset: 0;
    background: linear-gradient(180deg, transparent 0%, var(--m-canvas) 74%);
    pointer-events: none;
  }

  .hero-content {
    position: relative;
    z-index: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
  }

  .cover-frame {
    width: 204px;
    height: 204px;
    border-radius: 12px;
    overflow: hidden;
    background: var(--m-surface-muted);
    border: 0.5px solid var(--m-cover-rim);
    box-shadow:
      0 22px 48px rgba(15, 23, 42, 0.2),
      0 4px 14px rgba(15, 23, 42, 0.08);

    img,
    .cover-fallback {
      width: 100%;
      height: 100%;
      object-fit: cover;
      display: block;
    }

    .cover-fallback {
      display: flex;
      align-items: center;
      justify-content: center;
      font-size: 46px;
      opacity: 0.35;
    }
  }

  .pl-title {
    margin: 18px 0 0;
    font-size: 21px;
    font-weight: 700;
    line-height: 1.28;
    letter-spacing: -0.025em;
    max-width: 100%;
  }

  .pl-creator {
    margin-top: 7px;
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 5px;
    font-size: 13px;
    font-weight: 500;
    color: var(--m-ink-secondary);

    .creator-avatar {
      width: 18px;
      height: 18px;
      border-radius: 50%;
      object-fit: cover;
    }
  }

  .pl-desc-preview {
    margin: 10px 0 0;
    max-width: 92%;
    font-size: 13px;
    line-height: 1.54;
    color: var(--m-ink-secondary);
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    overflow: hidden;
  }
}

.action-pair {
  width: 100%;
  margin-top: 20px;
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 10px;
  align-items: center;

  &.has-fav {
    grid-template-columns: 1fr 1fr 44px;
  }

  .pair-btn {
    height: 44px;
    border-radius: 13px;
    border: none;
    font-size: 14.5px;
    font-weight: 600;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 7px;
    transition: transform 0.14s ease;

    &:active {
      transform: scale(0.96);
    }

    .btn-ico {
      width: 16px;
      height: 16px;
    }

    &.primary {
      background: var(--m-accent);
      color: #ffffff;
    }

    &.secondary {
      background: var(--m-surface-muted);
      color: var(--m-accent);
    }
  }

  .fav-circle-btn {
    width: 44px;
    height: 44px;
    border-radius: 13px;
    border: none;
    background: var(--m-surface-muted);
    color: var(--m-ink-secondary);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 0;
    transition:
      transform 0.14s ease,
      color 0.14s ease,
      background 0.14s ease;

    .btn-ico {
      width: 19px;
      height: 19px;
    }

    &.active {
      background: var(--m-accent-soft);
      color: var(--m-accent);
    }

    &:active {
      transform: scale(0.92);
    }
  }
}

.pl-body {
  padding: 0 16px 16px;
}

.pl-list-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 2px 2px 6px;

  .pl-list-meta {
    font-size: 12.5px;
    font-weight: 500;
    color: var(--m-ink-secondary);
    font-variant-numeric: tabular-nums;
  }

  .pl-list-tools {
    display: flex;
    align-items: center;
    gap: 2px;
  }

  .pl-tool-btn {
    min-width: 40px;
    height: 36px;
    padding: 0 8px;
    border: none;
    border-radius: 999px;
    background: transparent;
    color: var(--m-ink-secondary);
    font-size: 12.5px;
    font-weight: 500;
    display: inline-flex;
    align-items: center;
    justify-content: center;

    svg {
      width: 16px;
      height: 16px;
    }

    &.active {
      color: var(--m-accent);
      font-weight: 600;
    }
  }
}

.inline-filter-bar {
  display: flex;
  align-items: center;
  gap: 8px;
  height: 40px;
  padding: 0 14px;
  margin-bottom: 10px;
  border-radius: 12px;
  background: var(--m-surface-muted);

  input {
    flex: 1;
    min-width: 0;
    border: none;
    background: transparent;
    color: var(--m-ink, var(--color-text));
    font-size: 14px;
    outline: none;
    user-select: text;
    &::placeholder {
      color: var(--m-ink-secondary);
    }
  }

  .clear-x {
    border: none;
    background: var(--m-surface);
    color: var(--m-ink-secondary);
    width: 22px;
    height: 22px;
    border-radius: 50%;
    font-size: 11px;
  }
}

.loading-state,
.empty-state {
  padding: 48px 16px;
  text-align: center;
  font-size: 13.5px;
  color: var(--m-ink-secondary);
}

html[data-mobile='true'] .track-rows .track-row {
  box-sizing: border-box;
  height: 60px;
}

.track-rows {
  display: flex;
  flex-direction: column;
}

.track-row {
  position: relative;
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 8px 2px;
  border-radius: 10px;

  &.selecting {
    padding-left: 6px;
    padding-right: 8px;
  }

  &.selected {
    background: var(--m-accent-soft);
  }

  .m-check {
    width: 20px;
    height: 20px;
    border-radius: 50%;
    border: 1.6px solid var(--m-ink-secondary);
    opacity: 0.65;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    color: #fff;
    transition:
      background 0.14s ease,
      border-color 0.14s ease,
      opacity 0.14s ease;
    svg {
      width: 12px;
      height: 12px;
    }
    &.checked {
      opacity: 1;
      border-color: var(--m-accent);
      background: var(--m-accent);
    }
    &.disabled {
      opacity: 0.22;
    }
  }

  &::after {
    content: '';
    position: absolute;
    left: 58px;
    right: 2px;
    bottom: 0;
    height: 0.5px;
    background: var(--m-hairline);
    pointer-events: none;
  }

  &.is-last-row::after {
    display: none;
  }

  &.playing {
    background: transparent;
    .row-title {
      color: var(--m-accent);
      font-weight: 600;
    }
  }

  &:active {
    opacity: 0.68;
  }

  .row-cover {
    position: relative;
    width: 44px;
    height: 44px;
    border-radius: 8px;
    overflow: hidden;
    flex-shrink: 0;
    background: var(--m-surface-muted);

    img {
      width: 100%;
      height: 100%;
      object-fit: cover;
      display: block;
    }
  }

  .row-info {
    flex: 1;
    min-width: 0;
  }

  .row-title {
    font-size: 15.5px;
    font-weight: 500;
    letter-spacing: -0.01em;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;

    .row-sub-tag {
      font-weight: 400;
      color: var(--m-ink-secondary);
      margin-left: 4px;
    }
  }

  .row-sub {
    margin-top: 2px;
    font-size: 12.5px;
    color: var(--m-ink-secondary);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .row-more-btn {
    width: 44px;
    height: 44px;
    margin-right: -10px;
    border: none;
    border-radius: 50%;
    background: transparent;
    color: var(--m-label-muted);
    display: flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;

    svg {
      width: 18px;
      height: 18px;
    }
  }
}

.load-more-wrap {
  margin-top: 18px;

  .load-more-btn {
    width: 100%;
    border: 0.5px solid var(--m-hairline);
    border-radius: 12px;
    padding: 11px;
    background: var(--m-surface);
    color: var(--color-text);
    font-size: 13px;
    font-weight: 600;
  }
}

/* ===== 底部抽屉 ===== */
.bottom-sheet-mask {
  position: fixed;
  inset: 0;
  z-index: 300;
  background: rgba(8, 10, 16, 0.48);
  display: flex;
  align-items: flex-end;
}

.bottom-sheet {
  width: 100%;
  background: var(--m-surface);
  color: var(--color-text);
  border-radius: 22px 22px 0 0;
  border-top: 0.5px solid var(--m-hairline);
  display: flex;
  flex-direction: column;
  padding-bottom: calc(var(--safe-bottom, 0px) + 12px);
  overflow: hidden;

  .sheet-grab {
    width: 36px;
    height: 4px;
    border-radius: 999px;
    background: rgba(128, 128, 128, 0.3);
    margin: 10px auto 6px;
    flex-shrink: 0;
  }
}

.desc-sheet {
  max-height: 76vh;

  .sheet-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 6px 20px 14px;
    border-bottom: 0.5px solid var(--m-hairline);

    .sheet-kicker {
      display: block;
      font-size: 10px;
      font-weight: 700;
      letter-spacing: 0.1em;
      color: var(--m-accent);
      margin-bottom: 2px;
    }

    h3 {
      margin: 0;
      font-size: 17px;
      font-weight: 800;
    }

    .sheet-close {
      width: 30px;
      height: 30px;
      border: none;
      border-radius: 50%;
      background: var(--m-surface-muted);
      color: var(--color-text);
      font-size: 13px;
    }
  }

  .desc-sheet-body {
    flex: 1;
    overflow-y: auto;
    padding: 18px 20px 24px;

    p {
      margin: 0 0 14px;
      font-size: 14.5px;
      line-height: 1.76;
      opacity: 0.86;
      user-select: text;
    }
  }
}

.sheet-mini-title {
  padding: 6px 20px 12px;
  font-size: 15px;
  font-weight: 800;
  border-bottom: 0.5px solid var(--m-hairline);
}

.action-sheet {
  .action-track-head {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 8px 20px 14px;
    border-bottom: 0.5px solid var(--m-hairline);

    img {
      width: 44px;
      height: 44px;
      border-radius: 8px;
      object-fit: cover;
      border: 0.5px solid var(--m-cover-rim);
      flex-shrink: 0;
    }

    .at-meta {
      min-width: 0;
      flex: 1;
    }

    .at-name {
      font-size: 15px;
      font-weight: 700;
      white-space: nowrap;
      overflow: hidden;
      text-overflow: ellipsis;
    }

    .at-sub {
      font-size: 12px;
      opacity: 0.54;
      margin-top: 2px;
      white-space: nowrap;
      overflow: hidden;
      text-overflow: ellipsis;
    }
  }

  .action-list {
    padding: 6px 12px;
    display: flex;
    flex-direction: column;
  }

  .action-item {
    border: none;
    background: transparent;
    color: var(--color-text);
    text-align: left;
    padding: 13px 12px;
    border-radius: 10px;
    font-size: 15px;
    font-weight: 600;
    display: flex;
    align-items: center;
    justify-content: space-between;

    &.selected {
      color: var(--m-accent);
    }

    .check-mark {
      font-weight: 800;
    }

    &:active {
      background: var(--m-surface-muted);
    }
  }
}

.sheet-fade-enter-active,
.sheet-fade-leave-active {
  transition: opacity 0.2s ease;
  .bottom-sheet {
    transition: transform 0.26s cubic-bezier(0.22, 1, 0.36, 1);
  }
}
.sheet-fade-enter-from,
.sheet-fade-leave-to {
  opacity: 0;
  .bottom-sheet {
    transform: translateY(100%);
  }
}
</style>
