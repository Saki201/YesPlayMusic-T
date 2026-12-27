import router from '@/router';
import store from '@/store';
import { authRevision, doLogout, getCookie } from '@/utils/auth';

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

export const usesEmbeddedApi = Boolean(
  process.env.IS_TAURI && (baseURL === '/api' || baseURL === '/api/')
);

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

function createAbortError() {
  if (typeof DOMException === 'function') {
    return new DOMException('The operation was aborted.', 'AbortError');
  }
  const err = new Error('The operation was aborted.');
  err.name = 'AbortError';
  return err;
}

function getAbortReason(signal) {
  return signal?.reason !== undefined ? signal.reason : createAbortError();
}

function cancelResponseBody(response) {
  try {
    const body = response?.body;
    if (body && !body.locked && typeof body.cancel === 'function') {
      Promise.resolve(body.cancel()).catch(() => {});
    }
  } catch {
    // 忽略已锁定或不可取消流抛出的异常
  }
}

function createAbortScope(externalSignal, timeoutMs) {
  const delay = Number(timeoutMs);
  if (!Number.isFinite(delay) || delay <= 0 || externalSignal?.aborted) {
    return {
      signal: externalSignal || undefined,
      cleanup() {},
    };
  }
  const controller = new AbortController();
  let signal = controller.signal;
  let onAbort;
  if (
    externalSignal &&
    typeof AbortSignal !== 'undefined' &&
    typeof AbortSignal.any === 'function' &&
    externalSignal instanceof AbortSignal
  ) {
    signal = AbortSignal.any([externalSignal, signal]);
  } else if (externalSignal) {
    onAbort = () => controller.abort(externalSignal.reason);
    externalSignal.addEventListener('abort', onAbort, { once: true });
  }
  const timer = setTimeout(() => controller.abort(), delay);
  return {
    signal,
    cleanup() {
      clearTimeout(timer);
      if (onAbort) externalSignal.removeEventListener('abort', onAbort);
    },
  };
}

function runWithSignal(signal, start, { onAbort, onLateResolve } = {}) {
  if (signal?.aborted) {
    onAbort?.();
    return Promise.reject(getAbortReason(signal));
  }
  if (!signal) {
    try {
      return Promise.resolve(start());
    } catch (err) {
      return Promise.reject(err);
    }
  }
  return new Promise((resolve, reject) => {
    let settled = false;
    const handleAbort = () => {
      if (settled) return;
      settled = true;
      onAbort?.();
      reject(getAbortReason(signal));
    };
    const detach = () => {
      signal.removeEventListener('abort', handleAbort);
    };
    signal.addEventListener('abort', handleAbort, { once: true });
    let pending;
    try {
      pending = Promise.resolve(start());
    } catch (err) {
      if (!settled) {
        settled = true;
        detach();
        reject(err);
      }
      return;
    }
    pending.then(
      value => {
        if (settled) {
          onLateResolve?.(value);
          return;
        }
        settled = true;
        detach();
        resolve(value);
      },
      err => {
        if (settled) return;
        settled = true;
        detach();
        reject(err);
      }
    );
  });
}

function fetchWithSignal(url, options, signal) {
  const fetchOptions =
    signal !== undefined ? { ...options, signal } : { ...options };
  return runWithSignal(signal, () => fetch(url, fetchOptions), {
    onLateResolve: cancelResponseBody,
  });
}

export async function fetchWithTimeout(url, options = {}, timeoutMs = 15000) {
  const { signal, cleanup } = createAbortScope(options?.signal, timeoutMs);
  try {
    return await fetchWithSignal(url, options, signal);
  } finally {
    cleanup();
  }
}

async function request(config = {}) {
  const effectiveBase = config.baseURL !== undefined ? config.baseURL : baseURL;
  const params = config.params ? { ...config.params } : {};
  const revision = authRevision.value;

  if (effectiveBase.length) {
    if (effectiveBase[0] !== '/' && !process.env.IS_ELECTRON) {
      const musicU = getCookie('MUSIC_U');
      if (musicU) params.cookie = `MUSIC_U=${musicU};`;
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
  const { signal, cleanup } = createAbortScope(config.signal, timeout);
  let response;
  let data;
  try {
    response = await fetchWithSignal(
      finalUrl,
      {
        method,
        headers,
        body,
        credentials: 'include',
      },
      signal
    );
    const text = await runWithSignal(signal, () => response.text(), {
      onAbort: () => cancelResponseBody(response),
    });
    if (!text) {
      data = {};
    } else {
      try {
        data = JSON.parse(text);
      } catch {
        data = text;
      }
    }
  } finally {
    cleanup();
  }

  if (!response.ok) {
    if (
      typeof data === 'object' &&
      data !== null &&
      data.code === 301 &&
      data.msg === '需要登录' &&
      revision === authRevision.value &&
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
