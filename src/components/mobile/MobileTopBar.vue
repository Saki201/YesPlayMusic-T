<template>
  <header
    class="mobile-topbar"
    :class="{ 'is-primary': isPrimaryRoute, 'is-secondary': !isPrimaryRoute }"
  >
    <template v-if="isPrimaryRoute">
      <div class="primary-title">{{ primaryTitle }}</div>
      <div class="top-actions">
        <button class="icon-pill" aria-label="搜索" @click="handleOpenSearch">
          <svg
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="2.1"
            stroke-linecap="round"
          >
            <circle cx="11" cy="11" r="7" />
            <path d="m20 20-3.8-3.8" />
          </svg>
        </button>
        <button class="icon-pill" aria-label="设置" @click="goSettings">
          <svg-icon icon-class="settings" />
        </button>
        <button
          class="avatar-btn"
          :aria-label="isLoggedIn ? '账号菜单' : '登录'"
          @click="openAccountSheet"
        >
          <img :src="avatarUrl" alt="" loading="lazy" />
        </button>
      </div>
    </template>

    <template v-else>
      <button class="back-btn" aria-label="返回" @click="goBack">
        <svg
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          stroke-width="2.3"
          stroke-linecap="round"
          stroke-linejoin="round"
        >
          <path d="M15 18l-6-6 6-6" />
        </svg>
      </button>
      <div class="secondary-title">{{ secondaryTitle }}</div>
      <div class="secondary-right">
        <button
          v-if="showSecondarySearch"
          class="icon-pill subtle"
          aria-label="搜索"
          @click="handleOpenSearch"
        >
          <svg
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="2.1"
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
        <img :src="avatarUrl" loading="lazy" />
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
import { openMobileSearch, triggerHaptic } from '@/utils/mobile';
import ContextMenu from '@/components/ContextMenu.vue';

export default {
  name: 'MobileTopBar',
  components: { ContextMenu },
  computed: {
    ...mapState(['data']),
    isPrimaryRoute() {
      return ['home', 'explore', 'library'].includes(this.$route.name);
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
      const map = {
        home: '现在就听',
        explore: '发现',
        library: '音乐库',
      };
      return map[this.$route.name] || 'YesPlayMusic';
    },
    secondaryTitle() {
      const name = this.$route.name;
      if (name === 'search' || name === 'searchType') {
        return this.$route.params?.keywords
          ? `搜索 · ${this.$route.params.keywords}`
          : '搜索';
      }
      const map = {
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
      };
      return map[name] || '';
    },
    showSecondarySearch() {
      return !['settings', 'login', 'loginAccount', 'loginUsername'].includes(
        this.$route.name
      );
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
    goBack() {
      triggerHaptic('light');
      if (window.history.length > 1) {
        this.$router.back();
      } else {
        this.$router.push('/');
      }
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
  height: calc(var(--mobile-navbar-height, 56px) + var(--safe-top, 0px));
  padding: var(--safe-top, 0px) 14px 0 16px;
  box-sizing: border-box;
  display: flex;
  align-items: center;
  justify-content: space-between;
  background: var(--color-navbar-bg);
  backdrop-filter: saturate(190%) blur(24px);
  border-bottom: 0.5px solid rgba(128, 128, 128, 0.12);
  user-select: none;
  -webkit-tap-highlight-color: transparent;

  &.is-secondary {
    padding-left: 6px;
    padding-right: 10px;
  }
}

.primary-title {
  font-size: 24px;
  font-weight: 800;
  letter-spacing: -0.025em;
  color: var(--color-text);
  line-height: 1.1;
}

.top-actions {
  display: flex;
  align-items: center;
  gap: 8px;
}

.icon-pill {
  width: 36px;
  height: 36px;
  border-radius: 50%;
  border: none;
  background: var(--color-secondary-bg-for-transparent);
  color: var(--color-text);
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 0;
  transition:
    transform 0.14s ease,
    opacity 0.14s ease;

  svg,
  .svg-icon {
    width: 18px;
    height: 18px;
  }

  &.subtle {
    background: transparent;
  }

  &:active {
    transform: scale(0.9);
    opacity: 0.72;
  }
}

.avatar-btn {
  width: 34px;
  height: 34px;
  border-radius: 50%;
  padding: 0;
  border: 1.5px solid rgba(128, 128, 128, 0.2);
  overflow: hidden;
  background: var(--color-secondary-bg);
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
  width: 40px;
  height: 40px;
  border-radius: 50%;
  border: none;
  background: transparent;
  color: var(--color-text);
  display: flex;
  align-items: center;
  justify-content: center;
  padding: 0;
  flex-shrink: 0;

  svg {
    width: 24px;
    height: 24px;
  }

  &:active {
    background: var(--color-secondary-bg-for-transparent);
    transform: scale(0.92);
  }
}

.secondary-title {
  flex: 1;
  min-width: 0;
  text-align: center;
  font-size: 16.5px;
  font-weight: 700;
  color: var(--color-text);
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
  padding: 0 6px;
}

.secondary-right {
  width: 40px;
  height: 40px;
  display: flex;
  align-items: center;
  justify-content: center;
  flex-shrink: 0;
}
</style>
