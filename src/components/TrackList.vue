<template>
  <div class="track-list">
    <ContextMenu ref="menu">
      <div v-show="type !== 'cloudDisk'" class="item-info">
        <img
          :src="$filters.resizeImage(rightClickedTrackComputed.al.picUrl, 224)"
          loading="lazy"
        />
        <div class="info">
          <div class="title">{{ rightClickedTrackComputed.name }}</div>
          <div class="subtitle">{{ rightClickedTrackComputed.ar[0].name }}</div>
        </div>
      </div>
      <hr v-show="type !== 'cloudDisk'" />
      <div class="item" @click="play">{{ $t('contextMenu.play') }}</div>
      <div class="item" @click="addToQueue">{{
        $t('contextMenu.addToQueue')
      }}</div>
      <div
        v-if="extraContextMenuItem.includes('removeTrackFromQueue')"
        class="item"
        @click="removeTrackFromQueue"
        >从队列删除</div
      >
      <hr v-show="type !== 'cloudDisk'" />
      <div
        v-show="!isRightClickedTrackLiked && type !== 'cloudDisk'"
        class="item"
        @click="like"
      >
        {{ $t('contextMenu.saveToMyLikedSongs') }}
      </div>
      <div
        v-show="isRightClickedTrackLiked && type !== 'cloudDisk'"
        class="item"
        @click="like"
      >
        {{ $t('contextMenu.removeFromMyLikedSongs') }}
      </div>
      <div
        v-if="extraContextMenuItem.includes('removeTrackFromPlaylist')"
        class="item"
        @click="removeTrackFromPlaylist"
        >从歌单中删除</div
      >
      <div
        v-show="type !== 'cloudDisk'"
        class="item"
        @click="addTrackToPlaylist"
        >{{ $t('contextMenu.addToPlaylist') }}</div
      >
      <div v-show="type !== 'cloudDisk'" class="item" @click="copyLink">{{
        $t('contextMenu.copyUrl')
      }}</div>
      <div
        v-if="isTauri && !rightClickedTrack._local && type !== 'cloudDisk'"
        class="item"
        @click="exportTrackToLocal"
      >
        导出单曲到本地（含封面与歌词）
      </div>
      <div
        v-if="extraContextMenuItem.includes('removeTrackFromCloudDisk')"
        class="item"
        @click="removeTrackFromCloudDisk"
        >从云盘中删除</div
      >
    </ContextMenu>

    <div ref="listRoot" :style="outerListStyles">
      <div :style="innerSliceStyles">
        <TrackListItem
          v-for="item in renderedItems"
          :key="
            itemKey === 'id'
              ? item.track.id
              : `${item.track.id}${item.realIndex}`
          "
          :track-prop="item.track"
          :track-no="item.realIndex + 1"
          :highlight-playing-track="highlightPlayingTrack"
          @click="onTrackClick($event, item.track.id || item.track.songId)"
          @click.right="openMenu($event, item.track, item.realIndex)"
        />
      </div>
    </div>
  </div>
</template>

<script>
import { mapActions, mapMutations, mapState } from 'vuex';
import { addOrRemoveTrackFromPlaylist } from '@/api/playlist';
import { cloudDiskTrackDelete } from '@/api/user';
import { getLyric, getMP3 } from '@/api/track';
import { getTrackSource } from '@/utils/db';
import { isAccountLoggedIn } from '@/utils/auth';

const VIRTUAL_THRESHOLD = 120;
const VIRTUAL_ROW_HEIGHT = 64;
const VIRTUAL_OVERSCAN = 28;
const VIRTUAL_RECOMPUTE_MARGIN = 10;

function arrayBufferToBase64(buf) {
  const bytes = new Uint8Array(buf);
  const chunkSize = 0x8000;
  let binary = '';
  for (let i = 0; i < bytes.length; i += chunkSize) {
    binary += String.fromCharCode.apply(null, bytes.subarray(i, i + chunkSize));
  }
  return btoa(binary);
}

import TrackListItem from '@/components/TrackListItem.vue';
import ContextMenu from '@/components/ContextMenu.vue';
import locale from '@/locale';

export default {
  name: 'TrackList',
  components: {
    TrackListItem,
    ContextMenu,
  },
  props: {
    tracks: {
      type: Array,
      default: () => {
        return [];
      },
    },
    type: {
      type: String,
      default: 'tracklist',
    }, // tracklist | album | playlist | cloudDisk
    id: {
      type: Number,
      default: 0,
    },
    dbclickTrackFunc: {
      type: String,
      default: 'default',
    },
    albumObject: {
      type: Object,
      default: () => {
        return {
          artist: {
            name: '',
          },
        };
      },
    },
    extraContextMenuItem: {
      type: Array,
      default: () => {
        return [
          // 'removeTrackFromPlaylist'
          // 'removeTrackFromQueue'
          // 'removeTrackFromCloudDisk'
        ];
      },
    },
    columnNumber: {
      type: Number,
      default: 4,
    },
    highlightPlayingTrack: {
      type: Boolean,
      default: true,
    },
    itemKey: {
      type: String,
      default: 'id',
    },
  },
  data() {
    return {
      rightClickedTrack: {
        id: 0,
        name: '',
        ar: [{ name: '' }],
        al: { picUrl: '' },
      },
      rightClickedTrackIndex: -1,
      listStyles: {},
      virtualStart: 0,
      virtualEnd: 68,
      rootOffsetTop: 0,
      hostClientHeight: 800,
      scrollHost: null,
      scrollRaf: 0,
    };
  },
  computed: {
    ...mapState(['liked', 'player']),
    isTauri() {
      return process.env.IS_TAURI === true;
    },
    likedSongSet() {
      return new Set(this.liked?.songs || []);
    },
    // 过滤接口返回的 null/undefined 占位，避免 TrackListItem 渲染崩溃
    validTracks() {
      if (!Array.isArray(this.tracks)) return [];
      return this.tracks.filter(t => t && (t.id != null || t.songId != null));
    },
    useVirtualScroll() {
      return (
        this.type === 'playlist' && this.validTracks.length > VIRTUAL_THRESHOLD
      );
    },
    renderedItems() {
      const list = this.validTracks;
      if (!this.useVirtualScroll) {
        return list.map((track, idx) => ({ track, realIndex: idx }));
      }
      const start = Math.max(0, Math.min(this.virtualStart, list.length));
      const end = Math.max(start, Math.min(this.virtualEnd, list.length));
      const out = new Array(end - start);
      for (let i = start; i < end; i++) {
        out[i - start] = { track: list[i], realIndex: i };
      }
      return out;
    },
    outerListStyles() {
      if (!this.useVirtualScroll) return {};
      return {
        height: `${this.validTracks.length * VIRTUAL_ROW_HEIGHT}px`,
        position: 'relative',
        overflowAnchor: 'none',
      };
    },
    innerSliceStyles() {
      if (!this.useVirtualScroll) return this.listStyles;
      const start = Math.max(
        0,
        Math.min(this.virtualStart, this.validTracks.length)
      );
      return {
        ...this.listStyles,
        transform: `translate3d(0, ${start * VIRTUAL_ROW_HEIGHT}px, 0)`,
        willChange: 'transform',
      };
    },
    isRightClickedTrackLiked() {
      return this.liked.songs.includes(this.rightClickedTrack?.id);
    },
    rightClickedTrackComputed() {
      return this.type === 'cloudDisk'
        ? {
            id: 0,
            name: '',
            ar: [{ name: '' }],
            al: { picUrl: '' },
          }
        : this.rightClickedTrack;
    },
  },
  watch: {
    validTracks() {
      if (this.useVirtualScroll) {
        this.$nextTick(() => {
          this.measureRootOffset();
          this.updateVirtualWindow(true);
        });
      }
    },
  },
  created() {
    if (this.type === 'tracklist') {
      this.listStyles = {
        display: 'grid',
        gap: '4px',
        gridTemplateColumns: `repeat(${this.columnNumber}, 1fr)`,
      };
    }
  },
  mounted() {
    this.scrollHost =
      this.$el?.closest?.('.tab-scroller') ||
      document.querySelector('#app > main');
    if (this.scrollHost) {
      this.scrollHost.addEventListener('scroll', this.onHostScroll, {
        passive: true,
      });
    }
    window.addEventListener('resize', this.onHostResize, { passive: true });
    if (this.useVirtualScroll) {
      this.$nextTick(() => {
        this.measureRootOffset();
        this.updateVirtualWindow(true);
      });
    }
  },
  activated() {
    if (this.useVirtualScroll) {
      this.$nextTick(() => {
        this.measureRootOffset();
        this.updateVirtualWindow(true);
      });
    }
  },
  beforeUnmount() {
    if (this.scrollHost) {
      this.scrollHost.removeEventListener('scroll', this.onHostScroll);
    }
    window.removeEventListener('resize', this.onHostResize);
    if (this.scrollRaf) {
      cancelAnimationFrame(this.scrollRaf);
      this.scrollRaf = 0;
    }
  },
  methods: {
    ...mapMutations(['updateModal']),
    ...mapActions(['nextTrack', 'showToast', 'likeATrack']),
    measureRootOffset() {
      const root = this.$refs.listRoot;
      const host = this.scrollHost;
      if (!root || !host) return;
      const rootRect = root.getBoundingClientRect();
      const hostRect = host.getBoundingClientRect();
      this.rootOffsetTop = rootRect.top - hostRect.top + host.scrollTop;
      this.hostClientHeight = host.clientHeight || window.innerHeight;
    },
    onHostResize() {
      if (!this.useVirtualScroll) return;
      this.measureRootOffset();
      this.updateVirtualWindow(true);
    },
    onHostScroll() {
      if (!this.useVirtualScroll || this.scrollRaf) return;
      this.scrollRaf = requestAnimationFrame(() => {
        this.scrollRaf = 0;
        this.updateVirtualWindow(false);
      });
    },
    updateVirtualWindow(force = false) {
      const host = this.scrollHost;
      if (!host) return;
      const total = this.validTracks.length;
      if (total === 0) return;

      const visibleTop = Math.max(0, host.scrollTop - this.rootOffsetTop);
      const visibleBottom =
        visibleTop + (this.hostClientHeight || host.clientHeight || 800);
      const visibleStart = Math.floor(visibleTop / VIRTUAL_ROW_HEIGHT);
      const visibleEnd = Math.ceil(visibleBottom / VIRTUAL_ROW_HEIGHT);

      const needReslice =
        force ||
        this.virtualEnd > total ||
        (this.virtualStart > 0 &&
          visibleStart < this.virtualStart + VIRTUAL_RECOMPUTE_MARGIN) ||
        (this.virtualEnd < total &&
          visibleEnd > this.virtualEnd - VIRTUAL_RECOMPUTE_MARGIN);

      if (!needReslice) return;

      // 仅在真正需要切片更新时校准一次容器偏移，防止上方介绍块展开后出现漂移
      if (!force) {
        this.measureRootOffset();
      }
      const adjTop = Math.max(0, host.scrollTop - this.rootOffsetTop);
      const adjBottom =
        adjTop + (this.hostClientHeight || host.clientHeight || 800);
      const start = Math.max(
        0,
        Math.floor(adjTop / VIRTUAL_ROW_HEIGHT) - VIRTUAL_OVERSCAN
      );
      const end = Math.min(
        total,
        Math.ceil(adjBottom / VIRTUAL_ROW_HEIGHT) + VIRTUAL_OVERSCAN
      );
      if (start !== this.virtualStart) this.virtualStart = start;
      if (end !== this.virtualEnd) this.virtualEnd = end;
    },
    openMenu(e, track, index = -1) {
      this.rightClickedTrack = track;
      this.rightClickedTrackIndex = index;
      this.$refs.menu.openMenu(e);
    },
    closeMenu() {
      this.rightClickedTrack = {
        id: 0,
        name: '',
        ar: [{ name: '' }],
        al: { picUrl: '' },
      };
      this.rightClickedTrackIndex = -1;
    },
    onTrackClick(event, trackID) {
      // 点击歌手/专辑链接或收藏/播放等内部按钮时不触发整行单击播放
      if (event?.target?.closest?.('a, button')) return;
      this.playThisList(trackID);
    },
    playThisList(trackID) {
      if (this.dbclickTrackFunc === 'default') {
        this.playThisListDefault(trackID);
      } else if (this.dbclickTrackFunc === 'none') {
        // do nothing
      } else if (this.dbclickTrackFunc === 'playTrackOnListByID') {
        this.player.playTrackOnListByID(trackID);
      } else if (this.dbclickTrackFunc === 'playPlaylistByID') {
        this.player.playPlaylistByID(this.id, trackID);
      } else if (this.dbclickTrackFunc === 'playAList') {
        let trackIDs = this.tracks.map(t => t.id || t.songId);
        this.player.replacePlaylist(trackIDs, this.id, 'artist', trackID);
      } else if (this.dbclickTrackFunc === 'dailyTracks') {
        let trackIDs = this.tracks.map(t => t.id);
        this.player.replacePlaylist(trackIDs, '/daily/songs', 'url', trackID);
      } else if (this.dbclickTrackFunc === 'playCloudDisk') {
        let trackIDs = this.tracks.map(t => t.id || t.songId);
        this.player.replacePlaylist(trackIDs, this.id, 'cloudDisk', trackID);
      } else if (this.dbclickTrackFunc === 'playLocalMusic') {
        let trackIDs = this.validTracks.map(t => t.id);
        this.player.replacePlaylist(trackIDs, 'local', 'local', trackID);
      }
    },
    playThisListDefault(trackID) {
      if (this.type === 'playlist') {
        this.player.playPlaylistByID(this.id, trackID);
      } else if (this.type === 'album') {
        this.player.playAlbumByID(this.id, trackID);
      } else if (this.type === 'tracklist') {
        let trackIDs = this.tracks.map(t => t.id);
        this.player.replacePlaylist(trackIDs, this.id, 'artist', trackID);
      }
    },
    play() {
      this.player.addTrackToPlayNext(this.rightClickedTrack.id, true);
    },
    addToQueue() {
      this.player.addTrackToPlayNext(this.rightClickedTrack.id);
    },
    like() {
      this.likeATrack(this.rightClickedTrack.id);
    },
    addTrackToPlaylist() {
      if (!isAccountLoggedIn()) {
        this.showToast(locale.t('toast.needToLogin'));
        return;
      }
      this.updateModal({
        modalName: 'addTrackToPlaylistModal',
        key: 'show',
        value: true,
      });
      this.updateModal({
        modalName: 'addTrackToPlaylistModal',
        key: 'selectedTrackID',
        value: this.rightClickedTrack.id,
      });
    },
    removeTrackFromPlaylist() {
      if (!isAccountLoggedIn()) {
        this.showToast(locale.t('toast.needToLogin'));
        return;
      }
      if (confirm(`确定要从歌单删除 ${this.rightClickedTrack.name}？`)) {
        let trackID = this.rightClickedTrack.id;
        addOrRemoveTrackFromPlaylist({
          op: 'del',
          pid: this.id,
          tracks: trackID,
        }).then(data => {
          this.showToast(
            data.body.code === 200
              ? locale.t('toast.removedFromPlaylist')
              : data.body.message
          );
          this.$parent.removeTrack(trackID);
        });
      }
    },
    copyLink() {
      this.$copyText(
        `https://music.163.com/song?id=${this.rightClickedTrack.id}`
      )
        .then(() => {
          this.showToast(locale.t('toast.copied'));
        })
        .catch(err => {
          this.showToast(`${locale.t('toast.copyFailed')}${err}`);
        });
    },
    async exportTrackToLocal() {
      const track = this.rightClickedTrack;
      if (!track || !track.id || !this.isTauri) return;
      const ipc = window.require && window.require('electron')?.ipcRenderer;
      if (!ipc?.invoke) return;

      const title = track.name || '未知歌曲';
      const artist =
        (track.ar || track.artists || [])
          .map(a => a?.name)
          .filter(Boolean)
          .join(' / ') || '未知歌手';
      const coverUrl = track.al?.picUrl || track.album?.picUrl || '';

      this.showToast(`正在准备导出：${title}`);
      try {
        let audioBase64 = null;
        let audioUrl = null;
        const cached = await getTrackSource(track.id).catch(() => null);
        if (cached?.source) {
          const buf =
            typeof Blob !== 'undefined' && cached.source instanceof Blob
              ? await cached.source.arrayBuffer()
              : cached.source;
          audioBase64 = arrayBufferToBase64(buf);
        } else {
          const mp3Res = await getMP3(track.id).catch(() => null);
          const info = mp3Res?.data?.[0];
          if (info?.url && !info.freeTrialInfo) {
            audioUrl = String(info.url).replace(/^http:/, 'https:');
          } else {
            const unm = await ipc
              .invoke(
                'unblock-music',
                this.$store.state.settings.unmSource,
                track,
                {
                  enableFlac: this.$store.state.settings.unmEnableFlac || null,
                  proxyUri: this.$store.state.settings.unmProxyUri || null,
                }
              )
              .catch(() => null);
            if (unm?.url) {
              if (unm.source === 'bilibili') audioBase64 = unm.url;
              else audioUrl = unm.url;
            }
          }
        }
        if (!audioBase64 && !audioUrl) {
          this.showToast('未获取到可导出的音源');
          return;
        }
        const lyricData = await getLyric(track.id).catch(() => null);
        const lyric = lyricData?.lrc?.lyric || '';
        const res = await ipc.invoke('export_track', {
          title,
          artist,
          audioBase64,
          audioUrl,
          coverUrl,
          lyric,
        });
        if (!res) return; // 用户取消目录选择
        const extras = [];
        if (res.wroteCover) extras.push('封面');
        if (res.wroteLyric) extras.push('.lrc 歌词');
        this.showToast(
          `已导出至 ${res.savedPath}${
            extras.length ? `（含${extras.join('与')}）` : ''
          }`
        );
      } catch (err) {
        this.showToast(`导出失败：${err}`);
      }
    },
    removeTrackFromQueue() {
      this.$store.state.player.removeTrackFromQueue(
        this.rightClickedTrackIndex
      );
    },
    removeTrackFromCloudDisk() {
      if (confirm(`确定要从云盘删除 ${this.rightClickedTrack.songName}？`)) {
        let trackID = this.rightClickedTrack.songId;
        cloudDiskTrackDelete(trackID).then(data => {
          this.showToast(
            data.code === 200 ? '已将此歌曲从云盘删除' : data.message
          );
          let newCloudDisk = this.liked.cloudDisk.filter(
            t => t.songId !== trackID
          );
          this.$store.commit('updateLikedXXX', {
            name: 'cloudDisk',
            data: newCloudDisk,
          });
        });
      }
    },
  },
};
</script>

<style lang="scss" scoped></style>
