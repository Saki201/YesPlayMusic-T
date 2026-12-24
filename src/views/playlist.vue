<template>
  <PageLayout
    v-slot="{ regions }"
    class="playlist"
    name="client.playlist"
    :inactive="pages?.total ? '' : 'toolbar'"
    @reflow="$refs.trackList?.syncVirtualWindow?.(true)"
  >
    <InterfaceLayout
      name="page.playlist"
      :values="{
        count: playlist.trackCount ?? 0,
        loaded: tracks.length,
        selecting: selectionMode,
        loading: !!pages?.loading,
      }"
      :actions="{
        toggleSelection: toggleSelectionMode,
        clearSearch: clearToolbarSearch,
      }"
    >
      <template #hero>
        <div
          v-if="specialPlaylistInfo === undefined && !isLikeSongsPage"
          v-bind="regions.hero"
          class="playlist-info"
        >
          <InterfaceLayout name="page.playlistHero">
            <template #cover>
              <Cover
                :id="playlist.id"
                :image-url="$filters.resizeImage(playlist.coverImgUrl, 512)"
                :show-play-button="true"
                :always-show-shadow="themeSurface?.playlist?.shadow !== false"
                :click-cover-to-play="true"
                :play-action="playPlaylistByID"
                :fixed-size="themeSurface?.playlist?.coverSize || 288"
                type="playlist"
                :cover-hover="false"
                :play-button-size="18"
                @click.right="openMenu"
              />
            </template>
            <template #info>
              <div class="info">
                <InterfaceLayout
                  name="page.playlistInfo"
                  :values="{ count: playlist.trackCount ?? 0 }"
                  :actions="{ showDescription: toggleFullDescription }"
                >
                  <template #badge>
                    <span
                      v-if="themeSurface?.playlist?.badge"
                      class="category-badge"
                      >{{ themeSurface?.playlist?.badge }}</span
                    >
                  </template>
                  <template #title>
                    <div class="title" @click.right="openMenu"
                      ><span v-if="playlist.privacy === 10" class="lock-icon">
                        <svg-icon icon-class="lock" /></span
                      >{{ playlist.name }}</div
                    >
                  </template>
                  <template #creator>
                    <div class="artist">
                      <template
                        v-if="themeSurface?.playlist?.authorPrefix !== false"
                        >Playlist by
                      </template>
                      <span
                        v-if="
                          [
                            5277771961, 5277965913, 5277969451, 5277778542,
                            5278068783,
                          ].includes(playlist.id)
                        "
                        style="font-weight: 600"
                        >Apple Music</span
                      >
                      <a
                        v-else
                        :href="`https://music.163.com/#/user/home?id=${playlist.creator.userId}`"
                        target="blank"
                        >{{ playlist.creator.nickname }}</a
                      >
                    </div>
                  </template>
                  <template #summary>
                    <div class="date-and-count">
                      {{ $t('playlist.updatedAt') }}
                      {{ $filters.formatDate(playlist.updateTime) }} ·
                      {{ playlist.trackCount }}
                      {{ $t('common.songs') }}
                    </div>
                  </template>
                  <template #description>
                    <div class="description" @click="toggleFullDescription">
                      {{ playlist.description }}
                    </div>
                  </template>
                  <template #actions>
                    <div class="buttons">
                      <InterfaceLayout
                        name="page.playlistActions"
                        :values="{ selecting: selectionMode }"
                        :actions="{ toggleSelection: toggleSelectionMode }"
                      >
                        <template #play>
                          <template v-if="themeSurface?.playlist?.shuffle">
                            <ButtonTwoTone
                              icon-class="play"
                              @click="playInMode(false)"
                              >播放全部</ButtonTwoTone
                            >
                            <ButtonTwoTone
                              icon-class="shuffle"
                              color="grey"
                              @click="playInMode(true)"
                              >随机播放</ButtonTwoTone
                            >
                          </template>
                          <ButtonTwoTone
                            v-else
                            icon-class="play"
                            @click="playPlaylistByID()"
                          >
                            {{ $t('common.play') }}
                          </ButtonTwoTone>
                        </template>
                        <template #save>
                          <ButtonTwoTone
                            v-if="playlist.creator.userId !== data.user.userId"
                            :icon-class="
                              playlist.subscribed ? 'heart-solid' : 'heart'
                            "
                            :icon-button="true"
                            :horizontal-padding="0"
                            :color="playlist.subscribed ? 'blue' : 'grey'"
                            :text-color="playlist.subscribed ? '#335eea' : ''"
                            :background-color="
                              playlist.subscribed
                                ? 'var(--color-secondary-bg)'
                                : ''
                            "
                            @click="likePlaylist"
                          >
                          </ButtonTwoTone>
                        </template>
                        <template #select>
                          <ButtonTwoTone
                            v-if="tracks.length"
                            icon-class="list"
                            :color="selectionMode ? 'blue' : 'grey'"
                            @click="toggleSelectionMode"
                          >
                            {{ selectionMode ? '退出多选' : '多选' }}
                          </ButtonTwoTone>
                        </template>
                        <template #more>
                          <ButtonTwoTone
                            icon-class="more"
                            :icon-button="true"
                            :horizontal-padding="0"
                            color="grey"
                            @click="openMenu"
                          >
                          </ButtonTwoTone>
                        </template>
                      </InterfaceLayout>
                    </div>
                  </template>
                </InterfaceLayout>
              </div>
            </template>
          </InterfaceLayout>
        </div>
      </template>
      <template #special>
        <div
          v-if="specialPlaylistInfo !== undefined"
          v-bind="regions.hero"
          class="special-playlist"
        >
          <InterfaceLayout name="page.specialPlaylist">
            <template #title>
              <div
                class="title"
                :class="specialPlaylistInfo.gradient"
                @click.right="openMenu"
              >
                <!-- <img :src="playlist.coverImgUrl | resizeImage" /> -->
                {{ specialPlaylistInfo.name }}
              </div>
            </template>
            <template #subtitle>
              <div class="subtitle"
                >{{ playlist.englishTitle }} · {{ playlist.updateFrequency }}
              </div>
            </template>
            <template #actions>
              <div class="buttons">
                <InterfaceLayout name="page.specialPlaylistActions">
                  <template #play>
                    <ButtonTwoTone
                      class="play-button"
                      icon-class="play"
                      color="grey"
                      @click="playPlaylistByID()"
                    >
                      {{ $t('common.play') }}
                    </ButtonTwoTone>
                  </template>
                  <template #save>
                    <ButtonTwoTone
                      v-if="playlist.creator.userId !== data.user.userId"
                      :icon-class="
                        playlist.subscribed ? 'heart-solid' : 'heart'
                      "
                      :icon-button="true"
                      :horizontal-padding="0"
                      :color="playlist.subscribed ? 'blue' : 'grey'"
                      :text-color="playlist.subscribed ? '#335eea' : ''"
                      :background-color="
                        playlist.subscribed ? 'var(--color-secondary-bg)' : ''
                      "
                      @click="likePlaylist"
                    >
                    </ButtonTwoTone>
                  </template>
                  <template #select>
                    <ButtonTwoTone
                      v-if="tracks.length"
                      icon-class="list"
                      :color="selectionMode ? 'blue' : 'grey'"
                      @click="toggleSelectionMode"
                    >
                      {{ selectionMode ? '退出多选' : '多选' }}
                    </ButtonTwoTone>
                  </template>
                  <template #more>
                    <ButtonTwoTone
                      icon-class="more"
                      :icon-button="true"
                      :horizontal-padding="0"
                      color="grey"
                      @click="openMenu"
                    >
                    </ButtonTwoTone>
                  </template>
                </InterfaceLayout>
              </div>
            </template>
          </InterfaceLayout>
        </div>
      </template>
      <template #liked>
        <div v-if="isLikeSongsPage" v-bind="regions.hero" class="user-info">
          <h1>
            <img
              class="avatar"
              :src="$filters.resizeImage(data.user.avatarUrl)"
              loading="lazy"
            />
            {{ data.user.nickname }}{{ $t('library.sLikedSongs') }}
          </h1>
        </div>
      </template>
      <template #toolbar>
        <!-- 歌单内快捷过滤与排序工具栏 -->
        <div
          v-if="pages?.total"
          v-bind="regions.toolbar"
          class="playlist-toolbar"
        >
          <InterfaceLayout
            name="page.playlistToolbar"
            :values="{ sort: sortKey, order: sortOrder, searching: scanning }"
            :actions="{ clearSearch: clearToolbarSearch }"
          >
            <template #search>
              <div class="toolbar-search" :class="{ active: inputFocus }">
                <svg-icon icon-class="search" />
                <input
                  ref="searchInput"
                  v-model.trim="inputSearchKeyWords"
                  type="text"
                  placeholder="搜索歌单内歌曲、歌手或专辑..."
                  @focus="inputFocus = true"
                  @blur="inputFocus = false"
                />
                <button
                  v-if="inputSearchKeyWords"
                  class="clear-btn"
                  title="清除筛选"
                  @click="clearToolbarSearch"
                >
                  ✕
                </button>
              </div>
            </template>
            <template #sort>
              <div class="toolbar-sort">
                <InterfaceLayout name="page.playlistSort">
                  <template #status>
                    <span v-if="canReorderTracks" class="reorder-hint"
                      >可拖拽排序</span
                    >
                    <span
                      v-if="inputSearchKeyWords !== searchKeyWords"
                      class="match-count"
                      role="status"
                      >正在检索…</span
                    >
                    <span
                      v-else-if="scanning"
                      class="match-count"
                      role="status"
                    >
                      {{ pages.progress(filteredTracks.length) }}
                    </span>
                  </template>
                  <template #select>
                    <button
                      v-if="filteredTracks.length"
                      class="sort-btn"
                      :class="{ active: selectionMode }"
                      @click="toggleSelectionMode"
                    >
                      {{ selectionMode ? '退出多选' : '多选' }}
                    </button>
                  </template>
                  <template #options>
                    <button
                      v-for="opt in sortOptions"
                      :key="opt.key"
                      class="sort-btn"
                      :class="{ active: sortKey === opt.key }"
                      @click="toggleSort(opt.key)"
                    >
                      {{ opt.label
                      }}<span
                        v-if="sortKey === opt.key && opt.key !== 'default'"
                        >{{ sortOrder === 'asc' ? ' ↑' : ' ↓' }}</span
                      >
                    </button>
                  </template>
                </InterfaceLayout>
              </div>
            </template>
          </InterfaceLayout>
        </div>
      </template>
      <template #tracks>
        <div v-bind="regions.tracks">
          <InterfaceLayout name="page.playlistTracks">
            <template #list>
              <TrackList
                :id="playlist.id"
                ref="trackList"
                :tracks="filteredTracks"
                :play-action="playPlaylistByID"
                type="playlist"
                :list-name="playlistDownloadName"
                :sortable="canReorderTracks && !selectionMode"
                :selection-mode="selectionMode"
                :selected-ids="selectedTrackIds"
                :allow-quick-select="true"
                :extra-context-menu-item="
                  isUserOwnPlaylist && !savingOrder && !removingSelected
                    ? ['removeTrackFromPlaylist']
                    : []
                "
                @update:selected-ids="selectedTrackIds = $event"
                @enter-selection="selectionMode = true"
                @remove-track="removeSelectedFromPlaylist($event)"
                @reorder="onReorderTrack"
              />
            </template>
            <template #selection>
              <MultiSelectBar
                :show="selectionMode"
                :selected-count="selectedTrackObjects.length"
                :total-count="downloadableFilteredTracks.length"
                :all-selected="allFilteredSelected"
                :can-download="isTauri"
                :can-add-to-playlist="true"
                :can-remove-from-playlist="canRemoveFromCurrentPlaylist"
                :removing="removingSelected"
                @select-all="selectAllFiltered"
                @clear="clearSelection"
                @add-to-playlist="addSelectedToPlaylist"
                @remove-from-playlist="removeSelectedFromPlaylist()"
                @download="downloadSelectedTracks"
                @cancel="exitSelectionMode"
              />
            </template>
            <template #loadMore>
              <div
                v-if="loadError || (pages && !pages.complete)"
                class="load-more"
              >
                <ButtonTwoTone
                  color="grey"
                  :loading="pages?.loading"
                  @click="loadError ? loadData(targetId) : pages.load(scanning)"
                  >{{
                    loadError || pages.error
                      ? '加载失败，重试'
                      : $t('explore.loadMore')
                  }}</ButtonTwoTone
                >
              </div>
            </template>
          </InterfaceLayout>
        </div>
      </template>
    </InterfaceLayout>
    <Teleport
      v-if="showFullDescription || showEditModal"
      to="[data-theme-surface]"
    >
      <Modal
        :show="showFullDescription"
        :close="toggleFullDescription"
        :show-footer="false"
        :click-outside-hide="true"
        title="歌单介绍"
        >{{ playlist.description }}</Modal
      >

      <Modal
        :show="showEditModal"
        :close="closeEditPlaylist"
        :click-outside-hide="true"
        title="编辑歌单信息"
      >
        <div class="edit-playlist-form">
          <label class="form-label">歌单名称</label>
          <input
            v-model.trim="editForm.name"
            type="text"
            maxlength="40"
            class="form-input"
            placeholder="输入歌单名称"
          />
          <label class="form-label">歌单简介</label>
          <textarea
            v-model="editForm.description"
            rows="4"
            maxlength="1000"
            class="form-textarea"
            placeholder="输入歌单介绍（选填）"
          ></textarea>
        </div>
        <template #footer>
          <button
            class="modal-save-btn"
            :disabled="!editForm.name || editSaving"
            @click="saveEditPlaylist"
          >
            {{ editSaving ? '保存中…' : '保存' }}
          </button>
        </template>
      </Modal>
    </Teleport>

    <ContextMenu ref="playlistMenu">
      <!-- <div class="item">{{ $t('contextMenu.addToQueue') }}</div> -->
      <div class="item" @click="likePlaylist(true)">{{
        playlist.subscribed
          ? $t('contextMenu.removeFromLibrary')
          : $t('contextMenu.saveToLibrary')
      }}</div>
      <div class="item" @click="$refs.searchInput?.focus()">{{
        $t('contextMenu.searchInPlaylist')
      }}</div>
      <div
        v-if="
          playlist.creator &&
          data.user &&
          playlist.creator.userId === data.user.userId
        "
        class="item"
        @click="editPlaylist"
        >编辑歌单信息</div
      >
      <div
        v-if="
          playlist.creator &&
          data.user &&
          playlist.creator.userId === data.user.userId
        "
        class="item"
        @click="deletePlaylist"
        >删除歌单</div
      >
    </ContextMenu>
  </PageLayout>
</template>

<script>
import InterfaceLayout from '@/extensions/interface/InterfaceLayout.vue';
import PageLayout from '@/extensions/PageLayout.vue';
import { mapActions, mapState } from 'vuex';
import NProgress from 'nprogress';
import {
  getPlaylistDetail,
  getPlaylistMutationRev,
  subscribePlaylist,
  deletePlaylist,
  updatePlaylistName,
  updatePlaylistDesc,
  updatePlaylistTrackOrder,
  addOrRemoveTrackFromPlaylist,
} from '@/api/playlist';
import { filterTracks, PlaylistPages } from '@/collections/tracks';
import { isAccountLoggedIn } from '@/utils/auth';
import nativeAlert from '@/utils/nativeAlert';
import locale from '@/locale';

import ButtonTwoTone from '@/components/ButtonTwoTone.vue';
import ContextMenu from '@/components/ContextMenu.vue';
import MultiSelectBar from '@/components/MultiSelectBar.vue';
import {
  isDownloadableTrack,
  openAddTracksToPlaylistModal,
  openBatchDownloadModal,
} from '@/utils/downloadClient';
import TrackList from '@/components/TrackList.vue';
import Cover from '@/components/Cover.vue';
import Modal from '@/components/Modal.vue';

const specialPlaylist = {
  2829816518: {
    name: '欧美私人订制',
    gradient: 'gradient-pink-purple-blue',
  },
  2890490211: {
    name: '助眠鸟鸣声',
    gradient: 'gradient-green',
  },
  5089855855: {
    name: '夜的胡思乱想',
    gradient: 'gradient-moonstone-blue',
  },
  2888212971: {
    name: '全球百大DJ',
    gradient: 'gradient-orange-red',
  },
  2829733864: {
    name: '睡眠伴侣',
    gradient: 'gradient-midnight-blue',
  },
  2829844572: {
    name: '洗澡时听的歌',
    gradient: 'gradient-yellow',
  },
  2920647537: {
    name: '还是会想你',
    gradient: 'gradient-dark-blue-midnight-blue',
  },
  2890501416: {
    name: '助眠白噪声',
    gradient: 'gradient-sky-blue',
  },
  5217150082: {
    name: '摇滚唱片行',
    gradient: 'gradient-yellow-red',
  },
  2829961453: {
    name: '古风音乐大赏',
    gradient: 'gradient-fog',
  },
  4923261701: {
    name: 'Trance',
    gradient: 'gradient-light-red-light-blue ',
  },
  5212729721: {
    name: '欧美点唱机',
    gradient: 'gradient-indigo-pink-yellow',
  },
  3103434282: {
    name: '甜蜜少女心',
    gradient: 'gradient-pink',
  },
  2829896389: {
    name: '日系私人订制',
    gradient: 'gradient-yellow-pink',
  },
  2829779628: {
    name: '运动随身听',
    gradient: 'gradient-orange-red',
  },
  2860654884: {
    name: '独立女声精选',
    gradient: 'gradient-sharp-blue',
  },
  898150: {
    name: '浪漫婚礼专用',
    gradient: 'gradient-pink',
  },
  2638104052: {
    name: '牛奶泡泡浴',
    gradient: 'gradient-fog',
  },
  5317236517: {
    name: '后朋克精选',
    gradient: 'gradient-pink-purple-blue',
  },
  2821115454: {
    name: '一周原创发现',
    gradient: 'gradient-blue-purple',
  },
  2829883282: {
    name: '华语私人雷达',
    gradient: 'gradient-yellow-red',
  },
  3136952023: {
    name: '私人雷达',
    gradient: 'gradient-radar',
  },
};

export default {
  name: 'Playlist',
  components: {
    InterfaceLayout,
    PageLayout,
    Cover,
    ButtonTwoTone,
    TrackList,
    Modal,
    ContextMenu,
    MultiSelectBar,
  },
  inject: { themeSurface: { default: null } },
  data() {
    return {
      pages: null,
      loadError: false,
      loadSeq: 0,
      savingOrder: false,
      active: true,
      playlist: {
        id: 0,
        coverImgUrl: '',
        creator: {
          userId: '',
        },
        trackIds: [],
      },
      showFullDescription: false,
      showEditModal: false,
      editSaving: false,
      editForm: {
        name: '',
        description: '',
      },
      searchKeyWords: '', // 搜索使用的关键字
      inputSearchKeyWords: '', // 搜索框中正在输入的关键字
      inputFocus: false,
      debounceTimeout: null,
      sortKey: 'default', // default | name | artist | duration
      sortOrder: 'asc',
      selectionMode: false,
      selectedTrackIds: [],
      removingSelected: false,
      hasActivatedOnce: false,
      loadedMutationRev: 0,
      loadedLikedSongsRef: null,
      progressTimer: null,
    };
  },
  computed: {
    ...mapState(['player', 'data']),
    isTauri() {
      return process.env.IS_TAURI === true;
    },
    playlistDownloadName() {
      if (this.isLikeSongsPage) return '我喜欢的音乐';
      return (
        this.specialPlaylistInfo?.name || this.playlist?.name || '歌单下载'
      );
    },
    sortOptions() {
      return [
        { key: 'default', label: '默认' },
        { key: 'name', label: '歌名' },
        { key: 'artist', label: '歌手' },
        { key: 'duration', label: '时长' },
      ];
    },
    isLikeSongsPage() {
      return this.$route.name === 'likedSongs';
    },
    specialPlaylistInfo() {
      return specialPlaylist[this.playlist.id];
    },
    isUserOwnPlaylist() {
      const uid = this.data?.user?.userId;
      return (
        Boolean(uid) &&
        this.playlist?.creator?.userId === uid &&
        this.playlist.id !== this.data?.likedSongPlaylistID
      );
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
    canReorderTracks() {
      return (
        this.isUserOwnPlaylist &&
        !this.savingOrder &&
        !this.removingSelected &&
        !this.pages?.loading &&
        !this.isLikeSongsPage &&
        !this.searchKeyWords &&
        this.sortKey === 'default' &&
        this.tracks.length > 1
      );
    },
    targetId() {
      return this.isLikeSongsPage
        ? this.data.likedSongPlaylistID
        : this.$route.params.id;
    },
    tracks() {
      return this.pages?.items || [];
    },
    scanning() {
      return Boolean(this.searchKeyWords) || this.sortKey !== 'default';
    },
    filteredTracks() {
      return filterTracks(
        this.tracks,
        this.searchKeyWords,
        this.sortKey,
        this.sortOrder
      );
    },
    downloadableFilteredTracks() {
      return this.filteredTracks.filter(isDownloadableTrack);
    },
    selectedTrackObjects() {
      const set = new Set((this.selectedTrackIds || []).map(String));
      if (!set.size) return [];
      return this.tracks.filter(
        t => isDownloadableTrack(t) && set.has(String(t.id))
      );
    },
    allFilteredSelected() {
      if (!this.downloadableFilteredTracks.length) return false;
      const set = new Set((this.selectedTrackIds || []).map(String));
      return this.downloadableFilteredTracks.every(t => set.has(String(t.id)));
    },
  },
  watch: {
    inputSearchKeyWords(value) {
      clearTimeout(this.debounceTimeout);
      if (!value) {
        this.searchKeyWords = '';
        return;
      }
      this.debounceTimeout = setTimeout(() => {
        this.searchKeyWords = value;
      }, 160);
    },
    scanning(needed) {
      if (!this.pages || !this.active) return;
      if (needed) this.pages.load(true);
      else this.pages.pause();
    },
    'data.user.userId'() {
      this.pages?.pause();
      this.pages = null;
      if (this.active) this.loadData(this.targetId);
      else this.invalidateData();
    },
    'data.likedSongPlaylistID'(id) {
      if (this.active && this.isLikeSongsPage && id) this.loadData(id);
    },
  },
  beforeUnmount() {
    if (this.showFullDescription) this.toggleFullDescription();
    if (this.showEditModal) this.closeEditPlaylist();
    this.invalidateData();
    this.exitSelectionMode();
  },
  activated() {
    this.active = true;
    const firstActivate = !this.hasActivatedOnce;
    this.hasActivatedOnce = true;
    if (!firstActivate) {
      if (
        !this.pages ||
        getPlaylistMutationRev(this.targetId) !== this.loadedMutationRev ||
        (this.isLikeSongsPage &&
          this.$store.state.liked.songs !== this.loadedLikedSongsRef)
      )
        this.loadData(this.targetId);
      else if (this.scanning) this.pages.load(true);
    }
    this.$nextTick(() => {
      this.$root?.$refs?.scrollbar?.restorePosition();
      this.$refs.trackList?.syncVirtualWindow?.(true);
    });
  },
  deactivated() {
    if (this.showFullDescription) this.toggleFullDescription();
    if (this.showEditModal) this.closeEditPlaylist();
    this.active = false;
    this.invalidateData();
    this.searchKeyWords = this.inputSearchKeyWords;
    this.exitSelectionMode();
  },
  created() {
    this.loadData(this.targetId);
  },
  methods: {
    ...mapActions(['showToast']),
    playInMode(shuffle) {
      if (!this.filteredTracks.length) return;
      if (this.player.shuffle !== shuffle) this.player.shuffle = shuffle;
      this.playPlaylistByID();
    },
    playPlaylistByID(index) {
      this.pages?.play(
        this.player,
        this.playlist.id,
        this.filteredTracks,
        index
      );
    },
    clearToolbarSearch() {
      clearTimeout(this.debounceTimeout);
      this.inputSearchKeyWords = '';
      this.searchKeyWords = '';
    },
    toggleSort(key) {
      if (this.sortKey === key && key !== 'default') {
        this.sortOrder = this.sortOrder === 'asc' ? 'desc' : 'asc';
      } else {
        this.sortKey = key;
        this.sortOrder = 'asc';
      }
    },
    likePlaylist(toast = false) {
      if (!isAccountLoggedIn()) {
        this.showToast(locale.t('toast.needToLogin'));
        return;
      }
      subscribePlaylist({
        id: this.playlist.id,
        t: this.playlist.subscribed ? 2 : 1,
      }).then(data => {
        if (data.code === 200) {
          this.playlist.subscribed = !this.playlist.subscribed;
          if (toast === true)
            this.showToast(
              this.playlist.subscribed ? '已保存到音乐库' : '已从音乐库删除'
            );
        }
      });
    },
    invalidateData() {
      this.loadSeq++;
      this.pages?.pause();
      clearTimeout(this.debounceTimeout);
      clearTimeout(this.progressTimer);
      if (this.progressTimer) NProgress.done();
      this.progressTimer = null;
    },
    async loadData(id) {
      this.invalidateData();
      this.exitSelectionMode();
      this.loadError = false;
      this.pages = null;
      if (!id) return;
      const seq = this.loadSeq;
      this.loadedMutationRev = getPlaylistMutationRev(id);
      if (this.isLikeSongsPage)
        this.loadedLikedSongsRef = this.$store.state.liked.songs;
      this.progressTimer = setTimeout(() => NProgress.start(), 1000);
      try {
        const data = await getPlaylistDetail(id, true);
        if (seq !== this.loadSeq) return;
        if (!data?.playlist) throw new Error(data?.msg || '歌单加载失败');
        this.playlist = data.playlist;
        this.pages = new PlaylistPages(data.playlist);
        if (!this.tracks.length || this.scanning)
          this.pages.load(this.scanning);
      } catch (err) {
        if (seq !== this.loadSeq) return;
        this.loadError = true;
        this.showToast(err.message);
      } finally {
        if (seq === this.loadSeq) {
          clearTimeout(this.progressTimer);
          this.progressTimer = null;
          NProgress.done();
        }
      }
    },
    openMenu(e) {
      this.$refs.playlistMenu.openMenu(e);
    },
    toggleSelectionMode() {
      if (this.selectionMode) {
        this.exitSelectionMode();
      } else {
        this.selectionMode = true;
      }
    },
    exitSelectionMode() {
      this.selectionMode = false;
      this.selectedTrackIds = [];
    },
    selectAllFiltered() {
      const next = new Set((this.selectedTrackIds || []).map(String));
      for (const t of this.downloadableFilteredTracks) {
        next.add(String(t.id));
      }
      this.selectedTrackIds = Array.from(next);
    },
    clearSelection() {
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
      openAddTracksToPlaylistModal(
        this.selectedTrackObjects.map(t => t.id),
        {
          onSuccess: () => this.exitSelectionMode(),
        }
      );
    },
    async removeSelectedFromPlaylist(single) {
      if (this.removingSelected || this.savingOrder) return;
      if (!isAccountLoggedIn()) {
        this.showToast(locale.t('toast.needToLogin'));
        return;
      }
      if (!this.canRemoveFromCurrentPlaylist) {
        this.showToast('只能从自己创建的歌单移除歌曲');
        return;
      }
      const targets = single ? [single] : this.selectedTrackObjects;
      if (!targets.length) {
        this.showToast('请先勾选至少一首歌曲');
        return;
      }
      const ids = new Set(targets.map(t => String(t.id)));
      const question = single
        ? `确定要从歌单删除 ${single.name}？`
        : `确定要从当前歌单移除已选的 ${ids.size} 首歌曲？`;
      if (!confirm(question)) return;
      const pages = this.pages;
      this.removingSelected = true;
      try {
        const res = await addOrRemoveTrackFromPlaylist({
          op: 'del',
          pid: this.playlist.id,
          tracks: [...ids].join(','),
        });
        if (pages !== this.pages) return;
        const code = res?.body?.code ?? res?.code;
        if (code !== 200) {
          this.showToast(
            res?.body?.message || res?.message || '移出当前歌单失败'
          );
          return;
        }
        pages.remove(this.playlist, ids);
        this.loadedMutationRev = getPlaylistMutationRev(this.playlist.id);
        if (this.active && this.scanning) pages.load(true);
        this.$store.dispatch('fetchLikedPlaylist');
        if (this.playlist.id === this.data?.likedSongPlaylistID) {
          this.$store.dispatch('fetchLikedSongs');
        }
        this.showToast(`已从当前歌单移除 ${ids.size} 首歌曲`);
        this.exitSelectionMode();
      } catch (err) {
        if (pages !== this.pages) return;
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
      openBatchDownloadModal(
        this.selectedTrackObjects,
        this.playlistDownloadName,
        {
          onSuccess: () => this.exitSelectionMode(),
        }
      );
    },
    deletePlaylist() {
      if (!isAccountLoggedIn()) {
        this.showToast(locale.t('toast.needToLogin'));
        return;
      }
      let confirmation = confirm(`确定要删除歌单 ${this.playlist.name}？`);
      if (confirmation === true) {
        deletePlaylist(this.playlist.id).then(data => {
          if (data.code === 200) {
            nativeAlert(`已删除歌单 ${this.playlist.name}`);
            this.$router.go(-1);
          } else {
            nativeAlert('发生错误');
          }
        });
      }
    },
    editPlaylist() {
      if (!isAccountLoggedIn()) {
        this.showToast(locale.t('toast.needToLogin'));
        return;
      }
      this.editForm = {
        name: this.playlist.name || '',
        description: this.playlist.description || '',
      };
      this.showEditModal = true;
      this.$store.commit('enableScrolling', false);
    },
    closeEditPlaylist() {
      this.showEditModal = false;
      this.$store.commit('enableScrolling', true);
    },
    async saveEditPlaylist() {
      const name = String(this.editForm.name || '').trim();
      const desc = String(this.editForm.description || '').trim();
      if (!name || this.editSaving) return;
      this.editSaving = true;
      try {
        const tasks = [];
        if (name !== (this.playlist.name || '')) {
          tasks.push(updatePlaylistName({ id: this.playlist.id, name }));
        }
        if (desc !== (this.playlist.description || '')) {
          tasks.push(updatePlaylistDesc({ id: this.playlist.id, desc }));
        }
        if (tasks.length) {
          const results = await Promise.all(tasks);
          const failed = results.find(r => r && r.code && r.code !== 200);
          if (failed) {
            this.showToast(failed.message || failed.msg || '更新歌单信息失败');
            return;
          }
          this.playlist.name = name;
          this.playlist.description = desc;
          this.loadedMutationRev = getPlaylistMutationRev(this.playlist.id);
          this.$store.dispatch('fetchLikedPlaylist');
          this.showToast('歌单信息已更新');
        }
        this.closeEditPlaylist();
      } catch (err) {
        this.showToast(
          err?.response?.data?.msg || err?.message || '更新歌单信息失败'
        );
      } finally {
        this.editSaving = false;
      }
    },
    async onReorderTrack({ fromIndex, toIndex }) {
      if (!this.canReorderTracks) return;
      if (!isAccountLoggedIn()) {
        this.showToast(locale.t('toast.needToLogin'));
        return;
      }
      const pages = this.pages;
      const previous = this.playlist.trackIds;
      const ordered = previous.slice();
      const [moved] = ordered.splice(pages.positions[fromIndex], 1);
      ordered.splice(pages.positions[toIndex], 0, moved);
      this.savingOrder = true;
      this.playlist.trackIds = Object.freeze(ordered);
      pages.resetOrder(ordered);

      try {
        const res = await updatePlaylistTrackOrder({
          pid: this.playlist.id,
          ids: pages.ids,
        });
        if (pages !== this.pages) return;
        if (res && res.code && res.code !== 200) {
          throw new Error(res.message || res.msg || '排序保存失败');
        }
        this.loadedMutationRev = getPlaylistMutationRev(this.playlist.id);
        this.showToast('歌单歌曲顺序已保存');
      } catch (err) {
        if (pages !== this.pages) return;
        pages.resetOrder(previous);
        this.playlist.trackIds = previous;
        this.showToast(
          err?.response?.data?.msg || err?.message || '保存歌曲顺序失败'
        );
      } finally {
        this.savingOrder = false;
      }
    },
    toggleFullDescription() {
      this.showFullDescription = !this.showFullDescription;
      if (this.showFullDescription) {
        this.$store.commit('enableScrolling', false);
      } else {
        this.$store.commit('enableScrolling', true);
      }
    },
  },
};
</script>

<style lang="scss" scoped>
.playlist {
  margin-top: 32px;
}

.playlist-toolbar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 12px;
  margin-bottom: 16px;

  .toolbar-search {
    display: flex;
    align-items: center;
    height: 34px;
    width: 280px;
    max-width: 100%;
    padding: 0 10px;
    border-radius: 8px;
    background: var(--color-secondary-bg-for-transparent);
    transition: background 0.15s;

    &.active {
      background: var(--color-primary-bg-for-transparent);
      .svg-icon {
        color: var(--color-primary);
        opacity: 1;
      }
    }
    .svg-icon {
      width: 15px;
      height: 15px;
      color: var(--color-text);
      opacity: 0.45;
      margin-right: 8px;
      flex-shrink: 0;
    }
    input {
      flex: 1;
      min-width: 0;
      border: none;
      background: transparent;
      color: var(--color-text);
      font-size: 14px;
      font-weight: 500;
    }
    .clear-btn {
      font-size: 12px;
      color: var(--color-text);
      opacity: 0.5;
      padding: 2px 4px;
      &:hover {
        opacity: 1;
      }
    }
  }

  .toolbar-sort {
    display: flex;
    align-items: center;
    gap: 6px;

    .reorder-hint {
      font-size: 12px;
      padding: 4px 10px;
      border-radius: 999px;
      background: var(--color-secondary-bg-for-transparent);
      color: var(--color-text);
      opacity: 0.72;
    }

    .match-count {
      font-size: 12px;
      color: var(--color-secondary);
      margin-right: 6px;
    }
    .sort-btn {
      font-size: 13px;
      font-weight: 600;
      padding: 5px 10px;
      border-radius: 7px;
      color: var(--color-text);
      opacity: 0.68;
      background: var(--color-secondary-bg-for-transparent);
      transition:
        opacity 0.15s ease,
        background-color 0.15s ease,
        color 0.15s ease;

      &:hover {
        opacity: 1;
      }
      &.active {
        opacity: 1;
        background: var(--color-primary-bg-for-transparent);
        color: var(--color-primary);
      }
    }
  }
}
.playlist-info {
  display: flex;
  margin-bottom: 72px;
  position: relative;
  .info {
    display: flex;
    flex-direction: column;
    justify-content: center;
    flex: 1;
    margin-left: 56px;
    .title {
      font-size: 36px;
      font-weight: 700;
      color: var(--color-text);

      .lock-icon {
        opacity: 0.28;
        color: var(--color-text);
        margin-right: 8px;
        .svg-icon {
          height: 26px;
          width: 26px;
        }
      }
    }
    .artist {
      font-size: 18px;
      opacity: 0.88;
      color: var(--color-text);
      margin-top: 24px;
    }
    .date-and-count {
      font-size: 14px;
      opacity: 0.68;
      color: var(--color-text);
      margin-top: 2px;
    }
    .description {
      font-size: 14px;
      opacity: 0.68;
      color: var(--color-text);
      margin-top: 24px;
      display: -webkit-box;
      -webkit-box-orient: vertical;
      -webkit-line-clamp: 3;
      overflow: hidden;
      cursor: pointer;
      &:hover {
        transition: opacity 0.3s;
        opacity: 0.88;
      }
    }
    .buttons {
      margin-top: 32px;
      display: flex;
      button {
        margin-right: 16px;
      }
    }
  }
}

.special-playlist {
  margin-top: 192px;
  margin-bottom: 128px;
  border-radius: 1.25em;
  text-align: center;

  @keyframes letterSpacing4 {
    from {
      letter-spacing: 0px;
    }

    to {
      letter-spacing: 4px;
    }
  }

  @keyframes letterSpacing1 {
    from {
      letter-spacing: 0px;
    }

    to {
      letter-spacing: 1px;
    }
  }

  .title {
    font-size: 84px;
    line-height: 1.05;
    font-weight: 700;
    text-transform: uppercase;

    letter-spacing: 4px;
    animation-duration: 0.8s;
    animation-name: letterSpacing4;
    -webkit-text-fill-color: transparent;
    background-clip: text;
    // background-image: linear-gradient(
    //   225deg,
    //   var(--color-primary),
    //   var(--color-primary)
    // );

    img {
      height: 78px;
      border-radius: 0.125em;
      margin-right: 24px;
    }
  }
  .subtitle {
    font-size: 18px;
    letter-spacing: 1px;
    margin: 28px 0 54px 0;
    animation-duration: 0.8s;
    animation-name: letterSpacing1;
    text-transform: uppercase;
    color: var(--color-text);
  }
  .buttons {
    margin-top: 32px;
    display: flex;
    justify-content: center;
    button {
      margin-right: 16px;
    }
  }
}

.gradient-test {
  background-image: linear-gradient(to left, #92fe9d 0%, #00c9ff 100%);
}

[data-theme='dark'] {
  .gradient-radar {
    background-image: linear-gradient(to left, #92fe9d 0%, #00c9ff 100%);
  }
}

.gradient-radar {
  background-image: linear-gradient(to left, #0ba360 0%, #3cba92 100%);
}

.gradient-blue-purple {
  background-image: linear-gradient(
    45deg,
    #89c4f5 0%,
    #6284ff 42%,
    #ff0000 100%
  );
}

.gradient-sharp-blue {
  background-image: linear-gradient(45deg, #00c6fb 0%, #005bea 100%);
}

.gradient-yellow-pink {
  background-image: linear-gradient(45deg, #f6d365 0%, #fda085 100%);
}

.gradient-pink {
  background-image: linear-gradient(45deg, #ee9ca7 0%, #ffdde1 100%);
}

.gradient-indigo-pink-yellow {
  background-image: linear-gradient(
    43deg,
    #4158d0 0%,
    #c850c0 46%,
    #ffcc70 100%
  );
}

.gradient-light-red-light-blue {
  background-image: linear-gradient(
    225deg,
    hsl(190, 30%, 50%) 0%,
    #081abb 38%,
    #ec3841 58%,
    hsl(13, 99%, 49%) 100%
  );
}

.gradient-fog {
  background:
    linear-gradient(-180deg, #bcc5ce 0%, #929ead 98%),
    radial-gradient(
      at top left,
      rgba(255, 255, 255, 0.3) 0%,
      rgba(0, 0, 0, 0.3) 100%
    );
  background-blend-mode: screen;
}

.gradient-red {
  background-image: linear-gradient(213deg, #ff0844 0%, #ffb199 100%);
}

.gradient-sky-blue {
  background-image: linear-gradient(147deg, #48c6ef 0%, #6f86d6 100%);
}

.gradient-dark-blue-midnight-blue {
  background-image: linear-gradient(213deg, #09203f 0%, #537895 100%);
}

.gradient-yellow-red {
  background: linear-gradient(147deg, #fec867 0%, #f72c61 100%);
}

.gradient-yellow {
  background: linear-gradient(147deg, #fceb02 0%, #fec401 100%);
}

.gradient-midnight-blue {
  background-image: linear-gradient(-20deg, #2b5876 0%, #4e4376 100%);
}

.gradient-orange-red {
  background-image: linear-gradient(147deg, #ffe53b 0%, #ff2525 74%);
}

.gradient-moonstone-blue {
  background-image: linear-gradient(
    147deg,
    hsl(200, 34%, 8%) 0%,
    hsl(204, 35%, 38%) 50%,
    hsl(200, 34%, 18%) 100%
  );
}

.gradient-pink-purple-blue {
  background-image: linear-gradient(
    to right,
    #ff3cac 0%,
    #784ba0 50%,
    #2b86c5 100%
  ) !important;
}

.gradient-green {
  background-image: linear-gradient(
    90deg,
    #c6f6d5,
    #68d391,
    #38b2ac
  ) !important;
}

.user-info {
  h1 {
    font-size: 42px;
    position: relative;
    color: var(--color-text);
    .avatar {
      height: 44px;
      margin-right: 12px;
      vertical-align: -7px;
      border-radius: 50%;
      border: rgba(0, 0, 0, 0.2);
    }
  }
}

.load-more {
  display: flex;
  justify-content: center;
  margin-top: 32px;
}

.edit-playlist-form {
  display: flex;
  flex-direction: column;
  gap: 10px;
  min-width: 360px;

  .form-label {
    font-size: 13px;
    font-weight: 600;
    color: var(--color-text);
    opacity: 0.78;
  }

  .form-input,
  .form-textarea {
    width: 100%;
    box-sizing: border-box;
    padding: 9px 12px;
    border-radius: 8px;
    border: 1px solid rgba(128, 128, 128, 0.24);
    background: var(--color-secondary-bg);
    color: var(--color-text);
    font-size: 14px;
    font-family: inherit;
    resize: vertical;
    &:focus {
      outline: none;
      border-color: var(--color-primary);
    }
  }
}

.modal-save-btn {
  padding: 7px 20px;
  border-radius: 8px;
  background: var(--color-primary);
  color: #fff;
  font-size: 14px;
  font-weight: 600;
  cursor: pointer;
  &:disabled {
    opacity: 0.45;
    cursor: not-allowed;
  }
}
</style>
