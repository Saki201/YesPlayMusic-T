<template>
  <nav v-if="visible" class="mobile-tabbar" aria-label="主导航">
    <button
      class="tab-btn"
      :class="{ active: $route.name === 'home' }"
      @click="go('/')"
    >
      <svg viewBox="0 0 24 24" class="tab-icon" fill="currentColor">
        <path
          d="M12 3.3 3.7 10a1 1 0 0 0 .62 1.78H6v7.72A1.5 1.5 0 0 0 7.5 21h3a1 1 0 0 0 1-1v-4.5a.5.5 0 0 1 1 0V20a1 1 0 0 0 1 1h3a1.5 1.5 0 0 0 1.5-1.5v-7.72h1.68a1 1 0 0 0 .62-1.78L12 3.3z"
        />
      </svg>
      <span>{{ $t('nav.home') }}</span>
    </button>
    <button
      class="tab-btn"
      :class="{ active: $route.name === 'explore' }"
      @click="go('/explore')"
    >
      <svg viewBox="0 0 24 24" class="tab-icon" fill="currentColor">
        <path
          d="M12 2a10 10 0 1 0 10 10A10 10 0 0 0 12 2zm3.94 6.06-2.12 5.3a2 2 0 0 1-1.12 1.12l-5.3 2.12a.5.5 0 0 1-.64-.64l2.12-5.3a2 2 0 0 1 1.12-1.12l5.3-2.12a.5.5 0 0 1 .64.64zM12 10.9a1.1 1.1 0 1 0 1.1 1.1 1.1 1.1 0 0 0-1.1-1.1z"
        />
      </svg>
      <span>{{ $t('nav.explore') }}</span>
    </button>
    <button
      class="tab-btn"
      :class="{ active: isLibraryActive }"
      @click="goLibrary"
    >
      <svg viewBox="0 0 24 24" class="tab-icon" fill="currentColor">
        <path
          d="M4 6a2 2 0 0 1 2-2h12a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6zm10.5 2.5v5.66a2.35 2.35 0 1 0 1.5 2.19V10.5h2v-2h-3.5zM8 10h4v1.6H8V10zm0 3.2h3.2v1.6H8v-1.6z"
        />
      </svg>
      <span>{{ $t('nav.library') }}</span>
    </button>
  </nav>
</template>

<script>
import { isLooseLoggedIn } from '@/utils/auth';
import {
  clearPlayerReturnAnchor,
  mobileState,
  triggerHaptic,
} from '@/utils/mobile';

export default {
  name: 'MobileTabBar',
  props: {
    show: {
      type: Boolean,
      default: true,
    },
  },
  computed: {
    visible() {
      return this.show && mobileState.isMobile;
    },
    isLibraryActive() {
      return ['library', 'likedSongs'].includes(this.$route.name);
    },
  },
  methods: {
    go(path) {
      triggerHaptic('light');
      clearPlayerReturnAnchor();
      if (this.$route.path === path && !Object.keys(this.$route.query).length) {
        return;
      }
      this.$router.push(path);
    },
    goLibrary() {
      triggerHaptic('light');
      if (isLooseLoggedIn()) {
        this.go('/library');
      } else {
        this.go('/login/account');
      }
    },
  },
};
</script>

<style lang="scss" scoped>
.mobile-tabbar {
  position: fixed;
  left: 0;
  right: 0;
  bottom: 0;
  height: calc(var(--mobile-tabbar-height, 54px) + var(--safe-bottom, 0px));
  padding-bottom: var(--safe-bottom, 0px);
  box-sizing: border-box;
  display: grid;
  grid-template-columns: repeat(3, 1fr);
  align-items: center;
  /* 无硬横线、无双层毛玻璃硬叠：底栏柔和融入 76px 滚动边缘画布羽化底纱 */
  background: transparent;
  z-index: 120;
  user-select: none;
  -webkit-tap-highlight-color: transparent;

  &::before {
    content: '';
    position: absolute;
    left: 0;
    right: 0;
    bottom: 0;
    height: calc(
      var(--mobile-tabbar-height, 54px) + var(--safe-bottom, 0px) + 76px
    );
    background: linear-gradient(
      to top,
      var(--m-canvas, #f7f8fa) 44%,
      color-mix(in srgb, var(--m-canvas, #f7f8fa) 72%, transparent) 68%,
      transparent 100%
    );
    pointer-events: none;
    z-index: -1;
  }
}

.tab-btn {
  position: relative;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 3px;
  min-height: 44px;
  height: 100%;
  padding: 4px 0 2px;
  border: none;
  background: transparent;
  /* HIG 无障碍修复：>=11px 且浅/深对比度 6.79:1 / 7.14:1（不再用 opacity:0.44 降淡） */
  color: var(--m-label-muted, #525968);
  font-size: 11px;
  font-weight: 500;
  letter-spacing: 0.01em;
  transition:
    color 0.18s ease,
    transform 0.14s ease;

  .tab-icon {
    width: 22px;
    height: 22px;
    transition: transform 0.2s cubic-bezier(0.22, 1, 0.36, 1);
  }

  &.active {
    color: var(--m-accent, var(--color-primary));
    font-weight: 600;
    .tab-icon {
      transform: translateY(-1px);
    }
  }

  &:active {
    transform: scale(0.92);
  }
}
</style>
