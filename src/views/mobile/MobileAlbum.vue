<template>
  <div class="mobile-album">
    <!-- 顶部柔和封面弥散光晕（仅顶部 360px 轻柔过渡到纯画布） -->
    <header class="album-hero">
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

        <h1 class="album-title">{{ album.name || '专辑' }}</h1>

        <button
          v-if="album.artist?.name"
          class="album-artist-link"
          @click="openArtist(album.artist.id)"
        >
          {{ album.artist.name }}
        </button>

        <div class="album-meta">
          <span>{{ album.type || '专辑' }}</span>
          <span v-if="releaseYear">· {{ releaseYear }}</span>
          <span v-if="tracks.length">· {{ tracks.length }} 首歌曲</span>
        </div>

        <!-- 单行黄金操作区：播放 + 随机 + 圆形无框收藏（彻底告别两排叠框药丸） -->
        <div class="action-pair">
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
            <span>播放</span>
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
            class="fav-circle-btn"
            :class="{ active: isSubscribed }"
            :aria-label="isSubscribed ? '取消收藏专辑' : '收藏专辑'"
            @click="toggleSubscribe"
          >
            <svg
              v-if="isSubscribed"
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

    <div v-if="loading && !tracks.length" class="loading-state">
      正在加载专辑曲目…
    </div>

    <div v-else class="album-body">
      <!-- 可点击展开的 2 行专辑简介 -->
      <section
        v-if="album.description"
        class="desc-strip"
        @click="openDescSheet"
      >
        <p class="desc-excerpt">{{ album.description }}</p>
        <span class="desc-more">更多</span>
      </section>

      <!-- 专辑多选轻量条 -->
      <div v-if="tracks.length" class="album-dl-bar">
        <span class="album-dl-meta">共 {{ tracks.length }} 首曲目</span>
        <div class="album-dl-actions">
          <button
            class="album-dl-btn ghost"
            :class="{ active: selectionMode }"
            @click="toggleSelectionMode"
          >
            {{ selectionMode ? '完成' : '多选' }}
          </button>
        </div>
      </div>

      <!-- 按光盘分组的缩进 0.5px 发丝线曲目列表 -->
      <section class="tracks-section">
        <template v-for="group in discGroups" :key="group.disc">
          <div v-if="discGroups.length > 1" class="disc-heading">
            Disc {{ group.disc }}
          </div>
          <div class="track-rows">
            <div
              v-for="track in group.tracks"
              :key="track.id"
              class="track-row"
              :class="{
                playing: isPlayingTrack(track.id),
                selecting: selectionMode,
                selected: selectionMode && isTrackSelected(track),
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
              <span
                v-else-if="isPlayingTrack(track.id)"
                class="track-no eq-slot"
              >
                <span
                  class="m-eq-bars"
                  :class="{ paused: !player.playing }"
                  aria-hidden="true"
                  ><i></i><i></i><i></i
                ></span>
              </span>
              <span v-else class="track-no">{{ formatTrackNo(track.no) }}</span>
              <div class="track-info">
                <div class="track-title">
                  {{ track.name }}
                  <span v-if="subtitleOf(track)" class="track-sub-tag"
                    >({{ subtitleOf(track) }})</span
                  >
                </div>
                <div v-if="extraArtistsOf(track)" class="track-artists">
                  {{ extraArtistsOf(track) }}
                </div>
              </div>
              <span class="track-dur">{{ formatDuration(track.dt) }}</span>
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
        </template>
      </section>

      <!-- 专辑出版信息脚注 -->
      <footer v-if="album.publishTime || album.company" class="album-footer">
        <div v-if="album.publishTime">
          发行于 {{ formatFullDate(album.publishTime) }}
        </div>
        <div v-if="album.company">℗ {{ album.company }}</div>
      </footer>

      <!-- 该艺人更多专辑 -->
      <section v-if="moreAlbums.length" class="more-section">
        <div class="section-head">
          <h2>{{ album.artist?.name }}的更多作品</h2>
        </div>
        <div class="h-carousel">
          <div
            v-for="al in moreAlbums"
            :key="al.id"
            class="more-album-card"
            @click="openAlbum(al.id)"
          >
            <div class="more-cover">
              <img decoding="async" :src="coverOf(al)" loading="lazy" alt="" />
            </div>
            <div class="more-name">{{ al.name }}</div>
            <div class="more-year">{{ formatYear(al.publishTime) }}</div>
          </div>
        </div>
      </section>
    </div>

    <!-- 专辑简介底部抽屉 -->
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
                <span class="sheet-kicker">ALBUM NOTES</span>
                <h3>{{ album.name }}</h3>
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
              <img v-if="coverUrl" decoding="async" :src="coverUrl" alt="" />
              <div class="at-meta">
                <div class="at-name">{{ activeTrackMenu.name }}</div>
                <div class="at-sub">
                  {{
                    (activeTrackMenu.ar || []).map(a => a.name).join(' / ') ||
                    album.artist?.name
                  }}
                </div>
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
                <span>加入下载队列（按本专辑分目录）</span>
              </button>
              <button
                v-if="activeTrackMenu.ar?.[0]?.id"
                class="action-item"
                @click="goArtistFromSheet(activeTrackMenu.ar[0].id)"
              >
                <span>查看艺人：{{ activeTrackMenu.ar[0].name }}</span>
              </button>
            </div>
          </div>
        </div>
      </transition>
    </teleport>

    <MultiSelectBar
      :show="selectionMode"
      :selected-count="selectedTrackObjects.length"
      :total-count="downloadableTracks.length"
      :all-selected="allTracksSelected"
      :can-download="isTauri"
      :can-add-to-playlist="true"
      :can-remove-from-playlist="false"
      @select-all="selectAllTracks"
      @clear="clearSelection"
      @add-to-playlist="addSelectedToPlaylist"
      @download="downloadSelectedTracks"
      @cancel="exitSelectionMode"
    />
  </div>
</template>

<script>
import { mapState, mapMutations, mapActions } from 'vuex';
import { getAlbum, albumDynamicDetail, likeAAlbum } from '@/api/album';
import { getArtistAlbum } from '@/api/artist';
import { getTrackSubTitle, formatTrackTime } from '@/utils/common';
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

export default {
  name: 'MobileAlbum',
  components: { MultiSelectBar },
  data() {
    return {
      loading: true,
      album: {},
      tracks: [],
      moreAlbums: [],
      isSubscribed: false,
      showDescSheet: false,
      activeTrackMenu: null,
      loadSeq: 0,
      selectionMode: false,
      selectedTrackIds: [],
    };
  },
  computed: {
    ...mapState(['player', 'liked', 'settings']),
    isTauri() {
      return process.env.IS_TAURI === true;
    },
    coverAuraUrl() {
      return this.coverUrl.replace(
        /([?&]param=)\d+y\d+/i,
        (_, prefix) => `${prefix}64y64`
      );
    },
    coverUrl() {
      const raw = this.album?.picUrl || '';
      if (!raw) return '';
      if (raw.startsWith('/')) return raw;
      return `${raw.replace(/^http:/, 'https:')}?param=512y512`;
    },
    releaseYear() {
      return this.formatYear(this.album?.publishTime);
    },
    discGroups() {
      const map = new Map();
      this.tracks.forEach((t, idx) => {
        const disc = String(t?.cd || '1').trim() || '1';
        if (!map.has(disc)) map.set(disc, []);
        map.get(disc).push({ ...t, no: t.no || idx + 1 });
      });
      return Array.from(map.entries()).map(([disc, list]) => ({
        disc,
        tracks: list,
      }));
    },
    descParagraphs() {
      const raw = String(this.album?.description || '').trim();
      if (!raw) return ['暂无专辑简介'];
      return raw
        .split(/\n+/)
        .map(s => s.trim())
        .filter(Boolean);
    },
    selectedIdSet() {
      return new Set((this.selectedTrackIds || []).map(String));
    },
    downloadableTracks() {
      return (this.tracks || []).filter(isDownloadableTrack);
    },
    selectedTrackObjects() {
      if (!this.selectedIdSet.size) return [];
      return this.downloadableTracks.filter(t =>
        this.selectedIdSet.has(String(t.id))
      );
    },
    allTracksSelected() {
      if (!this.downloadableTracks.length) return false;
      return this.downloadableTracks.every(t =>
        this.selectedIdSet.has(String(t.id))
      );
    },
  },
  watch: {
    '$route.params.id': {
      immediate: true,
      handler(id) {
        if (id) this.loadAlbum(id);
      },
    },
  },
  mounted() {
    setMobileHeader({
      immersive: true,
      lightOnHero: false,
      scrolled: false,
      title: this.album?.name || '',
    });
  },
  beforeUnmount() {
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
    clearOverlayRegistration() {
      if (
        mobileState.closeTopOverlay === this.closeDescSheet ||
        mobileState.closeTopOverlay === this.closeTrackSheet ||
        mobileState.closeTopOverlay === this.exitSelectionMode
      ) {
        mobileState.closeTopOverlay = null;
      }
    },
    loadAlbum(id) {
      const seq = ++this.loadSeq;
      this.loading = true;
      this.exitSelectionMode();
      this.moreAlbums = [];
      this.closeDescSheet();
      this.closeTrackSheet();

      setMobileHeader({
        immersive: true,
        lightOnHero: false,
        scrolled: false,
        title: '',
      });

      getAlbum(id)
        .then(data => {
          if (seq !== this.loadSeq) return;
          this.album = data?.album || {};
          this.tracks = data?.songs || [];
          setMobileHeader({
            immersive: true,
            lightOnHero: false,
            title: this.album.name || '专辑',
          });
          const artistId = this.album?.artist?.id;
          if (artistId) {
            getArtistAlbum({ id: artistId, limit: 10, offset: 0 })
              .then(res => {
                if (seq !== this.loadSeq) return;
                this.moreAlbums = (res?.hotAlbums || []).filter(
                  al => String(al.id) !== String(id)
                );
              })
              .catch(() => {});
          }
        })
        .catch(() => {})
        .finally(() => {
          if (seq === this.loadSeq) this.loading = false;
        });

      albumDynamicDetail(id)
        .then(res => {
          if (seq !== this.loadSeq) return;
          this.isSubscribed = Boolean(res?.isSub);
        })
        .catch(() => {});
    },
    coverOf(item) {
      const raw = item?.picUrl || '';
      if (!raw) return '';
      if (raw.startsWith('/')) return raw;
      return `${raw.replace(/^http:/, 'https:')}?param=320y320`;
    },
    formatYear(ts) {
      if (!ts) return '';
      return new Date(ts).getFullYear();
    },
    formatFullDate(ts) {
      if (!ts) return '';
      const d = new Date(ts);
      return `${d.getFullYear()}年${d.getMonth() + 1}月${d.getDate()}日`;
    },
    formatTrackNo(n) {
      return String(n || '').padStart(2, '0');
    },
    formatDuration(ms) {
      if (!ms) return '';
      return formatTrackTime(Math.floor(ms / 1000)) || '0:00';
    },
    subtitleOf(track) {
      return getTrackSubTitle(track, Boolean(this.settings?.subTitleDefault));
    },
    extraArtistsOf(track) {
      const ar = track?.ar || [];
      const mainName = this.album?.artist?.name;
      if (ar.length === 1 && ar[0]?.name === mainName) return '';
      return ar
        .map(a => a?.name)
        .filter(Boolean)
        .join(' / ');
    },
    isPlayingTrack(id) {
      return String(this.player?.currentTrack?.id) === String(id);
    },
    isTrackLiked(id) {
      return (this.liked?.songs || []).includes(id);
    },
    playAll(shuffleMode) {
      const ids = this.tracks.map(t => t.id);
      if (!ids.length) return;
      triggerHaptic('medium');
      this.player.shuffle = Boolean(shuffleMode);
      this.player.replacePlaylist(
        ids,
        this.album.id,
        'album',
        shuffleMode ? 'first' : ids[0]
      );
    },
    playTrack(trackId) {
      const ids = this.tracks.map(t => t.id);
      if (!ids.length) return;
      triggerHaptic('light');
      this.player.replacePlaylist(ids, this.album.id, 'album', trackId);
    },
    toggleSubscribe() {
      if (!isAccountLoggedIn()) {
        this.showToast(locale.t('toast.needToLogin'));
        return;
      }
      triggerHaptic('light');
      const next = !this.isSubscribed;
      likeAAlbum({ id: this.album.id, t: next ? 1 : 2 })
        .then(res => {
          if (res?.code === 200) {
            this.isSubscribed = next;
            this.showToast(next ? '已收藏专辑' : '已取消收藏');
          }
        })
        .catch(() => {
          this.showToast('操作失败');
        });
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
        this.showToast('本地曲目无需下载');
        return;
      }
      triggerHaptic('light');
      const key = String(track.id);
      const next = new Set(this.selectedIdSet);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      this.selectedTrackIds = Array.from(next);
    },
    selectAllTracks() {
      triggerHaptic('light');
      this.selectedTrackIds = this.downloadableTracks.map(t => String(t.id));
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
    downloadSelectedTracks() {
      if (!this.selectedTrackObjects.length) {
        this.showToast('请先勾选至少一首歌曲');
        return;
      }
      triggerHaptic('medium');
      openBatchDownloadModal(
        this.selectedTrackObjects,
        this.album?.name || '专辑下载',
        { onSuccess: () => this.exitSelectionMode() }
      );
    },
    async downloadSingleTrack(track) {
      triggerHaptic('light');
      this.closeTrackSheet();
      const res = await enqueueDownloadBatch({
        tracks: [track],
        listName: this.album?.name || '专辑下载',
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
    goArtistFromSheet(artistId) {
      this.closeTrackSheet();
      this.openArtist(artistId);
    },
    openArtist(id) {
      if (!id) return;
      triggerHaptic('light');
      this.$router.push(`/artist/${id}`);
    },
    openAlbum(id) {
      triggerHaptic('light');
      this.$router.push(`/album/${id}`);
    },
  },
};
</script>

<style lang="scss" scoped>
.mobile-album {
  color: var(--color-text);
  user-select: none;
  -webkit-tap-highlight-color: transparent;
}

.album-hero {
  position: relative;
  padding: calc(var(--safe-top, 0px) + 64px) 20px 18px;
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
    width: 212px;
    height: 212px;
    border-radius: 12px;
    overflow: hidden;
    background: var(--m-surface-muted);
    border: 0.5px solid var(--m-cover-rim);
    box-shadow:
      0 22px 48px rgba(15, 23, 42, 0.22),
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

  .album-title {
    margin: 18px 0 0;
    font-size: 22px;
    font-weight: 700;
    line-height: 1.25;
    letter-spacing: -0.025em;
    max-width: 100%;
  }

  .album-artist-link {
    margin-top: 6px;
    border: none;
    background: transparent;
    padding: 2px 6px;
    font-size: 16px;
    font-weight: 500;
    color: var(--m-accent);
  }

  .album-meta {
    margin-top: 4px;
    display: flex;
    gap: 5px;
    font-size: 12.5px;
    font-weight: 400;
    color: var(--m-ink-secondary);
  }
}

.action-pair {
  width: 100%;
  margin-top: 20px;
  display: grid;
  grid-template-columns: 1fr 1fr 44px;
  gap: 10px;
  align-items: center;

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

.loading-state {
  padding: 48px 20px;
  text-align: center;
  font-size: 13.5px;
  color: var(--m-ink-secondary);
}

.album-body {
  padding: 0 16px 16px;
}

/* 无盒杂志简介导语（直接铺在画布上，彻底去掉白框） */
.desc-strip {
  display: flex;
  align-items: flex-end;
  gap: 10px;
  padding: 4px 2px 14px;
  border-bottom: 0.5px solid var(--m-hairline);
  margin-bottom: 10px;

  .desc-excerpt {
    margin: 0;
    flex: 1;
    font-size: 13px;
    line-height: 1.56;
    color: var(--m-ink-secondary);
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    overflow: hidden;
  }

  .desc-more {
    flex-shrink: 0;
    font-size: 12.5px;
    font-weight: 500;
    color: var(--m-accent);
  }
}

.disc-heading {
  margin: 16px 4px 6px;
  font-size: 12px;
  font-weight: 600;
  letter-spacing: 0.06em;
  text-transform: uppercase;
  color: var(--m-ink-secondary);
}

.track-rows {
  display: flex;
  flex-direction: column;
}

.track-row {
  position: relative;
  display: flex;
  align-items: center;
  gap: 10px;
  padding: 11px 2px;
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
    left: 34px;
    right: 2px;
    bottom: 0;
    height: 0.5px;
    background: var(--m-hairline);
    pointer-events: none;
  }

  &:last-child::after {
    display: none;
  }

  &.playing {
    background: transparent;

    .track-no,
    .track-title {
      color: var(--m-accent);
      font-weight: 600;
    }
  }

  &:active {
    opacity: 0.68;
  }

  .track-no {
    width: 24px;
    text-align: center;
    font-size: 12.5px;
    font-weight: 500;
    color: var(--m-ink-secondary);
    font-variant-numeric: tabular-nums;
    flex-shrink: 0;

    &.eq-slot {
      display: inline-flex;
      align-items: center;
      justify-content: center;
    }
  }

  .track-info {
    flex: 1;
    min-width: 0;
  }

  .track-title {
    font-size: 15.5px;
    font-weight: 500;
    letter-spacing: -0.01em;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;

    .track-sub-tag {
      font-weight: 400;
      color: var(--m-ink-secondary);
      margin-left: 4px;
    }
  }

  .track-artists {
    margin-top: 2px;
    font-size: 12.5px;
    color: var(--m-ink-secondary);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .track-dur {
    font-size: 12px;
    color: var(--m-ink-secondary);
    font-variant-numeric: tabular-nums;
    flex-shrink: 0;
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
      width: 17px;
      height: 17px;
    }
  }
}

.album-footer {
  margin-top: 22px;
  padding: 14px 4px 0;
  border-top: 0.5px solid var(--m-hairline);
  font-size: 12px;
  line-height: 1.6;
  opacity: 0.44;
}

.more-section {
  margin-top: 28px;

  .section-head {
    margin-bottom: 12px;

    h2 {
      margin: 0;
      font-size: 18px;
      font-weight: 800;
      letter-spacing: -0.02em;
    }
  }
}

.h-carousel {
  display: flex;
  gap: 13px;
  overflow-x: auto;
  margin: 0 -16px;
  padding: 0 16px 4px;
  scrollbar-width: none;

  &::-webkit-scrollbar {
    display: none;
  }
}

.more-album-card {
  width: 136px;
  flex-shrink: 0;

  .more-cover {
    width: 136px;
    height: 136px;
    border-radius: 10px;
    overflow: hidden;
    border: 0.5px solid var(--m-cover-rim);
    background: var(--m-surface-muted);

    img {
      width: 100%;
      height: 100%;
      object-fit: cover;
      display: block;
    }
  }

  .more-name {
    margin-top: 7px;
    font-size: 13px;
    font-weight: 600;
    line-height: 1.3;
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    overflow: hidden;
  }

  .more-year {
    margin-top: 2px;
    font-size: 11.5px;
    opacity: 0.48;
  }
}

/* ===== 原生底部抽屉 ===== */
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

    &:active {
      background: var(--m-surface-muted);
    }
  }
}

.album-dl-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 4px 2px 10px;
  .album-dl-meta {
    font-size: 12.5px;
    font-weight: 500;
    color: var(--m-ink-secondary);
  }
  .album-dl-actions {
    display: inline-flex;
    align-items: center;
    gap: 8px;
  }
  .album-dl-btn {
    border: none;
    background: var(--m-accent-soft);
    color: var(--m-accent);
    font-size: 12px;
    font-weight: 600;
    padding: 6px 12px;
    border-radius: 999px;
    &.ghost {
      background: var(--m-surface-muted);
      color: var(--m-ink);
      &.active {
        background: var(--m-accent);
        color: #fff;
      }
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
