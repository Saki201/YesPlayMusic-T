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
      <span class="active-dot" aria-hidden="true"></span>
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
      <span class="active-dot" aria-hidden="true"></span>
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
      <span class="active-dot" aria-hidden="true"></span>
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
  background: var(--m-glass-bg, var(--color-navbar-bg));
  backdrop-filter: saturate(200%) blur(28px);
  border-top: 0.5px solid var(--m-hairline, rgba(128, 128, 128, 0.14));
  box-shadow: inset 0 0.5px 0 var(--m-glass-highlight, transparent);
  z-index: 120;
  user-select: none;
  -webkit-tap-highlight-color: transparent;
}

.tab-btn {
  position: relative;
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 3px;
  height: 100%;
  padding: 4px;
  border: none;
  background: transparent;
  color: var(--color-text);
  opacity: 0.44;
  font-size: 10px;
  font-weight: 600;
  letter-spacing: 0.01em;
  transition:
    opacity 0.18s ease,
    color 0.18s ease,
    transform 0.14s ease;

  .tab-icon {
    width: 21px;
    height: 21px;
  }

  .active-dot {
    width: 4px;
    height: 4px;
    border-radius: 50%;
    background: var(--m-accent, var(--color-primary));
    opacity: 0;
    transform: scale(0.4);
    transition:
      opacity 0.2s ease,
      transform 0.22s cubic-bezier(0.22, 1, 0.36, 1);
  }

  &.active {
    opacity: 1;
    color: var(--m-accent, var(--color-primary));
    .active-dot {
      opacity: 1;
      transform: scale(1);
    }
  }

  &:active {
    transform: scale(0.92);
  }
}
</style>
