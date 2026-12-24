<template>
  <transition
    appear
    name="queue-fade"
    @enter="onDrawerEnter"
    @after-enter="onDrawerAfterEnter"
    @leave="onDrawerLeave"
    @after-leave="onDrawerAfterLeave"
  >
    <div v-if="showQueueDrawer" class="queue-overlay">
      <div class="queue-scrim" @click="close"></div>
      <aside
        ref="drawer"
        class="queue-drawer"
        :class="{ 'is-dragging': dragging }"
        @click.stop
      >
        <InterfaceLayout
          name="queue.panel"
          :values="queueValues"
          :actions="{ close, locate: scrollToCurrent }"
        >
          <template #header>
            <header class="drawer-header">
              <InterfaceLayout
                name="queue.header"
                :values="queueValues"
                :actions="{ close, locate: scrollToCurrent }"
              >
                <template #title>
                  <div class="title-wrap">
                    <h3>{{ themeSurface?.queue?.title || '播放队列' }}</h3>
                    <span class="count">{{
                      (themeSurface?.queue?.count || '{count} 首').replace(
                        '{count}',
                        totalCount
                      )
                    }}</span>
                  </div>
                </template>
                <template #actions>
                  <div class="header-actions">
                    <InterfaceLayout
                      name="queue.actions"
                      :values="queueValues"
                      :actions="{ close, locate: scrollToCurrent }"
                    >
                      <template #locate>
                        <button
                          v-if="!customQueue"
                          class="action-btn"
                          title="定位当前播放歌曲"
                          @click="scrollToCurrent"
                        >
                          定位当前
                        </button>
                      </template>
                      <template #clear>
                        <button
                          class="action-btn danger"
                          title="清空播放队列"
                          @click="clearAll"
                        >
                          清空
                        </button>
                      </template>
                      <template #close>
                        <button class="icon-close" title="关闭" @click="close"
                          >✕</button
                        >
                      </template>
                    </InterfaceLayout>
                  </div>
                </template>
              </InterfaceLayout>
            </header>
          </template>

          <template #body>
            <PluginSlot
              v-if="customQueue"
              name="player.queue"
              platform="desktop"
            />
            <div
              v-else
              ref="scrollArea"
              class="drawer-body"
              :tabindex="themeSurface?.queue?.scrollFocus ? 0 : undefined"
              aria-label="播放队列"
              @scroll.passive="scheduleQueueWindow"
            >
              <InterfaceLayout
                name="queue.sections"
                :values="queueValues"
                :actions="{ locate: scrollToCurrent }"
              >
                <template #upNext>
                  <!-- 即将播放（插播队列） -->
                  <section v-if="playNextTracks.length" class="queue-section">
                    <div class="section-head">
                      <span>即将播放（{{ playNextTracks.length }}）</span>
                      <a class="clear-link" @click="clearPlayNext">清空插播</a>
                    </div>
                    <div
                      v-for="(
                        { track, entryId, values }, idx
                      ) in playNextTracks"
                      :key="entryId"
                      class="queue-item"
                      :class="{
                        'is-dragging-source':
                          dragging &&
                          dragType === 'playNext' &&
                          dragFrom === idx,
                        'drag-over-before':
                          dragging &&
                          dragHoverKey === `playNext-${idx}` &&
                          dragHoverPos === 'before',
                        'drag-over-after':
                          dragging &&
                          dragHoverKey === `playNext-${idx}` &&
                          dragHoverPos === 'after',
                      }"
                      data-drag-type="playNext"
                      :data-drag-index="idx"
                      @pointerdown="
                        onItemPointerDown('playNext', idx, track, $event)
                      "
                      @click="
                        onQueueItemClick($event, () =>
                          player.playEntry(entryId)
                        )
                      "
                    >
                      <InterfaceLayout
                        name="queue.row"
                        :values="values"
                        :actions="{ play: () => player.playEntry(entryId) }"
                      >
                        <template #grip>
                          <span class="drag-grip" title="拖动排序">⋮⋮</span>
                        </template>
                        <template #cover>
                          <img
                            v-if="coverOf(track)"
                            decoding="async"
                            class="cover"
                            :src="coverOf(track)"
                            loading="lazy"
                          />
                          <div v-else class="cover placeholder">♪</div>
                        </template>
                        <template #metadata>
                          <div class="meta">
                            <div class="name">{{ track.name }}</div>
                            <div class="artist">{{ values.artist }}</div>
                          </div>
                        </template>
                        <template #duration>
                          <span class="duration">{{ values.duration }}</span>
                        </template>
                        <template #remove>
                          <button
                            class="remove-btn"
                            title="移出队列"
                            @click.stop="player.removeEntry(entryId)"
                          >
                            ✕
                          </button>
                        </template>
                      </InterfaceLayout>
                    </div>
                  </section>
                </template>

                <template #playlist>
                  <!-- 主播放列表 -->
                  <section class="queue-section">
                    <InterfaceLayout
                      name="queue.list"
                      :values="queueValues"
                      :actions="{ locate: scrollToCurrent }"
                    >
                      <template #heading>
                        <div
                          v-if="
                            !themeSurface?.queue?.hideEmptyNext ||
                            playNextTracks.length
                          "
                          class="section-head"
                        >
                          <span>播放列表（{{ player.entries.length }}）</span>
                          <span class="hint">拖动调整顺序 · 单击播放</span>
                        </div>
                      </template>

                      <template #empty>
                        <div
                          v-if="!listTracks.length && !loading"
                          class="empty-tip"
                        >
                          队列为空
                        </div>
                        <div
                          v-if="loading && !listTracks.length"
                          class="empty-tip"
                        >
                          加载队列中...
                        </div>
                      </template>

                      <template #rows>
                        <div
                          ref="listRows"
                          class="queue-list-rows"
                          :style="listPadding"
                        >
                          <div
                            v-for="item in listTracks"
                            :key="item.entryId"
                            class="queue-item"
                            :class="{
                              playing: item.entryId === player.currentEntryId,
                              'is-dragging-source':
                                dragging &&
                                dragType === 'list' &&
                                dragFrom === item.listIndex,
                              'drag-over-before':
                                dragging &&
                                dragHoverKey === `list-${item.listIndex}` &&
                                dragHoverPos === 'before',
                              'drag-over-after':
                                dragging &&
                                dragHoverKey === `list-${item.listIndex}` &&
                                dragHoverPos === 'after',
                            }"
                            data-drag-type="list"
                            :data-drag-index="item.listIndex"
                            @pointerdown="
                              onItemPointerDown(
                                'list',
                                item.listIndex,
                                item.track,
                                $event
                              )
                            "
                            @click="
                              onQueueItemClick($event, () =>
                                player.playEntry(item.entryId)
                              )
                            "
                          >
                            <InterfaceLayout
                              name="queue.row"
                              :values="item.values"
                              :actions="{
                                play: () => player.playEntry(item.entryId),
                              }"
                            >
                              <template #grip>
                                <span class="drag-grip" title="拖动排序"
                                  >⋮⋮</span
                                >
                              </template>
                              <template #cover>
                                <img
                                  v-if="coverOf(item.track)"
                                  decoding="async"
                                  class="cover"
                                  :src="coverOf(item.track)"
                                  loading="lazy"
                                />
                                <div v-else class="cover placeholder">♪</div>
                              </template>
                              <template #metadata>
                                <div class="meta">
                                  <div class="name">
                                    <span
                                      v-if="
                                        item.entryId === player.currentEntryId
                                      "
                                      class="playing-dot"
                                      >▶</span
                                    >
                                    {{ item.track.name }}
                                  </div>
                                  <div class="artist">{{
                                    item.values.artist
                                  }}</div>
                                </div>
                              </template>
                              <template #duration>
                                <span class="duration">{{
                                  item.values.duration
                                }}</span>
                              </template>
                              <template #remove>
                                <button
                                  class="remove-btn"
                                  title="从队列移除"
                                  @click.stop="player.removeEntry(item.entryId)"
                                >
                                  ✕
                                </button>
                              </template>
                            </InterfaceLayout>
                          </div>
                        </div>
                      </template>

                      <template #loadMore>
                        <button
                          v-if="hasMore"
                          class="load-more-btn"
                          :disabled="loading"
                          @click="loadMore"
                        >
                          {{ loading ? '加载中...' : '加载更多曲目' }}
                        </button>
                      </template>
                    </InterfaceLayout>
                  </section>
                </template>
              </InterfaceLayout>
            </div>
          </template>
        </InterfaceLayout>
      </aside>
      <!-- 拖拽坐标相对于视口，避免抽屉的玻璃滤镜改变 fixed 的定位基准。 -->
      <div
        v-if="dragging && dragGhost"
        class="queue-item drag-ghost"
        :style="dragGhostStyle"
      >
        <InterfaceLayout
          name="queue.ghost"
          :values="{ title: dragGhost.name, artist: dragGhost.artist }"
        >
          <template #grip>
            <span class="drag-grip">⋮⋮</span>
          </template>
          <template #cover>
            <img
              v-if="dragGhost.cover"
              decoding="async"
              class="cover"
              :src="dragGhost.cover"
            />
            <div v-else class="cover placeholder">♪</div>
          </template>
          <template #metadata>
            <div class="meta">
              <div class="name">{{ dragGhost.name }}</div>
              <div class="artist">{{ dragGhost.artist }}</div>
            </div>
          </template>
        </InterfaceLayout>
      </div>
    </div>
  </transition>
</template>

<script>
import InterfaceLayout from '@/extensions/interface/InterfaceLayout.vue';
import { markRaw } from 'vue';
import { mapState } from 'vuex';
import { getTrackDetail } from '@/api/track';
import { isLocalTrackId } from '@/playback/trackId';
import { localTracksById, queryLocalTracks } from '@/utils/localMusicClient';
import { formatTrackTime } from '@/utils/common';
import { mobileState } from '@/utils/mobile';
import PluginSlot from '@/extensions/PluginSlot.vue';
import { extensionManager } from '@/extensions/manager';
import { createDragAutoScroll } from '@/utils/dragAutoScroll';
import { getVirtualRows, virtualRowPadding } from '@/utils/virtualRows';
import { createBackdropMaskTracker } from '@/utils/backdropMask';
import { observeQueueBounds } from '@/utils/queueBounds';

const PAGE_SIZE = 100;

export default {
  name: 'PlayQueueDrawer',
  components: { InterfaceLayout, PluginSlot },
  inject: { themeSurface: { default: null } },
  data() {
    return {
      trackCache: markRaw(new Map()),
      trackCacheRev: 0,
      virtualStart: 0,
      virtualEnd: 32,
      visibleEnd: PAGE_SIZE,
      loading: false,
      dragging: false,
      dragType: '',
      dragFrom: -1,
      dragToIndex: -1,
      dragHoverKey: '',
      dragHoverPos: '',
      dragGhost: null,
      dragPending: null,
      suppressClickUntil: 0,
      lastPointerY: 0,
    };
  },
  computed: {
    ...mapState(['showQueueDrawer', 'player', 'localMusic']),
    customQueue() {
      return (
        !mobileState.isMobile &&
        extensionManager.resolveSlot('desktop', 'player.queue').mode ===
          'plugin'
      );
    },
    builtinQueueVisible() {
      return this.showQueueDrawer && !this.customQueue;
    },
    dragGhostStyle() {
      if (!this.dragGhost) return {};
      return {
        left: `${this.dragGhost.left}px`,
        top: `${this.dragGhost.top}px`,
        width: `${this.dragGhost.width}px`,
      };
    },
    queueValues() {
      return {
        total: this.totalCount,
        upNext: this.player.upNext.length,
        count: this.player.entries.length,
        loading: this.loading,
        hasMore: this.hasMore,
      };
    },
    totalCount() {
      return this.player.upNext.length + this.player.entries.length;
    },
    localTracksById() {
      return localTracksById(this.localMusic.tracks);
    },
    playNextTracks() {
      return this.player.upNext.map(({ entryId, trackId }, index) =>
        this.queueRow(entryId, trackId, index, true)
      );
    },
    rowHeight() {
      return mobileState.isMobile ? 54 : 50;
    },
    listCount() {
      return Math.min(this.player.entries.length, this.visibleEnd);
    },
    useVirtualRows() {
      return this.player.entries.length > PAGE_SIZE;
    },
    listTracks() {
      const start = this.useVirtualRows
        ? Math.min(this.virtualStart, this.listCount)
        : 0;
      const end = this.useVirtualRows
        ? Math.min(this.virtualEnd, this.listCount)
        : this.listCount;
      return this.player.entries
        .slice(start, end)
        .map(({ entryId, trackId }, offset) =>
          this.queueRow(entryId, trackId, start + offset, false)
        );
    },
    listPadding() {
      return this.useVirtualRows
        ? virtualRowPadding(
            Math.min(this.virtualStart, this.listCount),
            Math.min(this.virtualEnd, this.listCount),
            this.listCount,
            this.rowHeight
          )
        : undefined;
    },
    hasMore() {
      return this.player.entries.length > this.visibleEnd;
    },
  },
  watch: {
    themeSurface() {
      if (this.showQueueDrawer) this.$nextTick(this.onDrawerEnter);
    },
    builtinQueueVisible(open) {
      if (open) {
        this.visibleEnd = Math.max(PAGE_SIZE, (this.player.current || 0) + 40);
        this.$nextTick(this.scrollToCurrent);
      } else {
        this.cleanupPointerDrag();
        this.clearQueueWindow();
        this.loading = false;
      }
    },
    listCount() {
      if (this.builtinQueueVisible) this.$nextTick(this.updateQueueWindow);
    },
    'player.queueRevision'() {
      if (this.builtinQueueVisible) this.$nextTick(this.updateQueueWindow);
    },
    rowHeight() {
      if (this.builtinQueueVisible) this.$nextTick(this.updateQueueWindow);
    },
  },
  created() {
    this.dragScroll = createDragAutoScroll(48, 840, true);
    this._maskTracker = createBackdropMaskTracker('play-queue-drawer', 280, 0);
  },
  mounted() {
    window.addEventListener('keydown', this.onKeydown);
    window.addEventListener('resize', this.onQueueResize);
    if (this.builtinQueueVisible) {
      this.visibleEnd = Math.max(PAGE_SIZE, (this.player.current || 0) + 40);
      this.$nextTick(this.scrollToCurrent);
    }
  },
  beforeUnmount() {
    window.removeEventListener('keydown', this.onKeydown);
    window.removeEventListener('resize', this.onQueueResize);
    this.clearQueueWindow();
    this.cleanupPointerDrag();
    this._maskTracker?.dispose();
    this.releaseBounds?.();
  },
  methods: {
    onDrawerEnter() {
      this.releaseBounds?.();
      const drawer = this.$refs.drawer;
      if (!drawer || !this.showQueueDrawer) return;
      this._maskTracker?.enter(drawer, this.themeSurface?.drawerRadius ?? 0);
      this.releaseBounds = this.themeSurface?.queue?.trackBounds
        ? observeQueueBounds(drawer)
        : null;
    },
    onDrawerAfterEnter() {
      this._maskTracker?.afterEnter();
    },
    onDrawerLeave() {
      this._maskTracker?.leave();
    },
    onDrawerAfterLeave() {
      this.releaseBounds?.();
      this.releaseBounds = null;
      this._maskTracker?.afterLeave();
    },
    close() {
      this.$store.commit('setShowQueueDrawer', false);
    },
    onKeydown(e) {
      if (e.key === 'Escape' && this.showQueueDrawer) {
        this.close();
      }
    },
    queueRow(entryId, trackId, listIndex, upNext) {
      const track = this.resolveTrack(trackId);
      return {
        entryId,
        track,
        listIndex,
        values: {
          number: listIndex + 1,
          title: track.name === track.id ? '' : track.name,
          artist: this.artistOf(track),
          duration: this.formatDuration(track.dt),
          playing: !upNext && this.player.currentEntryId === entryId,
          upNext,
        },
      };
    },
    resolveTrack(id) {
      void this.trackCacheRev;
      if (
        this.player.currentTrack?.id === id &&
        this.player.currentTrack?.name
      ) {
        return this.player.currentTrack;
      }
      const local = isLocalTrackId(id);
      const cached =
        (local && this.localTracksById.get(id)) ||
        this.trackCache.get(String(id));
      return (
        cached || {
          id,
          name: local ? id : '未知歌曲',
          ar: [{ name: local ? '本地音乐' : '未知歌手' }],
          al: { picUrl: '' },
          dt: 0,
        }
      );
    },
    clearQueueWindow() {
      clearTimeout(this.queueFetchTimer);
      cancelAnimationFrame(this.queueWindowFrame);
      this.queueWindowFrame = 0;
      this.queueRequests = null;
    },
    onQueueResize() {
      if (
        !this.builtinQueueVisible ||
        document.hidden ||
        window.innerWidth <= 0 ||
        window.innerHeight <= 0
      ) {
        return;
      }
      if (this.dragging) {
        this.dragScroll.update(this.$refs.scrollArea, this.lastPointerY);
      }
      this.scheduleQueueWindow();
    },
    scheduleQueueWindow() {
      if (this.queueWindowFrame) return;
      this.queueWindowFrame = requestAnimationFrame(() => {
        this.queueWindowFrame = 0;
        this.updateQueueWindow();
        if (this.dragging) this.updateDropTarget();
      });
    },
    updateQueueWindow() {
      if (!this.builtinQueueVisible) return;
      const host = this.$refs.scrollArea;
      const rows = this.$refs.listRows;
      if (!host || !rows) return;
      if (this.useVirtualRows) {
        const top =
          host.getBoundingClientRect().top - rows.getBoundingClientRect().top;
        const { start, end } = getVirtualRows(
          this.listCount,
          this.rowHeight,
          host.clientHeight,
          top
        );
        this.virtualStart = start;
        this.virtualEnd = end;
      }
      clearTimeout(this.queueFetchTimer);
      this.queueFetchTimer = setTimeout(this.fetchMissingTracks, 75);
    },
    async fetchMissingTracks() {
      if (!this.builtinQueueVisible) return;
      const requests = this.queueRequests || (this.queueRequests = new Set());
      const start = this.useVirtualRows
        ? Math.max(0, this.virtualStart - 16)
        : 0;
      const end = this.useVirtualRows
        ? Math.min(this.listCount, this.virtualEnd + 16)
        : this.listCount;
      const ids = new Set(this.player.upNext.map(item => String(item.trackId)));
      for (let i = start; i < end; i++) {
        ids.add(String(this.player.entries[i].trackId));
      }
      const missing = [...ids].filter(
        id =>
          !requests.has(id) &&
          !this.trackCache.has(id) &&
          !(isLocalTrackId(id) && this.localTracksById.has(id))
      );
      if (!missing.length) return;
      missing.forEach(id => requests.add(id));
      this.loading = true;
      try {
        for (
          let i = 0;
          i < missing.length && requests === this.queueRequests;
          i += PAGE_SIZE
        ) {
          const chunk = missing.slice(i, i + PAGE_SIZE);
          const local = [];
          const online = [];
          for (const id of chunk) {
            if (isLocalTrackId(id)) local.push(id);
            else online.push(id);
          }
          const [res, tracks] = await Promise.all([
            online.length
              ? getTrackDetail(online.join(',')).catch(() => null)
              : null,
            local.length ? queryLocalTracks(local) : null,
          ]);
          if (requests !== this.queueRequests) return;
          let updated = false;
          for (const song of [...(res?.songs || []), ...(tracks || [])]) {
            if (song?.id != null) {
              this.trackCache.set(String(song.id), Object.freeze(song));
              updated = true;
            }
          }
          if (this.trackCache.size > 500) {
            for (const key of this.trackCache.keys()) {
              if (!ids.has(key)) this.trackCache.delete(key);
              if (this.trackCache.size <= 500) break;
            }
          }
          if (updated) this.trackCacheRev += 1;
        }
      } finally {
        missing.forEach(id => requests.delete(id));
        if (requests === this.queueRequests) this.loading = requests.size > 0;
      }
    },
    loadMore() {
      this.visibleEnd += PAGE_SIZE;
      this.$nextTick(this.updateQueueWindow);
    },
    scrollToCurrent() {
      const index = this.player.current || 0;
      if (index >= this.visibleEnd) this.visibleEnd = index + 40;
      this.$nextTick(() => {
        const host = this.$refs.scrollArea;
        const rows = this.$refs.listRows;
        if (!host || !rows || index >= this.listCount) return;
        const top =
          rows.getBoundingClientRect().top - host.getBoundingClientRect().top;
        const targetTop =
          host.scrollTop +
          top +
          (index + 0.5) * this.rowHeight -
          host.clientHeight / 2;
        host.scrollTo({
          top: targetTop,
          behavior:
            Math.abs(targetTop - host.scrollTop) > host.clientHeight
              ? 'auto'
              : 'smooth',
        });
        this.updateQueueWindow();
      });
    },
    coverOf(track) {
      const pic = track?.al?.picUrl || track?.album?.picUrl || '';
      if (!pic) return '';
      if (pic.startsWith('/')) return pic;
      return `${pic.replace(/^http:/, 'https:')}?param=64y64`;
    },
    artistOf(track) {
      const ar = track?.ar || track?.artists || [];
      return (
        ar
          .map(a => a?.name)
          .filter(Boolean)
          .join(' / ') || '未知歌手'
      );
    },
    formatDuration(ms) {
      if (!ms) return '--:--';
      return formatTrackTime(Math.floor(ms / 1000)) || '0:00';
    },
    onQueueItemClick(event, action) {
      if (Date.now() < this.suppressClickUntil) return;
      if (event?.target?.closest?.('button, .drag-grip')) return;
      action();
    },
    clearPlayNext() {
      this.player.clearPlayNextList();
    },
    clearAll() {
      this.player.clearPlaylist();
    },
    onItemPointerDown(type, index, track, e) {
      if (e.button !== 0) return;
      if (e.target?.closest?.('button')) return;
      const rowEl = e.currentTarget;
      const rect = rowEl?.getBoundingClientRect?.();
      if (!rect) return;
      const fromGrip = Boolean(e.target?.closest?.('.drag-grip'));
      if (e.pointerType === 'touch' && !fromGrip) return;
      // 从拖拽手柄按下时直接阻断默认选择，任意位置拖动则等待超过阈值再进入拖拽态
      if (fromGrip) e.preventDefault();
      this.cleanupPointerDrag();
      const entries =
        type === 'list' ? this.player.entries : this.player.upNext;
      this.dragPending = {
        type,
        entryId: entries[index].entryId,
        revision: this.player.queueRevision,
        fromIndex: index,
        startX: e.clientX,
        startY: e.clientY,
        threshold: fromGrip ? 2 : 6,
        left: rect.left,
        width: rect.width,
        offsetY: e.clientY - rect.top,
        name: track?.name || '',
        artist: this.artistOf(track),
        cover: this.coverOf(track),
      };
      this.lastPointerY = e.clientY;
      window.addEventListener('pointermove', this.onPointerMove, {
        passive: false,
      });
      window.addEventListener('pointerup', this.onPointerUp);
      window.addEventListener('pointercancel', this.onPointerCancel);
    },
    onPointerMove(e) {
      const pending = this.dragPending;
      if (!pending) return;
      this.lastPointerY = e.clientY;
      if (!this.dragging) {
        const dist = Math.hypot(
          e.clientX - pending.startX,
          e.clientY - pending.startY
        );
        if (dist < pending.threshold) return;
        this.dragging = true;
        this.dragType = pending.type;
        this.dragFrom = pending.fromIndex;
        this.dragToIndex = pending.fromIndex;
        this.dragGhost = {
          left: pending.left,
          top: e.clientY - pending.offsetY,
          width: pending.width,
          name: pending.name,
          artist: pending.artist,
          cover: pending.cover,
        };
      }
      e.preventDefault();
      if (this.dragGhost) {
        this.dragGhost.top = e.clientY - pending.offsetY;
      }
      this.dragScroll.update(this.$refs.scrollArea, e.clientY);
      this.updateDropTarget();
    },
    updateDropTarget() {
      if (this.dropTargetFrame) return;
      this.dropTargetFrame = requestAnimationFrame(() => {
        this.dropTargetFrame = 0;
        this.applyDropTarget(this.lastPointerY);
      });
    },
    applyDropTarget(clientY) {
      const container = this.$refs.scrollArea;
      if (!container || !this.dragType) return;
      let hoveredIdx;
      let pos;
      if (this.dragType === 'list') {
        const rows = this.$refs.listRows;
        if (!rows || !this.listCount) return;
        const row =
          (clientY - rows.getBoundingClientRect().top) / this.rowHeight;
        hoveredIdx = Math.max(0, Math.min(this.listCount - 1, Math.floor(row)));
        pos = row < hoveredIdx + 0.5 ? 'before' : 'after';
      } else {
        const rows = container.querySelectorAll(
          '.queue-item[data-drag-type="playNext"]'
        );
        if (!rows.length) return;
        const row =
          (clientY - rows[0].getBoundingClientRect().top) / this.rowHeight;
        hoveredIdx = Math.max(0, Math.min(rows.length - 1, Math.floor(row)));
        pos = row < hoveredIdx + 0.5 ? 'before' : 'after';
      }

      const slot = pos === 'before' ? hoveredIdx : hoveredIdx + 1;
      const rawTarget = this.dragFrom < slot ? slot - 1 : slot;
      const arrLen =
        this.dragType === 'playNext'
          ? this.player.upNext.length
          : this.player.entries.length;
      const clampedTarget = Math.max(
        0,
        Math.min(Math.max(0, arrLen - 1), rawTarget)
      );

      this.dragHoverKey = `${this.dragType}-${hoveredIdx}`;
      this.dragHoverPos = pos;
      this.dragToIndex = clampedTarget;
    },
    onPointerUp(event) {
      if (this.dragging) this.applyDropTarget(event.clientY);
      const wasDragging = this.dragging;
      const pending = this.dragPending;
      const from = this.dragFrom;
      const to = this.dragToIndex;
      this.cleanupPointerDrag();
      if (wasDragging) {
        this.suppressClickUntil = Date.now() + 260;
        if (from >= 0 && to >= 0 && from !== to) {
          this.player.moveEntry(pending.entryId, to, pending.revision);
        }
      }
    },
    onPointerCancel() {
      const wasDragging = this.dragging;
      this.cleanupPointerDrag();
      if (wasDragging) {
        this.suppressClickUntil = Date.now() + 260;
      }
    },
    cleanupPointerDrag() {
      cancelAnimationFrame(this.dropTargetFrame);
      this.dropTargetFrame = 0;
      window.removeEventListener('pointermove', this.onPointerMove);
      window.removeEventListener('pointerup', this.onPointerUp);
      window.removeEventListener('pointercancel', this.onPointerCancel);
      this.dragScroll.stop();
      this.dragging = false;
      this.dragType = '';
      this.dragFrom = -1;
      this.dragToIndex = -1;
      this.dragHoverKey = '';
      this.dragHoverPos = '';
      this.dragGhost = null;
      this.dragPending = null;
    },
  },
};
</script>

<style lang="scss" scoped>
.queue-overlay {
  position: fixed;
  inset: 0 0 56px 0;
  z-index: 180;
  display: flex;
  justify-content: flex-end;
}

.queue-scrim {
  flex: 1;
  background: rgba(0, 0, 0, 0.16);
}

.queue-drawer {
  width: 420px;
  max-width: 92vw;
  height: 100%;
  display: flex;
  flex-direction: column;
  background: var(--color-drawer-bg, var(--color-navbar-bg));
  backdrop-filter: var(--popup-backdrop-filter, saturate(180%) blur(28px));
  border-left: 1px solid var(--color-popup-border, rgba(128, 128, 128, 0.16));
  box-shadow: -8px 0 32px rgba(0, 0, 0, 0.14);
  color: var(--color-text);
  padding-top: 64px;
  box-sizing: border-box;
}

.drawer-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 14px 18px 10px;
  border-bottom: 1px solid rgba(128, 128, 128, 0.14);

  .title-wrap {
    display: flex;
    align-items: baseline;
    gap: 8px;

    h3 {
      margin: 0;
      font-size: 18px;
      font-weight: 700;
    }
    .count {
      font-size: 12px;
      opacity: 0.6;
    }
  }

  .header-actions {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .action-btn {
    font-size: 12px;
    font-weight: 600;
    padding: 5px 10px;
    border-radius: 6px;
    color: var(--color-text);
    background: var(--color-secondary-bg-for-transparent);
    transition: 0.15s;

    &:hover {
      background: var(--color-primary-bg-for-transparent);
      color: var(--color-primary);
    }
    &.danger:hover {
      background: rgba(220, 53, 69, 0.16);
      color: #e05260;
    }
  }

  .icon-close {
    width: 28px;
    height: 28px;
    border-radius: 6px;
    font-size: 14px;
    color: var(--color-text);
    opacity: 0.72;
    &:hover {
      opacity: 1;
      background: var(--color-secondary-bg-for-transparent);
    }
  }
}

.drawer-body {
  flex: 1;
  overflow-y: auto;
  padding: 10px 10px 18px;
}

.queue-section {
  margin-bottom: 14px;
}

.section-head {
  display: flex;
  justify-content: space-between;
  align-items: center;
  padding: 4px 8px 8px;
  font-size: 12px;
  font-weight: 600;
  opacity: 0.62;

  .hint {
    font-weight: 400;
    font-size: 11px;
  }
  .clear-link {
    color: var(--color-primary);
    cursor: pointer;
  }
}

.queue-drawer.is-dragging {
  cursor: grabbing;
  user-select: none;
}

.queue-list-rows .queue-item {
  height: 50px;
  box-sizing: border-box;
}

.queue-item {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 8px;
  border-radius: 8px;
  cursor: pointer;
  user-select: none;
  -webkit-user-drag: none;
  transition: background 0.15s;

  &:hover {
    background: var(--color-secondary-bg-for-transparent);
    .remove-btn,
    .drag-grip {
      opacity: 0.75;
    }
  }

  &.playing {
    background: var(--color-primary-bg-for-transparent);
    .name {
      color: var(--color-primary);
    }
  }

  &.is-dragging-source {
    opacity: 0.35;
  }

  &.drag-over-before {
    box-shadow: inset 0 2px 0 0 var(--color-primary);
  }

  &.drag-over-after {
    box-shadow: inset 0 -2px 0 0 var(--color-primary);
  }

  &.drag-ghost {
    position: fixed;
    box-sizing: border-box;
    color: var(--color-text);
    z-index: 300;
    pointer-events: none;
    background: var(--color-solid-bg, var(--color-body-bg));
    box-shadow: 0 10px 28px rgba(0, 0, 0, 0.24);
    border: 1px solid var(--color-primary);
    opacity: 0.94;
  }

  .drag-grip {
    font-size: 12px;
    opacity: 0.32;
    cursor: grab;
    width: 16px;
    text-align: center;
    flex-shrink: 0;
    touch-action: none;
  }

  .cover {
    width: 38px;
    height: 38px;
    border-radius: 6px;
    object-fit: cover;
    flex-shrink: 0;
    -webkit-user-drag: none;
    &.placeholder {
      display: flex;
      align-items: center;
      justify-content: center;
      background: var(--color-secondary-bg);
      opacity: 0.6;
      font-size: 16px;
    }
  }

  .meta {
    flex: 1;
    min-width: 0;

    .name {
      font-size: 14px;
      font-weight: 600;
      white-space: nowrap;
      overflow: hidden;
      text-overflow: ellipsis;
    }
    .playing-dot {
      font-size: 11px;
      margin-right: 4px;
    }
    .artist {
      font-size: 12px;
      opacity: 0.62;
      white-space: nowrap;
      overflow: hidden;
      text-overflow: ellipsis;
      margin-top: 2px;
    }
  }

  .duration {
    font-size: 12px;
    opacity: 0.52;
    font-variant-numeric: tabular-nums;
    flex-shrink: 0;
  }

  .remove-btn {
    width: 24px;
    height: 24px;
    border-radius: 6px;
    font-size: 12px;
    color: var(--color-text);
    opacity: 0;
    transition:
      opacity 0.15s,
      background 0.15s;
    flex-shrink: 0;

    &:hover {
      opacity: 1 !important;
      background: rgba(220, 53, 69, 0.18);
      color: #e05260;
    }
  }
}

.empty-tip {
  text-align: center;
  padding: 28px 0;
  font-size: 13px;
  opacity: 0.5;
}

.load-more-btn {
  display: block;
  width: 100%;
  margin-top: 10px;
  padding: 8px;
  border-radius: 8px;
  font-size: 13px;
  font-weight: 600;
  color: var(--color-text);
  background: var(--color-secondary-bg-for-transparent);
  &:hover {
    background: var(--color-primary-bg-for-transparent);
    color: var(--color-primary);
  }
}

.queue-fade-enter-active,
.queue-fade-leave-active {
  transition: opacity 0.2s ease;
  .queue-drawer {
    transition: transform 0.24s cubic-bezier(0.22, 1, 0.36, 1);
  }
}
.queue-fade-enter-from,
.queue-fade-leave-to {
  opacity: 0;
  .queue-drawer {
    transform: translateX(100%);
  }
}

html[data-mobile='true'] {
  .queue-overlay {
    inset: 0;
    z-index: 260;
    flex-direction: column;
    justify-content: flex-end;
  }

  .queue-drawer {
    width: 100%;
    max-width: 100vw;
    height: 74vh;
    padding-top: 0;
    padding-bottom: var(--safe-bottom, 0px);
    border-left: none;
    border-top: 1px solid var(--color-popup-border, rgba(128, 128, 128, 0.16));
    border-radius: 18px 18px 0 0;
    box-shadow: 0 -8px 32px rgba(0, 0, 0, 0.22);
  }

  .drawer-header {
    padding: 14px 16px 10px;
  }

  .queue-list-rows .queue-item {
    height: 54px;
  }

  .queue-item {
    padding: 8px 8px;
    .remove-btn,
    .drag-grip {
      opacity: 0.62;
    }
  }

  .queue-fade-enter-from .queue-drawer,
  .queue-fade-leave-to .queue-drawer {
    transform: translateY(100%);
  }
}
</style>
