<template>
  <div v-show="show" class="search">
    <h1>
      <span>{{ $t('search.searchFor') }} {{ typeNameTable[type] }}</span> "{{
        keywords
      }}"
    </h1>

    <div v-if="type === 'artists'">
      <CoverRow type="artist" :items="result" :column-number="6" />
    </div>
    <div v-if="type === 'albums'">
      <CoverRow
        type="album"
        :items="result"
        sub-text="artist"
        sub-text-font-size="14px"
      />
    </div>
    <div v-if="type === 'tracks'">
      <TrackList
        :tracks="result"
        type="playlist"
        dbclick-track-func="playAList"
      />
    </div>
    <div v-if="type === 'musicVideos'">
      <MvRow :mvs="result" />
    </div>
    <div v-if="type === 'playlists'">
      <CoverRow type="playlist" :items="result" sub-text="title" />
    </div>

    <div class="load-more">
      <ButtonTwoTone v-show="hasMore" color="grey" @click="fetchData">{{
        $t('explore.loadMore')
      }}</ButtonTwoTone>
    </div>
  </div>
</template>

<script>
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
