<template>
  <div class="mobile-search-view">
    <!-- 内联搜索输入框 -->
    <div class="inline-search-bar">
      <svg
        class="s-ico"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        stroke-width="2"
        stroke-linecap="round"
      >
        <circle cx="11" cy="11" r="7" />
        <path d="m20 20-3.6-3.6" />
      </svg>
      <input
        v-model="draftKeywords"
        type="search"
        enterkeyhint="search"
        placeholder="搜索歌曲、艺人、专辑、歌单"
        @keydown.enter.prevent="submitNewSearch"
      />
      <button
        v-if="draftKeywords"
        class="clear-btn"
        aria-label="清空"
        @click="draftKeywords = ''"
      >
        ✕
      </button>
    </div>

    <!-- 克制下划线分段导航 -->
    <div class="seg-tabs">
      <button
        v-for="tab in tabs"
        :key="tab.id"
        class="seg-tab"
        :class="{ active: activeTab === tab.id }"
        @click="switchTab(tab.id)"
      >
        {{ tab.label }}
      </button>
    </div>

    <div v-if="loading && !hasAnyResult" class="state-hint">
      正在搜索「{{ currentKeywords }}」…
    </div>

    <div v-else-if="!currentKeywords" class="state-hint">
      输入关键词开始搜索
    </div>

    <!-- 1. 综合视图 -->
    <div v-else-if="activeTab === 'all'" class="all-results">
      <!-- 最佳匹配艺人 -->
      <section v-if="artists.length" class="res-section">
        <div class="sec-head">
          <h3>艺人</h3>
          <button
            v-if="artists.length > 3"
            class="sec-more"
            @click="switchTab('artists')"
          >
            更多 ›
          </button>
        </div>
        <div class="native-list">
          <div
            v-for="ar in artists.slice(0, 3)"
            :key="ar.id"
            class="entity-row"
            @click="openArtist(ar.id)"
          >
            <img
              decoding="async"
              :src="coverOf(ar)"
              class="e-cover round"
              loading="lazy"
              alt=""
            />
            <div class="e-meta">
              <div class="e-title">{{ ar.name }}</div>
              <div class="e-sub">
                {{ ar.albumSize ? `${ar.albumSize} 张专辑` : '艺人' }}
              </div>
            </div>
            <span class="e-arrow">›</span>
          </div>
        </div>
      </section>

      <!-- 单曲 -->
      <section v-if="songs.length" class="res-section">
        <div class="sec-head">
          <h3>单曲</h3>
          <button
            v-if="songs.length > 6"
            class="sec-more"
            @click="switchTab('songs')"
          >
            更多 ›
          </button>
        </div>
        <div class="native-list">
          <div
            v-for="track in songs.slice(0, 6)"
            :key="track.id"
            class="song-row"
            :class="{ playing: isPlayingTrack(track.id) }"
            @click="playSong(track)"
          >
            <img
              decoding="async"
              :src="songCoverOf(track)"
              class="s-cover"
              loading="lazy"
              alt=""
            />
            <div class="s-meta">
              <div class="s-title">{{ track.name }}</div>
              <div class="s-sub">{{ songSubOf(track) }}</div>
            </div>
            <button
              class="s-next-btn"
              aria-label="下一首播放"
              @click.stop="queueNext(track)"
            >
              +
            </button>
          </div>
        </div>
      </section>

      <!-- 专辑 -->
      <section v-if="albums.length" class="res-section">
        <div class="sec-head">
          <h3>专辑</h3>
          <button
            v-if="albums.length > 4"
            class="sec-more"
            @click="switchTab('albums')"
          >
            更多 ›
          </button>
        </div>
        <div class="native-list">
          <div
            v-for="al in albums.slice(0, 4)"
            :key="al.id"
            class="entity-row"
            @click="openAlbum(al.id)"
          >
            <img
              decoding="async"
              :src="coverOf(al)"
              class="e-cover"
              loading="lazy"
              alt=""
            />
            <div class="e-meta">
              <div class="e-title">{{ al.name }}</div>
              <div class="e-sub">{{ al.artist?.name || '' }}</div>
            </div>
            <span class="e-arrow">›</span>
          </div>
        </div>
      </section>

      <!-- 歌单 -->
      <section v-if="playlists.length" class="res-section">
        <div class="sec-head">
          <h3>歌单</h3>
          <button
            v-if="playlists.length > 4"
            class="sec-more"
            @click="switchTab('playlists')"
          >
            更多 ›
          </button>
        </div>
        <div class="native-list">
          <div
            v-for="pl in playlists.slice(0, 4)"
            :key="pl.id"
            class="entity-row"
            @click="openPlaylist(pl.id)"
          >
            <img
              decoding="async"
              :src="coverOf(pl)"
              class="e-cover"
              loading="lazy"
              alt=""
            />
            <div class="e-meta">
              <div class="e-title">{{ pl.name }}</div>
              <div class="e-sub">
                {{ pl.trackCount || 0 }} 首 · {{ pl.creator?.nickname || '' }}
              </div>
            </div>
            <span class="e-arrow">›</span>
          </div>
        </div>
      </section>

      <div v-if="!hasAnyResult && !loading" class="state-hint">
        未找到与「{{ currentKeywords }}」相关的结果
      </div>
    </div>

    <!-- 2. 单曲分页 -->
    <div v-else-if="activeTab === 'songs'" class="native-list">
      <div
        v-for="track in songs"
        :key="track.id"
        class="song-row"
        :class="{ playing: isPlayingTrack(track.id) }"
        @click="playSong(track)"
      >
        <img
          decoding="async"
          :src="songCoverOf(track)"
          class="s-cover"
          loading="lazy"
          alt=""
        />
        <div class="s-meta">
          <div class="s-title">{{ track.name }}</div>
          <div class="s-sub">{{ songSubOf(track) }}</div>
        </div>
        <button
          class="s-next-btn"
          aria-label="下一首播放"
          @click.stop="queueNext(track)"
        >
          +
        </button>
      </div>
      <div v-if="!songs.length && !loading" class="state-hint"
        >暂无单曲结果</div
      >
    </div>

    <!-- 3. 艺人分页 -->
    <div v-else-if="activeTab === 'artists'" class="native-list">
      <div
        v-for="ar in artists"
        :key="ar.id"
        class="entity-row"
        @click="openArtist(ar.id)"
      >
        <img
          decoding="async"
          :src="coverOf(ar)"
          class="e-cover round"
          loading="lazy"
          alt=""
        />
        <div class="e-meta">
          <div class="e-title">{{ ar.name }}</div>
          <div class="e-sub">
            {{ ar.albumSize ? `${ar.albumSize} 张专辑` : '艺人' }}
          </div>
        </div>
        <span class="e-arrow">›</span>
      </div>
      <div v-if="!artists.length && !loading" class="state-hint">
        暂无艺人结果
      </div>
    </div>

    <!-- 4. 专辑分页 -->
    <div v-else-if="activeTab === 'albums'" class="native-list">
      <div
        v-for="al in albums"
        :key="al.id"
        class="entity-row"
        @click="openAlbum(al.id)"
      >
        <img
          decoding="async"
          :src="coverOf(al)"
          class="e-cover"
          loading="lazy"
          alt=""
        />
        <div class="e-meta">
          <div class="e-title">{{ al.name }}</div>
          <div class="e-sub">{{ al.artist?.name || '' }}</div>
        </div>
        <span class="e-arrow">›</span>
      </div>
      <div v-if="!albums.length && !loading" class="state-hint">
        暂无专辑结果
      </div>
    </div>

    <!-- 5. 歌单分页 -->
    <div v-else-if="activeTab === 'playlists'" class="native-list">
      <div
        v-for="pl in playlists"
        :key="pl.id"
        class="entity-row"
        @click="openPlaylist(pl.id)"
      >
        <img
          decoding="async"
          :src="coverOf(pl)"
          class="e-cover"
          loading="lazy"
          alt=""
        />
        <div class="e-meta">
          <div class="e-title">{{ pl.name }}</div>
          <div class="e-sub">
            {{ pl.trackCount || 0 }} 首 · {{ pl.creator?.nickname || '' }}
          </div>
        </div>
        <span class="e-arrow">›</span>
      </div>
      <div v-if="!playlists.length && !loading" class="state-hint">
        暂无歌单结果
      </div>
    </div>
  </div>
</template>

<script>
import { mapState, mapActions } from 'vuex';
import { search } from '@/api/others';
import { getTrackDetail } from '@/api/track';
import { triggerHaptic } from '@/utils/mobile';

export default {
  name: 'MobileSearch',
  data() {
    return {
      draftKeywords: '',
      currentKeywords: '',
      activeTab: 'all',
      loading: false,
      songs: [],
      artists: [],
      albums: [],
      playlists: [],
      searchSeq: 0,
    };
  },
  computed: {
    ...mapState(['player']),
    tabs() {
      return [
        { id: 'all', label: '综合' },
        { id: 'songs', label: '单曲' },
        { id: 'artists', label: '艺人' },
        { id: 'albums', label: '专辑' },
        { id: 'playlists', label: '歌单' },
      ];
    },
    hasAnyResult() {
      return (
        this.songs.length > 0 ||
        this.artists.length > 0 ||
        this.albums.length > 0 ||
        this.playlists.length > 0
      );
    },
  },
  watch: {
    '$route.params.keywords': {
      immediate: true,
      handler(kw) {
        const clean = String(kw || '').trim();
        this.draftKeywords = clean;
        this.currentKeywords = clean;
        const typeParam = this.$route.params?.type;
        if (
          typeParam &&
          ['songs', 'artists', 'albums', 'playlists'].includes(typeParam)
        ) {
          this.activeTab = typeParam;
        }
        if (clean) this.runSearch(clean);
      },
    },
  },
  methods: {
    ...mapActions(['showToast']),
    submitNewSearch() {
      const kw = this.draftKeywords.trim();
      if (!kw) return;
      triggerHaptic('light');
      if (kw === this.currentKeywords) {
        this.runSearch(kw);
      } else {
        this.$router.replace({ name: 'search', params: { keywords: kw } });
      }
    },
    switchTab(tabId) {
      triggerHaptic('light');
      this.activeTab = tabId;
    },
    async runSearch(keywords) {
      const seq = ++this.searchSeq;
      this.loading = true;
      this.songs = [];
      this.artists = [];
      this.albums = [];
      this.playlists = [];

      const safeSearch = (type, limit) =>
        search({ keywords, type, limit }).catch(() => null);

      const [songRes, artistRes, albumRes, playlistRes] = await Promise.all([
        safeSearch(1, 20),
        safeSearch(100, 12),
        safeSearch(10, 12),
        safeSearch(1000, 12),
      ]);

      if (seq !== this.searchSeq) return;

      const rawSongs = songRes?.result?.songs || [];
      this.artists = artistRes?.result?.artists || [];
      this.albums = albumRes?.result?.albums || [];
      this.playlists = playlistRes?.result?.playlists || [];

      if (rawSongs.length) {
        const ids = rawSongs.map(s => s.id).filter(Boolean);
        try {
          const detail = await getTrackDetail(ids.join(','));
          if (seq === this.searchSeq && detail?.songs?.length) {
            this.songs = detail.songs;
          } else if (seq === this.searchSeq) {
            this.songs = rawSongs;
          }
        } catch {
          if (seq === this.searchSeq) this.songs = rawSongs;
        }
      }

      if (seq === this.searchSeq) this.loading = false;
    },
    coverOf(item) {
      const raw = item?.picUrl || item?.coverImgUrl || item?.img1v1Url || '';
      if (!raw) return '';
      if (raw.startsWith('/')) return raw;
      return `${raw.replace(/^http:/, 'https:')}?param=160y160`;
    },
    songCoverOf(track) {
      const raw =
        track?.al?.picUrl ||
        track?.album?.picUrl ||
        track?.album?.artist?.img1v1Url ||
        '';
      if (!raw) return '';
      if (raw.startsWith('/')) return raw;
      return `${raw.replace(/^http:/, 'https:')}?param=120y120`;
    },
    songSubOf(track) {
      const ar = (track?.ar || track?.artists || [])
        .map(a => a?.name)
        .filter(Boolean)
        .join(' / ');
      const al = track?.al?.name || track?.album?.name || '';
      return al ? `${ar} · ${al}` : ar;
    },
    isPlayingTrack(id) {
      return String(this.player?.currentTrack?.id) === String(id);
    },
    playSong(track) {
      if (!track?.id) return;
      triggerHaptic('light');
      this.player.addTrackToPlayNext(track.id, true);
    },
    queueNext(track) {
      if (!track?.id) return;
      triggerHaptic('light');
      this.player.addTrackToPlayNext(track.id, false);
      this.showToast('已添加到下一首播放');
    },
    openArtist(id) {
      triggerHaptic('light');
      this.$router.push(`/artist/${id}`);
    },
    openAlbum(id) {
      triggerHaptic('light');
      this.$router.push(`/album/${id}`);
    },
    openPlaylist(id) {
      triggerHaptic('light');
      this.$router.push(`/playlist/${id}`);
    },
  },
};
</script>

<style lang="scss" scoped>
.mobile-search-view {
  padding-top: 6px;
  color: var(--color-text);
  user-select: none;
  -webkit-tap-highlight-color: transparent;
}

.inline-search-bar {
  display: flex;
  align-items: center;
  gap: 8px;
  height: 40px;
  padding: 0 12px;
  border-radius: 11px;
  background: var(--m-surface);
  border: 0.5px solid var(--m-hairline);
  margin-bottom: 12px;

  .s-ico {
    width: 17px;
    height: 17px;
    opacity: 0.45;
    flex-shrink: 0;
  }

  input {
    flex: 1;
    min-width: 0;
    border: none;
    background: transparent;
    color: var(--color-text);
    font-size: 14.5px;
    font-weight: 500;
    outline: none;
    user-select: text;
    &::placeholder {
      color: var(--color-text);
      opacity: 0.4;
    }
  }

  .clear-btn {
    width: 20px;
    height: 20px;
    border: none;
    border-radius: 50%;
    background: var(--m-surface-muted);
    color: var(--color-text);
    font-size: 11px;
    flex-shrink: 0;
  }
}

.seg-tabs {
  display: flex;
  gap: 22px;
  overflow-x: auto;
  margin: 0 -16px 14px;
  padding: 0 16px;
  border-bottom: 0.5px solid var(--m-hairline);
  scrollbar-width: none;

  &::-webkit-scrollbar {
    display: none;
  }

  .seg-tab {
    position: relative;
    flex-shrink: 0;
    border: none;
    background: transparent;
    padding: 8px 0 10px;
    font-size: 14.5px;
    font-weight: 600;
    color: var(--color-text);
    opacity: 0.46;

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

.state-hint {
  text-align: center;
  padding: 48px 16px;
  font-size: 13.5px;
  opacity: 0.48;
}

.res-section {
  margin-bottom: 24px;

  .sec-head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    margin-bottom: 8px;

    h3 {
      margin: 0;
      font-size: 17px;
      font-weight: 800;
      letter-spacing: -0.02em;
    }

    .sec-more {
      border: none;
      background: transparent;
      padding: 0;
      font-size: 13px;
      font-weight: 600;
      color: var(--m-accent);
    }
  }
}

.native-list {
  display: flex;
  flex-direction: column;
}

.song-row,
.entity-row {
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
    .s-title {
      color: var(--m-accent);
    }
  }

  &:active {
    opacity: 0.65;
  }
}

.s-cover,
.e-cover {
  width: 44px;
  height: 44px;
  border-radius: 8px;
  object-fit: cover;
  flex-shrink: 0;
  background: var(--m-surface-muted);
  border: 0.5px solid var(--m-cover-rim);

  &.round {
    border-radius: 50%;
  }
}

.s-meta,
.e-meta {
  flex: 1;
  min-width: 0;
}

.s-title,
.e-title {
  font-size: 15px;
  font-weight: 600;
  letter-spacing: -0.01em;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.s-sub,
.e-sub {
  margin-top: 2px;
  font-size: 12px;
  opacity: 0.52;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}

.s-next-btn {
  width: 30px;
  height: 30px;
  border: 0.5px solid var(--m-hairline);
  border-radius: 50%;
  background: var(--m-surface);
  color: var(--color-text);
  font-size: 16px;
  line-height: 1;
  opacity: 0.68;
  flex-shrink: 0;
  display: flex;
  align-items: center;
  justify-content: center;
}

.e-arrow {
  font-size: 18px;
  opacity: 0.26;
  padding-right: 4px;
}
</style>
