import store from '@/store';
import { authGetSession } from '@/api/lastfm';

const player = store.state.player;

export function ipcRenderer(vueInstance) {
  const self = vueInstance;
  // 添加专有的类名
  document.body.setAttribute('data-electron', 'yes');
  document.body.setAttribute(
    'data-electron-os',
    window.require('os').platform()
  );
  // ipc message channel
  const electron = window.require('electron');
  const ipcRenderer = electron.ipcRenderer;

  // listens to the main process 'changeRouteTo' event and changes the route from
  // inside this Vue instance, according to what path the main process requires.
  // responds to Menu click() events at the main process and changes the route accordingly.

  ipcRenderer.on('changeRouteTo', (event, path) => {
    self.$router.push(path);
    if (store.state.showLyrics) {
      store.commit('toggleLyrics');
    }
  });

  // 任务栏缩略图悬停/激活：主进程 show 窗口后通知打开播放/歌词页
  ipcRenderer.on('openLyrics', () => {
    store.commit('setShowLyrics', true);
  });

  ipcRenderer.on('search', () => {
    if (self.$refs.navbar?.$refs?.searchInput) {
      self.$refs.navbar.$refs.searchInput.focus();
      self.$refs.navbar.inputFocus = true;
    }
  });

  ipcRenderer.on('play', () => {
    player.playOrPause();
  });

  // 统一强类型媒体控制事件（SMTC / 任务栏缩略图按钮 / 桌面歌词共用，彻底取代 Rust win.eval）
  ipcRenderer.on('media-control', (_event, payload) => {
    const action = typeof payload === 'string' ? payload : payload?.action;
    if (!action) return;
    if (action === 'play') {
      if (!player.playing) player.play();
    } else if (action === 'pause') {
      if (player.playing) player.pause();
    } else if (action === 'toggle') {
      player.playOrPause();
    } else if (action === 'next') {
      if (player.isPersonalFM) player.playNextFMTrack();
      else player.playNextTrack();
    } else if (action === 'previous') {
      player.playPrevTrack();
    } else if (action === 'like') {
      if (player.currentTrack?.id) {
        store.dispatch('likeATrack', player.currentTrack.id);
      }
    } else if (action === 'seek' && typeof payload?.position === 'number') {
      player.progress = payload.position;
    }
  });

  ipcRenderer.on('next', () => {
    if (player.isPersonalFM) {
      player.playNextFMTrack();
    } else {
      player.playNextTrack();
    }
  });

  ipcRenderer.on('previous', () => {
    player.playPrevTrack();
  });

  ipcRenderer.on('increaseVolume', () => {
    if (player.volume + 0.1 >= 1) {
      return (player.volume = 1);
    }
    player.volume += 0.1;
  });

  ipcRenderer.on('decreaseVolume', () => {
    if (player.volume - 0.1 <= 0) {
      return (player.volume = 0);
    }
    player.volume -= 0.1;
  });

  ipcRenderer.on('like', () => {
    store.dispatch('likeATrack', player.currentTrack.id);
  });

  ipcRenderer.on('repeat', () => {
    player.switchRepeatMode();
  });

  ipcRenderer.on('shuffle', () => {
    player.switchShuffle();
  });

  ipcRenderer.on('routerGo', (event, where) => {
    self.$refs.navbar?.go?.(where);
  });

  ipcRenderer.on('nextUp', () => {
    self.$refs.player?.goToNextTracksPage?.();
  });

  ipcRenderer.on('rememberCloseAppOption', (event, value) => {
    store.commit('updateSettings', {
      key: 'closeAppOption',
      value,
    });
  });

  ipcRenderer.on('setPosition', (event, position) => {
    player._howler.seek(position);
  });

  // 应用内桌面歌词快捷键分发（全局快捷键由 Rust 直接处理）
  ipcRenderer.on('toggleOsdLyrics', () => {
    ipcRenderer.send('osdToggle');
  });
  ipcRenderer.on('toggleOsdLock', () => {
    ipcRenderer
      .invoke('osdGetConfig')
      .then(cfg => {
        ipcRenderer.send('osdLock', !(cfg && cfg.locked));
      })
      .catch(() => {});
  });

  // Tauri 本地 127.0.0.1:27232/lastfm/callback 回调 token 自动完成授权
  ipcRenderer.on('lastfm-callback', (event, token) => {
    if (!token) return;
    authGetSession(token)
      .then(res => {
        const session = res?.data?.session;
        if (session && session.key) {
          localStorage.setItem('lastfm', JSON.stringify(session));
          store.commit('updateLastfm', session);
          store.dispatch('showToast', `Last.fm 已连接：${session.name}`);
        } else {
          store.dispatch('showToast', 'Last.fm 授权失败，请重试');
        }
      })
      .catch(() => {
        store.dispatch('showToast', 'Last.fm 授权请求失败');
      });
  });
}
