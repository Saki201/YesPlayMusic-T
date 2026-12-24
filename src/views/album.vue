<template>
  <PageLayout
    v-show="show"
    v-slot="{ regions }"
    class="album-page"
    name="client.album"
    :inactive="filteredMoreAlbums.length ? '' : 'related'"
    @reflow="syncTrackLists"
  >
    <InterfaceLayout
      name="page.album"
      :values="{
        count: tracks.length,
        selecting: selectionMode,
        discs: tracksByDisc.length,
      }"
      :actions="{ toggleSelection: toggleSelectionMode }"
    >
      <template #hero>
        <div v-bind="regions.hero" class="playlist-info">
          <InterfaceLayout name="page.albumHero">
            <template #cover>
              <Cover
                :id="album.id"
                :image-url="$filters.resizeImage(album.picUrl, 512)"
                :show-play-button="true"
                :always-show-shadow="themeSurface?.album?.shadow !== false"
                :click-cover-to-play="true"
                :fixed-size="themeSurface?.album?.coverSize || 288"
                type="album"
                :cover-hover="false"
                :play-button-size="18"
                @click.right="openMenu"
              />
            </template>
            <template #info>
              <div class="info">
                <InterfaceLayout
                  name="page.albumInfo"
                  :values="{ title, subtitle, count: tracks.length }"
                  :actions="{ showDescription: toggleFullDescription }"
                >
                  <template #badge>
                    <span
                      v-if="themeSurface?.album?.badge"
                      class="category-badge"
                      >{{ themeSurface?.album?.badge }}</span
                    >
                  </template>
                  <template #title>
                    <div class="title" @click.right="openMenu">
                      {{ title }}</div
                    >
                  </template>
                  <template #subtitle>
                    <div
                      v-if="subtitle !== ''"
                      class="subtitle"
                      @click.right="openMenu"
                      >{{ subtitle }}</div
                    >
                  </template>
                  <template #artist>
                    <div class="artist">
                      <span v-if="album.artist.id !== 104700">
                        <span
                          >{{
                            $filters.formatAlbumType(album.type, album)
                          }}
                          by </span
                        ><router-link :to="`/artist/${album.artist.id}`">{{
                          album.artist.name
                        }}</router-link></span
                      >
                      <span v-else>Compilation by Various Artists</span>
                    </div>
                  </template>
                  <template #summary>
                    <div class="date-and-count">
                      <span
                        v-if="(album.mark & 1048576) === 1048576"
                        class="explicit-symbol"
                        ><ExplicitSymbol
                      /></span>
                      <span :title="$filters.formatDate(album.publishTime)">{{
                        new Date(album.publishTime).getFullYear()
                      }}</span>
                      <span> · {{ album.size }} {{ $t('common.songs') }}</span
                      >,
                      {{ $filters.formatTime(albumTime, 'Human') }}
                    </div>
                  </template>
                  <template #description>
                    <div class="description" @click="toggleFullDescription">
                      {{ album.description }}
                    </div>
                  </template>
                  <template #actions>
                    <div class="buttons" style="margin-top: 32px">
                      <InterfaceLayout
                        name="page.albumActions"
                        :values="{ selecting: selectionMode }"
                        :actions="{ toggleSelection: toggleSelectionMode }"
                      >
                        <template #play>
                          <ButtonTwoTone
                            icon-class="play"
                            @click="playAlbumByID(album.id)"
                          >
                            {{ $t('common.play') }}
                          </ButtonTwoTone>
                        </template>
                        <template #save>
                          <ButtonTwoTone
                            :icon-class="
                              dynamicDetail.isSub ? 'heart-solid' : 'heart'
                            "
                            :icon-button="true"
                            :horizontal-padding="0"
                            :color="dynamicDetail.isSub ? 'blue' : 'grey'"
                            :text-color="dynamicDetail.isSub ? '#335eea' : ''"
                            :background-color="
                              dynamicDetail.isSub
                                ? 'var(--color-secondary-bg)'
                                : ''
                            "
                            @click="likeAlbum"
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
      <template #tracks>
        <div v-if="tracksByDisc.length > 1" v-bind="regions.tracks">
          <div v-for="item in tracksByDisc" :key="item.disc">
            <h2 class="disc">Disc {{ item.disc }}</h2>
            <TrackList
              :id="album.id"
              ref="trackList"
              :tracks="item.tracks"
              :type="'album'"
              :list-name="album.name || ''"
              :album-object="album"
              :selection-mode="selectionMode"
              :selected-ids="selectedTrackIds"
              :allow-quick-select="true"
              @update:selected-ids="selectedTrackIds = $event"
              @enter-selection="selectionMode = true"
            />
          </div>
        </div>
        <div v-else v-bind="regions.tracks">
          <TrackList
            :id="album.id"
            ref="trackList"
            :tracks="tracks"
            :type="'album'"
            :list-name="album.name || ''"
            :album-object="album"
            :selection-mode="selectionMode"
            :selected-ids="selectedTrackIds"
            :allow-quick-select="true"
            @update:selected-ids="selectedTrackIds = $event"
            @enter-selection="selectionMode = true"
          />
        </div>
      </template>
      <template #selection>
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
      </template>
      <template #credits>
        <div v-bind="regions.credits" class="extra-info">
          <InterfaceLayout name="page.albumCredits">
            <template #time>
              <div class="album-time"></div>
            </template>
            <template #date>
              <div class="release-date">
                {{ $t('album.released') }}
                {{ $filters.formatDate(album.publishTime, 'MMMM D, YYYY') }}
              </div>
            </template>
            <template #company>
              <div v-if="album.company" class="copyright">
                © {{ album.company }}
              </div>
            </template>
          </InterfaceLayout>
        </div>
      </template>
      <template #related>
        <div
          v-if="filteredMoreAlbums.length !== 0"
          v-bind="regions.related"
          class="more-by"
        >
          <div class="section-title">
            More by
            <router-link :to="`/artist/${album.artist.id}`"
              >{{ album.artist.name }}
            </router-link>
          </div>
          <div>
            <CoverRow
              type="album"
              :items="filteredMoreAlbums"
              sub-text="albumType+releaseYear"
            />
          </div>
        </div>
      </template>
    </InterfaceLayout>
    <Teleport v-if="showFullDescription" to="[data-theme-surface]">
      <Modal
        show
        :close="toggleFullDescription"
        :show-footer="false"
        :click-outside-hide="true"
        :title="$t('album.albumDesc')"
      >
        <p class="description-fulltext">
          {{ album.description }}
        </p>
      </Modal>
    </Teleport>
    <ContextMenu ref="albumMenu">
      <!-- <div class="item">{{ $t('contextMenu.addToQueue') }}</div> -->
      <div class="item" @click="likeAlbum(true)">{{
        dynamicDetail.isSub
          ? $t('contextMenu.removeFromLibrary')
          : $t('contextMenu.saveToLibrary')
      }}</div>
      <div class="item" @click="addAlbumToPlaylist">{{
        $t('contextMenu.addToPlaylist')
      }}</div>
      <div class="item" @click="copyUrl(album.id)">{{
        $t('contextMenu.copyUrl')
      }}</div>
      <div class="item" @click="openInBrowser(album.id)">{{
        $t('contextMenu.openInBrowser')
      }}</div>
    </ContextMenu>
  </PageLayout>
</template>

<script>
import InterfaceLayout from '@/extensions/interface/InterfaceLayout.vue';
import PageLayout from '@/extensions/PageLayout.vue';
import { mapActions, mapState } from 'vuex';
import { getArtistAlbum } from '@/api/artist';
import { getTrackDetail } from '@/api/track';
import { getAlbum, albumDynamicDetail, likeAAlbum } from '@/api/album';
import locale from '@/locale';
import {
  freezeTracks,
  splitSoundtrackAlbumTitle,
  splitAlbumTitle,
} from '@/utils/common';
import NProgress from 'nprogress';
import { isAccountLoggedIn } from '@/utils/auth';

import ExplicitSymbol from '@/components/ExplicitSymbol.vue';
import ButtonTwoTone from '@/components/ButtonTwoTone.vue';
import ContextMenu from '@/components/ContextMenu.vue';
import MultiSelectBar from '@/components/MultiSelectBar.vue';
import {
  isDownloadableTrack,
  openAddTracksToPlaylistModal,
  openBatchDownloadModal,
} from '@/utils/downloadClient';
import TrackList from '@/components/TrackList.vue';
import CoverRow from '@/components/CoverRow.vue';
import Cover from '@/components/Cover.vue';
import Modal from '@/components/Modal.vue';

export default {
  name: 'Album',
  components: {
    InterfaceLayout,
    PageLayout,
    Cover,
    ButtonTwoTone,
    TrackList,
    ExplicitSymbol,
    CoverRow,
    Modal,
    ContextMenu,
    MultiSelectBar,
  },
  inject: { themeSurface: { default: null } },
  beforeRouteUpdate(to, from, next) {
    this.exitSelectionMode();
    this.show = false;
    this.loadData(to.params.id);
    next();
  },
  data() {
    return {
      show: false,
      album: {
        id: 0,
        picUrl: '',
        artist: {
          id: 0,
        },
      },
      tracks: [],
      showFullDescription: false,
      moreAlbums: [],
      dynamicDetail: {},
      subtitle: '',
      title: '',
      selectionMode: false,
      selectedTrackIds: [],
    };
  },
  computed: {
    ...mapState(['player', 'data']),
    isTauri() {
      return process.env.IS_TAURI === true;
    },
    albumTime() {
      let time = 0;
      this.tracks.map(t => (time = time + t.dt));
      return time;
    },
    filteredMoreAlbums() {
      let moreAlbums = this.moreAlbums.filter(a => a.id !== this.album.id);
      let realAlbums = moreAlbums.filter(a => a.type === '专辑');
      let eps = moreAlbums.filter(
        a => a.type === 'EP' || (a.type === 'EP/Single' && a.size > 1)
      );
      let restItems = moreAlbums.filter(
        a =>
          realAlbums.find(a1 => a1.id === a.id) === undefined &&
          eps.find(a1 => a1.id === a.id) === undefined
      );
      if (realAlbums.length === 0) {
        return [...realAlbums, ...eps, ...restItems].slice(0, 5);
      } else {
        return [...realAlbums, ...restItems].slice(0, 5);
      }
    },
    tracksByDisc() {
      if (this.tracks.length <= 1) return [];
      const groups = new Map();
      for (const track of this.tracks) {
        const key = String(track.cd ?? '');
        if (!groups.has(key)) groups.set(key, []);
        groups.get(key).push(track);
      }
      return Array.from(groups.entries())
        .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
        .map(([disc, tracks]) => ({ disc, tracks }));
    },
    downloadableTracks() {
      return (this.tracks || []).filter(isDownloadableTrack);
    },
    selectedTrackObjects() {
      const set = new Set((this.selectedTrackIds || []).map(String));
      if (!set.size) return [];
      return this.downloadableTracks.filter(t => set.has(String(t.id)));
    },
    allTracksSelected() {
      if (!this.downloadableTracks.length) return false;
      const set = new Set((this.selectedTrackIds || []).map(String));
      return this.downloadableTracks.every(t => set.has(String(t.id)));
    },
  },
  beforeUnmount() {
    if (this._progressTimer) {
      clearTimeout(this._progressTimer);
      this._progressTimer = null;
    }
    if (this.showFullDescription) {
      this.$store.commit('enableScrolling', true);
    }
    this.exitSelectionMode();
  },
  activated() {
    this.$nextTick(() => {
      this.$root?.$refs?.scrollbar?.restorePosition();
      this.syncTrackLists();
    });
  },
  deactivated() {
    if (this.showFullDescription) this.toggleFullDescription();
    if (this._progressTimer) {
      clearTimeout(this._progressTimer);
      this._progressTimer = null;
    }
    this.exitSelectionMode();
  },
  created() {
    this.loadData(this.$route.params.id);
  },
  methods: {
    syncTrackLists() {
      const lists = this.$refs.trackList;
      if (Array.isArray(lists)) {
        lists.forEach(list => list?.syncVirtualWindow?.(true));
      } else {
        lists?.syncVirtualWindow?.(true);
      }
    },
    ...mapActions(['showToast']),
    playAlbumByID(id, trackID = 'first') {
      this.$store.state.player.playAlbumByID(id, trackID);
    },
    likeAlbum(toast = false) {
      if (!isAccountLoggedIn()) {
        this.showToast(locale.t('toast.needToLogin'));
        return;
      }
      likeAAlbum({
        id: this.album.id,
        t: this.dynamicDetail.isSub ? 0 : 1,
      })
        .then(data => {
          if (data.code === 200) {
            this.dynamicDetail.isSub = !this.dynamicDetail.isSub;
            if (toast === true)
              this.showToast(
                this.dynamicDetail.isSub ? '已保存到音乐库' : '已从音乐库删除'
              );
          }
        })
        .catch(error => {
          this.showToast(`${error.response.data.message || error}`);
        });
    },
    formatTitle() {
      let splitTitle = splitSoundtrackAlbumTitle(this.album.name);
      let splitTitle2 = splitAlbumTitle(splitTitle.title);
      this.title = splitTitle2.title;
      if (splitTitle.subtitle !== '' && splitTitle2.subtitle !== '') {
        this.subtitle = splitTitle.subtitle + ' · ' + splitTitle2.subtitle;
      } else {
        this.subtitle =
          splitTitle.subtitle === ''
            ? splitTitle2.subtitle
            : splitTitle.subtitle;
      }
    },
    loadData(id) {
      if (this._progressTimer) clearTimeout(this._progressTimer);
      this._progressTimer = setTimeout(() => {
        this._progressTimer = null;
        if (!this.show) NProgress.start();
      }, 1000);
      getAlbum(id).then(data => {
        this.album = data.album;
        this.tracks = freezeTracks(data.songs);
        this.formatTitle();
        if (this._progressTimer) {
          clearTimeout(this._progressTimer);
          this._progressTimer = null;
        }
        NProgress.done();
        this.show = true;

        // to get explicit mark
        let trackIDs = this.tracks.map(t => t.id);
        getTrackDetail(trackIDs.join(',')).then(data => {
          this.tracks = freezeTracks(data.songs);
        });

        // get more album by this artist
        getArtistAlbum({ id: this.album.artist.id, limit: 100 }).then(data => {
          this.moreAlbums = data.hotAlbums;
        });
      });
      albumDynamicDetail(id).then(data => {
        this.dynamicDetail = data;
      });
    },
    toggleFullDescription() {
      this.showFullDescription = !this.showFullDescription;
      if (this.showFullDescription) {
        this.$store.commit('enableScrolling', false);
      } else {
        this.$store.commit('enableScrolling', true);
      }
    },
    openMenu(e) {
      this.$refs.albumMenu.openMenu(e);
    },
    toggleSelectionMode() {
      if (this.selectionMode) this.exitSelectionMode();
      else this.selectionMode = true;
    },
    exitSelectionMode() {
      this.selectionMode = false;
      this.selectedTrackIds = [];
    },
    selectAllTracks() {
      this.selectedTrackIds = this.downloadableTracks.map(t => String(t.id));
    },
    clearSelection() {
      this.selectedTrackIds = [];
    },
    addAlbumToPlaylist() {
      if (!isAccountLoggedIn()) {
        this.showToast(locale.t('toast.needToLogin'));
        return;
      }
      const ids = (this.tracks || []).map(t => t.id).filter(Boolean);
      if (!ids.length) return;
      openAddTracksToPlaylistModal(ids);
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
        { onSuccess: () => this.exitSelectionMode() }
      );
    },
    downloadSelectedTracks() {
      if (!this.selectedTrackObjects.length) {
        this.showToast('请先勾选至少一首歌曲');
        return;
      }
      openBatchDownloadModal(
        this.selectedTrackObjects,
        this.album?.name || '专辑下载',
        {
          onSuccess: () => this.exitSelectionMode(),
        }
      );
    },
    copyUrl(id) {
      let showToast = this.showToast;
      this.$copyText(`https://music.163.com/#/album?id=${id}`)
        .then(function () {
          showToast(locale.t('toast.copied'));
        })
        .catch(error => {
          showToast(`${locale.t('toast.copyFailed')}${error}`);
        });
    },
    openInBrowser(id) {
      const url = `https://music.163.com/#/album?id=${id}`;
      window.open(url);
    },
  },
};
</script>

<style lang="scss" scoped>
.album-page {
  margin-top: 32px;
}
.playlist-info {
  display: flex;
  width: 78vw;
  margin-bottom: 72px;
  .info {
    display: flex;
    flex-direction: column;
    justify-content: center;
    flex: 1;
    margin-left: 56px;
    color: var(--color-text);
    .title {
      font-size: 56px;
      font-weight: 700;
    }
    .subtitle {
      font-size: 22px;
      font-weight: 600;
    }
    .artist {
      font-size: 18px;
      opacity: 0.88;
      margin-top: 24px;
      a {
        font-weight: 600;
      }
    }
    .date-and-count {
      font-size: 14px;
      opacity: 0.68;
      margin-top: 2px;
    }
    .description {
      user-select: none;
      font-size: 14px;
      opacity: 0.68;
      margin-top: 24px;
      display: -webkit-box;
      -webkit-box-orient: vertical;
      -webkit-line-clamp: 3;
      overflow: hidden;
      cursor: pointer;
      white-space: pre-line;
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
.disc {
  color: var(--color-text);
}

.explicit-symbol {
  opacity: 0.28;
  color: var(--color-text);
  margin-right: 4px;
  :deep(.svg-icon) {
    margin-bottom: -3px;
  }
}

.extra-info {
  margin-top: 36px;
  margin-bottom: 36px;
  font-size: 12px;
  opacity: 0.48;
  color: var(--color-text);
  div {
    margin-bottom: 4px;
  }
  .album-time {
    opacity: 0.68;
  }
}

.more-by {
  border-top: 1px solid rgba(128, 128, 128, 0.18);

  padding-top: 22px;
  .section-title {
    font-size: 22px;
    font-weight: 600;
    opacity: 0.88;
    color: var(--color-text);
    margin-bottom: 20px;
  }
}
.description-fulltext {
  font-size: 16px;
  margin-top: 24px;
  display: -webkit-box;
  -webkit-box-orient: vertical;
  overflow: hidden;
  white-space: pre-line;
}
</style>
