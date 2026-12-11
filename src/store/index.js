import { createStore } from 'vuex';
import state from './state';
import mutations from './mutations';
import actions from './actions';
import { changeAppearance } from '@/utils/common';
import Player from '@/utils/Player';
// vuex 自定义插件
import saveToLocalStorage from './plugins/localStorage';
import { getSendSettingsPlugin } from './plugins/sendSettings';

let plugins = [saveToLocalStorage];
if (process.env.IS_ELECTRON === true) {
  let sendSettings = getSendSettingsPlugin();
  plugins.push(sendSettings);
}

const store = createStore({
  state,
  mutations,
  actions,
  plugins,
});

if ([undefined, null].includes(store.state.settings.lang)) {
  const defaultLang = 'en';
  const langMapper = new Map()
    .set('zh', 'zh-CN')
    .set('zh-TW', 'zh-TW')
    .set('en', 'en')
    .set('tr', 'tr');
  store.state.settings.lang =
    langMapper.get(
      langMapper.has(navigator.language)
        ? navigator.language
        : navigator.language.slice(0, 2)
    ) || defaultLang;
  localStorage.setItem('settings', JSON.stringify(store.state.settings));
}

changeAppearance(
  store.state.settings.appearance,
  store.state.settings.windowBackdrop
);

window
  .matchMedia('(prefers-color-scheme: dark)')
  .addEventListener('change', () => {
    if (store.state.settings.appearance === 'auto') {
      changeAppearance(
        store.state.settings.appearance,
        store.state.settings.windowBackdrop
      );
    }
  });

const PLAYER_SKIP_SAVE_KEYS = new Set([
  '_howler',
  '_loadedTrack',
  'createdBlobRecords',
  '_volume',
  '_outgoingHowler',
  '_pendingHowler',
  '_pendingBlobUrl',
  '_pendingContext',
  '_loadWatchdog',
  '_loading',
  '_pendingTrackId',
  '_loadingStage',
  '_switchSeq',
  '_consecutiveFailures',
  '_playing',
  '_progress',
  '_personalFMLoading',
  '_personalFMNextLoading',
  '_audioSourceMeta',
  '_trackQualityOverride',
  '_currentPlayContext',
  '_playRequestSeq',
  '_preloadedTrack',
  '_preloadSeq',
  '_preloadAttemptedKey',
  '_metaPrewarmKey',
  '_metaPrewarmPromise',
  '_seekGraceUntil',
  '_lastExplicitSeekGrace',
  '_lastAndroidForcedSeekGrace',
  '_lastScrobbledKey',
  '_startedPlayKey',
  '_lastNotifiedTrackKey',
  '_crossfadeTriggeredId',
  '_gaplessTimer',
  '_gaplessTriggeredKey',
  '_sleepFadeOrigVolume',
  '_sleepTimer',
  '_lastIpcPlaying',
  '_lastIpcLiked',
]);

let playerSaveTimer = null;
let volumeSaveTimer = null;
const rawPlayer = new Player();
const flushPlayerSave = () => {
  if (playerSaveTimer) {
    clearTimeout(playerSaveTimer);
    playerSaveTimer = null;
  }
  clearTimeout(volumeSaveTimer);
  volumeSaveTimer = null;
  rawPlayer.saveSelfToLocalStorage();
  try {
    localStorage.setItem('playerCurrentTrackTime', rawPlayer._progress ?? 0);
  } catch (e) {
    /* ignore */
  }
};
if (typeof window !== 'undefined') {
  window.addEventListener('beforeunload', () => {
    flushPlayerSave();
    rawPlayer.flushScrobbleBeforeUnload();
  });
}

const proxiedPlayer = new Proxy(rawPlayer, {
  set(target, prop, val, receiver) {
    const ok = Reflect.set(target, prop, val, receiver);
    if (
      prop === '_howler' ||
      prop === '_outgoingHowler' ||
      prop === '_pendingHowler'
    ) {
      return ok;
    }
    if (prop === '_volume') {
      clearTimeout(volumeSaveTimer);
      volumeSaveTimer = setTimeout(flushPlayerSave, 600);
    } else if (!PLAYER_SKIP_SAVE_KEYS.has(prop)) {
      if (!playerSaveTimer) {
        playerSaveTimer = setTimeout(flushPlayerSave, 1000);
      }
    }
    if (prop === '_playing' || prop === '_currentTrack' || prop === 'playing') {
      target.sendSelfToIpcMain();
    }
    return ok;
  },
});

// 先挂入 Vuex 响应式 state，再通过响应式代理调用 init()，
// 确保所有定时器与 Howler 回调内的 this 都指向 Vue 3 响应式代理
store.state.player = proxiedPlayer;
window.yesplaymusic = { player: store.state.player };
store.state.player.init();

export { store as default };
