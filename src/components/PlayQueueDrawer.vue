<template>
  <transition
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
        <header class="drawer-header">
          <div class="title-wrap">
            <h3>播放队列</h3>
            <span class="count">{{ totalCount }} 首</span>
          </div>
          <div class="header-actions">
            <button
              class="action-btn"
              title="定位当前播放歌曲"
              @click="scrollToCurrent"
            >
              定位当前
            </button>
            <button
              class="action-btn danger"
              title="清空播放队列"
              @click="clearAll"
            >
              清空
            </button>
            <button class="icon-close" title="关闭" @click="close">✕</button>
          </div>
        </header>

        <div ref="scrollArea" class="drawer-body">
          <!-- 即将播放（插播队列） -->
          <section v-if="playNextTracks.length" class="queue-section">
            <div class="section-head">
              <span>即将播放（{{ playNextTracks.length }}）</span>
              <a class="clear-link" @click="clearPlayNext">清空插播</a>
            </div>
            <div
              v-for="(track, idx) in playNextTracks"
              :key="`pn-${track.id}-${idx}`"
              class="queue-item"
              :class="{
                'is-dragging-source':
                  dragging && dragType === 'playNext' && dragFrom === idx,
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
              @pointerdown="onItemPointerDown('playNext', idx, track, $event)"
              @click="onQueueItemClick($event, () => playNextItem(track.id))"
            >
              <span class="drag-grip" title="拖动排序">⋮⋮</span>
              <img
                v-if="coverOf(track)"
                class="cover"
                :src="coverOf(track)"
                loading="lazy"
              />
              <div v-else class="cover placeholder">♪</div>
              <div class="meta">
                <div class="name">{{ track.name }}</div>
                <div class="artist">{{ artistOf(track) }}</div>
              </div>
              <span class="duration">{{ formatDuration(track.dt) }}</span>
              <button
                class="remove-btn"
                title="移出队列"
                @click.stop="removePlayNext(idx)"
              >
                ✕
              </button>
            </div>
          </section>

          <!-- 主播放列表 -->
          <section class="queue-section">
            <div class="section-head">
              <span>播放列表（{{ player.list.length }}）</span>
              <span class="hint">拖动调整顺序 · 单击播放</span>
            </div>

            <div v-if="!listTracks.length && !loading" class="empty-tip">
              队列为空
            </div>
            <div v-if="loading && !listTracks.length" class="empty-tip">
              加载队列中...
            </div>

            <div
              v-for="item in listTracks"
              :key="`list-${item.id}-${item.listIndex}`"
              :ref="item.listIndex === player.current ? 'currentItem' : null"
              class="queue-item"
              :class="{
                playing: item.listIndex === player.current,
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
                onItemPointerDown('list', item.listIndex, item.track, $event)
              "
              @click="onQueueItemClick($event, () => playListTrack(item.id))"
            >
              <span class="drag-grip" title="拖动排序">⋮⋮</span>
              <img
                v-if="coverOf(item.track)"
                class="cover"
                :src="coverOf(item.track)"
                loading="lazy"
              />
              <div v-else class="cover placeholder">♪</div>
              <div class="meta">
                <div class="name">
                  <span
                    v-if="item.listIndex === player.current"
                    class="playing-dot"
                    >▶</span
                  >
                  {{ item.track.name }}
                </div>
                <div class="artist">{{ artistOf(item.track) }}</div>
              </div>
              <span class="duration">{{ formatDuration(item.track.dt) }}</span>
              <button
                class="remove-btn"
                title="从队列移除"
                @click.stop="removeListItem(item.listIndex)"
              >
                ✕
              </button>
            </div>

            <button
              v-if="hasMore"
              class="load-more-btn"
              :disabled="loading"
              @click="loadMore"
            >
              {{ loading ? '加载中...' : '加载更多曲目' }}
            </button>
          </section>
        </div>

        <div
          v-if="dragging && dragGhost"
          class="queue-item drag-ghost"
          :style="dragGhostStyle"
        >
          <span class="drag-grip">⋮⋮</span>
          <img v-if="dragGhost.cover" class="cover" :src="dragGhost.cover" />
          <div v-else class="cover placeholder">♪</div>
          <div class="meta">
            <div class="name">{{ dragGhost.name }}</div>
            <div class="artist">{{ dragGhost.artist }}</div>
          </div>
        </div>
      </aside>
    </div>
  </transition>
</template>

<script>
import { mapState } from 'vuex';
import { getTrackDetail } from '@/api/track';
import { isLocalTrackId } from '@/utils/Player';
import { formatTrackTime } from '@/utils/common';
import {
  observeBackdropCutout,
  refreshBackdropMask,
  unobserveBackdropCutout,
} from '@/utils/backdropMask';

const PAGE_SIZE = 100;

export default {
  name: 'PlayQueueDrawer',
  data() {
    return {
      trackCache: {},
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
      autoScrollRaf: 0,
      lastPointerY: 0,
      maskTrackRaf: 0,
    };
  },
  computed: {
    ...mapState(['showQueueDrawer', 'player', 'localMusic']),
    dragGhostStyle() {
      if (!this.dragGhost) return {};
      return {
        left: `${this.dragGhost.left}px`,
        top: `${this.dragGhost.top}px`,
        width: `${this.dragGhost.width}px`,
      };
    },
    totalCount() {
      return (
        (this.player.playNextList?.length || 0) +
        (this.player.list?.length || 0)
      );
    },
    playNextTracks() {
      return (this.player.playNextList || [])
        .map(id => this.resolveTrack(id))
        .filter(Boolean);
    },
    listTracks() {
      const ids = this.player.list || [];
      const limit = Math.min(ids.length, this.visibleEnd);
      const out = [];
      for (let i = 0; i < limit; i++) {
        const id = ids[i];
        const track = this.resolveTrack(id);
        if (track) {
          out.push({ id, listIndex: i, track });
        }
      }
      return out;
    },
    hasMore() {
      return (this.player.list?.length || 0) > this.visibleEnd;
    },
  },
  watch: {
    showQueueDrawer(open) {
      if (open) {
        const cur = this.player.current || 0;
        this.visibleEnd = Math.max(PAGE_SIZE, cur + 40);
        this.fetchMissingTracks().then(() => {
          this.$nextTick(() => this.scrollToCurrent());
        });
      } else {
        this.cleanupPointerDrag();
        // 关闭抽屉时裁剪大队列缓存，避免数百首歌曲元数据持续常驻 Vue 响应式代理
        if (Object.keys(this.trackCache).length > 120) {
          this.trackCache = {};
          this.visibleEnd = PAGE_SIZE;
        }
      }
    },
    'player.list'() {
      if (this.showQueueDrawer) this.fetchMissingTracks();
    },
    'player.playNextList'() {
      if (this.showQueueDrawer) this.fetchMissingTracks();
    },
  },
  mounted() {
    window.addEventListener('keydown', this.onKeydown);
  },
  beforeUnmount() {
    window.removeEventListener('keydown', this.onKeydown);
    this.cleanupPointerDrag();
    this.stopMaskTracking();
    unobserveBackdropCutout('play-queue-drawer');
  },
  methods: {
    startMaskTracking(durationMs = 280) {
      this.stopMaskTracking();
      const endAt = performance.now() + durationMs;
      const tick = now => {
        refreshBackdropMask(true);
        if (now < endAt) {
          this.maskTrackRaf = requestAnimationFrame(tick);
        } else {
          this.maskTrackRaf = 0;
        }
      };
      this.maskTrackRaf = requestAnimationFrame(tick);
    },
    stopMaskTracking() {
      if (this.maskTrackRaf) {
        cancelAnimationFrame(this.maskTrackRaf);
        this.maskTrackRaf = 0;
      }
    },
    onDrawerEnter() {
      if (this.$refs.drawer) {
        observeBackdropCutout('play-queue-drawer', this.$refs.drawer, 0);
        this.startMaskTracking(280);
      }
    },
    onDrawerAfterEnter() {
      this.stopMaskTracking();
      refreshBackdropMask(true);
    },
    onDrawerLeave() {
      this.startMaskTracking(280);
    },
    onDrawerAfterLeave() {
      this.stopMaskTracking();
      unobserveBackdropCutout('play-queue-drawer');
    },
    close() {
      this.$store.commit('setShowQueueDrawer', false);
    },
    onKeydown(e) {
      if (e.key === 'Escape' && this.showQueueDrawer) {
        this.close();
      }
    },
    resolveTrack(id) {
      if (id == null) return null;
      if (
        this.player.currentTrack?.id === id &&
        this.player.currentTrack?.name
      ) {
        return this.player.currentTrack;
      }
      if (isLocalTrackId(id)) {
        return (
          (this.localMusic?.tracks || []).find(t => t.id === id) || {
            id,
            name: id,
            ar: [{ name: '本地音乐' }],
            al: { picUrl: '' },
            dt: 0,
          }
        );
      }
      return this.trackCache[id] || null;
    },
    async fetchMissingTracks() {
      const ids = new Set();
      (this.player.playNextList || []).forEach(id => ids.add(id));
      (this.player.list || [])
        .slice(0, this.visibleEnd)
        .forEach(id => ids.add(id));

      const missing = Array.from(ids).filter(
        id => id != null && !isLocalTrackId(id) && !this.trackCache[id]
      );
      if (!missing.length) return;
      this.loading = true;
      try {
        // 分批 100 首查询，避免 URL 过长
        for (let i = 0; i < missing.length; i += 100) {
          const chunk = missing.slice(i, i + 100);
          const res = await getTrackDetail(chunk.join(',')).catch(() => null);
          const songs = res?.songs || [];
          songs.forEach(song => {
            if (song && song.id != null) {
              this.trackCache[song.id] = song;
            }
          });
        }
      } finally {
        this.loading = false;
      }
    },
    loadMore() {
      this.visibleEnd += PAGE_SIZE;
      this.fetchMissingTracks();
    },
    scrollToCurrent() {
      const cur = this.player.current || 0;
      if (cur >= this.visibleEnd) {
        this.visibleEnd = cur + 40;
        this.fetchMissingTracks().then(() => {
          this.$nextTick(() => this._doScrollCurrent());
        });
      } else {
        this._doScrollCurrent();
      }
    },
    _doScrollCurrent() {
      const ref = this.$refs.currentItem;
      const el = Array.isArray(ref) ? ref[0] : ref;
      if (el && el.scrollIntoView) {
        el.scrollIntoView({ behavior: 'smooth', block: 'center' });
      }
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
    playListTrack(id) {
      this.player.playTrackOnListByID(id);
    },
    playNextItem(id) {
      this.player.addTrackToPlayNext(id, true);
    },
    removePlayNext(idx) {
      this.player.removeTrackFromQueue(idx);
    },
    removeListItem(listIndex) {
      this.player.removeTrackFromList(listIndex);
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
      this.dragPending = {
        type,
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
        this.startAutoScroll();
      }
      e.preventDefault();
      if (this.dragGhost) {
        this.dragGhost.top = e.clientY - pending.offsetY;
      }
      this.updateDropTarget(e.clientY);
    },
    updateDropTarget(clientY) {
      const container = this.$refs.scrollArea;
      if (!container || !this.dragType) return;
      const rows = Array.from(
        container.querySelectorAll(
          `.queue-item[data-drag-type="${this.dragType}"]`
        )
      );
      if (!rows.length) return;

      let chosenRow = rows[rows.length - 1];
      let pos = 'after';
      for (let i = 0; i < rows.length; i++) {
        const r = rows[i].getBoundingClientRect();
        if (clientY < r.top + r.height / 2) {
          chosenRow = rows[i];
          pos = 'before';
          break;
        }
        if (clientY <= r.bottom) {
          chosenRow = rows[i];
          pos = 'after';
          break;
        }
      }

      const hoveredIdx = Number(chosenRow.dataset.dragIndex);
      if (!Number.isFinite(hoveredIdx)) return;

      const slot = pos === 'before' ? hoveredIdx : hoveredIdx + 1;
      const rawTarget = this.dragFrom < slot ? slot - 1 : slot;
      const arrLen =
        this.dragType === 'playNext'
          ? this.player.playNextList?.length || 0
          : this.player.list?.length || 0;
      const clampedTarget = Math.max(
        0,
        Math.min(Math.max(0, arrLen - 1), rawTarget)
      );

      this.dragHoverKey = `${this.dragType}-${hoveredIdx}`;
      this.dragHoverPos = pos;
      this.dragToIndex = clampedTarget;
    },
    startAutoScroll() {
      if (this.autoScrollRaf) return;
      const step = () => {
        if (!this.dragging) {
          this.autoScrollRaf = 0;
          return;
        }
        const container = this.$refs.scrollArea;
        if (container) {
          const rect = container.getBoundingClientRect();
          const edge = 48;
          let delta = 0;
          if (this.lastPointerY < rect.top + edge) {
            delta = -Math.ceil(
              ((rect.top + edge - this.lastPointerY) / edge) * 14
            );
          } else if (this.lastPointerY > rect.bottom - edge) {
            delta = Math.ceil(
              ((this.lastPointerY - (rect.bottom - edge)) / edge) * 14
            );
          }
          if (delta !== 0) {
            container.scrollTop += delta;
            this.updateDropTarget(this.lastPointerY);
          }
        }
        this.autoScrollRaf = requestAnimationFrame(step);
      };
      this.autoScrollRaf = requestAnimationFrame(step);
    },
    onPointerUp() {
      const wasDragging = this.dragging;
      const type = this.dragType;
      const from = this.dragFrom;
      const to = this.dragToIndex;
      this.cleanupPointerDrag();
      if (wasDragging) {
        this.suppressClickUntil = Date.now() + 260;
        if (from >= 0 && to >= 0 && from !== to) {
          if (type === 'playNext') {
            this.player.movePlayNextTrack(from, to);
          } else if (type === 'list') {
            this.player.moveTrackInList(from, to);
          }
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
      window.removeEventListener('pointermove', this.onPointerMove);
      window.removeEventListener('pointerup', this.onPointerUp);
      window.removeEventListener('pointercancel', this.onPointerCancel);
      if (this.autoScrollRaf) {
        cancelAnimationFrame(this.autoScrollRaf);
        this.autoScrollRaf = 0;
      }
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
