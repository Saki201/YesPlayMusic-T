import router from '@/router';
import store from '@/store';
import { doLogout, getCookie } from '@/utils/auth';
import axios from 'axios';

let baseURL = '';
// Web 和 Electron 跑在不同端口避免同时启动时冲突
if (process.env.IS_ELECTRON) {
  if (process.env.NODE_ENV === 'production') {
    baseURL = process.env.VUE_APP_ELECTRON_API_URL;
  } else {
    baseURL = process.env.VUE_APP_ELECTRON_API_URL_DEV;
  }
} else {
  baseURL = process.env.VUE_APP_NETEASE_API_URL;
}

if (process.env.IS_TAURI && !baseURL) {
  baseURL = '/api';
}

const service = axios.create({
  baseURL,
  withCredentials: true,
  timeout: 15000,
});

let handlingAuthExpired = false;

service.interceptors.request.use(function (config) {
  if (!config.params) config.params = {};
  if (baseURL.length) {
    const musicU = getCookie('MUSIC_U');
    if (baseURL[0] !== '/' && !process.env.IS_ELECTRON && musicU) {
      config.params.cookie = `MUSIC_U=${musicU};`;
    }
  } else {
    console.error("You must set up the baseURL in the service's config");
  }

  if (!process.env.IS_ELECTRON && !config.url.includes('/login')) {
    config.params.realIP = '211.161.244.70';
  }

  const settings = store.state.settings;
  const enableRealIP = settings.enableRealIP;
  const realIP = settings.realIP;
  if (process.env.VUE_APP_REAL_IP) {
    config.params.realIP = process.env.VUE_APP_REAL_IP;
  } else if (enableRealIP) {
    config.params.realIP = realIP;
  }

  const proxy = settings.proxyConfig || {};
  if (
    ['HTTP', 'HTTPS'].includes(proxy.protocol) &&
    proxy.server &&
    proxy.port
  ) {
    config.params.proxy = `${proxy.protocol}://${proxy.server}:${proxy.port}`;
  }

  return config;
});

service.interceptors.response.use(
  response => {
    const res = response.data;
    return res;
  },
  async error => {
    /** @type {import('axios').AxiosResponse | null} */
    const response = error?.response || null;
    const data = response?.data;

    if (
      response &&
      typeof data === 'object' &&
      data !== null &&
      data.code === 301 &&
      data.msg === '需要登录' &&
      !handlingAuthExpired
    ) {
      handlingAuthExpired = true;
      console.warn('Token has expired. Logout now!');

      // 登出账户
      doLogout();

      // 导向登录页面
      if (process.env.IS_ELECTRON === true) {
        router.push({ name: 'loginAccount' });
      } else {
        router.push({ name: 'login' });
      }
      setTimeout(() => {
        handlingAuthExpired = false;
      }, 2000);
    }

    // 必须 reject，否则调用方 .then 会把失败当成功（res === undefined）
    return Promise.reject(error);
  }
);

export default service;
