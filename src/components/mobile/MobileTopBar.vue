<template>
  <header
    class="mobile-topbar"
    :class="{
      'is-primary': isPrimaryRoute,
      'is-secondary': !isPrimaryRoute,
      'is-immersive': isImmersive && !isScrolled,
      'is-hero-light': isImmersive && !isScrolled && isHeroLight,
    }"
  >
    <template v-if="isPrimaryRoute">
      <div class="primary-title">{{ primaryTitle }}</div>
      <div class="top-actions">
        <button class="icon-btn" aria-label="搜索" @click="handleOpenSearch">
          <svg
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="2"
            stroke-linecap="round"
          >
            <circle cx="11" cy="11" r="7" />
            <path d="m20 20-3.8-3.8" />
          </svg>
        </button>
        <button
          class="avatar-btn"
          :aria-label="isLoggedIn ? '账号菜单' : '登录'"
          @click="openAccountSheet"
        >
          <img decoding="async" :src="avatarUrl" alt="" loading="lazy" />
        </button>
      </div>
    </template>

    <template v-else>
      <button class="back-btn" aria-label="返回" @click="goBack">
        <svg
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          stroke-width="2.2"
          stroke-linecap="round"
          stroke-linejoin="round"
        >
          <path d="M15 18l-6-6 6-6" />
        </svg>
      </button>
      <div
        class="secondary-title"
        :class="{ hidden: isImmersive && !isScrolled }"
      >
        <MobileMarquee
          :text="secondaryTitle"
          :speed="28"
          :active="!(isImmersive && !isScrolled)"
        />
      </div>
      <div class="secondary-right">
        <button
          v-if="showSecondarySearch"
          class="icon-btn"
          aria-label="搜索"
          @click="handleOpenSearch"
        >
          <svg
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="2"
            stroke-linecap="round"
          >
            <circle cx="11" cy="11" r="7" />
            <path d="m20 20-3.8-3.8" />
          </svg>
        </button>
      </div>
    </template>

    <ContextMenu ref="accountMenu">
      <div v-if="isLoggedIn" class="item-info">
        <img decoding="async" :src="avatarUrl" loading="lazy" />
        <div class="info">
          <div class="title">{{ data?.user?.nickname || '网易云用户' }}</div>
          <div class="subtitle">
            {{ data?.user?.vipType ? '黑胶 VIP' : '已登录账号' }}
          </div>
        </div>
      </div>
      <hr v-if="isLoggedIn" />
      <div class="item" @click="goSettings">
        <svg-icon icon-class="settings" />
        应用设置
      </div>
      <div v-if="isTauri" class="item" @click="openDownloads">
        <svg-icon icon-class="arrow-down" />
        下载管理
        <span v-if="downloadActiveCount > 0" class="menu-dl-badge">{{
          downloadActiveCount
        }}</span>
      </div>
      <div v-if="!isLoggedIn" class="item" @click="goLogin">
        <svg-icon icon-class="login" />
        登录网易云账号
      </div>
      <div v-if="isLoggedIn" class="item danger" @click="handleLogout">
        <svg-icon icon-class="logout" />
        退出登录
      </div>
      <hr />
      <div class="item" @click="openGithub">
        <svg-icon icon-class="github" />
        项目主页 (GitHub)
      </div>
    </ContextMenu>
  </header>
</template>

<script>
import { mapState } from 'vuex';
import { isLooseLoggedIn, doLogout } from '@/utils/auth';
import {
  goBackMobile,
  mobileState,
  openMobileSearch,
  triggerHaptic,
} from '@/utils/mobile';
import ContextMenu from '@/components/ContextMenu.vue';
import MobileMarquee from '@/components/mobile/MobileMarquee.vue';

export default {
  name: 'MobileTopBar',
  components: { ContextMenu, MobileMarquee },
  computed: {
    ...mapState(['data', 'downloadState']),
    isTauri() {
      return process.env.IS_TAURI === true;
    },
    downloadActiveCount() {
      return this.downloadState?.summary?.active || 0;
    },
    isPrimaryRoute() {
      return ['home', 'explore', 'library'].includes(this.$route.name);
    },
    isImmersive() {
      return !this.isPrimaryRoute && mobileState.header.immersive;
    },
    isScrolled() {
      return mobileState.header.scrolled;
    },
    isHeroLight() {
      return mobileState.header.lightOnHero;
    },
    isLoggedIn() {
      void this.data?.loginMode;
      return isLooseLoggedIn();
    },
    avatarUrl() {
      return this.data?.user?.avatarUrl && this.isLoggedIn
        ? `${this.data.user.avatarUrl.replace(/^http:/, 'https:')}?param=128y128`
        : 'https://s4.music.126.net/style/web2/img/default/default_avatar.jpg?param=80y80';
    },
    primaryTitle() {
      return (
        {
          home: '首页',
          explore: '发现',
          library: '音乐库',
        }[this.$route.name] || 'YesPlayMusic'
      );
    },
    secondaryTitle() {
      if (mobileState.header.title) return mobileState.header.title;
      const name = this.$route.name;
      if (name === 'search' || name === 'searchType') {
        return '搜索';
      }
      return (
        {
          settings: '设置',
          playlist: '歌单',
          likedSongs: '我喜欢的音乐',
          album: '专辑',
          artist: '艺人',
          artistMV: '艺人 MV',
          dailySongs: '每日推荐',
          newAlbum: '新专速递',
          next: '播放队列',
          mv: 'MV',
          login: '登录',
          loginAccount: '登录网易云',
          loginUsername: '搜索账号',
        }[name] || ''
      );
    },
    showSecondarySearch() {
      return ![
        'settings',
        'search',
        'searchType',
        'login',
        'loginAccount',
        'loginUsername',
      ].includes(this.$route.name);
    },
  },
  methods: {
    handleOpenSearch() {
      triggerHaptic('light');
      openMobileSearch();
    },
    goSettings() {
      triggerHaptic('light');
      if (this.$route.name !== 'settings') {
        this.$router.push({ name: 'settings' });
      }
    },
    openDownloads() {
      triggerHaptic('light');
      this.$store.commit('setShowDownloadDrawer', true);
    },
    goBack() {
      triggerHaptic('light');
      goBackMobile(this.$store, this.$router);
    },
    openAccountSheet(e) {
      triggerHaptic('light');
      this.$refs.accountMenu?.openMenu(e);
    },
    goLogin() {
      this.$router.push({ name: 'loginAccount' });
    },
    handleLogout() {
      if (!confirm('确定要退出登录吗？')) return;
      doLogout();
      this.$router.push({ name: 'home' });
    },
    openGithub() {
      window.open('https://github.com/Saki201/YesPlayMusic-T');
    },
  },
};
</script>

<style lang="scss" scoped>
.mobile-topbar {
  position: fixed;
  top: 0;
  left: 0;
  right: 0;
  z-index: 120;
  height: calc(var(--mobile-navbar-height, 54px) + var(--safe-top, 0px));
  padding: var(--safe-top, 0px) 16px 0 18px;
  box-sizing: border-box;
  display: flex;
  align-items: center;
  justify-content: space-between;
  background: color-mix(in srgb, var(--m-canvas, #f7f8fa) 84%, transparent);
  -webkit-backdrop-filter: saturate(180%) blur(24px);
  backdrop-filter: saturate(180%) blur(24px);
  border-bottom: 0.5px solid transparent;
  color: var(--m-ink, var(--color-text));
  user-select: none;
  -webkit-tap-highlight-color: transparent;
  transition:
    background-color 0.24s ease,
    border-color 0.24s ease;

  &.is-secondary {
    padding-left: 8px;
    padding-right: 10px;
    border-bottom-color: var(--m-hairline);
  }

  &.is-immersive {
    background: transparent;
    -webkit-backdrop-filter: none;
    backdrop-filter: none;
    border-bottom-color: transparent;

    .back-btn,
    .icon-btn {
      width: 40px;
      height: 40px;
      background: var(--m-glass-bg);
      -webkit-backdrop-filter: saturate(180%) blur(18px);
      backdrop-filter: saturate(180%) blur(18px);
      border: 0.5px solid var(--m-glass-border);
      box-shadow: inset 0 0.5px 0 var(--m-glass-highlight);
    }
  }

  &.is-hero-light {
    .back-btn,
    .icon-btn {
      background: rgba(16, 18, 24, 0.36);
      border-color: rgba(255, 255, 255, 0.18);
      box-shadow: inset 0 0.5px 0 rgba(255, 255, 255, 0.22);
      color: #ffffff;
    }
  }
}

.primary-title {
  font-size: 27px;
  font-weight: 700;
  letter-spacing: -0.025em;
  line-height: 1.12;
}

.top-actions {
  display: flex;
  align-items: center;
  gap: 2px;
}

.icon-btn {
  width: 44px;
  height: 44px;
  border-radius: 50%;
  border: none;
  background: transparent;
  color: inherit;
  opacity: 0.86;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 0;
  transition:
    transform 0.14s ease,
    opacity 0.14s ease,
    background-color 0.2s ease;

  svg,
  .svg-icon {
    width: 20px;
    height: 20px;
  }

  &:active {
    transform: scale(0.9);
    opacity: 0.6;
  }
}

.avatar-btn {
  width: 32px;
  height: 32px;
  margin-left: 4px;
  border-radius: 50%;
  padding: 0;
  border: 0.5px solid var(--m-cover-rim, rgba(128, 128, 128, 0.2));
  overflow: hidden;
  background: var(--m-surface-muted);
  transition: transform 0.14s ease;

  img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }

  &:active {
    transform: scale(0.92);
  }
}

.back-btn {
  width: 44px;
  height: 44px;
  border-radius: 50%;
  border: none;
  background: transparent;
  color: inherit;
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 0;
  flex-shrink: 0;
  transition:
    transform 0.14s ease,
    background-color 0.2s ease;

  svg {
    width: 23px;
    height: 23px;
  }

  &:active {
    transform: scale(0.9);
  }
}

.secondary-title {
  flex: 1;
  min-width: 0;
  text-align: center;
  font-size: 16px;
  font-weight: 700;
  letter-spacing: -0.01em;
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  padding: 0 8px;
  transition: opacity 0.22s ease;

  &.hidden {
    opacity: 0;
    pointer-events: none;
  }
}

.secondary-right {
  width: 38px;
  height: 38px;
  display: flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
}
</style>
