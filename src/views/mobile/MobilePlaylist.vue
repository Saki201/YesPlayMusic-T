<template>
  <div class="mobile-playlist">
    <!-- 顶部柔和封面弥散光晕 -->
    <header class="pl-hero">
      <div
        v-if="coverUrl"
        class="hero-aura"
        :style="{ backgroundImage: `url(${coverUrl})` }"
        aria-hidden="true"
      ></div>
      <div class="hero-aura-fade" aria-hidden="true"></div>

      <div class="hero-content">
        <div class="cover-frame">
          <img v-if="coverUrl" :src="coverUrl" loading="eager" alt="" />
          <div v-else class="cover-fallback">♪</div>
        </div>

        <h1 class="pl-title">{{ displayTitle }}</h1>

        <div class="pl-creator">
          <img
            v-if="playlist.creator?.avatarUrl"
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

        <!-- 50/50 并排「播放」与「随机播放」双主按钮 -->
        <div class="action-pair">
          <button
            class="pair-btn primary"
            :disabled="!tracks.length"
            @click="playAll(false)"
          >
            <svg-icon icon-class="play" />
            <span>播放全部</span>
          </button>
          <button
            class="pair-btn secondary"
            :disabled="!tracks.length"
            @click="playAll(true)"
          >
            <svg-icon icon-class="shuffle" />
            <span>随机播放</span>
          </button>
        </div>

        <!-- 克制次级操作栏（收藏 / 展开筛选 / 排序） -->
        <div class="sub-actions">
          <button
            v-if="canSubscribe"
            class="sub-pill"
            :class="{ active: playlist.subscribed }"
            @click="toggleSubscribe"
          >
            <svg-icon
              :icon-class="playlist.subscribed ? 'heart-solid' : 'heart'"
            />
            <span>{{ playlist.subscribed ? '已收藏' : '收藏歌单' }}</span>
          </button>
          <button
            class="sub-pill"
            :class="{ active: showFilterBar }"
            @click="toggleFilterBar"
          >
            <svg
              class="mini-svg"
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="2"
              stroke-linecap="round"
            >
              <circle cx="11" cy="11" r="7" />
              <path d="m20 20-3.5-3.5" />
            </svg>
            <span>歌单内筛选</span>
          </button>
          <button
            class="sub-pill"
            :class="{ active: sortMode !== 'default' }"
            @click="openSortSheet"
          >
            <span>{{ currentSortLabel }}</span>
          </button>
        </div>
      </div>
    </header>

    <div class="pl-body">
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

      <div v-else-if="displayedTracks.length" class="track-rows">
        <div
          v-for="track in displayedTracks"
          :key="track.id"
          class="track-row"
          :class="{ playing: isPlayingTrack(track.id) }"
          @click="playTrack(track.id)"
        >
          <div class="row-cover">
            <img :src="trackCoverOf(track)" loading="lazy" alt="" />
            <div v-if="isPlayingTrack(track.id)" class="playing-dot"></div>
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
              <img :src="trackCoverOf(activeTrackMenu)" alt="" />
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
  </div>
</template>

<script>
import { mapState, mapMutations, mapActions } from 'vuex';
import { getPlaylistDetail, subscribePlaylist } from '@/api/playlist';
import { getTrackDetail } from '@/api/track';
import { getTrackSubTitle } from '@/utils/common';
import { isAccountLoggedIn } from '@/utils/auth';
import { mobileState, setMobileHeader, triggerHaptic } from '@/utils/mobile';
import locale from '@/locale';

export default {
  name: 'MobilePlaylist',
  data() {
    return {
      loading: true,
      loadingMore: false,
      playlist: {},
      tracks: [],
      showFilterBar: false,
      filterQuery: '',
      sortMode: 'default',
      showDescSheet: false,
      showSortSheet: false,
      activeTrackMenu: null,
      loadSeq: 0,
    };
  },
  computed: {
    ...mapState(['player', 'data', 'liked', 'settings']),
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
      let list = this.tracks.slice();
      const q = this.filterQuery.trim().toLowerCase();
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
      if (this.sortMode === 'name') {
        list.sort((a, b) =>
          String(a?.name || '').localeCompare(String(b?.name || ''), 'zh-CN')
        );
      } else if (this.sortMode === 'artist') {
        list.sort((a, b) =>
          String(a?.ar?.[0]?.name || '').localeCompare(
            String(b?.ar?.[0]?.name || ''),
            'zh-CN'
          )
        );
      } else if (this.sortMode === 'duration') {
        list.sort((a, b) => (b?.dt || 0) - (a?.dt || 0));
      }
      return list;
    },
    descParagraphs() {
      const raw = String(this.playlist?.description || '').trim();
      if (!raw) return ['暂无歌单简介'];
      return raw
        .split(/\n+/)
        .map(s => s.trim())
        .filter(Boolean);
    },
  },
  watch: {
    resolvedId: {
      immediate: true,
      handler(id) {
        if (id) this.loadPlaylist(id);
      },
    },
  },
  mounted() {
    setMobileHeader({
      immersive: true,
      lightOnHero: false,
      scrolled: false,
      title: this.displayTitle,
    });
  },
  beforeUnmount() {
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
    clearOverlayRegistration() {
      if (
        mobileState.closeTopOverlay === this.closeDescSheet ||
        mobileState.closeTopOverlay === this.closeSortSheet ||
        mobileState.closeTopOverlay === this.closeTrackSheet
      ) {
        mobileState.closeTopOverlay = null;
      }
    },
    loadPlaylist(id) {
      const seq = ++this.loadSeq;
      this.loading = true;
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
          this.tracks = Array.isArray(this.playlist.tracks)
            ? this.playlist.tracks.slice()
            : [];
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
            this.tracks = this.tracks.concat(extra);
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
        !this.filterQuery &&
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
        !this.filterQuery &&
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
      this.$store.dispatch('fetchLikedPlaylist');
      this.updateModal({
        modalName: 'addTrackToPlaylistModal',
        key: 'show',
        value: true,
      });
      this.updateModal({
        modalName: 'addTrackToPlaylistModal',
        key: 'selectedTrackID',
        value: track.id,
      });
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
    font-size: 20.5px;
    font-weight: 800;
    line-height: 1.28;
    letter-spacing: -0.02em;
    max-width: 100%;
  }

  .pl-creator {
    margin-top: 7px;
    display: flex;
    align-items: center;
    justify-content: center;
    gap: 5px;
    font-size: 12.5px;
    font-weight: 600;
    opacity: 0.56;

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
    font-size: 12.5px;
    line-height: 1.48;
    opacity: 0.56;
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    overflow: hidden;
  }
}

.action-pair {
  width: 100%;
  margin-top: 18px;
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 11px;

  .pair-btn {
    height: 44px;
    border-radius: 12px;
    border: none;
    font-size: 14.5px;
    font-weight: 700;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 8px;
    transition: transform 0.14s ease;

    &:active {
      transform: scale(0.96);
    }

    .svg-icon {
      width: 15px;
      height: 15px;
    }

    &.primary {
      background: var(--m-accent);
      color: #ffffff;
    }

    &.secondary {
      background: var(--m-surface);
      color: var(--m-accent);
      border: 0.5px solid var(--m-hairline);
    }
  }
}

.sub-actions {
  margin-top: 12px;
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 8px;
  flex-wrap: wrap;

  .sub-pill {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    padding: 6px 12px;
    border-radius: 999px;
    border: 0.5px solid var(--m-hairline);
    background: var(--m-surface);
    color: var(--color-text);
    font-size: 12px;
    font-weight: 600;
    opacity: 0.84;

    .svg-icon,
    .mini-svg {
      width: 13px;
      height: 13px;
    }

    &.active {
      border-color: transparent;
      background: var(--m-accent-soft);
      color: var(--m-accent);
      opacity: 1;
    }
  }
}

.pl-body {
  padding: 2px 16px 16px;
}

.inline-filter-bar {
  display: flex;
  align-items: center;
  gap: 8px;
  height: 38px;
  padding: 0 12px;
  margin-bottom: 12px;
  border-radius: 10px;
  background: var(--m-surface);
  border: 0.5px solid var(--m-hairline);

  input {
    flex: 1;
    min-width: 0;
    border: none;
    background: transparent;
    color: var(--color-text);
    font-size: 14px;
    outline: none;
    user-select: text;
    &::placeholder {
      color: var(--color-text);
      opacity: 0.4;
    }
  }

  .clear-x {
    border: none;
    background: var(--m-surface-muted);
    color: var(--color-text);
    width: 20px;
    height: 20px;
    border-radius: 50%;
    font-size: 11px;
  }
}

.loading-state,
.empty-state {
  padding: 48px 16px;
  text-align: center;
  font-size: 13.5px;
  opacity: 0.48;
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
  padding: 8px 4px;
  border-radius: 10px;

  &::after {
    content: '';
    position: absolute;
    left: 60px;
    right: 4px;
    bottom: 0;
    height: 0.5px;
    background: var(--m-hairline);
    pointer-events: none;
  }

  &:last-child::after,
  &.playing::after {
    display: none;
  }

  &.playing {
    background: var(--m-accent-soft);
    .row-title {
      color: var(--m-accent);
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
    border: 0.5px solid var(--m-cover-rim);

    img {
      width: 100%;
      height: 100%;
      object-fit: cover;
      display: block;
    }

    .playing-dot {
      position: absolute;
      right: 4px;
      bottom: 4px;
      width: 8px;
      height: 8px;
      border-radius: 50%;
      background: var(--m-accent);
      box-shadow: 0 0 0 2px rgba(255, 255, 255, 0.9);
    }
  }

  .row-info {
    flex: 1;
    min-width: 0;
  }

  .row-title {
    font-size: 15px;
    font-weight: 600;
    letter-spacing: -0.01em;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;

    .row-sub-tag {
      font-weight: 500;
      opacity: 0.52;
      margin-left: 4px;
    }
  }

  .row-sub {
    margin-top: 2px;
    font-size: 12px;
    opacity: 0.52;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .row-more-btn {
    width: 34px;
    height: 34px;
    border: none;
    border-radius: 50%;
    background: transparent;
    color: var(--color-text);
    opacity: 0.44;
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
