<template>
  <PageLayout
    v-show="show"
    v-slot="{ regions }"
    ref="library"
    class="library-page"
    name="client.library"
    @reflow="syncTrackLists"
  >
    <InterfaceLayout
      name="page.library"
      :values="{ tab: currentTab }"
      :actions="{ showLiked: goToLikedSongsList }"
    >
      <template #profile>
        <h1 v-bind="regions.profile">
          <img
            class="avatar"
            :src="$filters.resizeImage(data.user.avatarUrl, 128)"
            loading="lazy"
          />{{ data.user.nickname }}{{ $t('library.sLibrary') }}
        </h1>
      </template>
      <template #featured>
        <div class="section-one page-group">
          <InterfaceLayout name="page.libraryFeatured">
            <template #liked>
              <div
                class="liked-songs"
                v-bind="regions.liked"
                @click="goToLikedSongsList"
              >
                <div class="top">
                  <p>
                    <span
                      v-for="(line, index) in pickedLyric"
                      v-show="line !== ''"
                      :key="`${line}${index}`"
                      >{{ line }}<br
                    /></span>
                  </p>
                </div>
                <div class="bottom">
                  <div class="titles">
                    <div class="title">{{ $t('library.likedSongs') }}</div>
                    <div class="sub-title">
                      {{ liked.songs.length }} {{ $t('common.songs') }}
                    </div>
                  </div>
                  <button @click.stop="openPlayModeTabMenu">
                    <svg-icon icon-class="play" />
                  </button>
                </div>
              </div>
            </template>
            <template #songs>
              <div class="songs" v-bind="regions.songs">
                <TrackList
                  :id="liked.playlists.length > 0 ? liked.playlists[0].id : 0"
                  ref="likedTracks"
                  :tracks="liked.songsWithDetails"
                  :column-number="3"
                  type="tracklist"
                  dbclick-track-func="playPlaylistByID"
                />
              </div>
            </template>
          </InterfaceLayout>
        </div>
      </template>
      <template #collections>
        <div class="section-two page-group">
          <InterfaceLayout
            name="page.libraryCollections"
            :values="{ tab: currentTab }"
          >
            <template #toolbar>
              <div ref="tabs" v-bind="regions.tabs" class="tabs-row">
                <InterfaceLayout name="page.libraryToolbar">
                  <template #tabs>
                    <div class="tabs">
                      <InterfaceLayout
                        name="page.libraryTabs"
                        :values="{ tab: currentTab }"
                      >
                        <template #playlists>
                          <div
                            class="tab dropdown"
                            :class="{ active: currentTab === 'playlists' }"
                            @click="updateCurrentTab('playlists')"
                          >
                            <span class="text">{{
                              {
                                all: $t('contextMenu.allPlaylists'),
                                mine: $t('contextMenu.minePlaylists'),
                                liked: $t('contextMenu.likedPlaylists'),
                              }[playlistFilter]
                            }}</span>
                            <span class="icon" @click.stop="openPlaylistTabMenu"
                              ><svg-icon icon-class="dropdown"
                            /></span>
                          </div>
                        </template>
                        <template #albums>
                          <div
                            class="tab"
                            :class="{ active: currentTab === 'albums' }"
                            @click="updateCurrentTab('albums')"
                          >
                            {{ $t('library.albums') }}
                          </div>
                        </template>
                        <template #artists>
                          <div
                            class="tab"
                            :class="{ active: currentTab === 'artists' }"
                            @click="updateCurrentTab('artists')"
                          >
                            {{ $t('library.artists') }}
                          </div>
                        </template>
                        <template #videos>
                          <div
                            class="tab"
                            :class="{ active: currentTab === 'mvs' }"
                            @click="updateCurrentTab('mvs')"
                          >
                            {{ $t('library.mvs') }}
                          </div>
                        </template>
                        <template #cloud>
                          <div
                            class="tab"
                            :class="{ active: currentTab === 'cloudDisk' }"
                            @click="updateCurrentTab('cloudDisk')"
                          >
                            {{ $t('library.cloudDisk') }}
                          </div>
                        </template>
                        <template #history>
                          <div
                            class="tab"
                            :class="{ active: currentTab === 'playHistory' }"
                            @click="updateCurrentTab('playHistory')"
                          >
                            {{ $t('library.playHistory.title') }}
                          </div>
                        </template>
                        <template #local>
                          <div
                            v-if="isTauri"
                            class="tab"
                            :class="{ active: currentTab === 'localMusic' }"
                            @click="updateCurrentTab('localMusic')"
                          >
                            本地音乐
                          </div>
                        </template>
                      </InterfaceLayout>
                    </div>
                  </template>
                  <template #newPlaylist>
                    <button
                      v-show="currentTab === 'playlists'"
                      class="tab-button"
                      @click="openAddPlaylistModal"
                      ><svg-icon icon-class="plus" />{{
                        $t('library.newPlayList')
                      }}
                    </button>
                  </template>
                  <template #upload>
                    <button
                      v-show="currentTab === 'cloudDisk'"
                      class="tab-button"
                      @click="selectUploadFiles"
                      ><svg-icon icon-class="arrow-up-alt" />{{
                        $t('library.uploadSongs')
                      }}
                    </button>
                  </template>
                  <template #local>
                    <div
                      v-show="currentTab === 'localMusic'"
                      class="local-actions"
                    >
                      <button class="tab-button" @click="addLocalMusicDir">
                        <svg-icon icon-class="plus" />添加文件夹
                      </button>
                      <button
                        v-if="localMusic.dirs.length"
                        class="tab-button"
                        :disabled="localMusic.loading"
                        @click="rescanLocalMusic"
                      >
                        {{ localMusic.loading ? '扫描中...' : '重新扫描' }}
                      </button>
                      <button
                        v-if="localMusic.tracks.length"
                        class="tab-button"
                        @click="playAllLocalMusic"
                      >
                        <svg-icon icon-class="play" />播放全部
                      </button>
                    </div>
                  </template>
                </InterfaceLayout>
              </div>
            </template>
            <template #playlists>
              <div
                v-show="currentTab === 'playlists'"
                v-bind="regions.collections"
              >
                <div v-if="liked.playlists.length > 1">
                  <CoverRow
                    :items="filterPlaylists"
                    type="playlist"
                    sub-text="creator"
                    :show-play-button="true"
                  />
                </div>
              </div>
            </template>
            <template #albums>
              <div
                v-if="visitedTabs.albums"
                v-show="currentTab === 'albums'"
                v-bind="regions.collections"
              >
                <CoverRow
                  :items="liked.albums"
                  type="album"
                  sub-text="artist"
                  :show-play-button="true"
                />
              </div>
            </template>
            <template #artists>
              <div
                v-if="visitedTabs.artists"
                v-show="currentTab === 'artists'"
                v-bind="regions.collections"
              >
                <CoverRow
                  :items="liked.artists"
                  type="artist"
                  :show-play-button="true"
                />
              </div>
            </template>
            <template #videos>
              <div
                v-if="visitedTabs.mvs"
                v-show="currentTab === 'mvs'"
                v-bind="regions.collections"
              >
                <MvRow :mvs="liked.mvs" />
              </div>
            </template>
            <template #cloud>
              <CloudLibrary
                v-if="visitedTabs.cloudDisk"
                v-show="currentTab === 'cloudDisk'"
                ref="cloud"
                v-bind="regions.collections"
                :active="active && currentTab === 'cloudDisk'"
              />
            </template>
            <template #history>
              <div
                v-if="visitedTabs.playHistory"
                v-show="currentTab === 'playHistory'"
                v-bind="regions.collections"
              >
                <InterfaceLayout name="page.libraryHistory">
                  <template #week>
                    <button
                      :class="{
                        'playHistory-button': true,
                        'playHistory-button--selected':
                          playHistoryMode === 'week',
                      }"
                      @click="playHistoryMode = 'week'"
                    >
                      {{ $t('library.playHistory.week') }}
                    </button>
                  </template>
                  <template #all>
                    <button
                      :class="{
                        'playHistory-button': true,
                        'playHistory-button--selected':
                          playHistoryMode === 'all',
                      }"
                      @click="playHistoryMode = 'all'"
                    >
                      {{ $t('library.playHistory.all') }}
                    </button>
                  </template>
                  <template #tracks>
                    <TrackList
                      ref="historyTracks"
                      :tracks="playHistoryList"
                      :column-number="1"
                      type="tracklist"
                    />
                  </template>
                </InterfaceLayout>
              </div>
            </template>
            <template #local>
              <div
                v-if="isTauri && visitedTabs.localMusic"
                v-show="currentTab === 'localMusic'"
                v-bind="regions.collections"
              >
                <div v-if="localMusic.dirs.length" class="local-dirs-bar">
                  <span
                    v-for="dir in localMusic.dirs"
                    :key="dir"
                    class="dir-chip"
                    :title="dir"
                  >
                    {{ dir }}
                    <a class="remove-dir" @click="removeLocalMusicDir(dir)"
                      >✕</a
                    >
                  </span>
                </div>
                <div
                  v-if="!localMusic.tracks.length && !localMusic.loading"
                  class="local-empty"
                >
                  <p
                    >暂无本地音乐。点击右上角「添加文件夹」扫描 MP3 / FLAC / WAV
                    / M4A / OGG 音频。</p
                  >
                </div>
                <TrackList
                  v-else
                  ref="localTracks"
                  :tracks="localMusic.tracks"
                  type="playlist"
                  dbclick-track-func="playLocalMusic"
                />
              </div>
            </template>
          </InterfaceLayout>
        </div>
      </template>
    </InterfaceLayout>

    <input
      ref="cloudDiskUploadInput"
      type="file"
      style="display: none"
      @change="uploadSongToCloudDisk"
    />

    <ContextMenu ref="playlistTabMenu">
      <div class="item" @click="changePlaylistFilter('all')">{{
        $t('contextMenu.allPlaylists')
      }}</div>
      <hr />
      <div class="item" @click="changePlaylistFilter('mine')">{{
        $t('contextMenu.minePlaylists')
      }}</div>
      <div class="item" @click="changePlaylistFilter('liked')">{{
        $t('contextMenu.likedPlaylists')
      }}</div>
    </ContextMenu>

    <ContextMenu ref="playModeTabMenu">
      <div class="item" @click="playLikedSongs">{{
        $t('library.likedSongs')
      }}</div>
      <hr />
      <div class="item" @click="playIntelligenceList">{{
        $t('contextMenu.cardiacMode')
      }}</div>
    </ContextMenu>
  </PageLayout>
</template>

<script>
import InterfaceLayout from '@/extensions/interface/InterfaceLayout.vue';
import PageLayout from '@/extensions/PageLayout.vue';
import { mapActions, mapMutations, mapState } from 'vuex';
import { randomNum, dailyTask } from '@/utils/common';
import { isAccountLoggedIn } from '@/utils/auth';
import { uploadSong } from '@/api/user';
import { getLyric } from '@/api/track';
import {
  loadLocalMusicState,
  pickLocalMusicDir,
  scanLocalMusicDirs,
} from '@/utils/localMusicClient';
import NProgress from 'nprogress';
import locale from '@/locale';

import ContextMenu from '@/components/ContextMenu.vue';
import CloudLibrary from '@/components/CloudLibrary.vue';
import TrackList from '@/components/TrackList.vue';
import CoverRow from '@/components/CoverRow.vue';
import SvgIcon from '@/components/SvgIcon.vue';
import MvRow from '@/components/MvRow.vue';

/**
 * Pick the lyric part from a string formed in `[timecode] lyric`.
 *
 * @param {string} rawLyric The raw lyric string formed in `[timecode] lyric`
 * @returns {string} The lyric part
 */
function extractLyricPart(rawLyric) {
  return rawLyric.split(']').pop().trim();
}

export default {
  name: 'Library',
  components: {
    InterfaceLayout,
    PageLayout,
    SvgIcon,
    CoverRow,
    TrackList,
    MvRow,
    ContextMenu,
    CloudLibrary,
  },
  props: {
    active: { type: Boolean, default: true },
  },
  data() {
    return {
      show: false,
      likedSongs: [],
      lyric: undefined,
      currentTab: 'playlists',
      playHistoryMode: 'week',
      visitedTabs: { playlists: true },
      lastLoadedAt: 0,
    };
  },
  computed: {
    ...mapState(['data', 'liked', 'localMusic', 'settings']),
    isTauri() {
      return process.env.IS_TAURI === true;
    },
    /**
     * @returns {string[]}
     */
    pickedLyric() {
      /** @type {string?} */
      const lyric = this.lyric;

      // Returns [] if we got no lyrics.
      if (!lyric) return [];

      const lyricLine = lyric
        .split('\n')
        .filter(line => !line.includes('作词') && !line.includes('作曲'));

      // Pick 3 or fewer lyrics based on the lyric lines.
      const lyricsToPick = Math.min(lyricLine.length, 3);

      // The upperBound of the lyric line to pick
      const randomUpperBound = lyricLine.length - lyricsToPick;
      const startLyricLineIndex = randomNum(0, randomUpperBound - 1);

      // Pick lyric lines to render.
      return lyricLine
        .slice(startLyricLineIndex, startLyricLineIndex + lyricsToPick)
        .map(extractLyricPart);
    },
    playlistFilter() {
      return this.data.libraryPlaylistFilter || 'all';
    },
    filterPlaylists() {
      const playlists = this.liked.playlists.slice(1);
      const userId = this.data.user.userId;
      if (this.playlistFilter === 'mine') {
        return playlists.filter(p => p.creator.userId === userId);
      } else if (this.playlistFilter === 'liked') {
        return playlists.filter(p => p.creator.userId !== userId);
      }
      return playlists;
    },
    playHistoryList() {
      if (this.show && this.playHistoryMode === 'week') {
        return this.liked.playHistory.weekData;
      }
      if (this.show && this.playHistoryMode === 'all') {
        return this.liked.playHistory.allData;
      }
      return [];
    },
  },
  watch: {
    '$route.fullPath'() {
      if (
        this.$route.name === 'library' &&
        this.$route.query.tab === 'cloudDisk'
      ) {
        this.$nextTick(() => this.updateCurrentTab('cloudDisk'));
      }
    },
    active(val) {
      if (val) this.onActivate();
    },
  },
  created() {
    this.initDefaultTab();
    this._progressTimer = setTimeout(() => {
      this._progressTimer = null;
      if (!this.show) NProgress.start();
    }, 1000);
    this.lastLoadedAt = Date.now();
    this.loadData();
  },
  mounted() {
    if (this.active) {
      if (this.$route.query.tab === 'cloudDisk') {
        this.$nextTick(() => this.updateCurrentTab('cloudDisk'));
      }
      this.$nextTick(() => {
        this.$root?.$refs?.scrollbar?.restorePosition();
      });
    }
  },
  beforeUnmount() {
    if (this._progressTimer) {
      clearTimeout(this._progressTimer);
      this._progressTimer = null;
    }
  },
  activated() {
    this.onActivate();
  },
  methods: {
    ...mapActions(['showToast']),
    ...mapMutations(['updateModal', 'updateData']),
    onActivate() {
      this.$nextTick(() => {
        this.$root?.$refs?.scrollbar?.restorePosition();
      });
      dailyTask();
      if (this.show && Date.now() - this.lastLoadedAt < 60000) {
        return;
      }
      this.lastLoadedAt = Date.now();
      this.loadData();
    },
    loadTabData(tab) {
      if (!isAccountLoggedIn() && tab !== 'playlists' && tab !== 'localMusic') {
        return;
      }
      if (tab === 'albums') this.$store.dispatch('fetchLikedAlbums');
      else if (tab === 'artists') this.$store.dispatch('fetchLikedArtists');
      else if (tab === 'mvs') this.$store.dispatch('fetchLikedMVs');
      else if (tab === 'playHistory') this.$store.dispatch('fetchPlayHistory');
      else if (tab === 'localMusic' && !this.localMusic.tracks.length) {
        this.loadLocalMusic();
      }
    },
    loadData() {
      if (this.liked.songsWithDetails.length > 0) {
        NProgress.done();
        this.show = true;
        this.$store.dispatch('fetchLikedSongsWithDetails');
        this.getRandomLyric();
      } else {
        this.$store.dispatch('fetchLikedSongsWithDetails').then(() => {
          NProgress.done();
          this.show = true;
          this.getRandomLyric();
        });
      }
      this.$store.dispatch('fetchLikedSongs');
      this.$store.dispatch('fetchLikedPlaylist');
      this.loadTabData(this.currentTab);
    },
    playLikedSongs() {
      this.$store.state.player.playPlaylistByID(
        this.liked.playlists[0].id,
        'first',
        true
      );
    },
    playIntelligenceList() {
      this.$store.state.player.playIntelligenceListById(
        this.liked.playlists[0].id,
        'first',
        true
      );
    },
    initDefaultTab() {
      const pref = this.settings?.libraryDefaultTab || 'playlists';
      let target =
        pref === 'last' ? this.settings?.libraryLastTab || 'playlists' : pref;
      const valid = [
        'playlists',
        'albums',
        'artists',
        'mvs',
        'cloudDisk',
        'playHistory',
        ...(this.isTauri ? ['localMusic'] : []),
      ];
      if (!valid.includes(target)) target = 'playlists';
      if (
        !isAccountLoggedIn() &&
        target !== 'playlists' &&
        target !== 'localMusic'
      ) {
        target = 'playlists';
      }
      this.currentTab = target;
      this.visitedTabs[target] = true;
      if (target === 'localMusic' && !this.localMusic.tracks.length) {
        this.loadLocalMusic();
      }
    },
    syncTrackLists() {
      this.$refs.likedTracks?.syncVirtualWindow(true);
      if (this.currentTab === 'playHistory')
        this.$refs.historyTracks?.syncVirtualWindow(true);
      if (this.currentTab === 'localMusic')
        this.$refs.localTracks?.syncVirtualWindow(true);
    },
    updateCurrentTab(tab) {
      if (!isAccountLoggedIn() && tab !== 'playlists' && tab !== 'localMusic') {
        this.showToast(locale.t('toast.needToLogin'));
        return;
      }
      this.visitedTabs[tab] = true;
      this.currentTab = tab;
      this.$store.commit('updateSettings', {
        key: 'libraryLastTab',
        value: tab,
      });
      this.loadTabData(tab);
      const scroller =
        this.$el?.closest?.('.tab-scroller') ||
        this.$root?.getActiveScroller?.() ||
        this.$root?.$refs?.main;
      if (!this.$el.hasAttribute('data-page-layout')) {
        scroller?.scrollTo({ top: 375, behavior: 'smooth' });
        return;
      }
      this.$nextTick(() => {
        const content = Array.from(
          this.$el.querySelectorAll('[data-page-region="collections"]')
        ).find(el => el.getClientRects().length > 0);
        const anchor = content || this.$refs.tabs;
        if (!scroller || !anchor) return;
        const contentTop = anchor.getBoundingClientRect().top;
        const tabsTop =
          this.$refs.tabs?.getBoundingClientRect().top ?? contentTop;
        const top =
          Math.abs(tabsTop - contentTop) < scroller.clientHeight / 2
            ? Math.min(tabsTop, contentTop)
            : contentTop;
        const offset = top - scroller.getBoundingClientRect().top;
        scroller.scrollTo({
          top: scroller.scrollTop + offset - 88,
          behavior: window.matchMedia('(prefers-reduced-motion: reduce)')
            .matches
            ? 'auto'
            : 'smooth',
        });
      });
    },
    async loadLocalMusic() {
      if (!this.isTauri) return;
      await loadLocalMusicState(this.$store, { setLoading: true });
    },
    async addLocalMusicDir() {
      const dir = await pickLocalMusicDir();
      if (!dir) return;
      const dirs = Array.from(new Set([...(this.localMusic.dirs || []), dir]));
      await this.scanDirs(dirs);
    },
    async removeLocalMusicDir(target) {
      const dirs = (this.localMusic.dirs || []).filter(d => d !== target);
      await this.scanDirs(dirs);
    },
    async rescanLocalMusic() {
      await this.scanDirs(this.localMusic.dirs || []);
    },
    async scanDirs(dirs) {
      try {
        const res = await scanLocalMusicDirs(this.$store, dirs);
        if (res) {
          this.showToast(`扫描完成，共发现 ${res.tracks.length} 首本地曲目`);
        }
      } catch (e) {
        this.showToast(`扫描失败：${e}`);
      }
    },
    playAllLocalMusic() {
      const ids = (this.localMusic.tracks || []).map(t => t.id);
      if (!ids.length) return;
      this.$store.state.player.replacePlaylist(ids, 'local', 'local', 'first');
    },
    goToLikedSongsList() {
      this.$router.push({ path: '/library/liked-songs' });
    },
    getRandomLyric() {
      if (this.liked.songs.length === 0) return;
      getLyric(
        this.liked.songs[randomNum(0, this.liked.songs.length - 1)]
      ).then(data => {
        if (data.lrc !== undefined) {
          const isInstrumental = data.lrc.lyric
            .split('\n')
            .filter(l => l.includes('纯音乐，请欣赏'));
          if (isInstrumental.length === 0) {
            this.lyric = data.lrc.lyric;
          }
        }
      });
    },
    openAddPlaylistModal() {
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
    openPlaylistTabMenu(e) {
      this.$refs.playlistTabMenu.openMenu(e);
    },
    openPlayModeTabMenu(e) {
      this.$refs.playModeTabMenu.openMenu(e);
    },
    changePlaylistFilter(type) {
      this.updateData({ key: 'libraryPlaylistFilter', value: type });
      const scroller =
        this.$root?.getActiveScroller?.() || this.$root?.$refs?.main;
      scroller?.scrollTo({ top: 375, behavior: 'smooth' });
    },
    selectUploadFiles() {
      this.$refs.cloudDiskUploadInput.click();
    },
    async uploadSongToCloudDisk(event) {
      const [file] = event.target.files;
      if (!file) return;
      event.target.value = '';
      const account = this.data.user.userId;
      try {
        const result = await uploadSong(file);
        if (result.code !== 200) throw new Error(result.message || '上传失败');
        if (account === this.data.user.userId) this.$refs.cloud?.refresh();
      } catch (err) {
        this.showToast(err.message);
      }
    },
  },
};
</script>

<style lang="scss" scoped>
h1 {
  font-size: 42px;
  color: var(--color-text);
  display: flex;
  align-items: center;
  .avatar {
    height: 44px;
    margin-right: 12px;
    vertical-align: -7px;
    border-radius: 50%;
    border: rgba(0, 0, 0, 0.2);
  }
}

.section-one {
  display: flex;
  margin-top: 24px;
  .songs {
    flex: 7;
    margin-top: 8px;
    margin-left: 36px;
    overflow: hidden;
  }
}

.liked-songs {
  flex: 3;
  margin-top: 8px;
  cursor: pointer;
  border-radius: 16px;
  padding: 18px 24px;
  display: flex;
  flex-direction: column;
  transition: background-color 0.24s ease;
  box-sizing: border-box;

  background: var(--color-primary-bg);

  .bottom {
    display: flex;
    justify-content: space-between;
    align-items: center;
    color: var(--color-primary);

    .title {
      font-size: 24px;
      font-weight: 700;
    }
    .sub-title {
      font-size: 15px;
      margin-top: 2px;
    }

    button {
      margin-bottom: 2px;
      display: flex;
      justify-content: center;
      align-items: center;
      height: 44px;
      width: 44px;
      background: var(--color-primary);
      border-radius: 50%;
      transition:
        transform 0.18s ease,
        box-shadow 0.18s ease,
        background-color 0.18s ease;
      box-shadow: 0 6px 12px -4px rgba(0, 0, 0, 0.2);
      cursor: default;

      .svg-icon {
        color: var(--color-primary-bg);
        margin-left: 4px;
        height: 16px;
        width: 16px;
      }
      &:hover {
        transform: scale(1.06);
        box-shadow: 0 6px 12px -4px rgba(0, 0, 0, 0.4);
      }
      &:active {
        transform: scale(0.94);
      }
    }
  }

  .top {
    flex: 1;
    display: flex;
    flex-wrap: wrap;
    font-size: 14px;
    opacity: 0.88;
    color: var(--color-primary);
    p {
      margin-top: 2px;
    }
  }
}

.section-two {
  margin-top: 54px;
  min-height: calc(100vh - 182px);
}

.tabs-row {
  display: flex;
  justify-content: space-between;
  margin-bottom: 24px;
}

.tabs {
  display: flex;
  flex-wrap: wrap;
  font-size: 18px;
  color: var(--color-text);
  .tab {
    font-weight: 600;
    padding: 8px 14px;
    margin-right: 14px;
    border-radius: 8px;
    cursor: pointer;
    user-select: none;
    transition:
      opacity 0.18s ease,
      background-color 0.18s ease;
    opacity: 0.68;
    &:hover {
      opacity: 0.88;
      background-color: var(--color-secondary-bg);
    }
  }
  .tab.active {
    opacity: 0.88;
    background-color: var(--color-secondary-bg);
  }
  .tab.dropdown {
    display: flex;
    align-items: center;
    padding: 0;
    overflow: hidden;
    .text {
      padding: 8px 3px 8px 14px;
    }
    .icon {
      height: 100%;
      display: flex;
      align-items: center;
      padding: 0 8px 0 3px;
      .svg-icon {
        height: 16px;
        width: 16px;
      }
    }
  }
}

button.tab-button {
  color: var(--color-text);
  border-radius: 8px;
  padding: 0 14px;
  display: flex;
  justify-content: center;
  align-items: center;
  transition:
    opacity 0.18s ease,
    background-color 0.18s ease,
    transform 0.16s ease;
  opacity: 0.68;
  font-weight: 500;
  .svg-icon {
    width: 14px;
    height: 14px;
    margin-right: 8px;
  }
  &:hover {
    opacity: 1;
    background: var(--color-secondary-bg);
  }
  &:active {
    opacity: 1;
    transform: scale(0.92);
  }
}

button.playHistory-button {
  color: var(--color-text);
  border-radius: 8px;
  padding: 6px 8px;
  margin-bottom: 12px;
  margin-right: 4px;
  transition:
    opacity 0.18s ease,
    background-color 0.18s ease,
    transform 0.16s ease;
  opacity: 0.68;
  font-weight: 500;
  cursor: pointer;
  &:hover {
    opacity: 1;
    background: var(--color-secondary-bg);
  }
  &:active {
    transform: scale(0.95);
  }
}

button.playHistory-button--selected {
  color: var(--color-text);
  background: var(--color-secondary-bg);
  opacity: 1;
  font-weight: 700;
  &:active {
    transform: none;
  }
}

.local-actions {
  display: flex;
  align-items: center;
  gap: 6px;
}

.local-dirs-bar {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  margin-bottom: 16px;
  .dir-chip {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    max-width: 360px;
    padding: 5px 10px;
    border-radius: 8px;
    background: var(--color-secondary-bg);
    color: var(--color-text);
    font-size: 12px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    .remove-dir {
      cursor: pointer;
      opacity: 0.6;
      font-size: 11px;
      flex-shrink: 0;
      &:hover {
        opacity: 1;
        color: var(--color-primary);
      }
    }
  }
}

.local-empty {
  padding: 48px 16px;
  text-align: center;
  color: var(--color-secondary);
  font-size: 14px;
}
</style>
