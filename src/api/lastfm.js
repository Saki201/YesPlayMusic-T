// Last.fm API documents 👉 https://www.last.fm/api

import store from '@/store';
import md5 from '@/utils/md5';
import { fetchWithTimeout } from '@/utils/request';

const apiKey = process.env.VUE_APP_LASTFM_API_KEY;
const apiSharedSecret = process.env.VUE_APP_LASTFM_API_SHARED_SECRET;
const baseUrl = window.location.origin;
const url = 'https://ws.audioscrobbler.com/2.0/';

const sign = params => {
  const sortParamsKeys = Object.keys(params).sort();
  let signature = '';
  for (const key of sortParamsKeys) {
    signature += `${key}${params[key]}`;
  }
  return md5(signature + apiSharedSecret);
};

async function lastfmRequest(method, params) {
  const qs = new URLSearchParams();
  for (const [k, v] of Object.entries(params)) {
    if (v !== undefined && v !== null) qs.append(k, String(v));
  }
  const resp = await fetchWithTimeout(
    `${url}?${qs.toString()}`,
    { method },
    15000
  );
  const data = await resp.json().catch(() => ({}));
  if (!resp.ok) {
    const err = new Error(`Last.fm HTTP ${resp.status}`);
    err.response = { status: resp.status, data };
    throw err;
  }
  return { data, status: resp.status };
}

function getLastfmSessionKey() {
  if (store.state.lastfm?.key) return store.state.lastfm.key;
  try {
    return JSON.parse(localStorage.getItem('lastfm'))?.key || '';
  } catch {
    return '';
  }
}

export function auth() {
  const cbUrl = process.env.IS_TAURI
    ? 'http://127.0.0.1:27232/lastfm/callback'
    : `${baseUrl}/lastfm/callback`;
  const authUrl = `https://www.last.fm/api/auth/?api_key=${apiKey}&cb=${encodeURIComponent(
    cbUrl
  )}`;
  window.open(authUrl);
}

export function authGetSession(token) {
  const signature = md5(
    `api_key${apiKey}methodauth.getSessiontoken${token}${apiSharedSecret}`
  );
  return lastfmRequest('GET', {
    method: 'auth.getSession',
    format: 'json',
    api_key: apiKey,
    api_sig: signature,
    token,
  });
}

export function trackUpdateNowPlaying(params) {
  const sk = getLastfmSessionKey();
  if (!sk) return Promise.resolve({ data: {} });
  const payload = {
    ...params,
    api_key: apiKey,
    method: 'track.updateNowPlaying',
    sk,
  };
  const signature = sign(payload);
  return lastfmRequest('POST', {
    ...payload,
    api_sig: signature,
    format: 'json',
  });
}

export function trackScrobble(params) {
  const sk = getLastfmSessionKey();
  if (!sk) return Promise.resolve({ data: {} });
  const payload = {
    ...params,
    api_key: apiKey,
    method: 'track.scrobble',
    sk,
  };
  const signature = sign(payload);
  return lastfmRequest('POST', {
    ...payload,
    api_sig: signature,
    format: 'json',
  });
}
