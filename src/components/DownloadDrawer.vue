<template>
  <transition
    appear
    name="dl-drawer-fade"
    @enter="onDrawerEnter"
    @after-enter="onDrawerAfterEnter"
    @leave="onDrawerLeave"
    @after-leave="onDrawerAfterLeave"
  >
    <div v-if="showDownloadDrawer" class="dl-overlay" @click="close">
      <aside ref="drawer" class="dl-drawer" @click.stop>
        <InterfaceLayout
          name="download.panel"
          :values="{
            activeTab,
            total: summary.total,
            active: summary.active,
            completed: summary.completed,
            failed: summary.failed,
            speed: totalSpeedText,
          }"
          :actions="{ close }"
        >
          <template #header>
            <header class="dl-header">
              <InterfaceLayout
                name="download.header"
                :values="{
                  activeTab,
                  active: summary.active,
                  speed: totalSpeedText,
                }"
              >
                <template #title>
                  <div class="dl-title-row">
                    <InterfaceLayout
                      name="download.title"
                      :values="{
                        total: summary.total,
                        active: summary.active,
                        speed: totalSpeedText,
                      }"
                      :actions="{ close }"
                    >
                      <template #summary>
                        <div class="dl-title-wrap">
                          <h3>下载管理</h3>
                          <span v-if="summary.active > 0" class="dl-live-pill">
                            {{ summary.active }} 进行中
                            <template v-if="totalSpeedText"
                              >· {{ totalSpeedText }}</template
                            >
                          </span>
                          <span v-else class="dl-count-pill">
                            共 {{ summary.total }} 项
                          </span>
                        </div>
                      </template>
                      <template #close>
                        <button
                          class="dl-close"
                          title="关闭"
                          aria-label="关闭"
                          @click="close"
                        >
                          ✕
                        </button>
                      </template>
                    </InterfaceLayout>
                  </div>
                </template>

                <template #directory>
                  <div class="dl-dir-strip">
                    <InterfaceLayout
                      name="download.directory"
                      :values="{ mode: folderModeLabel }"
                    >
                      <template #mode>
                        <span class="dir-tag">{{ folderModeLabel }}</span>
                      </template>
                      <template #path>
                        <span
                          class="dir-path"
                          :title="downloadState.effectiveDir"
                        >
                          {{ downloadState.effectiveDir || '默认音乐目录' }}
                        </span>
                      </template>
                      <template #open>
                        <button
                          v-if="!isAndroid"
                          class="dir-open-btn"
                          title="打开下载根目录"
                          @click="openFolder(null)"
                        >
                          打开目录
                        </button>
                      </template>
                    </InterfaceLayout>
                  </div>
                </template>

                <template #toolbar>
                  <div class="dl-toolbar">
                    <InterfaceLayout
                      name="download.toolbar"
                      :values="{ activeTab, hasPaused, hasRunningOrQueued }"
                    >
                      <template #tabs>
                        <div class="dl-tabs">
                          <InterfaceLayout
                            name="download.filters"
                            :values="{
                              activeTab,
                              active: activeTabCount,
                              completed: summary.completed,
                              total: summary.total,
                            }"
                            :actions="{
                              active: () => (activeTab = 'active'),
                              completed: () => (activeTab = 'completed'),
                              all: () => (activeTab = 'all'),
                            }"
                          >
                            <template #active>
                              <button
                                :class="{ active: activeTab === 'active' }"
                                @click="activeTab = 'active'"
                              >
                                进行中
                                <span v-if="activeTabCount" class="tab-badge">{{
                                  activeTabCount
                                }}</span>
                              </button>
                            </template>
                            <template #completed>
                              <button
                                :class="{ active: activeTab === 'completed' }"
                                @click="activeTab = 'completed'"
                              >
                                已完成
                                <span
                                  v-if="summary.completed"
                                  class="tab-badge"
                                  >{{ summary.completed }}</span
                                >
                              </button>
                            </template>
                            <template #all>
                              <button
                                :class="{ active: activeTab === 'all' }"
                                @click="activeTab = 'all'"
                              >
                                全部
                              </button>
                            </template>
                          </InterfaceLayout>
                        </div>
                      </template>
                      <template #bulk>
                        <div class="dl-global-actions">
                          <InterfaceLayout
                            name="download.bulk"
                            :values="{
                              hasRunningOrQueued,
                              hasPaused,
                              failed: summary.failed,
                              completed: summary.completed,
                            }"
                          >
                            <template #pause>
                              <button
                                v-if="hasRunningOrQueued"
                                class="tool-btn"
                                @click="pauseAll"
                              >
                                全部暂停
                              </button>
                            </template>
                            <template #resume>
                              <button
                                v-if="hasPaused"
                                class="tool-btn primary"
                                @click="resumeAll"
                              >
                                全部继续
                              </button>
                            </template>
                            <template #retry>
                              <button
                                v-if="summary.failed > 0"
                                class="tool-btn"
                                @click="retryFailed"
                              >
                                重试失败
                              </button>
                            </template>
                            <template #clear>
                              <button
                                v-if="summary.completed > 0"
                                class="tool-btn danger"
                                @click="clearCompleted"
                              >
                                清空已完成
                              </button>
                            </template>
                          </InterfaceLayout>
                        </div>
                      </template>
                    </InterfaceLayout>
                  </div>
                </template>
              </InterfaceLayout>
            </header>
          </template>

          <template #body>
            <div class="dl-body">
              <div v-if="!filteredTasks.length" class="dl-empty">
                <InterfaceLayout
                  name="download.empty"
                  :values="{ activeTab, title: emptyHintTitle }"
                >
                  <template #icon>
                    <div class="empty-icon">↓</div>
                  </template>
                  <template #title>
                    <div class="empty-title">{{ emptyHintTitle }}</div>
                  </template>
                  <template #description>
                    <div class="empty-desc">
                      在歌单、专辑或每日推荐页点击「多选」勾选歌曲，或右键单曲加入多线程队列（支持按音质下载、自动写标签并内嵌封面歌词、按列表分目录）
                    </div>
                  </template>
                </InterfaceLayout>
              </div>

              <div
                v-for="task in filteredTasks"
                :key="task.id"
                class="dl-item"
                :class="`status-${task.status}`"
              >
                <div class="item-main">
                  <InterfaceLayout
                    name="download.row"
                    :values="{
                      title: task.title,
                      artist: task.artist,
                      status: task.status,
                      percent: task.percent,
                      quality: qualityDisplay(task),
                    }"
                  >
                    <template #cover>
                      <img
                        v-if="coverOf(task)"
                        decoding="async"
                        class="item-cover"
                        :src="coverOf(task)"
                        loading="lazy"
                        alt=""
                      />
                      <div v-else class="item-cover placeholder">♪</div>
                    </template>

                    <template #info>
                      <div class="item-info">
                        <InterfaceLayout
                          name="download.metadata"
                          :values="{
                            title: task.title,
                            artist: task.artist,
                            status: task.status,
                            percent: task.percent,
                            quality: qualityDisplay(task),
                          }"
                        >
                          <template #heading>
                            <div class="item-top">
                              <span class="item-title" :title="task.title">{{
                                task.title
                              }}</span>
                              <span
                                v-if="
                                  task.actualQuality || task.requestedQuality
                                "
                                class="quality-chip"
                                :class="qualityChipClass(task)"
                              >
                                {{ qualityDisplay(task) }}
                              </span>
                            </div>
                          </template>

                          <template #artist>
                            <div class="item-sub">
                              <span class="item-artist">{{ task.artist }}</span>
                              <span
                                v-if="task.listName"
                                class="list-chip"
                                :title="task.relativeDir || task.listName"
                              >
                                📁 {{ task.listName }}
                              </span>
                              <span v-if="task.sourceLabel" class="source-chip">
                                {{ task.sourceLabel }}
                              </span>
                            </div>
                          </template>

                          <template #progress>
                            <!-- 进度条与状态行 -->
                            <div
                              v-if="isInProgress(task.status)"
                              class="item-progress-wrap"
                            >
                              <div class="progress-track">
                                <div
                                  class="progress-fill"
                                  :class="{
                                    indeterminate:
                                      task.status === 'resolving' ||
                                      task.status === 'tagging' ||
                                      task.status === 'publishing',
                                  }"
                                  :style="{
                                    width:
                                      task.status === 'resolving'
                                        ? '28%'
                                        : task.status === 'tagging' ||
                                            task.status === 'publishing'
                                          ? '99%'
                                          : `${Math.max(4, Math.min(100, task.percent || 0))}%`,
                                  }"
                                ></div>
                              </div>
                              <div class="progress-meta">
                                <span>{{ stageText(task) }}</span>
                                <span
                                  v-if="task.status === 'downloading'"
                                  class="nums"
                                >
                                  {{ formatBytes(task.downloadedBytes)
                                  }}<template v-if="task.totalBytes > 0">
                                    /
                                    {{ formatBytes(task.totalBytes) }}</template
                                  >
                                  <template v-if="task.speedBytesPerSec > 0">
                                    ·
                                    {{
                                      formatSpeed(task.speedBytesPerSec)
                                    }}</template
                                  >
                                </span>
                              </div>
                            </div>

                            <!-- 完成态：标签/封面/歌词写入明细 -->
                            <div
                              v-else-if="task.status === 'completed'"
                              class="item-done-row"
                            >
                              <span class="done-badge">✓ 已完成</span>
                              <span v-if="task.ext" class="tag-chip">{{
                                task.ext.toUpperCase()
                              }}</span>
                              <span v-if="task.wroteCover" class="tag-chip ok"
                                >内嵌封面</span
                              >
                              <span v-if="task.wroteLyric" class="tag-chip ok"
                                >内嵌歌词</span
                              >
                              <span v-if="task.wroteLrcFile" class="tag-chip ok"
                                >.lrc</span
                              >
                            </div>

                            <!-- 暂停/失败态 -->
                            <div v-else class="item-error-row">
                              <span class="status-label">{{
                                stageText(task)
                              }}</span>
                              <span
                                v-if="task.error"
                                class="err-msg"
                                :title="task.error"
                              >
                                {{ task.error }}
                              </span>
                            </div>
                          </template>
                        </InterfaceLayout>
                      </div>
                    </template>

                    <template #actions>
                      <div class="item-actions">
                        <InterfaceLayout
                          name="download.actions"
                          :values="{ status: task.status }"
                        >
                          <template #pause>
                            <button
                              v-if="
                                isInProgress(task.status) &&
                                task.status !== 'publishing'
                              "
                              class="icon-action"
                              title="暂停"
                              @click="pauseTask(task.id)"
                            >
                              ⏸
                            </button>
                          </template>
                          <template #resume>
                            <button
                              v-if="task.status === 'paused'"
                              class="icon-action primary"
                              title="继续下载"
                              @click="resumeTask(task.id)"
                            >
                              ▶
                            </button>
                          </template>
                          <template #retry>
                            <button
                              v-if="
                                task.status === 'failed' ||
                                task.status === 'cancelled'
                              "
                              class="icon-action primary"
                              title="重试"
                              @click="resumeTask(task.id)"
                            >
                              ↻
                            </button>
                          </template>
                          <template #folder>
                            <button
                              v-if="
                                task.status === 'completed' &&
                                !isAndroid &&
                                task.savedPath
                              "
                              class="icon-action"
                              title="打开所在目录"
                              @click="openFolder(task.savedPath)"
                            >
                              📂
                            </button>
                          </template>
                          <template #remove>
                            <button
                              class="icon-action danger"
                              title="移除记录"
                              @click="removeTask(task.id)"
                            >
                              ✕
                            </button>
                          </template>
                        </InterfaceLayout>
                      </div>
                    </template>
                  </InterfaceLayout>
                </div>
              </div>
            </div>
          </template>
        </InterfaceLayout>
      </aside>
    </div>
  </transition>
</template>

<script>
import InterfaceLayout from '@/extensions/interface/InterfaceLayout.vue';
import { mapState } from 'vuex';
import { isAndroidEnv } from '@/utils/mobile';
import { createBackdropMaskTracker } from '@/utils/backdropMask';
import {
  downloadPauseTask,
  downloadResumeTask,
  downloadRemoveTask,
  downloadPauseAll,
  downloadResumeAll,
  downloadRetryFailed,
  downloadClearCompleted,
  downloadOpenFolder,
  refreshDownloadState,
  formatSpeed,
  formatBytes,
} from '@/utils/downloadClient';

const QUALITY_LABELS = {
  auto: '最高',
  hires: 'Hi-Res',
  lossless: 'FLAC',
  exhigh: '320K',
  higher: '192K',
  standard: '128K',
};

export default {
  name: 'DownloadDrawer',
  components: { InterfaceLayout },
  inject: { themeSurface: { default: null } },
  data() {
    return {
      activeTab: 'active',
    };
  },
  computed: {
    ...mapState(['showDownloadDrawer', 'downloadState']),
    isAndroid() {
      return isAndroidEnv();
    },
    summary() {
      return (
        this.downloadState?.summary || {
          active: 0,
          completed: 0,
          failed: 0,
          total: 0,
          totalSpeed: 0,
        }
      );
    },
    tasks() {
      return this.downloadState?.tasks || [];
    },
    totalSpeedText() {
      return formatSpeed(this.summary.totalSpeed);
    },
    folderModeLabel() {
      const m = this.downloadState?.config?.folderMode || 'list';
      if (m === 'artist_album') return '按歌手 / 专辑分目录';
      if (m === 'flat') return '平铺根目录';
      return '按列表分目录';
    },
    activeTabCount() {
      return this.tasks.filter(t => t.status !== 'completed').length;
    },
    hasRunningOrQueued() {
      return this.tasks.some(t =>
        ['queued', 'resolving', 'downloading', 'tagging'].includes(t.status)
      );
    },
    hasPaused() {
      return this.tasks.some(t => t.status === 'paused');
    },
    filteredTasks() {
      if (this.activeTab === 'active') {
        return this.tasks.filter(t => t.status !== 'completed');
      }
      if (this.activeTab === 'completed') {
        return this.tasks.filter(t => t.status === 'completed');
      }
      return this.tasks;
    },
    emptyHintTitle() {
      if (this.activeTab === 'completed') return '暂无已完成曲目';
      if (this.activeTab === 'active') return '当前没有进行中的下载任务';
      return '下载队列为空';
    },
  },
  watch: {
    showDownloadDrawer: {
      immediate: true,
      handler(open) {
        if (open) {
          refreshDownloadState().catch(() => {});
          if (this.activeTabCount === 0 && this.summary.completed > 0) {
            this.activeTab = 'completed';
          } else if (this.activeTabCount > 0) {
            this.activeTab = 'active';
          }
        }
      },
    },
  },
  created() {
    this._maskTracker = createBackdropMaskTracker('download-drawer', 260, 0);
  },
  beforeUnmount() {
    this._maskTracker?.dispose();
  },
  methods: {
    formatSpeed,
    formatBytes,
    onDrawerEnter() {
      this.$nextTick(() => {
        if (this.$refs.drawer) {
          this._maskTracker?.enter(
            this.$refs.drawer,
            this.themeSurface?.drawerRadius ?? 0
          );
        }
      });
    },
    onDrawerAfterEnter() {
      this._maskTracker?.afterEnter();
    },
    onDrawerLeave() {
      this._maskTracker?.leave();
    },
    onDrawerAfterLeave() {
      this._maskTracker?.afterLeave();
    },
    close() {
      this.$store.commit('setShowDownloadDrawer', false);
    },
    isInProgress(status) {
      return [
        'queued',
        'resolving',
        'downloading',
        'tagging',
        'publishing',
      ].includes(status);
    },
    coverOf(task) {
      const pic = task?.coverUrl || '';
      if (!pic) return '';
      if (pic.startsWith('/') || pic.startsWith('data:')) return pic;
      return `${pic.split('?')[0].replace(/^http:/, 'https:')}?param=96y96`;
    },
    qualityDisplay(task) {
      return (
        task.actualQuality ||
        QUALITY_LABELS[task.requestedQuality] ||
        task.requestedQuality ||
        ''
      );
    },
    qualityChipClass(task) {
      const q = this.qualityDisplay(task).toLowerCase();
      if (q.includes('hi-res') || q.includes('flac')) return 'hi';
      if ((task.sourceLabel || '').startsWith('LX')) return 'lx';
      return '';
    },
    stageText(task) {
      switch (task.status) {
        case 'queued':
          return '排队等待中…';
        case 'resolving':
          return '正在匹配高音质音源…';
        case 'downloading':
          return `下载中 ${Math.round(task.percent || 0)}%`;
        case 'tagging':
          return '正在写入 ID3/FLAC 标签与封面歌词…';
        case 'publishing':
          return '正在写入系统音乐库…';
        case 'paused':
          return '已暂停';
        case 'failed':
          return '下载失败';
        case 'cancelled':
          return '已取消';
        default:
          return '';
      }
    },
    pauseTask(id) {
      downloadPauseTask(id).catch(() => {});
    },
    resumeTask(id) {
      downloadResumeTask(id).catch(() => {});
    },
    removeTask(id) {
      downloadRemoveTask(id).catch(() => {});
    },
    pauseAll() {
      downloadPauseAll().catch(() => {});
    },
    resumeAll() {
      downloadResumeAll().catch(() => {});
    },
    retryFailed() {
      downloadRetryFailed().catch(() => {});
    },
    clearCompleted() {
      downloadClearCompleted().catch(() => {});
    },
    openFolder(path) {
      downloadOpenFolder(path).catch(err => {
        this.$store.dispatch('showToast', String(err));
      });
    },
  },
};
</script>

<style lang="scss" scoped>
.dl-overlay {
  position: fixed;
  inset: 64px 0 0 0;
  z-index: 185;
  background: rgba(0, 0, 0, 0.24);
  display: flex;
  justify-content: flex-end;
}

.dl-drawer {
  width: 468px;
  max-width: 94vw;
  height: 100%;
  background: var(--color-drawer-bg, var(--color-solid-bg, #ffffff));
  backdrop-filter: var(--popup-backdrop-filter, saturate(180%) blur(28px));
  color: var(--color-text);
  box-shadow: -12px 0 36px rgba(0, 0, 0, 0.2);
  border-left: 1px solid var(--color-popup-border, rgba(128, 128, 128, 0.16));
  display: flex;
  flex-direction: column;
  overflow: hidden;
}

.dl-header {
  padding: 20px 20px 14px;
  border-bottom: 1px solid rgba(128, 128, 128, 0.14);
  flex-shrink: 0;
}

.dl-title-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-bottom: 12px;
}

.dl-title-wrap {
  display: flex;
  align-items: center;
  gap: 10px;
  h3 {
    margin: 0;
    font-size: 19px;
    font-weight: 700;
    letter-spacing: -0.01em;
  }
}

.dl-live-pill {
  font-size: 11px;
  font-weight: 700;
  padding: 3px 9px;
  border-radius: 999px;
  background: rgba(51, 94, 234, 0.14);
  color: var(--color-primary);
  font-variant-numeric: tabular-nums;
}

.dl-count-pill {
  font-size: 12px;
  opacity: 0.6;
}

.dl-close {
  width: 30px;
  height: 30px;
  border-radius: 8px;
  background: transparent;
  color: var(--color-text);
  opacity: 0.65;
  font-size: 15px;
  cursor: pointer;
  &:hover {
    opacity: 1;
    background: var(--color-secondary-bg);
  }
}

.dl-dir-strip {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 8px 10px;
  border-radius: 10px;
  background: var(--color-secondary-bg);
  margin-bottom: 12px;
  font-size: 12px;

  .dir-tag {
    flex-shrink: 0;
    font-size: 11px;
    font-weight: 700;
    padding: 2px 7px;
    border-radius: 6px;
    background: rgba(51, 94, 234, 0.14);
    color: var(--color-primary);
  }
  .dir-path {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    opacity: 0.72;
    font-family: Consolas, monospace;
    font-size: 11px;
  }
  .dir-open-btn {
    flex-shrink: 0;
    font-size: 11px;
    font-weight: 600;
    padding: 3px 8px;
    border-radius: 6px;
    background: var(--color-solid-bg, #ffffff);
    color: var(--color-text);
    cursor: pointer;
    &:hover {
      color: var(--color-primary);
    }
  }
}

.dl-toolbar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  flex-wrap: wrap;
}

.dl-tabs {
  display: inline-flex;
  background: var(--color-secondary-bg);
  padding: 3px;
  border-radius: 9px;
  gap: 2px;

  button {
    font-size: 12px;
    font-weight: 600;
    padding: 5px 10px;
    border-radius: 7px;
    background: transparent;
    color: var(--color-text);
    opacity: 0.68;
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    gap: 5px;
    &.active {
      opacity: 1;
      background: var(--color-solid-bg, #ffffff);
      color: var(--color-primary);
      box-shadow: 0 1px 3px rgba(0, 0, 0, 0.08);
    }
    .tab-badge {
      font-size: 10px;
      padding: 1px 5px;
      border-radius: 999px;
      background: rgba(51, 94, 234, 0.14);
      color: var(--color-primary);
    }
  }
}

.dl-global-actions {
  display: flex;
  align-items: center;
  gap: 6px;
  flex-wrap: wrap;

  .tool-btn {
    font-size: 12px;
    font-weight: 600;
    padding: 5px 10px;
    border-radius: 7px;
    background: var(--color-secondary-bg);
    color: var(--color-text);
    cursor: pointer;
    &:hover {
      opacity: 0.9;
    }
    &.primary {
      background: rgba(51, 94, 234, 0.14);
      color: var(--color-primary);
    }
    &.danger:hover {
      color: #ef4444;
    }
  }
}

.dl-body {
  flex: 1;
  overflow-y: auto;
  padding: 12px 16px 24px;
}

.dl-empty {
  text-align: center;
  padding: 56px 24px;
  .empty-icon {
    width: 48px;
    height: 48px;
    margin: 0 auto 14px;
    border-radius: 14px;
    background: var(--color-secondary-bg);
    display: flex;
    align-items: center;
    justify-content: center;
    font-size: 22px;
    font-weight: 700;
    color: var(--color-primary);
  }
  .empty-title {
    font-size: 15px;
    font-weight: 700;
    margin-bottom: 8px;
  }
  .empty-desc {
    font-size: 12px;
    line-height: 1.6;
    opacity: 0.62;
  }
}

.dl-item {
  padding: 11px 12px;
  border-radius: 12px;
  margin-bottom: 8px;
  background: var(--color-secondary-bg);
  transition: background 0.15s;

  .item-main {
    display: flex;
    align-items: flex-start;
    gap: 11px;
  }

  .item-cover {
    width: 46px;
    height: 46px;
    border-radius: 8px;
    object-fit: cover;
    flex-shrink: 0;
    &.placeholder {
      background: rgba(128, 128, 128, 0.16);
      display: flex;
      align-items: center;
      justify-content: center;
      font-size: 18px;
      opacity: 0.65;
    }
  }

  .item-info {
    flex: 1;
    min-width: 0;
  }

  .item-top {
    display: flex;
    align-items: center;
    gap: 6px;
    margin-bottom: 3px;
  }

  .item-title {
    font-size: 14px;
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .quality-chip {
    flex-shrink: 0;
    font-size: 10px;
    font-weight: 700;
    padding: 2px 6px;
    border-radius: 5px;
    background: rgba(128, 128, 128, 0.16);
    &.hi {
      background: rgba(217, 154, 38, 0.18);
      color: #d99a26;
    }
    &.lx {
      background: rgba(124, 58, 237, 0.16);
      color: #8b5cf6;
    }
  }

  .item-sub {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 12px;
    opacity: 0.72;
    margin-bottom: 7px;
    flex-wrap: wrap;
    .item-artist {
      max-width: 140px;
      overflow: hidden;
      text-overflow: ellipsis;
      white-space: nowrap;
    }
    .list-chip {
      font-size: 11px;
      padding: 1px 6px;
      border-radius: 5px;
      background: var(--color-solid-bg, #ffffff);
      max-width: 150px;
      overflow: hidden;
      text-overflow: ellipsis;
      white-space: nowrap;
    }
    .source-chip {
      font-size: 10px;
      font-weight: 600;
      padding: 1px 5px;
      border-radius: 4px;
      background: rgba(51, 94, 234, 0.12);
      color: var(--color-primary);
    }
  }

  .item-progress-wrap {
    .progress-track {
      height: 5px;
      border-radius: 999px;
      background: rgba(128, 128, 128, 0.2);
      overflow: hidden;
      margin-bottom: 5px;
    }
    .progress-fill {
      height: 100%;
      border-radius: 999px;
      background: var(--color-primary);
      transition: width 0.2s ease;
      &.indeterminate {
        animation: dl-pulse 1.2s ease-in-out infinite;
      }
    }
    .progress-meta {
      display: flex;
      justify-content: space-between;
      font-size: 11px;
      opacity: 0.68;
      font-variant-numeric: tabular-nums;
    }
  }

  .item-done-row {
    display: flex;
    align-items: center;
    gap: 5px;
    flex-wrap: wrap;
    .done-badge {
      font-size: 11px;
      font-weight: 700;
      color: #10b981;
    }
    .tag-chip {
      font-size: 10px;
      font-weight: 600;
      padding: 1px 6px;
      border-radius: 4px;
      background: var(--color-solid-bg, #ffffff);
      opacity: 0.85;
      &.ok {
        background: rgba(16, 185, 129, 0.14);
        color: #10b981;
      }
    }
  }

  .item-error-row {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 11px;
    .status-label {
      font-weight: 700;
      color: #f59e0b;
    }
    .err-msg {
      color: #ef4444;
      overflow: hidden;
      text-overflow: ellipsis;
      white-space: nowrap;
      flex: 1;
    }
  }

  &.status-failed .item-error-row .status-label {
    color: #ef4444;
  }

  .item-actions {
    display: flex;
    flex-direction: column;
    gap: 4px;
    flex-shrink: 0;
    .icon-action {
      width: 28px;
      height: 28px;
      border-radius: 7px;
      background: var(--color-solid-bg, #ffffff);
      color: var(--color-text);
      font-size: 12px;
      cursor: pointer;
      display: flex;
      align-items: center;
      justify-content: center;
      &:hover {
        color: var(--color-primary);
      }
      &.primary {
        color: var(--color-primary);
      }
      &.danger:hover {
        color: #ef4444;
      }
    }
  }
}

@keyframes dl-pulse {
  0%,
  100% {
    opacity: 0.55;
  }
  50% {
    opacity: 1;
  }
}

.dl-drawer-fade-enter-active,
.dl-drawer-fade-leave-active {
  transition: opacity 0.2s ease;
  .dl-drawer {
    transition: transform 0.24s cubic-bezier(0.22, 1, 0.36, 1);
  }
}
.dl-drawer-fade-enter-from,
.dl-drawer-fade-leave-to {
  opacity: 0;
  .dl-drawer {
    transform: translateX(100%);
  }
}
</style>

<style lang="scss">
#app.has-player .dl-overlay {
  bottom: 56px;
}
html[data-mobile='true'] .dl-overlay,
html[data-mobile='true'] #app.has-player .dl-overlay {
  inset: 0;
  z-index: 1200;
  align-items: flex-end;
  justify-content: center;
}
html[data-mobile='true'] .dl-overlay .dl-drawer {
  width: 100%;
  max-width: 100%;
  height: 82vh;
  border-left: none;
  border-top: 1px solid rgba(128, 128, 128, 0.16);
  border-radius: 22px 22px 0 0;
  padding-bottom: calc(var(--safe-bottom, 0px) + 8px);
}
html[data-mobile='true'] .dl-drawer-fade-enter-from .dl-drawer,
html[data-mobile='true'] .dl-drawer-fade-leave-to .dl-drawer {
  transform: translateY(100%);
}
body[data-theme='dark'] .dl-drawer .dl-live-pill,
body[data-theme='dark'] .dl-drawer .dir-tag,
body[data-theme='dark'] .dl-drawer .tool-btn.primary,
body[data-theme='dark'] .dl-drawer .dl-tabs .tab-badge,
body[data-theme='dark'] .dl-drawer .item-sub .source-chip {
  background: rgba(110, 146, 255, 0.18);
  color: #8fb0ff;
}
body[data-theme='dark'] .dl-drawer .dl-tabs button.active {
  color: #8fb0ff;
}
html[data-backdrop='mica'] .dl-drawer,
html[data-backdrop='acrylic'] .dl-drawer,
html[data-backdrop='tabbed'] .dl-drawer,
html[data-custom-bg='true'] .dl-drawer {
  background: rgba(252, 252, 254, 0.95);
}
html[data-backdrop='mica'] body[data-theme='dark'] .dl-drawer,
html[data-backdrop='acrylic'] body[data-theme='dark'] .dl-drawer,
html[data-backdrop='tabbed'] body[data-theme='dark'] .dl-drawer,
html[data-custom-bg='true'] body[data-theme='dark'] .dl-drawer {
  background: rgba(26, 28, 34, 0.95);
}
</style>
