<template>
  <div v-show="show">
    <InterfaceLayout
      name="page.dailyTracks"
      :values="{ count: dailyTracks.length, selecting: selectionMode }"
      :actions="{ toggleSelection: toggleSelectionMode }"
    >
      <template #hero>
        <div class="special-playlist">
          <InterfaceLayout name="page.dailyTracksHero">
            <template #heading>
              <div class="title gradient"> 每日歌曲推荐 </div>
            </template>
            <template #description>
              <div class="subtitle">根据你的音乐口味生成 · 每天6:00更新</div>
            </template>
            <template #controls>
              <div v-if="dailyTracks.length" class="buttons">
                <ButtonTwoTone
                  icon-class="list"
                  :color="selectionMode ? 'blue' : 'grey'"
                  @click="toggleSelectionMode"
                >
                  {{ selectionMode ? '退出多选' : '多选' }}
                </ButtonTwoTone>
              </div>
            </template>
          </InterfaceLayout>
        </div>
      </template>
      <template #tracks>
        <TrackList
          :tracks="dailyTracks"
          type="playlist"
          list-name="每日歌曲推荐"
          dbclick-track-func="dailyTracks"
          :selection-mode="selectionMode"
          :selected-ids="selectedTrackIds"
          :allow-quick-select="true"
          @update:selected-ids="selectedTrackIds = $event"
          @enter-selection="selectionMode = true"
        />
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
    </InterfaceLayout>
  </div>
</template>

<script>
import InterfaceLayout from '@/extensions/interface/InterfaceLayout.vue';
import { mapMutations, mapState } from 'vuex';
import NProgress from 'nprogress';
import { dailyRecommendTracks } from '@/api/playlist';
import { isAccountLoggedIn } from '@/utils/auth';
import locale from '@/locale';

import TrackList from '@/components/TrackList.vue';
import ButtonTwoTone from '@/components/ButtonTwoTone.vue';
import MultiSelectBar from '@/components/MultiSelectBar.vue';
import {
  isDownloadableTrack,
  openAddTracksToPlaylistModal,
  openBatchDownloadModal,
} from '@/utils/downloadClient';

export default {
  name: 'DailyTracks',
  components: { InterfaceLayout, TrackList, ButtonTwoTone, MultiSelectBar },
  data() {
    return {
      show: false,
      selectionMode: false,
      selectedTrackIds: [],
    };
  },
  computed: {
    ...mapState(['player', 'data', 'dailyTracks']),
    isTauri() {
      return process.env.IS_TAURI === true;
    },
    downloadableTracks() {
      return (this.dailyTracks || []).filter(isDownloadableTrack);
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
    this.exitSelectionMode();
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
    this.exitSelectionMode();
  },
  created() {
    if (this.dailyTracks.length === 0) {
      this._progressTimer = setTimeout(() => {
        this._progressTimer = null;
        if (!this.show) NProgress.start();
      }, 1000);
      this.loadDailyTracks();
    } else {
      this.show = true;
    }
    this.$root?.getActiveScroller?.()?.scrollTo(0, 0);
  },
  methods: {
    ...mapMutations(['updateDailyTracks']),
    loadDailyTracks() {
      dailyRecommendTracks().then(result => {
        this.updateDailyTracks(result.data.dailySongs);
        if (this._progressTimer) {
          clearTimeout(this._progressTimer);
          this._progressTimer = null;
        }
        NProgress.done();
        this.show = true;
      });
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
    addSelectedToPlaylist() {
      if (!isAccountLoggedIn()) {
        this.$store.dispatch('showToast', locale.t('toast.needToLogin'));
        return;
      }
      if (!this.selectedTrackObjects.length) {
        this.$store.dispatch('showToast', '请先勾选至少一首歌曲');
        return;
      }
      openAddTracksToPlaylistModal(
        this.selectedTrackObjects.map(t => t.id),
        { onSuccess: () => this.exitSelectionMode() }
      );
    },
    downloadSelectedTracks() {
      if (!this.selectedTrackObjects.length) {
        this.$store.dispatch('showToast', '请先勾选至少一首歌曲');
        return;
      }
      openBatchDownloadModal(this.selectedTrackObjects, '每日歌曲推荐', {
        onSuccess: () => this.exitSelectionMode(),
      });
    },
  },
};
</script>

<style lang="scss" scoped>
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

.gradient {
  background: linear-gradient(to left, #dd2476, #ff512f);
}
</style>
