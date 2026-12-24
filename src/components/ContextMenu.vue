<template>
  <Teleport to="body">
    <div ref="contextMenu" class="context-menu" data-interface-menu>
      <div
        v-if="showMenu && isMobile"
        class="menu-scrim"
        @click="closeMenu"
      ></div>
      <div
        v-if="showMenu"
        ref="menu"
        class="menu"
        :class="{ 'is-mobile-sheet': isMobile }"
        tabindex="-1"
        :style="isMobile ? {} : { top: top, left: left }"
        @focusout="onMenuBlur"
        @click="closeMenu"
      >
        <InterfaceLayout name="menu.content" :actions="{ close: closeMenu }">
          <template #items>
            <slot></slot>
          </template>
        </InterfaceLayout>
      </div>
    </div>
  </Teleport>
</template>

<script>
import InterfaceLayout from '@/extensions/interface/InterfaceLayout.vue';
import { mapState } from 'vuex';
import {
  observeBackdropCutout,
  unobserveBackdropCutout,
} from '@/utils/backdropMask';
import { mobileState } from '@/utils/mobile';

let contextMenuSeq = 0;

export default {
  name: 'ContextMenu',
  components: { InterfaceLayout },
  data() {
    return {
      cutoutId: `context-menu-${++contextMenuSeq}`,
      showMenu: false,
      top: '0px',
      left: '0px',
    };
  },
  computed: {
    ...mapState(['player']),
    isMobile() {
      return mobileState.isMobile;
    },
  },
  beforeUnmount() {
    if (this.showMenu) {
      this.$store.commit('enableScrolling', true);
    }
    unobserveBackdropCutout(this.cutoutId);
  },
  methods: {
    setMenu(top, left) {
      let heightOffset = this.player.enabled ? 56 : 0;
      let largestHeight =
        window.innerHeight - this.$refs.menu.offsetHeight - heightOffset;
      let largestWidth = window.innerWidth - this.$refs.menu.offsetWidth - 25;
      if (top > largestHeight) top = largestHeight;
      if (left > largestWidth) left = largestWidth;
      if (top < 8) top = 8;
      if (left < 8) left = 8;
      this.top = top + 'px';
      this.left = left + 'px';
    },

    closeMenu() {
      if (!this.showMenu) return;
      this.showMenu = false;
      unobserveBackdropCutout(this.cutoutId);
      if (this.$parent.closeMenu !== undefined) {
        this.$parent.closeMenu();
      }
      this.$store.commit('enableScrolling', true);
    },

    onMenuBlur(event) {
      // 主题可用可聚焦的按钮排列菜单，菜单内部焦点移动时不能提前关闭。
      if (this.isMobile || this.$refs.menu?.contains(event.relatedTarget))
        return;
      this.closeMenu();
    },

    openMenu(e) {
      this.showMenu = true;
      this.$nextTick(
        function () {
          if (this.$refs.menu) {
            this.$refs.menu.focus();
            if (!this.isMobile) {
              this.setMenu(e?.y ?? 0, e?.x ?? 0);
              this.$nextTick(() => {
                if (this.showMenu && this.$refs.menu) {
                  observeBackdropCutout(this.cutoutId, this.$refs.menu, 12);
                }
              });
            }
          }
        }.bind(this)
      );
      e?.preventDefault?.();
      this.$store.commit('enableScrolling', false);
    },
  },
};
</script>

<style lang="scss" scoped>
.context-menu {
  position: fixed;
  width: 0;
  height: 0;
  z-index: 2000;
  user-select: none;
}

.menu {
  position: fixed;
  min-width: 136px;
  max-width: 240px;
  list-style: none;
  background: var(--color-popup-bg, rgba(255, 255, 255, 0.88));
  box-shadow:
    inset 0 1px 0 var(--color-popup-highlight, rgba(255, 255, 255, 0.5)),
    var(--color-popup-shadow, 0 6px 12px -4px rgba(0, 0, 0, 0.08));
  border: 1px solid var(--color-popup-border, rgba(0, 0, 0, 0.06));
  backdrop-filter: var(--popup-backdrop-filter, blur(12px));
  border-radius: 12px;
  box-sizing: border-box;
  padding: 6px;
  z-index: 1000;
  -webkit-app-region: no-drag;
  transition:
    background 125ms ease-out,
    opacity 125ms ease-out,
    transform 125ms ease-out;

  &:focus {
    outline: none;
  }
}

[data-theme='dark'] {
  .menu :deep(.item:hover) {
    color: var(--color-text);
  }
}

.menu :deep(.item) {
  font-weight: 600;
  font-size: 14px;
  padding: 10px 14px;
  border-radius: 8px;
  cursor: default;
  color: var(--color-text);
  display: flex;
  align-items: center;
  &:hover {
    color: var(--color-primary);
    background: var(--color-primary-bg-for-transparent);
    transition:
      opacity 125ms ease-out,
      transform 125ms ease-out;
  }
  &:active {
    opacity: 0.75;
    transform: scale(0.95);
  }

  .svg-icon {
    height: 16px;
    width: 16px;
    margin-right: 5px;
  }
}

.menu :deep(.item.danger) {
  color: #e5484d;
  &:hover {
    color: #e5484d;
    background: rgba(229, 72, 77, 0.12);
  }
}

.menu :deep(hr) {
  margin: 4px 10px;
  background: rgba(128, 128, 128, 0.18);
  height: 1px;
  box-shadow: none;
  border: none;
}

.menu :deep(.item-info) {
  padding: 10px 10px;
  display: flex;
  align-items: center;
  color: var(--color-text);
  cursor: default;
  img {
    height: 38px;
    width: 38px;
    border-radius: 4px;
  }
  .info {
    margin-left: 10px;
  }
  .title {
    font-size: 16px;
    font-weight: 600;
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 1;
    overflow: hidden;
    word-break: break-all;
  }
  .subtitle {
    font-size: 12px;
    opacity: 0.68;
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 1;
    overflow: hidden;
    word-break: break-all;
  }
}

.menu-scrim {
  position: fixed;
  inset: 0;
  background: rgba(0, 0, 0, 0.36);
  z-index: 999;
}

.menu.is-mobile-sheet {
  left: 10px !important;
  right: 10px !important;
  top: auto !important;
  bottom: calc(10px + var(--safe-bottom, 0px)) !important;
  min-width: 0;
  max-width: none;
  width: auto;
  max-height: 70vh;
  overflow-y: auto;
  border-radius: 16px;
  padding: 10px;
  box-shadow: 0 12px 36px rgba(0, 0, 0, 0.28);

  :deep(.item) {
    padding: 13px 14px;
    font-size: 15px;
    border-radius: 10px;
  }
}
</style>
