<template>
  <div>
    <transition name="fade">
      <div
        v-show="show"
        id="scrollbar"
        class="scrollbar"
        :class="{ 'on-drag': isOnDrag }"
        @click="handleClick"
      >
        <InterfaceLayout
          name="scrollbar.track"
          :values="{ active, dragging: isOnDrag, top, thumbHeight }"
          :actions="{
            pageUp: () => scrollPage(-1),
            pageDown: () => scrollPage(1),
          }"
        >
          <template #rail>
            <div aria-hidden="true" class="scrollbar-track"></div>
          </template>
          <template #thumb>
            <div
              id="thumbContainer"
              class="scrollbar-thumb"
              :class="{ active }"
              :style="thumbStyle"
              @mouseenter="handleMouseenter"
              @mouseleave="handleMouseleave"
              @mousedown="handleDragStart"
              @click.stop
            >
              <InterfaceLayout
                name="scrollbar.thumb"
                :values="{ active, dragging: isOnDrag, top, thumbHeight }"
              >
                <template #grip>
                  <div class="scrollbar-grip"></div>
                </template>
              </InterfaceLayout>
            </div>
          </template>
        </InterfaceLayout>
      </div>
    </transition>
  </div>
</template>

<script>
import InterfaceLayout from '@/extensions/interface/InterfaceLayout.vue';
import { markRaw } from 'vue';
import { isPopNavigation } from '@/router';

const PRIMARY_TAB_ROUTES = new Set(['home', 'explore', 'library']);
const MAX_SAVED_POSITIONS = 50;

export default {
  name: 'Scrollbar',
  components: { InterfaceLayout },
  data() {
    return {
      top: 0,
      thumbHeight: 0,
      active: false,
      show: false,
      hideTimer: null,
      scrollRaf: 0,
      isOnDrag: false,
      onDragClientY: 0,
      positions: markRaw(new Map()),
    };
  },
  computed: {
    thumbStyle() {
      return {
        transform: `translateY(${this.top}px)`,
        height: `${this.thumbHeight}px`,
      };
    },
    main() {
      return (
        this.$root?.getActiveScroller?.() || this.$root?.$refs?.main || null
      );
    },
  },

  created() {
    this.removeRouterGuard = this.$router.beforeEach((to, from, next) => {
      if (
        !this.$root?.isMobile &&
        from?.fullPath &&
        from.meta?.savePosition &&
        !PRIMARY_TAB_ROUTES.has(from.name)
      ) {
        const scroller = this.$root?.$refs?.scrollerSecondary;
        if (scroller) {
          this.savePosition(from.fullPath, scroller.scrollTop);
        }
      }
      this.show = false;
      next();
    });
  },

  beforeUnmount() {
    this.removeRouterGuard?.();
    if (this.isOnDrag) {
      this.handleDragEnd();
    } else {
      document.removeEventListener('mousemove', this.handleDragMove);
      document.removeEventListener('mouseup', this.handleDragEnd);
    }
    if (this.scrollRaf) {
      cancelAnimationFrame(this.scrollRaf);
      this.scrollRaf = 0;
    }
    if (this.hideTimer !== null) {
      clearTimeout(this.hideTimer);
      this.hideTimer = null;
    }
  },

  methods: {
    handleScroll() {
      if (this.scrollRaf) return;
      this.scrollRaf = requestAnimationFrame(() => {
        this.scrollRaf = 0;
        this.updateThumb();
      });
    },
    updateThumb() {
      const main = this.main;
      if (!main) return;
      const clientHeight = main.clientHeight;
      const scrollHeight = main.scrollHeight;
      const scrollTop = main.scrollTop;
      const trackHeight = Math.max(64, window.innerHeight - 120);
      const maxScroll = scrollHeight - clientHeight;
      if (maxScroll <= 0) {
        if (this.show) this.show = false;
        return;
      }
      let thumbHeight = ~~((clientHeight / scrollHeight) * trackHeight);
      if (thumbHeight < 24) thumbHeight = 24;
      if (thumbHeight > trackHeight) thumbHeight = trackHeight;
      let top = ~~((scrollTop / maxScroll) * (trackHeight - thumbHeight));
      if (top < 0) top = 0;
      if (top > trackHeight - thumbHeight) {
        top = trackHeight - thumbHeight;
      }
      if (this.top !== top) this.top = top;
      if (this.thumbHeight !== thumbHeight) this.thumbHeight = thumbHeight;

      if (!this.show && trackHeight !== thumbHeight) this.show = true;
      this.setScrollbarHideTimeout();

      const route = this.$route;
      if (route.meta.savePosition && !PRIMARY_TAB_ROUTES.has(route.name)) {
        this.savePosition(route.fullPath, scrollTop);
      }
    },
    savePosition(fullPath, scrollTop) {
      if (!fullPath) return;
      if (this.positions.has(fullPath)) {
        this.positions.delete(fullPath);
      } else if (this.positions.size >= MAX_SAVED_POSITIONS) {
        const oldestKey = this.positions.keys().next().value;
        this.positions.delete(oldestKey);
      }
      this.positions.set(fullPath, Math.max(0, Number(scrollTop) || 0));
    },
    handleMouseenter() {
      this.active = true;
    },
    handleMouseleave() {
      this.active = false;
      this.setScrollbarHideTimeout();
    },
    handleDragStart(e) {
      this.onDragClientY = e.clientY;
      this.isOnDrag = true;
      if (this.$root) this.$root.userSelectNone = true;
      document.addEventListener('mousemove', this.handleDragMove);
      document.addEventListener('mouseup', this.handleDragEnd);
    },
    handleDragMove(e) {
      if (!this.isOnDrag || !this.main) return;
      const trackHeight = Math.max(64, window.innerHeight - 120);
      const maxScroll = Math.max(
        1,
        this.main.scrollHeight - this.main.clientHeight
      );
      const usableTrack = Math.max(1, trackHeight - this.thumbHeight);
      const clientY = e.clientY;
      const offset = ~~(
        ((clientY - this.onDragClientY) / usableTrack) *
        maxScroll
      );
      this.main.scrollBy(0, offset);
      this.onDragClientY = clientY;
      this.updateThumb();
    },
    handleDragEnd() {
      this.isOnDrag = false;
      if (this.$root) this.$root.userSelectNone = false;
      document.removeEventListener('mousemove', this.handleDragMove);
      document.removeEventListener('mouseup', this.handleDragEnd);
    },
    handleClick(e) {
      if (e.target.closest?.('button, a')) return;
      this.scrollPage(e.clientY < this.top + 84 ? -1 : 1);
    },
    scrollPage(direction) {
      this.main?.scrollBy({
        top: direction * 256,
        behavior: 'smooth',
      });
    },
    setScrollbarHideTimeout() {
      if (this.hideTimer !== null) clearTimeout(this.hideTimer);
      this.hideTimer = setTimeout(() => {
        if (!this.active) this.show = false;
        this.hideTimer = null;
      }, 4000);
    },
    restorePosition(fullPath = this.$route?.fullPath) {
      const route = this.$route;
      // 首页 / 发现 / 音乐库拥有独立滚动容器，天然保留滚动位置，无需强制 scrollTo
      if (PRIMARY_TAB_ROUTES.has(route?.name)) {
        return;
      }
      if (!route?.meta?.savePosition || !this.main) {
        return;
      }
      const targetTop = isPopNavigation()
        ? (this.positions.get(fullPath) ?? 0)
        : 0;
      if (this.main.scrollTop !== targetTop) {
        this.main.scrollTop = targetTop;
      }
    },
  },
};
</script>

<style lang="scss" scoped>
#scrollbar {
  position: fixed;
  right: 0;
  top: 0;
  bottom: 0;
  width: 16px;
  z-index: 1000;

  .scrollbar-track {
    position: absolute;
    inset: 64px 0 56px;
    pointer-events: none;
  }
  #thumbContainer {
    margin-top: 64px;
    .scrollbar-grip {
      transition: background 0.4s;
      position: absolute;
      right: 2px;
      width: 8px;
      height: 100%;
      border-radius: 4px;
      background: rgba(128, 128, 128, 0.38);
    }
  }
  #thumbContainer.active .scrollbar-grip {
    background: rgba(128, 128, 128, 0.58);
  }
}

[data-theme='dark'] {
  #thumbContainer .scrollbar-grip {
    background: var(--color-secondary-bg);
  }
}

#scrollbar.on-drag {
  left: 0;
  width: auto;
}

.fade-enter-active,
.fade-leave-active {
  transition: opacity 0.2s;
}
.fade-enter-from,
.fade-leave-to {
  opacity: 0;
}
</style>
