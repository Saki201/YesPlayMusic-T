<template>
  <transition
    name="bdl-fade"
    @enter="onModalEnter"
    @after-enter="onModalAfterEnter"
    @after-leave="onModalAfterLeave"
  >
    <div v-if="modal.show" class="bdl-mask" @click.self="close">
      <div ref="card" class="bdl-card">
        <header class="bdl-head">
          <div>
            <h3>下载到队列</h3>
            <p class="bdl-sub">
              已选 {{ selectedTracks.length }} / {{ allTracks.length }}
              首在线曲目 · 支持多线程并发与自动写标签
            </p>
          </div>
          <button class="bdl-close" aria-label="关闭" @click="close">✕</button>
        </header>

        <div class="bdl-body">
          <!-- 曲目精细多选区 -->
          <div v-if="allTracks.length > 0" class="bdl-picker">
            <div class="bdl-picker-head">
              <span class="picker-title">
                下载曲目清单
                <span class="picker-badge"
                  >{{ selectedTracks.length }}/{{ allTracks.length }}</span
                >
              </span>
              <div class="picker-actions">
                <button
                  type="button"
                  class="picker-act-btn"
                  @click="selectFiltered"
                >
                  {{ filterQuery ? '全选命中' : '全选' }}
                </button>
                <button
                  type="button"
                  class="picker-act-btn"
                  @click="invertFiltered"
                >
                  反选
                </button>
                <button
                  type="button"
                  class="picker-act-btn"
                  @click="clearFiltered"
                >
                  清空
                </button>
              </div>
            </div>

            <div v-if="allTracks.length >= 4" class="bdl-picker-search">
              <input
                v-model.trim="filterQuery"
                type="text"
                class="bdl-search-input"
                placeholder="筛选曲目名、歌手或专辑…"
              />
              <button
                v-if="filterQuery"
                type="button"
                class="bdl-search-clear"
                aria-label="清除筛选"
                @click="filterQuery = ''"
              >
                ✕
              </button>
            </div>

            <div class="bdl-track-list">
              <div
                v-for="(item, idx) in filteredTrackItems"
                :key="item.key"
                class="bdl-track-row"
                :class="{ checked: isTrackSelected(item.key) }"
                role="checkbox"
                :aria-checked="isTrackSelected(item.key)"
                tabindex="0"
                @click="toggleTrack(item.key, idx, $event)"
                @keydown.space.prevent="toggleTrack(item.key, idx, $event)"
              >
                <span
                  class="bdl-check"
                  :class="{ checked: isTrackSelected(item.key) }"
                >
                  <svg
                    v-if="isTrackSelected(item.key)"
                    viewBox="0 0 16 16"
                    fill="none"
                    stroke="currentColor"
                    stroke-width="2.2"
                    stroke-linecap="round"
                    stroke-linejoin="round"
                  >
                    <path d="M3.5 8.2 6.6 11.3 12.5 5" />
                  </svg>
                </span>
                <span class="bdl-track-idx">{{ item.order }}</span>
                <div class="bdl-track-meta">
                  <span class="bdl-track-name">{{ item.name }}</span>
                  <span class="bdl-track-artist">{{ item.artist }}</span>
                </div>
              </div>
              <div v-if="filteredTrackItems.length === 0" class="bdl-empty">
                没有匹配“{{ filterQuery }}”的曲目
              </div>
            </div>
          </div>

          <div class="bdl-field">
            <label>目标子目录（按列表分目录）</label>
            <input
              v-model.trim="listNameInput"
              type="text"
              class="bdl-input"
              placeholder="例如：我喜欢的音乐"
            />
          </div>

          <div class="bdl-row">
            <div class="bdl-field">
              <label>下载音质档位</label>
              <select v-model="selectedQuality" class="bdl-select">
                <option value="auto">最高可用（自动降级）</option>
                <option value="hires">Hi-Res 超清无损</option>
                <option value="lossless">无损 FLAC</option>
                <option value="exhigh">极高 320K</option>
                <option value="higher">较高 192K</option>
                <option value="standard">标准 128K</option>
              </select>
            </div>

            <div class="bdl-field">
              <label>目录组织规则</label>
              <select v-model="selectedFolderMode" class="bdl-select">
                <option value="list">按列表名分目录</option>
                <option value="artist_album">按歌手 / 专辑分目录</option>
                <option value="flat">直接放下载根目录</option>
              </select>
            </div>
          </div>

          <div class="bdl-summary-box">
            <div class="summary-line">
              <span class="k">并发调度</span>
              <span class="v"
                >{{ cfg.concurrency || 3 }} 线程并发 · 官方 → LX 自定义源 → UNM
                兜底</span
              >
            </div>
            <div class="summary-line">
              <span class="k">标签与资源</span>
              <span class="v">
                自动写 ID3/FLAC 标签
                <template v-if="cfg.embedCover"> · 内嵌封面</template>
                <template v-if="cfg.embedLyric"> · 内嵌歌词</template>
                <template v-if="cfg.saveLrcFile"> · 同步保存 .lrc</template>
              </span>
            </div>
            <div class="summary-line">
              <span class="k">落盘位置</span>
              <span class="v mono">{{ previewPath }}</span>
            </div>
          </div>
        </div>

        <footer class="bdl-foot">
          <button class="btn-ghost" @click="close">取消</button>
          <button
            class="btn-primary"
            :disabled="submitting || selectedTracks.length === 0"
            @click="confirm"
          >
            {{
              submitting
                ? '正在加入队列…'
                : `加入下载队列（${selectedTracks.length} 首）`
            }}
          </button>
        </footer>
      </div>
    </div>
  </transition>
</template>

<script>
import { mapState } from 'vuex';
import {
  observeBackdropCutout,
  refreshBackdropMask,
  unobserveBackdropCutout,
} from '@/utils/backdropMask';
import {
  clearBatchDownloadCallback,
  enqueueDownloadBatch,
  isDownloadableTrack,
  notifyBatchDownloadSubmitted,
} from '@/utils/downloadClient';

export default {
  name: 'ModalBatchDownload',
  data() {
    return {
      listNameInput: '',
      selectedQuality: 'lossless',
      selectedFolderMode: 'list',
      selectedKeyMap: {},
      filterQuery: '',
      lastClickedIdx: -1,
      submitting: false,
    };
  },
  computed: {
    ...mapState(['batchDownloadModal', 'downloadState']),
    modal() {
      return (
        this.batchDownloadModal || { show: false, listName: '', tracks: [] }
      );
    },
    cfg() {
      return this.downloadState?.config || {};
    },
    allTracks() {
      const seen = new Set();
      const out = [];
      for (const t of this.modal.tracks || []) {
        if (!isDownloadableTrack(t)) continue;
        const key = String(t.id);
        if (seen.has(key)) continue;
        seen.add(key);
        out.push(t);
      }
      return out;
    },
    trackItems() {
      return this.allTracks.map((track, idx) => {
        const artists = track.ar || track.artists || [];
        const artist =
          artists
            .map(a => a?.name)
            .filter(Boolean)
            .join(' / ') || '未知歌手';
        const album = track.al?.name || track.album?.name || '';
        return {
          key: String(track.id),
          order: String(idx + 1).padStart(2, '0'),
          name: String(track.name || '未知歌曲'),
          artist,
          album,
          track,
        };
      });
    },
    filteredTrackItems() {
      const q = this.filterQuery.trim().toLowerCase();
      if (!q) return this.trackItems;
      return this.trackItems.filter(
        item =>
          item.name.toLowerCase().includes(q) ||
          item.artist.toLowerCase().includes(q) ||
          item.album.toLowerCase().includes(q)
      );
    },
    selectedTracks() {
      return this.allTracks.filter(t =>
        Boolean(this.selectedKeyMap[String(t.id)])
      );
    },
    previewPath() {
      const root = this.downloadState?.effectiveDir || '音乐/YesPlayMusic-T';
      if (this.selectedFolderMode === 'flat') return root;
      if (this.selectedFolderMode === 'artist_album') {
        return `${root}/<歌手>/<专辑>/`;
      }
      const sub = this.listNameInput || '单曲下载';
      return `${root}/${sub}/`;
    },
  },
  watch: {
    'batchDownloadModal.show'(open) {
      if (open) {
        this.listNameInput = this.modal.listName || '';
        this.selectedQuality = this.cfg.quality || 'lossless';
        this.selectedFolderMode = this.cfg.folderMode || 'list';
        this.filterQuery = '';
        this.lastClickedIdx = -1;
        this.initAllSelected();
      }
    },
    'batchDownloadModal.tracks'() {
      if (this.modal.show) {
        this.filterQuery = '';
        this.lastClickedIdx = -1;
        this.initAllSelected();
      }
    },
  },
  mounted() {
    window.addEventListener('keydown', this.onKeydown);
  },
  beforeUnmount() {
    window.removeEventListener('keydown', this.onKeydown);
    unobserveBackdropCutout('batch-download-modal');
  },
  methods: {
    onModalEnter() {
      this.$nextTick(() => {
        if (this.modal.show && this.$refs.card) {
          observeBackdropCutout('batch-download-modal', this.$refs.card, 16);
        }
      });
    },
    onModalAfterEnter() {
      refreshBackdropMask(true);
    },
    onModalAfterLeave() {
      unobserveBackdropCutout('batch-download-modal');
    },
    initAllSelected() {
      const next = {};
      for (const t of this.allTracks) {
        next[String(t.id)] = true;
      }
      this.selectedKeyMap = next;
    },
    isTrackSelected(key) {
      return Boolean(this.selectedKeyMap[key]);
    },
    toggleTrack(key, filteredIdx, event) {
      const next = { ...this.selectedKeyMap };
      if (event?.shiftKey && this.lastClickedIdx >= 0) {
        const start = Math.min(this.lastClickedIdx, filteredIdx);
        const end = Math.max(this.lastClickedIdx, filteredIdx);
        const targetState = !this.isTrackSelected(key);
        for (let i = start; i <= end; i++) {
          const item = this.filteredTrackItems[i];
          if (item) {
            if (targetState) next[item.key] = true;
            else delete next[item.key];
          }
        }
      } else if (next[key]) {
        delete next[key];
      } else {
        next[key] = true;
      }
      this.selectedKeyMap = next;
      this.lastClickedIdx = filteredIdx;
    },
    selectFiltered() {
      const next = { ...this.selectedKeyMap };
      for (const item of this.filteredTrackItems) {
        next[item.key] = true;
      }
      this.selectedKeyMap = next;
    },
    invertFiltered() {
      const next = { ...this.selectedKeyMap };
      for (const item of this.filteredTrackItems) {
        if (next[item.key]) delete next[item.key];
        else next[item.key] = true;
      }
      this.selectedKeyMap = next;
    },
    clearFiltered() {
      const next = { ...this.selectedKeyMap };
      for (const item of this.filteredTrackItems) {
        delete next[item.key];
      }
      this.selectedKeyMap = next;
    },
    onKeydown(e) {
      if (e.key === 'Escape' && this.modal.show) {
        this.close();
      }
    },
    close() {
      clearBatchDownloadCallback();
      this.$store.commit('closeBatchDownloadModal');
    },
    async confirm() {
      if (this.submitting || this.selectedTracks.length === 0) return;
      this.submitting = true;
      try {
        const res = await enqueueDownloadBatch({
          tracks: this.selectedTracks,
          listName: this.listNameInput,
          quality: this.selectedQuality,
          folderMode: this.selectedFolderMode,
        });
        notifyBatchDownloadSubmitted();
        this.$store.commit('closeBatchDownloadModal');
        if (res) {
          const tip =
            res.skipped > 0
              ? `已加入 ${res.added} 首到下载队列（跳过 ${res.skipped} 首重复/本地曲目）`
              : `已加入 ${res.added} 首到下载队列`;
          this.$store.dispatch('showToast', tip);
          this.$store.commit('setShowDownloadDrawer', true);
        }
      } catch (err) {
        this.$store.dispatch('showToast', `加入队列失败：${err}`);
      } finally {
        this.submitting = false;
      }
    },
  },
};
</script>

<style lang="scss" scoped>
.bdl-mask {
  position: fixed;
  inset: 0;
  z-index: 1250;
  background: rgba(0, 0, 0, 0.28);
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 16px;
}

.bdl-card {
  width: 520px;
  max-width: 100%;
  max-height: 86vh;
  display: flex;
  flex-direction: column;
  border-radius: 16px;
  background: var(--color-popup-bg, var(--color-solid-bg, #ffffff));
  backdrop-filter: var(--popup-backdrop-filter, blur(20px) saturate(165%));
  color: var(--color-text);
  box-shadow:
    inset 0 1px 0 var(--color-popup-highlight, rgba(255, 255, 255, 0.55)),
    var(--color-popup-shadow, 0 24px 60px rgba(0, 0, 0, 0.28));
  border: 1px solid var(--color-popup-border, rgba(128, 128, 128, 0.16));
  overflow: hidden;
}

.bdl-head {
  flex-shrink: 0;
  padding: 16px 20px 13px;
  display: flex;
  align-items: flex-start;
  justify-content: space-between;
  border-bottom: 1px solid rgba(128, 128, 128, 0.12);
  h3 {
    margin: 0 0 3px;
    font-size: 17px;
    font-weight: 700;
  }
  .bdl-sub {
    margin: 0;
    font-size: 12px;
    opacity: 0.65;
  }
  .bdl-close {
    width: 28px;
    height: 28px;
    border-radius: 8px;
    background: transparent;
    color: var(--color-text);
    opacity: 0.6;
    cursor: pointer;
    &:hover {
      opacity: 1;
      background: var(--color-secondary-bg);
    }
  }
}

.bdl-body {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  padding: 14px 20px;
  display: flex;
  flex-direction: column;
  gap: 12px;
}

.bdl-picker {
  border-radius: 12px;
  border: 1px solid rgba(128, 128, 128, 0.16);
  background: var(--color-secondary-bg);
  padding: 10px 11px;
  display: flex;
  flex-direction: column;
  gap: 8px;
}

.bdl-picker-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  flex-wrap: wrap;
}

.picker-title {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 12px;
  font-weight: 700;
  color: var(--color-text);
}

.picker-badge {
  font-size: 11px;
  font-weight: 700;
  padding: 1px 7px;
  border-radius: 999px;
  background: rgba(51, 94, 234, 0.14);
  color: var(--color-primary);
  font-variant-numeric: tabular-nums;
}

.picker-actions {
  display: inline-flex;
  align-items: center;
  gap: 5px;
}

.picker-act-btn {
  padding: 3px 8px;
  border-radius: 6px;
  border: 1px solid rgba(128, 128, 128, 0.2);
  background: var(--color-solid-bg, #ffffff);
  color: var(--color-text);
  font-size: 11px;
  font-weight: 600;
  cursor: pointer;
  white-space: nowrap;
  &:hover {
    border-color: var(--color-primary);
    color: var(--color-primary);
  }
}

.bdl-picker-search {
  position: relative;
  display: flex;
  align-items: center;
}

.bdl-search-input {
  width: 100%;
  height: 31px;
  border-radius: 8px;
  border: 1px solid rgba(128, 128, 128, 0.18);
  background: var(--color-solid-bg, #ffffff);
  color: var(--color-text);
  padding: 0 28px 0 10px;
  font-size: 12px;
  outline: none;
  &:focus {
    border-color: var(--color-primary);
  }
}

.bdl-search-clear {
  position: absolute;
  right: 6px;
  width: 20px;
  height: 20px;
  border-radius: 50%;
  background: transparent;
  color: var(--color-text);
  opacity: 0.55;
  font-size: 11px;
  cursor: pointer;
  &:hover {
    opacity: 1;
  }
}

.bdl-track-list {
  max-height: 176px;
  overflow-y: auto;
  display: flex;
  flex-direction: column;
  gap: 3px;
  padding-right: 2px;
}

.bdl-track-row {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 6px 8px;
  border-radius: 8px;
  cursor: pointer;
  user-select: none;
  transition: background 0.12s ease;
  &:hover {
    background: rgba(128, 128, 128, 0.1);
  }
  &.checked {
    background: rgba(51, 94, 234, 0.1);
  }
}

.bdl-check {
  width: 16px;
  height: 16px;
  border-radius: 5px;
  border: 1.5px solid rgba(128, 128, 128, 0.45);
  background: var(--color-solid-bg, #ffffff);
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
  color: #fff;
  transition:
    background 0.12s ease,
    border-color 0.12s ease;
  svg {
    width: 11px;
    height: 11px;
  }
  &.checked {
    border-color: var(--color-primary);
    background: var(--color-primary);
  }
}

.bdl-track-idx {
  font-size: 11px;
  font-weight: 600;
  opacity: 0.48;
  width: 20px;
  text-align: right;
  font-variant-numeric: tabular-nums;
  flex-shrink: 0;
}

.bdl-track-meta {
  flex: 1;
  min-width: 0;
  display: flex;
  align-items: baseline;
  gap: 6px;
}

.bdl-track-name {
  font-size: 12.5px;
  font-weight: 600;
  color: var(--color-text);
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.bdl-track-artist {
  font-size: 11.5px;
  opacity: 0.62;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
  flex-shrink: 1;
}

.bdl-empty {
  padding: 18px 8px;
  text-align: center;
  font-size: 12px;
  opacity: 0.58;
}

.bdl-row {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 12px;
}

.bdl-field {
  display: flex;
  flex-direction: column;
  gap: 5px;
  label {
    font-size: 12px;
    font-weight: 600;
    opacity: 0.78;
  }
}

.bdl-input,
.bdl-select {
  height: 35px;
  border-radius: 9px;
  border: 1px solid rgba(128, 128, 128, 0.2);
  background: var(--color-secondary-bg);
  color: var(--color-text);
  padding: 0 11px;
  font-size: 13px;
  font-weight: 600;
  outline: none;
  &:focus {
    border-color: var(--color-primary);
  }
}

.bdl-summary-box {
  border-radius: 11px;
  padding: 10px 12px;
  background: var(--color-secondary-bg);
  display: flex;
  flex-direction: column;
  gap: 6px;
  font-size: 12px;

  .summary-line {
    display: flex;
    gap: 10px;
    align-items: baseline;
    .k {
      flex-shrink: 0;
      width: 66px;
      font-weight: 600;
      opacity: 0.62;
    }
    .v {
      flex: 1;
      min-width: 0;
      word-break: break-all;
      &.mono {
        font-family: Consolas, monospace;
        font-size: 11px;
        opacity: 0.85;
      }
    }
  }
}

.bdl-foot {
  flex-shrink: 0;
  padding: 12px 20px 16px;
  display: flex;
  justify-content: flex-end;
  gap: 10px;
  border-top: 1px solid rgba(128, 128, 128, 0.12);

  .btn-ghost {
    padding: 8px 16px;
    border-radius: 9px;
    background: var(--color-secondary-bg);
    color: var(--color-text);
    font-size: 13px;
    font-weight: 600;
    cursor: pointer;
  }
  .btn-primary {
    padding: 8px 18px;
    border-radius: 9px;
    background: var(--color-primary);
    color: #fff;
    font-size: 13px;
    font-weight: 700;
    cursor: pointer;
    &:disabled {
      opacity: 0.5;
      cursor: default;
    }
  }
}

.bdl-fade-enter-active,
.bdl-fade-leave-active {
  transition: opacity 0.18s ease;
}
.bdl-fade-enter-from,
.bdl-fade-leave-to {
  opacity: 0;
}
</style>

<style lang="scss">
body[data-theme='dark'] .bdl-card .picker-badge {
  background: rgba(122, 162, 247, 0.18);
  color: #8fb0ff;
}
body[data-theme='dark'] .bdl-card .bdl-track-row.checked {
  background: rgba(122, 162, 247, 0.14);
}
body[data-theme='dark'] .bdl-card .picker-act-btn {
  background: rgba(255, 255, 255, 0.06);
  border-color: rgba(255, 255, 255, 0.14);
}
html[data-backdrop='mica'] .bdl-card,
html[data-backdrop='acrylic'] .bdl-card,
html[data-backdrop='tabbed'] .bdl-card,
html[data-custom-bg='true'] .bdl-card {
  background: rgba(252, 252, 254, 0.94);
}
html[data-backdrop='mica'] body[data-theme='dark'] .bdl-card,
html[data-backdrop='acrylic'] body[data-theme='dark'] .bdl-card,
html[data-backdrop='tabbed'] body[data-theme='dark'] .bdl-card,
html[data-custom-bg='true'] body[data-theme='dark'] .bdl-card {
  background: rgba(28, 30, 36, 0.94);
}

html[data-mobile='true'] .bdl-mask {
  align-items: flex-end;
  padding: 0;
}
html[data-mobile='true'] .bdl-mask .bdl-card {
  width: 100%;
  max-height: 86vh;
  border-radius: 22px 22px 0 0;
  padding-bottom: calc(var(--safe-bottom, 0px) + 6px);
}
html[data-mobile='true'] .bdl-mask .bdl-row {
  grid-template-columns: 1fr;
}
html[data-mobile='true'] .bdl-mask .bdl-track-list {
  max-height: 24vh;
}
</style>
