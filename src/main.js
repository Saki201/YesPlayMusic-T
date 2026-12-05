// Tauri 桥接层必须最先执行（在任何模块级 window.require('electron') 之前）
import '@/utils/tauriBridge';
import { createApp } from 'vue';
import App from './App.vue';
import router from './router';
import store from './store';
import i18n from '@/locale';
import { registerSvgIcons } from '@/assets/icons';
import filters from '@/utils/filters';
import { dailyTask } from '@/utils/common';
import { initMobileBridge } from '@/utils/mobile';
import '@/assets/css/global.scss';
import '@/assets/css/mobile.scss';
import NProgress from 'nprogress';
import '@/assets/css/nprogress.css';

window.resetApp = () => {
  localStorage.clear();
  indexedDB.deleteDatabase('yesplaymusic');
  document.cookie.split(';').forEach(function (c) {
    document.cookie = c
      .replace(/^ +/, '')
      .replace(/=.*/, '=;expires=' + new Date().toUTCString() + ';path=/');
  });
  return '已重置应用，请刷新页面（按Ctrl/Command + R）';
};
console.log(
  '如出现问题，可尝试在本页输入 %cresetApp()%c 然后按回车重置应用。',
  'background: #eaeffd;color:#335eea;padding: 4px 6px;border-radius:3px;',
  'background:unset;color:unset;'
);

NProgress.configure({ showSpinner: false, trickleSpeed: 100 });
dailyTask();

// 供任务栏等主进程 eval 打开歌词页（Player 会覆盖 window.yesplaymusic）
window.__YPM_STORE__ = store;

const app = createApp(App);

registerSvgIcons(app);
app.config.globalProperties.$filters = filters;
app.config.globalProperties.$copyText = async text => {
  const str = String(text ?? '');
  if (navigator.clipboard && navigator.clipboard.writeText) {
    await navigator.clipboard.writeText(str);
    return str;
  }
  const textarea = document.createElement('textarea');
  textarea.value = str;
  textarea.style.cssText = 'position:fixed;opacity:0;pointer-events:none;';
  document.body.appendChild(textarea);
  textarea.select();
  try {
    document.execCommand('copy');
  } finally {
    document.body.removeChild(textarea);
  }
  return str;
};

app.use(store);
app.use(router);
app.use(i18n);
initMobileBridge(store, router);
app.mount('#app');
