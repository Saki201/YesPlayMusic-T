import { createStore } from 'vuex';
import state from './state';
import mutations from './mutations';
import actions from './actions';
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

// 启动重试时重新创建会话及定时器作用域，旧回调只持有已释放的实例。
export function ensurePlayer() {
  if (!store.state.player || store.state.player.disposed) {
    store.state.player = new Player();
    window.yesplaymusic ??= {};
    window.yesplaymusic.player = store.state.player;
  }
  return store.state.player;
}

ensurePlayer();

export { store as default };
