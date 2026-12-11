import router from '@/router';
import store from '@/store';
import { doLogout, getCookie } from '@/utils/auth';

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

let handlingAuthExpired = false;

function buildUrl(reqBase, reqUrl, params) {
  const raw =
    /^https?:\/\//i.test(reqUrl) || !reqBase
      ? reqUrl
      : `${reqBase.replace(/\/+$/, '')}/${reqUrl.replace(/^\/+/, '')}`;
  if (!params || typeof params !== 'object') return raw;
  const search = new URLSearchParams();
  for (const [k, v] of Object.entries(params)) {
    if (v === undefined || v === null) continue;
    if (Array.isArray(v)) {
      for (const item of v) {
        if (item !== undefined && item !== null) search.append(k, String(item));
      }
    } else if (typeof v === 'object') {
      search.append(k, JSON.stringify(v));
    } else {
      search.append(k, String(v));
    }
  }
  const qs = search.toString();
  if (!qs) return raw;
  return raw.includes('?') ? `${raw}&${qs}` : `${raw}?${qs}`;
}

export async function fetchWithTimeout(url, options = {}, timeoutMs = 15000) {
  const controller = new AbortController();
  const timer =
    timeoutMs > 0 ? setTimeout(() => controller.abort(), timeoutMs) : null;
  try {
    return await fetch(url, { ...options, signal: controller.signal });
  } finally {
    if (timer !== null) clearTimeout(timer);
  }
}

async function request(config = {}) {
  const effectiveBase = config.baseURL !== undefined ? config.baseURL : baseURL;
  const params = config.params ? { ...config.params } : {};

  if (effectiveBase.length) {
    const musicU = getCookie('MUSIC_U');
    if (effectiveBase[0] !== '/' && !process.env.IS_ELECTRON && musicU) {
      params.cookie = `MUSIC_U=${musicU};`;
    }
  } else if (config.baseURL === undefined) {
    console.error("You must set up the baseURL in the service's config");
  }

  if (
    !process.env.IS_ELECTRON &&
    !String(config.url || '').includes('/login')
  ) {
    params.realIP = '211.161.244.70';
  }

  const settings = store.state.settings;
  if (process.env.VUE_APP_REAL_IP) {
    params.realIP = process.env.VUE_APP_REAL_IP;
  } else if (settings?.enableRealIP) {
    params.realIP = settings.realIP;
  }

  const proxy = settings?.proxyConfig || {};
  if (
    ['HTTP', 'HTTPS'].includes(proxy.protocol) &&
    proxy.server &&
    proxy.port
  ) {
    params.proxy = `${proxy.protocol}://${proxy.server}:${proxy.port}`;
  }

  const method = String(config.method || 'get').toUpperCase();
  const finalUrl = buildUrl(effectiveBase, config.url || '', params);
  const headers = new Headers();
  if (config.headers) {
    for (const [k, v] of Object.entries(config.headers)) {
      if (v !== undefined && v !== null) headers.set(k, String(v));
    }
  }

  let body;
  if (config.data !== undefined && method !== 'GET' && method !== 'HEAD') {
    if (config.data instanceof FormData) {
      // FormData 必须由浏览器自动附带 multipart boundary，禁止手动覆盖 Content-Type
      headers.delete('Content-Type');
      body = config.data;
    } else if (
      typeof config.data === 'string' ||
      config.data instanceof Blob ||
      config.data instanceof URLSearchParams
    ) {
      body = config.data;
    } else {
      if (!headers.has('Content-Type')) {
        headers.set('Content-Type', 'application/json');
      }
      body = JSON.stringify(config.data);
    }
  }

  const timeout = config.timeout ?? 15000;
  let response;
  let data;
  try {
    response = await fetchWithTimeout(
      finalUrl,
      {
        method,
        headers,
        body,
        credentials: 'include',
      },
      timeout
    );
    const text = await response.text();
    if (!text) {
      data = {};
    } else {
      try {
        data = JSON.parse(text);
      } catch {
        data = text;
      }
    }
  } catch (err) {
    return Promise.reject(err);
  }

  if (!response.ok) {
    if (
      typeof data === 'object' &&
      data !== null &&
      data.code === 301 &&
      data.msg === '需要登录' &&
      !handlingAuthExpired
    ) {
      handlingAuthExpired = true;
      console.warn('Token has expired. Logout now!');
      doLogout();
      if (process.env.IS_ELECTRON === true) {
        router.push({ name: 'loginAccount' });
      } else {
        router.push({ name: 'login' });
      }
      setTimeout(() => {
        handlingAuthExpired = false;
      }, 2000);
    }
    const err = new Error(`Request failed with status code ${response.status}`);
    err.response = {
      status: response.status,
      statusText: response.statusText,
      data,
      headers: response.headers,
    };
    return Promise.reject(err);
  }

  return data;
}

export default request;
