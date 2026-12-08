<template>
  <div class="next-tracks">
    <h1>{{ $t('next.nowPlaying') }}</h1>
    <TrackList
      :tracks="[currentTrack]"
      type="playlist"
      dbclick-track-func="none"
    />
    <h1 v-show="player.playNextList.length > 0"
      >插队播放
      <button @click="player.clearPlayNextList()">清除队列</button>
    </h1>
    <TrackList
      v-show="player.playNextList.length > 0"
      :tracks="playNextTracks"
      type="playlist"
      :highlight-playing-track="false"
      dbclick-track-func="playTrackOnListByID"
      item-key="id+index"
      :extra-context-menu-item="['removeTrackFromQueue']"
    />
    <h1>{{ $t('next.nextUp') }}</h1>
    <TrackList
      :tracks="filteredTracks"
      type="playlist"
      :highlight-playing-track="false"
      dbclick-track-func="playTrackOnListByID"
    />
  </div>
</template>

<script>
import { mapState, mapActions } from 'vuex';
import { getTrackDetail } from '@/api/track';
import TrackList from '@/components/TrackList.vue';

export default {
  name: 'Next',
  components: {
    TrackList,
  },
  data() {
    return {
      tracks: new Map(),
    };
  },
  computed: {
    ...mapState(['player']),
    currentTrack() {
      return this.player.currentTrack;
    },
    upcomingIds() {
      return this.player.list.slice(
        this.player.current + 1,
        this.player.current + 100
      );
    },
    requestedIds() {
      return [...new Set([...this.upcomingIds, ...this.player.playNextList])];
    },
    filteredTracks() {
      return this.upcomingIds
        .map(id => this.tracks.get(String(id)))
        .filter(Boolean);
    },
    playNextTracks() {
      return this.player.playNextList.map(id => this.tracks.get(String(id)));
    },
  },
  mounted() {
    this.watchQueue();
  },
  activated() {
    this.watchQueue();
    this.$root?.$refs?.scrollbar?.restorePosition();
  },
  deactivated() {
    this.unwatchQueue();
  },
  beforeUnmount() {
    this.unwatchQueue();
  },
  methods: {
    ...mapActions(['playTrackOnListByID']),
    watchQueue() {
      if (this.stopQueueWatcher) return;
      this.stopQueueWatcher = this.$watch('requestedIds', this.loadTracks);
      this.loadTracks();
    },
    unwatchQueue() {
      this.stopQueueWatcher?.();
      this.stopQueueWatcher = null;
      this.pendingTracks = null;
    },
    async loadTracks() {
      const ids = new Set(this.requestedIds.map(String));
      for (const key of this.tracks.keys()) {
        if (!ids.has(key)) this.tracks.delete(key);
      }
      const pending = this.pendingTracks || (this.pendingTracks = new Set());
      const missing = [...ids].filter(
        id =>
          !this.tracks.has(id) && !pending.has(id) && !id.startsWith('local:')
      );
      if (!missing.length) return;
      missing.forEach(id => pending.add(id));
      try {
        const data = await getTrackDetail(missing.join(','));
        if (pending !== this.pendingTracks) return;
        const currentIds = new Set(this.requestedIds.map(String));
        for (const track of data.songs || []) {
          if (track && currentIds.has(String(track.id))) {
            this.tracks.set(String(track.id), Object.freeze(track));
          }
        }
      } catch (_) {
        /* 下一次播放队列变化时重试 */
      } finally {
        missing.forEach(id => pending.delete(id));
      }
    },
  },
};
</script>

<style lang="scss" scoped>
h1 {
  margin-top: 36px;
  margin-bottom: 18px;
  cursor: default;
  color: var(--color-text);
  display: flex;
  justify-content: space-between;
  button {
    color: var(--color-text);
    border-radius: 8px;
    padding: 0 14px;
    display: flex;
    justify-content: center;
    align-items: center;
    transition: 0.2s;
    opacity: 0.68;
    font-weight: 500;
    &:hover {
      opacity: 1;
      background: var(--color-secondary-bg);
    }
    &:active {
      opacity: 1;
      transform: scale(0.92);
    }
  }
}
</style>
