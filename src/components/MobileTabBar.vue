<template>
  <nav v-if="visible" class="mobile-tabbar" aria-label="主导航">
    <button
      class="tab-btn"
      :class="{ active: $route.name === 'home' }"
      @click="go('/')"
    >
      <svg viewBox="0 0 24 24" class="tab-icon" fill="currentColor">
        <path d="M10 20v-6h4v6h5v-8h3L12 3 2 12h3v8z" />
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
          d="M12 2a10 10 0 1 0 10 10A10 10 0 0 0 12 2zm2.19 12.19L6 18l3.81-8.19L18 6l-3.81 8.19zM12 10.9a1.1 1.1 0 1 0 1.1 1.1 1.1 1.1 0 0 0-1.1-1.1z"
        />
      </svg>
      <span>{{ $t('nav.explore') }}</span>
    </button>
    <button
      class="tab-btn"
      :class="{ active: $route.name === 'library' }"
      @click="goLibrary"
    >
      <svg viewBox="0 0 24 24" class="tab-icon" fill="currentColor">
        <path
          d="M12 3v10.55A4 4 0 1 0 14 17V7h4V3h-6zM10 19a2 2 0 1 1 2-2 2 2 0 0 1-2 2z"
        />
      </svg>
      <span>{{ $t('nav.library') }}</span>
    </button>
    <button
      class="tab-btn"
      :class="{ active: $route.name === 'settings' }"
      @click="go('/settings')"
    >
      <svg-icon icon-class="settings" class="tab-icon" />
      <span>设置</span>
    </button>
  </nav>
</template>

<script>
import { isLooseLoggedIn } from '@/utils/auth';
import { mobileState } from '@/utils/mobile';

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
  },
  methods: {
    go(path) {
      if (this.$route.path === path && !Object.keys(this.$route.query).length) {
        return;
      }
      this.$router.push(path);
    },
    goLibrary() {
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
  grid-template-columns: repeat(4, 1fr);
  align-items: center;
  background: var(--color-navbar-bg);
  backdrop-filter: saturate(180%) blur(22px);
  border-top: 1px solid rgba(128, 128, 128, 0.14);
  z-index: 120;
  user-select: none;
  -webkit-tap-highlight-color: transparent;
}

.tab-btn {
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 3px;
  height: 100%;
  padding: 6px 4px;
  color: var(--color-text);
  opacity: 0.6;
  font-size: 11px;
  font-weight: 600;
  transition:
    opacity 0.15s ease,
    color 0.15s ease;

  .tab-icon {
    width: 21px;
    height: 21px;
  }

  &.active {
    opacity: 1;
    color: var(--color-primary);
  }
}
</style>
