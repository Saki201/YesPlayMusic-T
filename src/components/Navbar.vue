<template>
  <div>
    <nav
      :class="{
        'has-custom-titlebar': enableLinuxTitlebar,
        'has-win-controls': enableWin32Titlebar,
      }"
      data-tauri-drag-region
      @dblclick="onNavDblClick"
    >
      <LinuxTitlebar v-if="enableLinuxTitlebar" />
      <button-icon
        class="fullscreen-button"
        :title="isFullscreen ? '退出全屏 (F11)' : '全屏 (F11)'"
        @click="toggleFullscreen"
      >
        <svg-icon v-if="isFullscreen" icon-class="fullscreen-exit" />
        <svg-icon v-else icon-class="fullscreen" />
      </button-icon>
      <div class="navigation-buttons" data-tauri-drag-region>
        <button-icon @click="go('back')"
          ><svg-icon icon-class="arrow-left"
        /></button-icon>
        <button-icon @click="go('forward')"
          ><svg-icon icon-class="arrow-right"
        /></button-icon>
      </div>
      <div class="navigation-links">
        <router-link
          to="/"
          :class="{ active: $route.name === 'home' }"
          @mousedown.left.prevent.stop="navigatePrimary('/')"
          @click.prevent="navigatePrimary('/')"
          >{{ $t('nav.home') }}</router-link
        >
        <router-link
          to="/explore"
          :class="{ active: $route.name === 'explore' }"
          @mousedown.left.prevent.stop="navigatePrimary('/explore')"
          @click.prevent="navigatePrimary('/explore')"
          >{{ $t('nav.explore') }}</router-link
        >
        <router-link
          to="/library"
          :class="{ active: $route.name === 'library' }"
          @mousedown.left.prevent.stop="navigatePrimary('/library')"
          @click.prevent="navigatePrimary('/library')"
          >{{ $t('nav.library') }}</router-link
        >
      </div>
      <div class="right-part" data-tauri-drag-region>
        <div class="search-box">
          <div class="container" :class="{ active: inputFocus }">
            <svg-icon icon-class="search" />
            <div class="input">
              <input
                ref="searchInput"
                v-model="keywords"
                type="search"
                :placeholder="inputFocus ? '' : $t('nav.search')"
                @keydown.enter="doSearch"
                @focus="inputFocus = true"
                @blur="inputFocus = false"
              />
            </div>
          </div>
        </div>
        <img
          class="avatar"
          :src="avatarUrl"
          loading="lazy"
          @click="showUserProfileMenu"
        />
        <!-- Win11 融合标题栏控制按钮：释放原 32px 顶栏高度，并上报最大化按钮矩形支持 Snap Layouts -->
        <div v-if="enableWin32Titlebar" class="win-controls">
          <div
            class="win-btn minimize codicon codicon-chrome-minimize"
            title="最小化"
            @click="windowMinimize"
          ></div>
          <div
            ref="maxBtn"
            class="win-btn max-restore codicon"
            :class="{
              'codicon-chrome-restore': isMaximized,
              'codicon-chrome-maximize': !isMaximized,
            }"
            :title="isMaximized ? '向下还原' : '最大化'"
            @click="windowMaxRestore"
          ></div>
          <div
            class="win-btn close codicon codicon-chrome-close"
            title="关闭"
            @click="windowClose"
          ></div>
        </div>
      </div>
    </nav>

    <ContextMenu ref="userProfileMenu">
      <div class="item" @click="toSettings">
        <svg-icon icon-class="settings" />
        {{ $t('library.userProfileMenu.settings') }}
      </div>
      <div v-if="!isLooseLoggedIn" class="item" @click="toLogin">
        <svg-icon icon-class="login" />
        {{ $t('login.login') }}
      </div>
      <div v-if="isLooseLoggedIn" class="item" @click="logout">
        <svg-icon icon-class="logout" />
        {{ $t('library.userProfileMenu.logout') }}
      </div>
      <hr />
      <div class="item" @click="toGitHub">
        <svg-icon icon-class="github" />
        {{ $t('nav.github') }}
      </div>
    </ContextMenu>
  </div>
</template>

<script>
import { mapState } from 'vuex';
import { isLooseLoggedIn, doLogout } from '@/utils/auth';
import {
  fullscreenState,
  initFullscreenSync,
  toggleFullscreen as toggleAppFullscreen,
} from '@/utils/fullscreen';

// import icons for win32 title bar
// icons by https://github.com/microsoft/vscode-codicons
import 'vscode-codicons/dist/codicon.css';

import LinuxTitlebar from '@/components/LinuxTitlebar.vue';
import ContextMenu from '@/components/ContextMenu.vue';
import ButtonIcon from '@/components/ButtonIcon.vue';

const electron =
  process.env.IS_ELECTRON === true ? window.require('electron') : null;
const ipcRenderer =
  process.env.IS_ELECTRON === true ? electron.ipcRenderer : null;

export default {
  name: 'Navbar',
  components: {
    LinuxTitlebar,
    ButtonIcon,
    ContextMenu,
  },
  data() {
    return {
      inputFocus: false,
      langs: ['zh-CN', 'zh-TW', 'en', 'tr'],
      keywords: '',
      enableWin32Titlebar: false,
      enableLinuxTitlebar: false,
      isMaximized: false,
    };
  },
  computed: {
    ...mapState(['settings', 'data', 'showLyrics']),
    isFullscreen() {
      return fullscreenState.active;
    },
    isLooseLoggedIn() {
      void this.data?.loginMode;
      return isLooseLoggedIn();
    },
    avatarUrl() {
      return this.data?.user?.avatarUrl && this.isLooseLoggedIn
        ? `${this.data?.user?.avatarUrl}?param=128y128`
        : 'http://s4.music.126.net/style/web2/img/default/default_avatar.jpg?param=60y60';
    },
  },
  watch: {
    showLyrics() {
      requestAnimationFrame(() => this.syncMaxButtonRect());
    },
    isFullscreen() {
      requestAnimationFrame(() => this.syncMaxButtonRect());
    },
  },
  created() {
    initFullscreenSync();
    if (process.platform === 'win32') {
      this.enableWin32Titlebar = true;
      ipcRenderer?.on('isMaximized', (_, value) => {
        this.isMaximized = value;
        this.$nextTick(() => this.syncMaxButtonRect());
      });
    } else if (
      process.platform === 'linux' &&
      this.settings.linuxEnableCustomTitlebar
    ) {
      this.enableLinuxTitlebar = true;
    }
  },
  mounted() {
    if (this.enableWin32Titlebar) {
      this.$nextTick(() => this.syncMaxButtonRect());
      window.addEventListener('resize', this.syncMaxButtonRect);
      document.addEventListener('fullscreenchange', this.syncMaxButtonRect);
    }
  },
  beforeUnmount() {
    window.removeEventListener('resize', this.syncMaxButtonRect);
    document.removeEventListener('fullscreenchange', this.syncMaxButtonRect);
  },
  methods: {
    syncMaxButtonRect() {
      if (!this.enableWin32Titlebar || !ipcRenderer) return;
      const btn = this.$refs.maxBtn;
      if (
        !btn ||
        this.showLyrics ||
        document.fullscreenElement ||
        this.isFullscreen
      ) {
        ipcRenderer.send('setMaxButtonRect', 0, 0, 0, 0);
        return;
      }
      const r = btn.getBoundingClientRect();
      const dpr = window.devicePixelRatio || 1;
      ipcRenderer.send(
        'setMaxButtonRect',
        Math.round(r.left * dpr),
        Math.round(r.top * dpr),
        Math.round(r.width * dpr),
        Math.round(r.height * dpr)
      );
    },
    onNavDblClick(e) {
      if (!this.enableWin32Titlebar) return;
      if (e.target.closest('button, a, input, .avatar, .win-controls')) return;
      this.windowMaxRestore();
    },
    toggleFullscreen() {
      toggleAppFullscreen();
    },
    windowMinimize() {
      ipcRenderer?.send('minimize');
    },
    windowMaxRestore() {
      if (this.isFullscreen) {
        toggleAppFullscreen();
        return;
      }
      ipcRenderer?.send('maximizeOrUnmaximize');
    },
    windowClose() {
      ipcRenderer?.send('close');
    },
    navigatePrimary(path) {
      if (this.$route.path === path && !Object.keys(this.$route.query).length) {
        return;
      }
      this.$router.push(path);
    },
    go(where) {
      if (where === 'back') this.$router.go(-1);
      else this.$router.go(1);
    },
    doSearch() {
      if (!this.keywords) return;
      if (
        this.$route.name === 'search' &&
        this.$route.params.keywords === this.keywords
      ) {
        return;
      }
      this.$router.push({
        name: 'search',
        params: { keywords: this.keywords },
      });
    },
    showUserProfileMenu(e) {
      const rect = e.currentTarget?.getBoundingClientRect?.();
      if (rect) {
        this.$refs.userProfileMenu.openMenu({
          x: Math.round(rect.left),
          y: Math.round(rect.bottom + 8),
          preventDefault() {},
        });
      } else {
        this.$refs.userProfileMenu.openMenu(e);
      }
    },
    logout() {
      if (!confirm('确定要退出登录吗？')) return;
      doLogout();
      this.$router.push({ name: 'home' });
    },
    toSettings() {
      this.$router.push({ name: 'settings' });
    },
    toGitHub() {
      window.open('https://github.com/Saki201/YesPlayMusic-T');
    },
    toLogin() {
      if (process.env.IS_ELECTRON === true) {
        this.$router.push({ name: 'loginAccount' });
      } else {
        this.$router.push({ name: 'login' });
      }
    },
  },
};
</script>

<style lang="scss" scoped>
nav {
  position: fixed;
  top: 0;
  right: 0;
  left: 0;
  display: grid;
  grid-template-columns: 1fr auto 1fr;
  align-items: center;
  height: 64px;
  padding: 0;
  background-color: var(--color-navbar-bg);
  border-bottom: 1px solid rgba(128, 128, 128, 0.08);
  z-index: 100;
  -webkit-app-region: drag;
}

@supports (-moz-appearance: none) {
  nav {
    background-color: var(--color-body-bg);
  }
}

nav.has-custom-titlebar {
  padding-top: 20px;
  -webkit-app-region: no-drag;
}

nav.has-win-controls .right-part {
  padding-right: 0;
}

.win-controls {
  display: flex;
  align-items: center;
  height: 64px;
  margin-left: 14px;
  -webkit-app-region: no-drag;
  --hover: rgba(128, 128, 128, 0.16);
  --active: rgba(128, 128, 128, 0.28);

  .win-btn {
    width: 46px;
    height: 100%;
    display: flex;
    align-items: center;
    justify-content: center;
    font-size: 14px;
    color: var(--color-text);
    transition: background 0.12s;
    user-select: none;

    &:hover {
      background: var(--hover);
    }
    &:active {
      background: var(--active);
    }
    &.close {
      &:hover {
        background: #c42b1c;
        color: #ffffff;
      }
      &:active {
        background: #a52417;
        color: #ffffff;
      }
    }
  }
}

.fullscreen-button {
  position: absolute;
  left: 18px;
  top: 50%;
  transform: translateY(-50%);
  -webkit-app-region: no-drag;
  .svg-icon {
    height: 20px;
    width: 20px;
  }
}

.navigation-buttons {
  justify-self: start;
  display: flex;
  align-items: center;
  padding-left: 10vw;
  .svg-icon {
    height: 24px;
    width: 24px;
  }
  button {
    -webkit-app-region: no-drag;
  }
}
@media (max-width: 1336px) {
  .navigation-buttons {
    padding-left: max(5vw, 68px);
  }
}

.navigation-links {
  justify-self: center;
  display: flex;
  justify-content: center;
  text-transform: uppercase;
  user-select: none;
  a {
    -webkit-app-region: no-drag;
    font-size: 18px;
    font-weight: 700;
    text-decoration: none;
    outline: none;
    border-radius: 6px;
    padding: 6px 10px;
    color: var(--color-text);
    -webkit-user-drag: none;
    margin: {
      right: 12px;
      left: 12px;
    }
    &:hover {
      background: var(--color-secondary-bg-for-transparent);
    }
    &:focus-visible {
      box-shadow: 0 0 0 2px var(--color-primary-bg-for-transparent);
    }
    &:active {
      opacity: 0.78;
    }
  }
  a.active {
    color: var(--color-primary);
  }
}

.search {
  .svg-icon {
    height: 18px;
    width: 18px;
  }
}

.search-box {
  display: flex;
  justify-content: flex-end;
  -webkit-app-region: no-drag;

  .container {
    display: flex;
    align-items: center;
    height: 32px;
    background: var(--color-secondary-bg-for-transparent);
    border-radius: 8px;
    width: clamp(140px, 14vw, 200px);
  }

  .svg-icon {
    height: 15px;
    width: 15px;
    color: var(--color-text);
    opacity: 0.28;
    margin: {
      left: 8px;
      right: 4px;
    }
  }

  input {
    font-size: 16px;
    border: none;
    background: transparent;
    width: 96%;
    font-weight: 600;
    margin-top: -1px;
    color: var(--color-text);
  }

  .active {
    background: var(--color-primary-bg-for-transparent);
    input,
    .svg-icon {
      opacity: 1;
      color: var(--color-primary);
    }
  }
}

[data-theme='dark'] {
  .search-box {
    .active {
      input,
      .svg-icon {
        color: var(--color-text);
      }
    }
  }
}

.right-part {
  justify-self: end;
  display: flex;
  align-items: center;
  justify-content: flex-end;
  padding-right: 10vw;
  .avatar {
    user-select: none;
    height: 30px;
    margin-left: 12px;
    vertical-align: -7px;
    border-radius: 50%;
    cursor: pointer;
    -webkit-app-region: no-drag;
    -webkit-user-drag: none;
    &:hover {
      filter: brightness(80%);
    }
  }
  .search-button {
    display: none;
    -webkit-app-region: no-drag;
  }
}
@media (max-width: 1336px) {
  .right-part {
    padding-right: 5vw;
  }
}
</style>
