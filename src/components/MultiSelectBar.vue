<template>
  <teleport to="body">
    <transition
      name="msb-slide"
      @enter="onBarEnter"
      @after-enter="onBarAfterEnter"
      @leave="onBarLeave"
      @after-leave="onBarAfterLeave"
    >
      <div
        v-if="effectiveShow"
        ref="bar"
        class="multi-select-bar"
        role="region"
        aria-label="多选歌曲操作栏"
      >
        <div class="msb-left">
          <button
            type="button"
            class="msb-check-all"
            :class="{ checked: allSelected }"
            @click="onToggleAll"
          >
            <span class="msb-box" :class="{ checked: allSelected }">
              <svg
                v-if="allSelected"
                viewBox="0 0 16 16"
                fill="none"
                stroke="currentColor"
                stroke-width="2.3"
                stroke-linecap="round"
                stroke-linejoin="round"
              >
                <path d="M3.5 8.2 6.6 11.3 12.5 5" />
              </svg>
            </span>
            <span>{{ allSelected ? '取消全选' : '全选' }}</span>
          </button>

          <span class="msb-count">
            已选 <strong>{{ selectedCount }}</strong>
            <template v-if="totalCount >= selectedCount">
              / {{ totalCount }}</template
            >
            首
          </span>
          <span v-if="hint" class="msb-hint">{{ hint }}</span>
          <button
            type="button"
            class="msb-mobile-done"
            @click="$emit('cancel')"
          >
            完成
          </button>
        </div>

        <div class="msb-right">
          <button
            v-if="canAddToPlaylist"
            type="button"
            class="msb-action"
            :disabled="selectedCount === 0 || removing"
            @click="$emit('add-to-playlist')"
          >
            <svg
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="2.1"
              stroke-linecap="round"
              stroke-linejoin="round"
              class="msb-ico"
            >
              <path d="M12 5v14" />
              <path d="M5 12h14" />
            </svg>
            <span>添加到歌单</span>
          </button>

          <button
            v-if="canRemoveFromPlaylist"
            type="button"
            class="msb-danger"
            :disabled="selectedCount === 0 || removing"
            @click="$emit('remove-from-playlist')"
          >
            <svg
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="2.1"
              stroke-linecap="round"
              stroke-linejoin="round"
              class="msb-ico"
            >
              <path d="M3 6h18" />
              <path d="M8 6V4h8v2" />
              <path d="M19 6l-1 14H6L5 6" />
              <path d="M10 11v6" />
              <path d="M14 11v6" />
            </svg>
            <span>{{ removing ? '移除中…' : '移出歌单' }}</span>
          </button>

          <button
            v-if="canDownload"
            type="button"
            class="msb-primary"
            :disabled="selectedCount === 0 || removing"
            @click="$emit('download')"
          >
            <svg
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              stroke-width="2.2"
              stroke-linecap="round"
              stroke-linejoin="round"
              class="msb-ico"
            >
              <path d="M12 4v12" />
              <path d="m7 11 5 5 5-5" />
              <path d="M5 20h14" />
            </svg>
            <span>下载（{{ selectedCount }}）</span>
          </button>

          <button
            type="button"
            class="msb-close desktop-only"
            title="退出多选"
            aria-label="退出多选"
            @click="$emit('cancel')"
          >
            ✕
          </button>
        </div>
      </div>
    </transition>
  </teleport>
</template>

<script>
import {
  observeBackdropCutout,
  refreshBackdropMask,
  unobserveBackdropCutout,
} from '@/utils/backdropMask';

export default {
  name: 'MultiSelectBar',
  props: {
    show: {
      type: Boolean,
      default: false,
    },
    selectedCount: {
      type: Number,
      default: 0,
    },
    totalCount: {
      type: Number,
      default: 0,
    },
    allSelected: {
      type: Boolean,
      default: false,
    },
    canDownload: {
      type: Boolean,
      default: true,
    },
    canAddToPlaylist: {
      type: Boolean,
      default: true,
    },
    canRemoveFromPlaylist: {
      type: Boolean,
      default: false,
    },
    removing: {
      type: Boolean,
      default: false,
    },
    hint: {
      type: String,
      default: '按住 Shift 可连选',
    },
  },
  emits: [
    'select-all',
    'clear',
    'download',
    'add-to-playlist',
    'remove-from-playlist',
    'cancel',
  ],
  data() {
    return {
      maskTrackRaf: 0,
    };
  },
  computed: {
    hasBlockingOverlay() {
      const st = this.$store?.state;
      return Boolean(
        st?.batchDownloadModal?.show ||
        st?.modals?.addTrackToPlaylistModal?.show ||
        st?.modals?.newPlaylistModal?.show ||
        st?.showDownloadDrawer
      );
    },
    effectiveShow() {
      return Boolean(this.show && !this.hasBlockingOverlay);
    },
  },
  mounted() {
    window.addEventListener('keydown', this.onKeydown);
  },
  beforeUnmount() {
    window.removeEventListener('keydown', this.onKeydown);
    this.stopMaskTracking();
    unobserveBackdropCutout('multi-select-bar');
  },
  methods: {
    startMaskTracking(durationMs = 240) {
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
    onBarEnter() {
      this.$nextTick(() => {
        if (this.effectiveShow && this.$refs.bar) {
          observeBackdropCutout('multi-select-bar', this.$refs.bar, 16);
          this.startMaskTracking(240);
        }
      });
    },
    onBarAfterEnter() {
      this.stopMaskTracking();
      refreshBackdropMask(true);
    },
    onBarLeave() {
      this.startMaskTracking(240);
    },
    onBarAfterLeave() {
      this.stopMaskTracking();
      unobserveBackdropCutout('multi-select-bar');
    },
    onKeydown(e) {
      if (e.key !== 'Escape' || !this.effectiveShow) return;
      this.$emit('cancel');
    },
    onToggleAll() {
      if (this.allSelected) {
        this.$emit('clear');
      } else {
        this.$emit('select-all');
      }
    },
  },
};
</script>

<style lang="scss" scoped>
.multi-select-bar {
  position: fixed;
  left: 50%;
  bottom: 84px;
  transform: translateX(-50%);
  z-index: 950;
  min-width: 560px;
  max-width: calc(100vw - 48px);
  padding: 10px 14px 10px 16px;
  border-radius: 16px;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 14px;
  background: var(--color-popup-bg, var(--color-solid-bg, #ffffff));
  color: var(--color-text);
  border: 1px solid var(--color-popup-border, rgba(51, 94, 234, 0.24));
  box-shadow:
    inset 0 1px 0 var(--color-popup-highlight, rgba(255, 255, 255, 0.55)),
    var(
      --color-popup-shadow,
      0 14px 36px rgba(15, 23, 42, 0.18),
      0 2px 8px rgba(15, 23, 42, 0.08)
    );
  backdrop-filter: var(--popup-backdrop-filter, saturate(180%) blur(20px));
  user-select: none;
}

.msb-left {
  display: flex;
  align-items: center;
  gap: 11px;
  min-width: 0;
}

.msb-mobile-done {
  display: none;
}

.msb-check-all {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  padding: 6px 10px 6px 8px;
  border-radius: 9px;
  background: var(--color-secondary-bg);
  color: var(--color-text);
  font-size: 13px;
  font-weight: 600;
  cursor: pointer;
  white-space: nowrap;
  flex-shrink: 0;
  transition: background 0.14s ease;
  &:hover {
    background: var(--color-primary-bg-for-transparent);
    color: var(--color-primary);
  }
}

.msb-box {
  width: 16px;
  height: 16px;
  border-radius: 5px;
  border: 1.5px solid rgba(128, 128, 128, 0.48);
  background: var(--color-solid-bg, #ffffff);
  color: #fff;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
  svg {
    width: 11px;
    height: 11px;
  }
  &.checked {
    border-color: var(--color-primary);
    background: var(--color-primary);
  }
}

.msb-count {
  font-size: 13px;
  font-weight: 600;
  white-space: nowrap;
  font-variant-numeric: tabular-nums;
  strong {
    color: var(--color-primary);
    font-weight: 700;
  }
}

.msb-hint {
  font-size: 12px;
  opacity: 0.55;
  white-space: nowrap;
}

.msb-right {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-shrink: 0;
}

.msb-action,
.msb-danger,
.msb-primary {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 5px;
  padding: 8px 13px;
  border-radius: 10px;
  font-size: 13px;
  font-weight: 600;
  cursor: pointer;
  white-space: nowrap;
  transition:
    opacity 0.14s ease,
    background 0.14s ease;
  &:disabled {
    opacity: 0.42;
    cursor: default;
  }
}

.msb-action {
  background: var(--color-secondary-bg);
  color: var(--color-text);
  &:hover:not(:disabled) {
    background: var(--color-primary-bg-for-transparent);
    color: var(--color-primary);
  }
}

.msb-danger {
  background: rgba(239, 68, 68, 0.11);
  color: #dc2626;
  &:hover:not(:disabled) {
    background: rgba(239, 68, 68, 0.18);
  }
}

.msb-primary {
  padding: 8px 15px;
  background: var(--color-primary);
  color: #fff;
  font-weight: 700;
  &:hover:not(:disabled) {
    opacity: 0.92;
  }
}

.msb-ico {
  width: 14px;
  height: 14px;
  flex-shrink: 0;
}

.msb-close {
  width: 32px;
  height: 32px;
  border-radius: 9px;
  background: var(--color-secondary-bg);
  color: var(--color-text);
  font-size: 13px;
  font-weight: 700;
  opacity: 0.72;
  cursor: pointer;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  &:hover {
    opacity: 1;
  }
}

.msb-slide-enter-active,
.msb-slide-leave-active {
  transition:
    opacity 0.2s ease,
    transform 0.22s cubic-bezier(0.22, 1, 0.36, 1);
}
.msb-slide-enter-from,
.msb-slide-leave-to {
  opacity: 0;
  transform: translate(-50%, 16px);
}
</style>

<style lang="scss">
body[data-theme='dark'] .multi-select-bar {
  background: var(--color-popup-bg, rgba(28, 30, 38, 0.95));
  border-color: var(--color-popup-border, rgba(122, 162, 247, 0.28));
  box-shadow:
    inset 0 1px 0 var(--color-popup-highlight, rgba(255, 255, 255, 0.08)),
    0 16px 40px rgba(0, 0, 0, 0.52),
    0 2px 10px rgba(0, 0, 0, 0.32);

  .msb-danger {
    background: rgba(248, 113, 113, 0.16);
    color: #fca5a5;
  }
}

html[data-backdrop='mica'] .multi-select-bar,
html[data-backdrop='acrylic'] .multi-select-bar,
html[data-backdrop='tabbed'] .multi-select-bar,
html[data-custom-bg='true'] .multi-select-bar {
  background: rgba(252, 252, 254, 0.94);
}
html[data-backdrop='mica'] body[data-theme='dark'] .multi-select-bar,
html[data-backdrop='acrylic'] body[data-theme='dark'] .multi-select-bar,
html[data-backdrop='tabbed'] body[data-theme='dark'] .multi-select-bar,
html[data-custom-bg='true'] body[data-theme='dark'] .multi-select-bar {
  background: rgba(28, 30, 38, 0.94);
}

html[data-mobile='true'] .multi-select-bar {
  left: 12px;
  right: 12px;
  transform: none;
  min-width: 0;
  max-width: none;
  bottom: calc(
    var(--mobile-tabbar-height, 54px) + var(--safe-bottom, 0px) + 6px
  );
  padding: 10px 12px;
  border-radius: 18px;
  flex-direction: column;
  align-items: stretch;
  gap: 9px;
  background: var(--m-surface, #ffffff);
  border: 0.5px solid var(--m-glass-border, rgba(17, 20, 26, 0.1));
  box-shadow:
    0 12px 30px rgba(15, 23, 42, 0.16),
    0 2px 8px rgba(15, 23, 42, 0.08);

  .msb-hint,
  .desktop-only {
    display: none;
  }
  .msb-left {
    width: 100%;
    gap: 8px;
  }
  .msb-check-all {
    padding: 5px 9px;
    font-size: 12.5px;
    background: var(--m-surface-muted);
    color: var(--m-ink);
  }
  .msb-count {
    font-size: 12.5px;
    color: var(--m-ink);
  }
  .msb-mobile-done {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    margin-left: auto;
    padding: 5px 10px;
    border-radius: 999px;
    background: var(--m-surface-muted);
    color: var(--m-ink-secondary);
    font-size: 12px;
    font-weight: 600;
  }
  .msb-right {
    width: 100%;
    display: flex;
    gap: 7px;
  }
  .msb-action,
  .msb-danger,
  .msb-primary {
    flex: 1;
    min-width: 0;
    padding: 9px 8px;
    font-size: 12.5px;
    border-radius: 11px;
  }
  .msb-action {
    background: var(--m-surface-muted);
    color: var(--m-ink);
  }
  .msb-primary {
    background: var(--m-accent, var(--color-primary));
  }
}

html[data-mobile='true'] .msb-slide-enter-from,
html[data-mobile='true'] .msb-slide-leave-to {
  transform: translateY(16px);
}
</style>
