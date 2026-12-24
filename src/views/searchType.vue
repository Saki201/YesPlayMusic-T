<template>
  <div v-show="show" class="search">
    <InterfaceLayout
      name="page.searchType"
      :values="{ count: result.length, category: type, hasMore }"
    >
      <template #heading>
        <h1>
          <span>{{ $t('search.searchFor') }} {{ typeNameTable[type] }}</span>
          "{{ keywords }}"
        </h1>
      </template>
      <template #results>
        <PageLayout
          v-slot="{ regions }"
          name="client.search"
          :inactive="inactiveSections"
          @reflow="$refs.trackList?.syncVirtualWindow?.(true)"
        >
          <InterfaceLayout
            name="page.searchTypeResults"
            :values="{ category: type }"
          >
            <template #artists>
              <div v-if="type === 'artists'" v-bind="regions.artists">
                <CoverRow type="artist" :items="result" :column-number="6" />
              </div>
            </template>
            <template #albums>
              <div v-if="type === 'albums'" v-bind="regions.albums">
                <CoverRow
                  type="album"
                  :items="result"
                  sub-text="artist"
                  sub-text-font-size="14px"
                />
              </div>
            </template>
            <template #tracks>
              <div v-if="type === 'tracks'" v-bind="regions.tracks">
                <TrackList
                  ref="trackList"
                  :tracks="result"
                  type="playlist"
                  dbclick-track-func="playAList"
                />
              </div>
            </template>
            <template #videos>
              <div v-if="type === 'musicVideos'" v-bind="regions.videos">
                <MvRow :mvs="result" />
              </div>
            </template>
            <template #playlists>
              <div v-if="type === 'playlists'" v-bind="regions.playlists">
                <CoverRow type="playlist" :items="result" sub-text="title" />
              </div>
            </template>
          </InterfaceLayout>
        </PageLayout>
      </template>
      <template #loadMore>
        <div class="load-more">
          <ButtonTwoTone v-show="hasMore" color="grey" @click="fetchData">{{
            $t('explore.loadMore')
          }}</ButtonTwoTone>
        </div>
      </template>
    </InterfaceLayout>
  </div>
</template>

<script>
import InterfaceLayout from '@/extensions/interface/InterfaceLayout.vue';
import PageLayout from '@/extensions/PageLayout.vue';
import { PLUGIN_CONTRACT } from '@/extensions/contract';
import { getTrackDetail } from '@/api/track';
import { search } from '@/api/others';
import locale from '@/locale';
import NProgress from 'nprogress';

const toCamelCase = str =>
  String(str || '').replace(/[-_\s]+([a-zA-Z0-9])/g, (_, c) => c.toUpperCase());

import TrackList from '@/components/TrackList.vue';
import MvRow from '@/components/MvRow.vue';
import CoverRow from '@/components/CoverRow.vue';
import ButtonTwoTone from '@/components/ButtonTwoTone.vue';

export default {
  name: 'SearchType',
  components: {
    InterfaceLayout,
    PageLayout,
    TrackList,
    MvRow,
    CoverRow,
    ButtonTwoTone,
  },
  data() {
    return {
      show: false,
      result: [],
      hasMore: true,
      searchSeq: 0,
    };
  },
  computed: {
    inactiveSections() {
      const active = this.type === 'musicVideos' ? 'videos' : this.type;
      return PLUGIN_CONTRACT.clientRegions['client.search'].filter(
        name => name !== active
      );
    },
    keywords() {
      return this.$route.params.keywords;
    },
    type() {
      return toCamelCase(this.$route.params.type || '');
    },
    searchKey() {
      return JSON.stringify([this.keywords, this.type]);
    },
    typeNameTable() {
      return {
        musicVideos: locale.t('search.mv'),
        tracks: locale.t('search.song'),
        albums: locale.t('search.album'),
        artists: locale.t('search.artist'),
        playlists: locale.t('search.playlist'),
      };
    },
  },
  watch: {
    searchKey: {
      immediate: true,
      handler() {
        this.searchSeq++;
        this.show = false;
        this.result = [];
        this.hasMore = true;
        if (this.keywords && this.type) this.fetchData();
      },
    },
  },
  methods: {
    fetchData() {
      const searchSeq = this.searchSeq;
      const typeTable = {
        musicVideos: 1004,
        tracks: 1,
        albums: 10,
        artists: 100,
        playlists: 1000,
      };
      return search({
        keywords: this.keywords,
        type: typeTable[this.type],
        offset: this.result.length,
      }).then(result => {
        if (searchSeq !== this.searchSeq) return;
        result = result.result;
        this.hasMore = result.hasMore ?? true;
        switch (this.type) {
          case 'musicVideos':
            this.result.push(...result.mvs);
            if (result.mvCount <= this.result.length) {
              this.hasMore = false;
            }
            break;
          case 'artists':
            this.result.push(...result.artists);
            break;
          case 'albums':
            this.result.push(...result.albums);
            if (result.albumCount <= this.result.length) {
              this.hasMore = false;
            }
            break;
          case 'tracks': {
            const startIndex = this.result.length;
            this.result.push(...result.songs);
            this.getTracksDetail(result.songs, startIndex, searchSeq);
            break;
          }
          case 'playlists':
            this.result.push(...result.playlists);
            break;
        }
        NProgress.done();
        this.show = true;
      });
    },
    getTracksDetail(tracks, startIndex, searchSeq) {
      if (!tracks.length) return;
      getTrackDetail(tracks.map(track => track.id).join(','))
        .then(result => {
          if (searchSeq !== this.searchSeq) return;
          const details = new Map(result.songs.map(track => [track.id, track]));
          for (const [index, track] of tracks.entries()) {
            if (this.result[startIndex + index]?.id === track.id) {
              this.result[startIndex + index] = details.get(track.id) || track;
            }
          }
        })
        .catch(() => {});
    },
  },
};
</script>

<style lang="scss" scoped>
h1 {
  margin-top: 32px;
  margin-bottom: 28px;
  color: var(--color-text);
  span {
    opacity: 0.58;
  }
}
.load-more {
  display: flex;
  justify-content: center;
  margin-top: 32px;
}

.button.more {
  .svg-icon {
    height: 24px;
    width: 24px;
  }
}
</style>
