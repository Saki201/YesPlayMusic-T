<template>
  <nav v-if="visible" class="mobile-tabbar" aria-label="主导航">
    <button
      class="tab-btn"
      :class="{ active: $route.name === 'home' }"
      @click="go('/')"
    >
      <span class="tab-icon-wrap">
        <svg viewBox="0 0 24 24" class="tab-icon" fill="currentColor">
          <path
            d="M12 3.2 3.6 10a1 1 0 0 0 .63 1.78H6v7.72A1.5 1.5 0 0 0 7.5 21h3a1 1 0 0 0 1-1v-4.5a.5.5 0 0 1 .5-.5h0a.5.5 0 0 1 .5.5V20a1 1 0 0 0 1 1h3a1.5 1.5 0 0 0 1.5-1.5v-7.72h1.77a1 1 0 0 0 .63-1.78L12 3.2z"
          />
        </svg>
      </span>
      <span>{{ $t('nav.home') }}</span>
    </button>
    <button
      class="tab-btn"
      :class="{ active: $route.name === 'explore' }"
      @click="go('/explore')"
    >
      <span class="tab-icon-wrap">
        <svg viewBox="0 0 24 24" class="tab-icon" fill="currentColor">
          <path
            d="M12 2a10 10 0 1 0 10 10A10 10 0 0 0 12 2zm3.94 6.06-2.12 5.3a2 2 0 0 1-1.12 1.12l-5.3 2.12a.5.5 0 0 1-.64-.64l2.12-5.3a2 2 0 0 1 1.12-1.12l5.3-2.12a.5.5 0 0 1 .64.64zM12 10.9a1.1 1.1 0 1 0 1.1 1.1 1.1 1.1 0 0 0-1.1-1.1z"
          />
        </svg>
      </span>
      <span>{{ $t('nav.explore') }}</span>
    </button>
    <button
      class="tab-btn"
      :class="{ active: isLibraryActive }"
      @click="goLibrary"
    >
      <span class="tab-icon-wrap">
        <svg viewBox="0 0 24 24" class="tab-icon" fill="currentColor">
          <path
            d="M4 6a2 2 0 0 1 2-2h12a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2V6zm10.5 2.5v5.66a2.35 2.35 0 1 0 1.5 2.19V10.5h2v-2h-3.5zM8 10h4v1.6H8V10zm0 3.2h3.2v1.6H8v-1.6z"
          />
        </svg>
      </span>
      <span>{{ $t('nav.library') }}</span>
    </button>
  </nav>
</template>

<script>
import { isLooseLoggedIn } from '@/utils/auth';
import { mobileState, triggerHaptic } from '@/utils/mobile';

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
  height: calc(var(--mobile-tabbar-height, 56px) + var(--safe-bottom, 0px));
  padding-bottom: var(--safe-bottom, 0px);
  box-sizing: border-box;
  display: grid;
  grid-template-columns: repeat(3, 1fr);
  align-items: center;
  background: var(--color-navbar-bg);
  backdrop-filter: saturate(190%) blur(26px);
  border-top: 0.5px solid rgba(128, 128, 128, 0.14);
  z-index: 120;
  user-select: none;
  -webkit-tap-highlight-color: transparent;
}

.tab-btn {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 2px;
  height: 100%;
  padding: 5px 4px;
  border: none;
  background: transparent;
  color: var(--color-text);
  opacity: 0.54;
  font-size: 10.5px;
  font-weight: 600;
  transition:
    opacity 0.16s ease,
    color 0.16s ease,
    transform 0.14s ease;

  .tab-icon-wrap {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 44px;
    height: 26px;
    border-radius: 999px;
    transition: background-color 0.18s ease;
  }

  .tab-icon {
    width: 21px;
    height: 21px;
  }

  &.active {
    opacity: 1;
    color: var(--color-primary);
    .tab-icon-wrap {
      background: var(--color-primary-bg-for-transparent);
    }
  }

  &:active {
    transform: scale(0.93);
  }
}
</style>
