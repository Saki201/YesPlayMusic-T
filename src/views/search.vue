<template>
  <PageLayout
    v-show="show"
    v-slot="{ regions }"
    class="search-page"
    name="client.search"
    :inactive="emptySections"
    @reflow="$refs.trackList?.syncVirtualWindow?.(true)"
  >
    <InterfaceLayout
      name="page.search"
      :values="{
        hasResults: haveResult,
        artistCount: artists.length,
        albumCount: albums.length,
        trackCount: tracks.length,
        videoCount: musicVideos.length,
        playlistCount: playlists.length,
      }"
    >
      <template #overview>
        <div
          v-show="artists.length > 0 || albums.length > 0"
          class="row page-group"
        >
          <InterfaceLayout name="page.searchOverview">
            <template #artists>
              <div
                v-show="artists.length > 0"
                v-bind="regions.artists"
                class="artists"
              >
                <InterfaceLayout name="page.searchArtists">
                  <template #heading>
                    <div v-show="artists.length > 0" class="section-title"
                      >{{ $t('search.artist')
                      }}<router-link :to="`/search/${keywords}/artists`">{{
                        $t('home.seeMore')
                      }}</router-link></div
                    >
                  </template>
                  <template #results>
                    <CoverRow
                      type="artist"
                      :column-number="3"
                      :items="artists.slice(0, 3)"
                      gap="34px 24px"
                    />
                  </template>
                </InterfaceLayout>
              </div>
            </template>
            <template #albums>
              <div
                v-show="!regions.artists || albums.length > 0"
                v-bind="regions.albums"
                class="albums"
              >
                <InterfaceLayout name="page.searchAlbums">
                  <template #heading>
                    <div v-show="albums.length > 0" class="section-title"
                      >{{ $t('search.album')
                      }}<router-link :to="`/search/${keywords}/albums`">{{
                        $t('home.seeMore')
                      }}</router-link></div
                    >
                  </template>
                  <template #results>
                    <CoverRow
                      type="album"
                      :items="albums.slice(0, 3)"
                      sub-text="artist"
                      :column-number="3"
                      sub-text-font-size="14px"
                      gap="34px 24px"
                      :play-button-size="26"
                    />
                  </template>
                </InterfaceLayout>
              </div>
            </template>
          </InterfaceLayout>
        </div>
      </template>
      <template #tracks>
        <div v-show="tracks.length > 0" v-bind="regions.tracks" class="tracks">
          <InterfaceLayout name="page.searchTracks">
            <template #heading>
              <div class="section-title"
                >{{ $t('search.song')
                }}<router-link :to="`/search/${keywords}/tracks`">{{
                  $t('home.seeMore')
                }}</router-link></div
              >
            </template>
            <template #results>
              <TrackList ref="trackList" :tracks="tracks" type="tracklist" />
            </template>
          </InterfaceLayout>
        </div>
      </template>
      <template #videos>
        <div
          v-show="musicVideos.length > 0"
          v-bind="regions.videos"
          class="music-videos"
        >
          <InterfaceLayout name="page.searchVideos">
            <template #heading>
              <div class="section-title"
                >{{ $t('search.mv')
                }}<router-link :to="`/search/${keywords}/music-videos`">{{
                  $t('home.seeMore')
                }}</router-link></div
              >
            </template>
            <template #results>
              <MvRow :mvs="musicVideos.slice(0, 5)" />
            </template>
          </InterfaceLayout>
        </div>
      </template>
      <template #playlists>
        <div
          v-show="playlists.length > 0"
          v-bind="regions.playlists"
          class="playlists"
        >
          <InterfaceLayout name="page.searchPlaylists">
            <template #heading>
              <div class="section-title"
                >{{ $t('search.playlist')
                }}<router-link :to="`/search/${keywords}/playlists`">{{
                  $t('home.seeMore')
                }}</router-link></div
              >
            </template>
            <template #results>
              <CoverRow
                type="playlist"
                :items="playlists.slice(0, 12)"
                sub-text="title"
                :column-number="6"
                sub-text-font-size="14px"
                gap="34px 24px"
                :play-button-size="26"
              />
            </template>
          </InterfaceLayout>
        </div>
      </template>
      <template #empty>
        <div v-show="!haveResult" class="no-results">
          <div
            ><svg-icon icon-class="search" />
            {{
              keywords.length === 0 ? '输入关键字搜索' : $t('search.noResult')
            }}</div
          >
        </div>
      </template>
    </InterfaceLayout>
  </PageLayout>
</template>

<script>
import InterfaceLayout from '@/extensions/interface/InterfaceLayout.vue';
import PageLayout from '@/extensions/PageLayout.vue';
import { PLUGIN_CONTRACT } from '@/extensions/contract';
import { mapActions } from 'vuex';
import { getTrackDetail } from '@/api/track';
import { search } from '@/api/others';
import NProgress from 'nprogress';

import TrackList from '@/components/TrackList.vue';
import MvRow from '@/components/MvRow.vue';
import CoverRow from '@/components/CoverRow.vue';

export default {
  name: 'Search',
  components: { InterfaceLayout, PageLayout, TrackList, MvRow, CoverRow },
  data() {
    return {
      show: false,
      loadedKeywords: '',
      tracks: [],
      artists: [],
      albums: [],
      playlists: [],
      musicVideos: [],
    };
  },
  computed: {
    emptySections() {
      return PLUGIN_CONTRACT.clientRegions['client.search'].filter(
        name => !this[name === 'videos' ? 'musicVideos' : name].length
      );
    },
    keywords() {
      return this.$route.params.keywords ?? '';
    },
    haveResult() {
      return (
        this.tracks.length +
          this.artists.length +
          this.albums.length +
          this.playlists.length +
          this.musicVideos.length >
        0
      );
    },
  },
  watch: {
    keywords: function (newKeywords) {
      if (
        !newKeywords ||
        this.$route.name !== 'search' ||
        newKeywords === this.loadedKeywords
      ) {
        return;
      }
      this.getData();
    },
  },
  created() {
    this.getData();
  },
  activated() {
    this.$nextTick(() => {
      this.$root?.$refs?.scrollbar?.restorePosition();
    });
  },
  deactivated() {
    if (this._progressTimer) {
      clearTimeout(this._progressTimer);
      this._progressTimer = null;
    }
  },
  beforeUnmount() {
    if (this._progressTimer) {
      clearTimeout(this._progressTimer);
      this._progressTimer = null;
    }
  },
  methods: {
    ...mapActions(['showToast']),
    search(type = 'all') {
      let showToast = this.showToast;
      const typeTable = {
        all: 1018,
        musicVideos: 1004,
        tracks: 1,
        albums: 10,
        artists: 100,
        playlists: 1000,
      };
      return search({
        keywords: this.keywords,
        type: typeTable[type],
        limit: 16,
      })
        .then(result => {
          return { result: result.result, type };
        })
        .catch(err => {
          showToast(err.response.data.msg || err.response.data.message);
        });
    },
    getData() {
      this.loadedKeywords = this.keywords;
      if (this._progressTimer) clearTimeout(this._progressTimer);
      this._progressTimer = setTimeout(() => {
        this._progressTimer = null;
        if (!this.show) NProgress.start();
      }, 1000);
      this.show = false;

      const requestAll = requests => {
        const keywords = this.keywords;
        Promise.all(requests).then(results => {
          if (keywords != this.keywords) return;
          results.map(result => {
            const searchType = result.type;
            if (result.result === undefined) return;
            result = result.result;
            switch (searchType) {
              case 'all':
                this.result = result;
                break;
              case 'musicVideos':
                this.musicVideos = result.mvs ?? [];
                break;
              case 'artists':
                this.artists = result.artists ?? [];
                break;
              case 'albums':
                this.albums = result.albums ?? [];
                break;
              case 'tracks':
                this.tracks = result.songs ?? [];
                this.getTracksDetail();
                break;
              case 'playlists':
                this.playlists = result.playlists ?? [];
                break;
            }
          });
          if (this._progressTimer) {
            clearTimeout(this._progressTimer);
            this._progressTimer = null;
          }
          NProgress.done();
          this.show = true;
        });
      };

      const requests = [
        this.search('artists'),
        this.search('albums'),
        this.search('tracks'),
      ];
      const requests2 = [this.search('musicVideos'), this.search('playlists')];

      requestAll(requests);
      requestAll(requests2);
    },
    getTracksDetail() {
      const trackIDs = this.tracks.map(t => t.id);
      if (trackIDs.length === 0) return;
      getTrackDetail(trackIDs.join(',')).then(result => {
        this.tracks = result.songs;
      });
    },
  },
};
</script>

<style lang="scss" scoped>
.section-title {
  font-weight: 600;
  font-size: 22px;
  opacity: 0.88;
  color: var(--color-text);
  margin-bottom: 16px;

  display: flex;
  justify-content: space-between;
  align-items: center;
  a {
    font-size: 13px;
    font-weight: 600;
    opacity: 0.68;
  }
}

.row {
  display: flex;
  flex-wrap: wrap;
  margin-top: 32px;

  .artists {
    flex: 1;
    margin-right: 8rem;
  }
  .albums {
    flex: 1;
  }
}

.tracks,
.music-videos,
.playlists {
  margin-top: 46px;
}

.no-results {
  position: absolute;
  top: 64px;
  right: 0;
  left: 0;
  bottom: 56px;
  font-size: 24px;
  color: var(--color-text);
  opacity: 0.38;
  display: flex;
  justify-content: center;
  align-items: center;
  div {
    display: flex;
    align-items: center;
  }
  .svg-icon {
    height: 24px;
    width: 24px;
    margin-right: 16px;
  }
}
</style>
