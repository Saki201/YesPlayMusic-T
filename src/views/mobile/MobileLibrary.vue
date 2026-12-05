<template>
  <div class="mobile-library">
    <!-- 我喜欢的音乐 · 质感大卡片 -->
    <div class="liked-hero" @click="goToLikedSongs">
      <div class="liked-art">
        <svg-icon icon-class="heart-solid" />
      </div>
      <div class="liked-info">
        <div class="liked-title">{{ $t('library.likedSongs') }}</div>
        <div class="liked-sub">
          {{ liked.songs.length }} 首歌曲 ·
          {{ data?.user?.nickname || '我的红心' }}
        </div>
      </div>
      <button
        class="liked-play-btn"
        aria-label="播放我喜欢的音乐"
        @click.stop="playLikedSongs"
      >
        <svg-icon icon-class="play" />
      </button>
    </div>

    <!-- 横向胶囊标签栏 -->
    <div class="lib-tabs">
      <button
        v-for="tab in tabs"
        :key="tab.id"
        class="lib-tab"
        :class="{ active: currentTab === tab.id }"
        @click="switchTab(tab.id)"
      >
        {{ tab.label }}
      </button>
    </div>

    <!-- 1. 歌单（原生列表化排版） -->
    <div v-show="currentTab === 'playlists'" class="tab-panel">
      <div class="sub-toolbar">
        <div class="filter-chips">
          <button
            v-for="f in playlistFilters"
            :key="f.id"
            :class="{ active: playlistFilter === f.id }"
            @click="playlistFilter = f.id"
          >
            {{ f.label }}
          </button>
        </div>
        <button class="pill-action" @click="openNewPlaylist">+ 新建</button>
      </div>

      <div v-if="filteredPlaylists.length" class="native-list">
        <div
          v-for="pl in filteredPlaylists"
          :key="pl.id"
          class="list-row"
          @click="openPlaylist(pl.id)"
        >
          <img :src="coverOf(pl)" class="row-cover" loading="lazy" alt="" />
          <div class="row-meta">
            <div class="row-title">{{ pl.name }}</div>
            <div class="row-sub">
              {{ pl.trackCount || 0 }} 首 · {{ pl.creator?.nickname || '' }}
            </div>
          </div>
          <span class="row-arrow">›</span>
        </div>
      </div>
      <div v-else class="empty-tip">暂无歌单</div>
    </div>

    <!-- 2. 专辑（原生列表） -->
    <div
      v-if="visited.albums"
      v-show="currentTab === 'albums'"
      class="tab-panel"
    >
      <div v-if="liked.albums.length" class="native-list">
        <div
          v-for="al in liked.albums"
          :key="al.id"
          class="list-row"
          @click="openAlbum(al.id)"
        >
          <img :src="coverOf(al)" class="row-cover" loading="lazy" alt="" />
          <div class="row-meta">
            <div class="row-title">{{ al.name }}</div>
            <div class="row-sub">
              {{ al.artists?.[0]?.name || al.artist?.name || '' }}
            </div>
          </div>
          <span class="row-arrow">›</span>
        </div>
      </div>
      <div v-else class="empty-tip">暂未收藏专辑</div>
    </div>

    <!-- 3. 艺人（圆形头像列表） -->
    <div
      v-if="visited.artists"
      v-show="currentTab === 'artists'"
      class="tab-panel"
    >
      <div v-if="liked.artists.length" class="native-list">
        <div
          v-for="ar in liked.artists"
          :key="ar.id"
          class="list-row"
          @click="openArtist(ar.id)"
        >
          <img
            :src="coverOf(ar)"
            class="row-cover round"
            loading="lazy"
            alt=""
          />
          <div class="row-meta">
            <div class="row-title">{{ ar.name }}</div>
            <div v-if="ar.albumSize" class="row-sub">
              {{ ar.albumSize }} 张专辑
            </div>
          </div>
          <span class="row-arrow">›</span>
        </div>
      </div>
      <div v-else class="empty-tip">暂未关注艺人</div>
    </div>

    <!-- 4. 听歌排行 -->
    <div
      v-if="visited.playHistory"
      v-show="currentTab === 'playHistory'"
      class="tab-panel"
    >
      <div class="sub-toolbar">
        <div class="filter-chips">
          <button
            :class="{ active: playHistoryMode === 'week' }"
            @click="playHistoryMode = 'week'"
          >
            最近一周
          </button>
          <button
            :class="{ active: playHistoryMode === 'all' }"
            @click="playHistoryMode = 'all'"
          >
            所有时间
          </button>
        </div>
      </div>
      <TrackList
        :tracks="playHistoryList"
        :column-number="1"
        type="tracklist"
      />
    </div>

    <!-- 5. 云盘 -->
    <div
      v-if="visited.cloudDisk"
      v-show="currentTab === 'cloudDisk'"
      class="tab-panel"
    >
      <TrackList
        v-if="liked.cloudDisk.length"
        :id="-8"
        :tracks="liked.cloudDisk"
        :column-number="1"
        type="cloudDisk"
        dbclick-track-func="playCloudDisk"
        :extra-context-menu-item="['removeTrackFromCloudDisk']"
      />
      <div v-else class="empty-tip">云盘暂无歌曲</div>
    </div>

    <!-- 6. 本地音乐 -->
    <div
      v-if="isTauri && visited.localMusic"
      v-show="currentTab === 'localMusic'"
      class="tab-panel"
    >
      <div class="local-bar">
        <button v-if="isAndroid" class="pill-action" @click="requestAudioPerm">
          授权音频权限
        </button>
        <button class="pill-action" @click="addLocalDir">添加音乐目录</button>
        <button
          v-if="localMusic.dirs.length"
          class="pill-action"
          :disabled="localMusic.loading"
          @click="rescanLocal"
        >
          {{ localMusic.loading ? '扫描中…' : '重新扫描' }}
        </button>
        <button
          v-if="localMusic.tracks.length"
          class="pill-action primary"
          @click="playAllLocal"
        >
          ▶ 播放全部
        </button>
      </div>
      <TrackList
        v-if="localMusic.tracks.length"
        id="local"
        :tracks="localMusic.tracks"
        type="playlist"
        dbclick-track-func="playLocalMusic"
      />
      <div v-else class="empty-tip">
        暂未扫描到本地音乐，点击上方「添加音乐目录」开始扫描
      </div>
    </div>
  </div>
</template>

<script>
import { mapState, mapMutations, mapActions } from 'vuex';
import { isAccountLoggedIn } from '@/utils/auth';
import {
  isAndroidEnv,
  requestAndroidAudioPermission,
  triggerHaptic,
} from '@/utils/mobile';
import TrackList from '@/components/TrackList.vue';
import locale from '@/locale';

export default {
  name: 'MobileLibrary',
  components: { TrackList },
  props: {
    active: { type: Boolean, default: true },
  },
  data() {
    return {
      currentTab: 'playlists',
      playlistFilter: 'all',
      playHistoryMode: 'week',
      visited: {
        playlists: true,
        albums: false,
        artists: false,
        playHistory: false,
        cloudDisk: false,
        localMusic: false,
      },
      lastLoadedAt: 0,
    };
  },
  computed: {
    ...mapState(['data', 'liked', 'player', 'localMusic', 'settings']),
    isTauri() {
      return process.env.IS_TAURI === true;
    },
    isAndroid() {
      return isAndroidEnv();
    },
    tabs() {
      const list = [
        { id: 'playlists', label: '歌单' },
        { id: 'albums', label: '专辑' },
        { id: 'artists', label: '艺人' },
        { id: 'playHistory', label: '听歌排行' },
        { id: 'cloudDisk', label: '云盘' },
      ];
      if (this.isTauri) {
        list.push({ id: 'localMusic', label: '本地音乐' });
      }
      return list;
    },
    playlistFilters() {
      return [
        { id: 'all', label: '全部' },
        { id: 'mine', label: '我创建的' },
        { id: 'liked', label: '收藏的' },
      ];
    },
    filteredPlaylists() {
      const list = (this.liked?.playlists || []).slice(1);
      const uid = this.data?.user?.userId;
      if (this.playlistFilter === 'mine') {
        return list.filter(p => p.creator?.userId === uid);
      }
      if (this.playlistFilter === 'liked') {
        return list.filter(p => p.creator?.userId !== uid);
      }
      return list;
    },
    playHistoryList() {
      const ph = this.liked?.playHistory;
      if (!ph) return [];
      return this.playHistoryMode === 'week'
        ? ph.weekData || []
        : ph.allData || [];
    },
  },
  watch: {
    active(val) {
      if (val) this.onActivate();
    },
    '$route.query.tab'(tab) {
      if (tab && this.tabs.some(t => t.id === tab)) {
        this.switchTab(tab);
      }
    },
  },
  mounted() {
    const qTab = this.$route.query?.tab;
    if (qTab && this.tabs.some(t => t.id === qTab)) {
      this.switchTab(qTab);
    }
    if (this.active) this.onActivate();
  },
  methods: {
    ...mapMutations(['updateModal']),
    ...mapActions(['showToast']),
    getIpc() {
      try {
        return window.require && window.require('electron')?.ipcRenderer;
      } catch {
        return null;
      }
    },
    onActivate() {
      if (Date.now() - this.lastLoadedAt < 60000) return;
      this.lastLoadedAt = Date.now();
      this.$store.dispatch('fetchLikedSongsWithDetails');
      this.$store.dispatch('fetchLikedPlaylist');
      if (this.currentTab === 'localMusic') {
        this.loadLocalMusic();
      }
    },
    switchTab(tab) {
      triggerHaptic('light');
      this.currentTab = tab;
      this.visited[tab] = true;
      if (tab === 'albums') this.$store.dispatch('fetchLikedAlbums');
      else if (tab === 'artists') this.$store.dispatch('fetchLikedArtists');
      else if (tab === 'playHistory') this.$store.dispatch('fetchPlayHistory');
      else if (tab === 'cloudDisk') this.$store.dispatch('fetchCloudDisk');
      else if (tab === 'localMusic') this.loadLocalMusic();
    },
    coverOf(item) {
      const raw = item?.coverImgUrl || item?.picUrl || item?.img1v1Url || '';
      if (!raw) return '';
      if (raw.startsWith('/')) return raw;
      return `${raw.replace(/^http:/, 'https:')}?param=160y160`;
    },
    goToLikedSongs() {
      triggerHaptic('light');
      this.$router.push('/library/liked-songs');
    },
    playLikedSongs() {
      triggerHaptic('medium');
      const id =
        this.data?.likedSongPlaylistID || this.liked?.playlists?.[0]?.id;
      if (id) this.player.playPlaylistByID(id, 'first', true);
    },
    openPlaylist(id) {
      triggerHaptic('light');
      this.$router.push(`/playlist/${id}`);
    },
    openAlbum(id) {
      triggerHaptic('light');
      this.$router.push(`/album/${id}`);
    },
    openArtist(id) {
      triggerHaptic('light');
      this.$router.push(`/artist/${id}`);
    },
    openNewPlaylist() {
      if (!isAccountLoggedIn()) {
        this.showToast(locale.t('toast.needToLogin'));
        return;
      }
      this.updateModal({
        modalName: 'newPlaylistModal',
        key: 'show',
        value: true,
      });
    },
    requestAudioPerm() {
      triggerHaptic('light');
      requestAndroidAudioPermission();
      this.showToast('已发起 Android 音频权限申请');
    },
    async loadLocalMusic() {
      const ipc = this.getIpc();
      if (!ipc?.invoke) return;
      try {
        const res = await ipc.invoke('get_local_music');
        this.$store.commit('updateLocalMusic', {
          dirs: res?.dirs || [],
          tracks: res?.tracks || [],
        });
      } catch {
        /* ignore */
      }
    },
    async addLocalDir() {
      const ipc = this.getIpc();
      if (!ipc?.invoke) return;
      const dir = await ipc.invoke('pick_local_music_dir').catch(() => null);
      if (!dir) return;
      const dirs = Array.from(new Set([...(this.localMusic.dirs || []), dir]));
      await this.scanDirs(dirs);
    },
    async rescanLocal() {
      await this.scanDirs(this.localMusic.dirs || []);
    },
    async scanDirs(dirs) {
      const ipc = this.getIpc();
      if (!ipc?.invoke) return;
      this.$store.commit('updateLocalMusic', { loading: true });
      try {
        const res = await ipc.invoke('scan_local_music', dirs);
        this.$store.commit('updateLocalMusic', {
          dirs: res?.dirs || [],
          tracks: res?.tracks || [],
          loading: false,
        });
        this.showToast(`已扫描 ${(res?.tracks || []).length} 首本地音乐`);
      } catch (e) {
        this.$store.commit('updateLocalMusic', { loading: false });
        this.showToast(`扫描失败：${e}`);
      }
    },
    playAllLocal() {
      const ids = (this.localMusic.tracks || []).map(t => t.id);
      if (ids.length) {
        triggerHaptic('medium');
        this.player.replacePlaylist(ids, 'local', 'local', ids[0]);
      }
    },
  },
};
</script>

<style lang="scss" scoped>
.mobile-library {
  padding-top: 8px;
  color: var(--color-text);
  user-select: none;
  -webkit-tap-highlight-color: transparent;
}

.liked-hero {
  display: flex;
  align-items: center;
  gap: 14px;
  padding: 14px;
  border-radius: 18px;
  background: linear-gradient(
    135deg,
    rgba(244, 63, 94, 0.14) 0%,
    rgba(99, 102, 241, 0.12) 100%
  );
  border: 0.5px solid rgba(244, 63, 94, 0.2);
  margin-bottom: 18px;
  transition: transform 0.14s ease;

  &:active {
    transform: scale(0.98);
  }

  .liked-art {
    width: 54px;
    height: 54px;
    border-radius: 14px;
    background: linear-gradient(135deg, #f43f5e, #fb7185);
    color: #fff;
    display: flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    box-shadow: 0 8px 18px rgba(244, 63, 94, 0.3);

    .svg-icon {
      width: 26px;
      height: 26px;
    }
  }

  .liked-info {
    flex: 1;
    min-width: 0;

    .liked-title {
      font-size: 17px;
      font-weight: 800;
      line-height: 1.25;
    }

    .liked-sub {
      font-size: 12.5px;
      opacity: 0.65;
      margin-top: 3px;
      white-space: nowrap;
      overflow: hidden;
      text-overflow: ellipsis;
    }
  }

  .liked-play-btn {
    width: 42px;
    height: 42px;
    border: none;
    border-radius: 50%;
    background: var(--color-primary);
    color: #fff;
    display: flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    box-shadow: 0 6px 14px rgba(51, 94, 234, 0.32);

    .svg-icon {
      width: 17px;
      height: 17px;
      margin-left: 2px;
    }

    &:active {
      transform: scale(0.92);
    }
  }
}

.lib-tabs {
  display: flex;
  gap: 8px;
  overflow-x: auto;
  margin: 0 -14px 14px;
  padding: 2px 14px 4px;
  scrollbar-width: none;

  &::-webkit-scrollbar {
    display: none;
  }

  .lib-tab {
    flex-shrink: 0;
    border: none;
    border-radius: 999px;
    padding: 7px 15px;
    font-size: 13.5px;
    font-weight: 700;
    background: var(--color-secondary-bg);
    color: var(--color-text);
    opacity: 0.68;

    &.active {
      opacity: 1;
      background: var(--color-primary);
      color: #fff;
    }
  }
}

.sub-toolbar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  margin-bottom: 12px;
}

.filter-chips {
  display: flex;
  gap: 6px;

  button {
    border: none;
    border-radius: 999px;
    padding: 5px 12px;
    font-size: 12.5px;
    font-weight: 600;
    background: transparent;
    color: var(--color-text);
    opacity: 0.56;

    &.active {
      opacity: 1;
      background: var(--color-primary-bg-for-transparent);
      color: var(--color-primary);
    }
  }
}

.local-bar {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  margin-bottom: 14px;
}

.pill-action {
  border: none;
  border-radius: 999px;
  padding: 6px 13px;
  font-size: 12.5px;
  font-weight: 700;
  background: var(--color-secondary-bg);
  color: var(--color-text);

  &.primary {
    background: var(--color-primary);
    color: #fff;
  }

  &:active {
    transform: scale(0.95);
  }
}

.native-list {
  display: flex;
  flex-direction: column;
}

.list-row {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 9px 4px;
  border-bottom: 0.5px solid rgba(128, 128, 128, 0.12);
  transition: opacity 0.12s ease;

  &:last-child {
    border-bottom: none;
  }

  &:active {
    opacity: 0.65;
  }

  .row-cover {
    width: 54px;
    height: 54px;
    border-radius: 10px;
    object-fit: cover;
    flex-shrink: 0;
    background: var(--color-secondary-bg);

    &.round {
      border-radius: 50%;
    }
  }

  .row-meta {
    flex: 1;
    min-width: 0;

    .row-title {
      font-size: 15px;
      font-weight: 700;
      line-height: 1.3;
      white-space: nowrap;
      overflow: hidden;
      text-overflow: ellipsis;
    }

    .row-sub {
      font-size: 12px;
      opacity: 0.56;
      margin-top: 3px;
      white-space: nowrap;
      overflow: hidden;
      text-overflow: ellipsis;
    }
  }

  .row-arrow {
    font-size: 20px;
    opacity: 0.3;
    padding-right: 4px;
    flex-shrink: 0;
  }
}

.empty-tip {
  text-align: center;
  padding: 40px 16px;
  font-size: 14px;
  opacity: 0.5;
}
</style>
