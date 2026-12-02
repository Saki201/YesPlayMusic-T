<template>
  <transition name="queue-fade">
    <div v-if="showQueueDrawer" class="queue-overlay" @click.self="close">
      <aside class="queue-drawer" @click.stop>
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
              :class="{ 'drag-over': dragTarget === `pn-${idx}` }"
              draggable="true"
              @dragstart="onDragStart('playNext', idx, $event)"
              @dragover.prevent="dragTarget = `pn-${idx}`"
              @dragleave="dragTarget = ''"
              @drop.prevent="onDrop('playNext', idx)"
              @dragend="resetDrag"
              @dblclick="playNextItem(track.id)"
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
              <span class="hint">拖动调整顺序 · 双击播放</span>
            </div>

            <div v-if="!listTracks.length && !loading" class="empty-tip">
              队列为空
            </div>
            <div v-if="loading && !listTracks.length" class="empty-tip">
              加载队列中...
            </div>

            <div
              v-for="(item, idx) in listTracks"
              :key="`list-${item.id}-${item.listIndex}`"
              :ref="item.listIndex === player.current ? 'currentItem' : null"
              class="queue-item"
              :class="{
                playing: item.listIndex === player.current,
                'drag-over': dragTarget === `list-${idx}`,
              }"
              draggable="true"
              @dragstart="onDragStart('list', item.listIndex, $event)"
              @dragover.prevent="dragTarget = `list-${idx}`"
              @dragleave="dragTarget = ''"
              @drop.prevent="onDrop('list', item.listIndex)"
              @dragend="resetDrag"
              @dblclick="playListTrack(item.id)"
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
      </aside>
    </div>
  </transition>
</template>

<script>
import { mapState } from 'vuex';
import { getTrackDetail } from '@/api/track';
import { isLocalTrackId } from '@/utils/Player';
import { formatTrackTime } from '@/utils/common';

const PAGE_SIZE = 100;

export default {
  name: 'PlayQueueDrawer',
  data() {
    return {
      trackCache: {},
      visibleEnd: PAGE_SIZE,
      loading: false,
      dragType: '',
      dragFrom: -1,
      dragTarget: '',
    };
  },
  computed: {
    ...mapState(['showQueueDrawer', 'player', 'localMusic']),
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
  },
  methods: {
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
    onDragStart(type, index, e) {
      this.dragType = type;
      this.dragFrom = index;
      if (e.dataTransfer) {
        e.dataTransfer.effectAllowed = 'move';
        e.dataTransfer.setData('text/plain', String(index));
      }
    },
    onDrop(type, toIndex) {
      if (this.dragType === type && this.dragFrom >= 0) {
        if (type === 'playNext') {
          this.player.movePlayNextTrack(this.dragFrom, toIndex);
        } else {
          this.player.moveTrackInList(this.dragFrom, toIndex);
        }
      }
      this.resetDrag();
    },
    resetDrag() {
      this.dragType = '';
      this.dragFrom = -1;
      this.dragTarget = '';
    },
  },
};
</script>

<style lang="scss" scoped>
.queue-overlay {
  position: fixed;
  inset: 0 0 56px 0;
  z-index: 180;
  background: rgba(0, 0, 0, 0.2);
  display: flex;
  justify-content: flex-end;
}

.queue-drawer {
  width: 420px;
  max-width: 92vw;
  height: 100%;
  display: flex;
  flex-direction: column;
  background: var(--color-navbar-bg);
  backdrop-filter: saturate(180%) blur(28px);
  border-left: 1px solid rgba(128, 128, 128, 0.16);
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

.queue-item {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 8px;
  border-radius: 8px;
  cursor: pointer;
  user-select: none;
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

  &.drag-over {
    border-top: 2px solid var(--color-primary);
  }

  .drag-grip {
    font-size: 12px;
    opacity: 0.25;
    cursor: grab;
    width: 14px;
    text-align: center;
    flex-shrink: 0;
  }

  .cover {
    width: 38px;
    height: 38px;
    border-radius: 6px;
    object-fit: cover;
    flex-shrink: 0;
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
</style>
