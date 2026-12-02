import { createI18n } from 'vue-i18n';
import store from '@/store';

import en from './lang/en.js';
import zhCN from './lang/zh-CN.js';
import zhTW from './lang/zh-TW.js';
import tr from './lang/tr.js';

const i18n = createI18n({
  legacy: true,
  globalInjection: true,
  locale: store.state.settings.lang || 'zh-CN',
  fallbackLocale: 'en',
  messages: {
    en,
    'zh-CN': zhCN,
    'zh-TW': zhTW,
    tr,
  },
  silentTranslationWarn: true,
  silentFallbackWarn: true,
});

// 兼容原有 JS 模块直接调用 locale.t(...) / locale.locale 的写法
i18n.t = (...args) => i18n.global.t(...args);
Object.defineProperty(i18n, 'locale', {
  get: () => i18n.global.locale,
  set: val => {
    i18n.global.locale = val;
  },
  configurable: true,
});

export default i18n;
