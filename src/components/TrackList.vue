<template>
  <div class="track-list">
    <ContextMenu ref="menu">
      <InterfaceLayout
        name="track.menu"
        :values="{
          title: rightClickedTrackComputed.name,
          liked: isRightClickedTrackLiked,
          kind: type,
        }"
        :actions="{ play, enqueue: addToQueue }"
      >
        <template #summary>
          <div v-show="type !== 'cloudDisk'" class="item-info">
            <img
              :src="
                $filters.resizeImage(rightClickedTrackComputed.al.picUrl, 224)
              "
              loading="lazy"
            />
            <div class="info">
              <div class="title">{{ rightClickedTrackComputed.name }}</div>
              <div class="subtitle">{{
                rightClickedTrackComputed.ar[0].name
              }}</div>
            </div>
          </div>
        </template>
        <template #summaryDivider>
          <hr v-show="type !== 'cloudDisk'" />
        </template>
        <template #play>
          <div class="item" @click="play">{{ $t('contextMenu.play') }}</div>
        </template>
        <template #enqueue>
          <div class="item" @click="addToQueue">{{
            $t('contextMenu.addToQueue')
          }}</div>
        </template>
        <template #removeFromQueue>
          <div
            v-if="extraContextMenuItem.includes('removeTrackFromQueue')"
            class="item"
            @click="removeTrackFromQueue"
            >从队列删除</div
          >
        </template>
        <template #actionsDivider>
          <hr v-show="type !== 'cloudDisk'" />
        </template>
        <template #like>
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
        </template>
        <template #removeFromPlaylist>
          <div
            v-if="extraContextMenuItem.includes('removeTrackFromPlaylist')"
            class="item"
            @click="removeTrackFromPlaylist"
            >从歌单中删除</div
          >
        </template>
        <template #addToPlaylist>
          <div
            v-show="type !== 'cloudDisk'"
            class="item"
            @click="addTrackToPlaylist"
            >{{ $t('contextMenu.addToPlaylist') }}</div
          >
        </template>
        <template #copyLink>
          <div v-show="type !== 'cloudDisk'" class="item" @click="copyLink">{{
            $t('contextMenu.copyUrl')
          }}</div>
        </template>
        <template #download>
          <div
            v-if="isTauri && !rightClickedTrack._local && type !== 'cloudDisk'"
            class="item"
            @click="enqueueTrackToDownload"
          >
            加入多线程下载队列
          </div>
        </template>
        <template #removeFromCloud>
          <div
            v-if="extraContextMenuItem.includes('removeTrackFromCloudDisk')"
            class="item"
            @click="removeTrackFromCloudDisk"
            >从云盘中删除</div
          >
        </template>
      </InterfaceLayout>
    </ContextMenu>

    <div ref="listRoot" :style="outerListStyles">
      <div :style="innerSliceStyles">
        <div
          v-for="item in renderedItems"
          :key="item.track.id + ':' + item.realIndex"
          class="track-row-wrap"
          :class="{
            'is-sortable': sortable,
            'is-dragging':
              dragState.active && dragState.fromIndex === item.realIndex,
            'drop-before':
              dragState.active &&
              dragState.overIndex === item.realIndex &&
              dragState.overPos === 'before',
            'drop-after':
              dragState.active &&
              dragState.overIndex === item.realIndex &&
              dragState.overPos === 'after',
          }"
          :data-track-index="item.realIndex"
          @pointerdown="onRowPointerDown($event, item.realIndex, item.track)"
        >
          <TrackListItem
            :class="{
              'single-column': type === 'tracklist' && columnNumber === 1,
            }"
            :track-prop="item.track"
            :track-no="item.realIndex + 1"
            :highlight-playing-track="highlightPlayingTrack"
            :selection-mode="selectionMode"
            :selected="selectionMode && isTrackSelected(item.track)"
            :selectable="isTrackSelectable(item.track)"
            @click="onTrackClick($event, item.track, item.realIndex)"
            @click.right="openMenu($event, item.track, item.realIndex)"
          />
        </div>
      </div>
    </div>

    <div
      v-if="dragState.active"
      class="track-drag-ghost"
      :style="{
        transform: `translate3d(${dragState.ghostX}px, ${dragState.ghostY}px, 0)`,
      }"
    >
      <span class="ghost-dot"></span>
      <span class="ghost-title">{{ dragState.title }}</span>
    </div>
  </div>
</template>

<script>
import InterfaceLayout from '@/extensions/interface/InterfaceLayout.vue';
import { mapActions, mapMutations, mapState } from 'vuex';
import { createDragAutoScroll } from '@/utils/dragAutoScroll';
import { isAccountLoggedIn } from '@/utils/auth';

const VIRTUAL_THRESHOLD = 50;
const VIRTUAL_ROW_HEIGHT = 64;
const VIRTUAL_OVERSCAN = 6;
const VIRTUAL_RECOMPUTE_MARGIN = 3;
const TRACKLIST_GAP = 4;

import TrackListItem from '@/components/TrackListItem.vue';
import ContextMenu from '@/components/ContextMenu.vue';
import locale from '@/locale';
import {
  enqueueDownloadBatch,
  isDownloadableTrack,
} from '@/utils/downloadClient';

export default {
  name: 'TrackList',
  components: { InterfaceLayout, TrackListItem, ContextMenu },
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
    playAction: Function,
    sortable: {
      type: Boolean,
      default: false,
    },
    listName: {
      type: String,
      default: '',
    },
    selectionMode: {
      type: Boolean,
      default: false,
    },
    selectedIds: {
      type: Array,
      default: () => [],
    },
    allowQuickSelect: {
      type: Boolean,
      default: false,
    },
  },
  emits: [
    'reorder',
    'update:selectedIds',
    'enter-selection',
    'remove-cloud',
    'remove-track',
  ],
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
      virtualEnd: 28,
      rootOffsetTop: 0,
      hostClientHeight: 800,
      scrollHost: null,
      scrollListenersAttached: false,
      scrollRaf: 0,
      dragState: {
        pending: false,
        active: false,
        fromIndex: -1,
        overIndex: -1,
        overPos: 'before',
        startX: 0,
        startY: 0,
        ghostX: 0,
        ghostY: 0,
        title: '',
      },
      dragPointerY: 0,
      suppressClickUntil: 0,
      lastSelectedIndex: -1,
    };
  },
  computed: {
    ...mapState(['liked', 'player']),
    isTauri() {
      return process.env.IS_TAURI === true;
    },
    likedSongSet() {
      void this.liked?.songsRev;
      if (this.liked?.songsSet) return this.liked.songsSet;
      return new Set(this.liked?.songs || []);
    },
    selectedIdSet() {
      return new Set((this.selectedIds || []).map(id => String(id)));
    },
    // 过滤接口返回的 null/undefined 占位，避免 TrackListItem 渲染崩溃
    validTracks() {
      if (!Array.isArray(this.tracks)) return [];
      if (this.playAction || this.type === 'cloudDisk') return this.tracks;
      return this.tracks.filter(t => t && (t.id != null || t.songId != null));
    },
    virtualRowHeight() {
      // 与 TrackListItem 的现有尺寸一致，专辑和单列曲目保留各自的紧凑行距。
      if (this.type === 'album') return 48;
      if (this.type === 'tracklist') return this.columnNumber === 1 ? 58 : 0;
      if (this.type === 'playlist' || this.type === 'cloudDisk')
        return VIRTUAL_ROW_HEIGHT;
      return 0;
    },
    useVirtualScroll() {
      return (
        this.virtualRowHeight > 0 && this.validTracks.length > VIRTUAL_THRESHOLD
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
        height: `${this.validTracks.length * this.virtualRowHeight - (this.type === 'tracklist' ? TRACKLIST_GAP : 0)}px`,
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
        transform: `translate3d(0, ${start * this.virtualRowHeight}px, 0)`,
      };
    },
    isRightClickedTrackLiked() {
      return this.likedSongSet.has(this.rightClickedTrack?.id);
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
    selectionMode(val) {
      if (!val) this.lastSelectedIndex = -1;
    },
    validTracks() {
      this.dragRowBounds = null;
      this.lastSelectedIndex = -1;
      if (this.useVirtualScroll) {
        this.$nextTick(() => {
          this.measureRootOffset();
          this.updateVirtualWindow(true);
        });
      }
    },
  },
  created() {
    this.dragScroll = createDragAutoScroll(64, 600);
    if (this.type === 'tracklist') {
      this.listStyles = {
        display: 'grid',
        gap: `${TRACKLIST_GAP}px`,
        gridTemplateColumns: `repeat(${this.columnNumber}, 1fr)`,
      };
    }
  },
  mounted() {
    this.attachScrollHost();
    if (this.useVirtualScroll) {
      this.$nextTick(() => {
        this.measureRootOffset();
        this.updateVirtualWindow(true);
      });
    }
  },
  activated() {
    this.attachScrollHost();
    this.syncVirtualWindow();
  },
  deactivated() {
    this.cleanupPointerDrag();
    this.detachScrollHost();
  },
  beforeUnmount() {
    this.cleanupPointerDrag();
    this.detachScrollHost();
  },
  methods: {
    ...mapMutations(['updateModal']),
    ...mapActions(['nextTrack', 'showToast', 'likeATrack']),
    attachScrollHost() {
      if (this.scrollListenersAttached) return;
      this.scrollHost =
        this.$el?.closest?.('.tab-scroller') ||
        document.querySelector('#app > main');
      if (this.scrollHost) {
        this.scrollHost.addEventListener('scroll', this.onHostScroll, {
          passive: true,
        });
      }
      window.addEventListener('resize', this.onHostResize, { passive: true });
      this.scrollListenersAttached = true;
    },
    detachScrollHost() {
      if (this.scrollHost) {
        this.scrollHost.removeEventListener('scroll', this.onHostScroll);
      }
      window.removeEventListener('resize', this.onHostResize);
      this.scrollListenersAttached = false;
      if (this.scrollRaf) {
        cancelAnimationFrame(this.scrollRaf);
        this.scrollRaf = 0;
      }
    },
    syncVirtualWindow(immediate = false) {
      if (!this.useVirtualScroll) return;
      const run = () => {
        this.measureRootOffset();
        this.updateVirtualWindow(true);
      };
      if (immediate) run();
      else this.$nextTick(run);
    },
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
      if (
        document.hidden ||
        window.innerWidth <= 0 ||
        window.innerHeight <= 0
      ) {
        return;
      }
      this.dragRowBounds = null;
      if (this.dragState.active) {
        this.dragScroll.update(this.scrollHost, this.dragPointerY);
        this.updateDragDropTarget();
      }
      if (!this.useVirtualScroll) return;
      this.measureRootOffset();
      this.updateVirtualWindow(true);
    },
    onHostScroll() {
      this.dragRowBounds = null;
      if (this.scrollRaf || (!this.useVirtualScroll && !this.dragState.active))
        return;
      this.scrollRaf = requestAnimationFrame(() => {
        this.scrollRaf = 0;
        if (this.useVirtualScroll) this.updateVirtualWindow(false);
        if (this.dragState.active) this.$nextTick(this.updateDragDropTarget);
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
      const visibleStart = Math.floor(visibleTop / this.virtualRowHeight);
      const visibleEnd = Math.ceil(visibleBottom / this.virtualRowHeight);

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
        Math.floor(adjTop / this.virtualRowHeight) - VIRTUAL_OVERSCAN
      );
      const end = Math.min(
        total,
        Math.ceil(adjBottom / this.virtualRowHeight) + VIRTUAL_OVERSCAN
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
    isTrackSelectable(track) {
      return isDownloadableTrack(track);
    },
    isTrackSelected(track) {
      if (!track || track.id == null) return false;
      return this.selectedIdSet.has(String(track.id));
    },
    toggleTrackSelection(track, realIndex, event) {
      if (!this.isTrackSelectable(track)) {
        this.showToast('本地曲目无需下载');
        return;
      }
      const key = String(track.id);
      const nextSet = new Set(this.selectedIdSet);
      const willSelect = !nextSet.has(key);

      if (
        event?.shiftKey &&
        this.lastSelectedIndex >= 0 &&
        this.lastSelectedIndex < this.validTracks.length
      ) {
        const start = Math.min(this.lastSelectedIndex, realIndex);
        const end = Math.max(this.lastSelectedIndex, realIndex);
        for (let i = start; i <= end; i++) {
          const t = this.validTracks[i];
          if (!this.isTrackSelectable(t)) continue;
          const tk = String(t.id);
          if (willSelect) nextSet.add(tk);
          else nextSet.delete(tk);
        }
      } else if (willSelect) {
        nextSet.add(key);
      } else {
        nextSet.delete(key);
      }

      this.lastSelectedIndex = realIndex;
      this.$emit('update:selectedIds', Array.from(nextSet));
    },
    onTrackClick(event, track, realIndex) {
      if (Date.now() < this.suppressClickUntil) return;
      if (
        !this.selectionMode &&
        this.allowQuickSelect &&
        (event?.ctrlKey || event?.metaKey)
      ) {
        if (!this.isTrackSelectable(track)) return;
        this.$emit('enter-selection');
        this.toggleTrackSelection(track, realIndex, event);
        return;
      }
      if (this.selectionMode) {
        this.toggleTrackSelection(track, realIndex, event);
        return;
      }
      // 点击歌手/专辑链接或收藏/播放等内部按钮时不触发整行单击播放
      if (event?.target?.closest?.('a, button')) return;
      this.playThisList(track.id ?? track.songId, realIndex);
    },
    onRowPointerDown(e, index, track) {
      if (this.selectionMode) return;
      if (!this.sortable || e.button !== 0 || e.pointerType === 'touch') return;
      if (e.target?.closest?.('a, button')) return;
      this.dragState.pending = true;
      this.dragState.active = false;
      this.dragState.fromIndex = index;
      this.dragState.overIndex = index;
      this.dragState.overPos = 'before';
      this.dragState.startX = e.clientX;
      this.dragState.startY = e.clientY;
      this.dragState.ghostX = e.clientX + 14;
      this.dragState.ghostY = e.clientY - 18;
      this.dragState.title = track?.name || '';
      this.dragPointerY = e.clientY;
      window.addEventListener('pointermove', this.onPointerDragMove);
      window.addEventListener('pointerup', this.onPointerDragEnd);
      window.addEventListener('pointercancel', this.onPointerDragEnd);
    },
    onPointerDragMove(e) {
      if (!this.dragState.pending && !this.dragState.active) return;
      const dy = Math.abs(e.clientY - this.dragState.startY);
      const dx = Math.abs(e.clientX - this.dragState.startX);
      if (!this.dragState.active) {
        if (dy < 6 && dx < 6) return;
        this.dragState.active = true;
        this.dragState.pending = false;
        document.body.style.userSelect = 'none';
        this.dragRowBounds = this.measureDragRows();
      }
      this.dragState.ghostX = e.clientX + 14;
      this.dragState.ghostY = e.clientY - 18;
      this.dragPointerY = e.clientY;
      this.dragScroll.update(this.scrollHost, e.clientY);
      this.updateDragDropTarget();
    },
    measureDragRows() {
      const rows = this.$refs.listRoot?.querySelectorAll(
        '.track-row-wrap[data-track-index]'
      );
      return Array.from(rows || [], row => {
        const rect = row.getBoundingClientRect();
        return {
          index: Number(row.dataset.trackIndex),
          top: rect.top,
          middle: rect.top + rect.height / 2,
          bottom: rect.bottom,
        };
      });
    },
    updateDragDropTarget() {
      if (!this.dragState.active || this.dragTargetFrame) return;
      this.dragTargetFrame = requestAnimationFrame(() => {
        this.dragTargetFrame = 0;
        this.applyDragDropTarget(this.dragPointerY);
      });
    },
    applyDragDropTarget(clientY) {
      const rows =
        this.dragRowBounds || (this.dragRowBounds = this.measureDragRows());
      if (!rows.length) return;
      const hit =
        rows.find(row => clientY >= row.top && clientY <= row.bottom) ||
        (clientY < rows[0].top ? rows[0] : null) ||
        (clientY > rows[rows.length - 1].bottom ? rows[rows.length - 1] : null);
      if (hit) {
        this.dragState.overIndex = hit.index;
        this.dragState.overPos = clientY < hit.middle ? 'before' : 'after';
      }
    },
    onPointerDragEnd(event) {
      if (event.type === 'pointercancel') {
        this.cleanupPointerDrag();
        return;
      }
      if (this.dragState.active) {
        this.dragRowBounds = null;
        this.applyDragDropTarget(event.clientY);
      }
      const wasActive = this.dragState.active;
      const from = this.dragState.fromIndex;
      const over = this.dragState.overIndex;
      const pos = this.dragState.overPos;
      this.cleanupPointerDrag();
      if (!wasActive || from < 0 || over < 0) return;
      this.suppressClickUntil = Date.now() + 300;
      let toIndex = pos === 'after' ? over + 1 : over;
      if (from < toIndex) toIndex -= 1;
      toIndex = Math.max(0, Math.min(this.validTracks.length - 1, toIndex));
      if (toIndex !== from) {
        this.$emit('reorder', { fromIndex: from, toIndex });
      }
    },
    cleanupPointerDrag() {
      cancelAnimationFrame(this.dragTargetFrame);
      this.dragTargetFrame = 0;
      this.dragRowBounds = null;
      window.removeEventListener('pointermove', this.onPointerDragMove);
      window.removeEventListener('pointerup', this.onPointerDragEnd);
      window.removeEventListener('pointercancel', this.onPointerDragEnd);
      this.dragScroll.stop();
      if (this.dragState.active) {
        document.body.style.userSelect = '';
      }
      this.dragState.pending = false;
      this.dragState.active = false;
      this.dragState.fromIndex = -1;
      this.dragState.overIndex = -1;
    },
    playThisList(trackID, index) {
      if (this.playAction) return this.playAction(index);
      if (this.dbclickTrackFunc === 'default') {
        this.playThisListDefault(trackID);
      } else if (this.dbclickTrackFunc === 'none') {
        // do nothing
      } else if (this.dbclickTrackFunc === 'playTrackOnListByID') {
        this.player.playTrackOnListByID(trackID);
      } else if (this.dbclickTrackFunc === 'playPlaylistByID') {
        this.player.playPlaylistByID(this.id, trackID);
      } else if (this.dbclickTrackFunc === 'playAList') {
        let trackIDs = this.validTracks.map(t => t.id || t.songId);
        this.player.replacePlaylist(trackIDs, this.id, 'artist', trackID);
      } else if (this.dbclickTrackFunc === 'dailyTracks') {
        let trackIDs = this.validTracks.map(t => t.id);
        this.player.replacePlaylist(trackIDs, '/daily/songs', 'url', trackID);
      } else if (this.dbclickTrackFunc === 'playCloudDisk') {
        const ids = this.validTracks.map(t => t.id);
        this.player.replacePlaylist(ids, this.id, 'cloudDisk', trackID, index);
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
        let trackIDs = this.validTracks.map(t => t.id);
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
        key: 'selectedTrackIDs',
        value: [],
      });
      this.updateModal({
        modalName: 'addTrackToPlaylistModal',
        key: 'selectedTrackID',
        value: this.rightClickedTrack.id,
      });
      this.updateModal({
        modalName: 'addTrackToPlaylistModal',
        key: 'show',
        value: true,
      });
    },
    removeTrackFromPlaylist() {
      this.$emit('remove-track', this.rightClickedTrack);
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
    async enqueueTrackToDownload() {
      const track = this.rightClickedTrack;
      if (!track || !track.id || !this.isTauri) return;
      const folder =
        this.listName ||
        this.albumObject?.name ||
        (this.type === 'album' ? track.al?.name || '' : '');
      try {
        const res = await enqueueDownloadBatch({
          tracks: [track],
          listName: folder,
        });
        if (res?.added > 0) {
          this.showToast(`已加入下载队列：${track.name}`);
        } else if (res?.skipped > 0) {
          this.showToast(`已在下载队列中：${track.name}`);
        }
      } catch (err) {
        this.showToast(`加入下载队列失败：${err}`);
      }
    },
    removeTrackFromQueue() {
      const entry = this.player.upNext[this.rightClickedTrackIndex];
      if (entry) this.player.removeEntry(entry.entryId);
    },
    removeTrackFromCloudDisk() {
      const { id, name } = this.rightClickedTrack;
      if (confirm(`确定要从云盘删除 ${name}？`)) this.$emit('remove-cloud', id);
    },
  },
};
</script>

<style lang="scss" scoped>
.track-row-wrap {
  position: relative;
  &.is-sortable {
    touch-action: pan-y;
  }
  &.is-dragging {
    opacity: 0.35;
  }
  &.drop-before::before,
  &.drop-after::after {
    content: '';
    position: absolute;
    left: 10px;
    right: 10px;
    height: 2px;
    border-radius: 2px;
    background: var(--color-primary);
    pointer-events: none;
    z-index: 4;
  }
  &.drop-before::before {
    top: -1px;
  }
  &.drop-after::after {
    bottom: -1px;
  }
}

.track-drag-ghost {
  position: fixed;
  top: 0;
  left: 0;
  z-index: 3000;
  pointer-events: none;
  display: flex;
  align-items: center;
  gap: 8px;
  max-width: 280px;
  padding: 8px 14px;
  border-radius: 10px;
  background: var(--color-solid-bg, var(--color-body-bg));
  color: var(--color-text);
  border: 1px solid rgba(51, 94, 234, 0.35);
  box-shadow: 0 10px 26px rgba(0, 0, 0, 0.22);
  font-size: 13px;
  font-weight: 600;
  .ghost-dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    background: var(--color-primary);
    flex-shrink: 0;
  }
  .ghost-title {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
}
</style>
