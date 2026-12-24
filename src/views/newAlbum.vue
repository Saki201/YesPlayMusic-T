<template>
  <div class="newAlbum">
    <InterfaceLayout name="page.newAlbum" :values="{ count: albums.length }">
      <template #heading>
        <h1>{{ $t('home.newAlbum') }}</h1>
      </template>
      <template #albums>
        <div class="playlist-row">
          <div class="playlists">
            <CoverRow
              type="album"
              :items="albums"
              sub-text="artist"
              :show-play-button="true"
            />
          </div>
        </div>
      </template>
    </InterfaceLayout>
  </div>
</template>

<script>
import InterfaceLayout from '@/extensions/interface/InterfaceLayout.vue';
import { newAlbums } from '@/api/album';
import NProgress from 'nprogress';

import CoverRow from '@/components/CoverRow.vue';

export default {
  components: { InterfaceLayout, CoverRow },
  data() {
    return {
      albums: [],
    };
  },
  created() {
    newAlbums({
      area: 'EA',
      limit: 100,
    }).then(data => {
      this.albums = data.albums;
      NProgress.done();
    });
  },
};
</script>

<style lang="scss" scoped>
h1 {
  color: var(--color-text);
  font-size: 56px;
}
</style>
