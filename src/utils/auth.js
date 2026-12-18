import { logout } from '@/api/auth';
import store from '@/store';
import { ref } from 'vue';

export const authRevision = ref(0);

function readBrowserCookie(key) {
  if (typeof document === 'undefined') return undefined;
  const target = `${encodeURIComponent(key)}=`;
  const parts = document.cookie.split('; ');
  for (const part of parts) {
    if (part.startsWith(target)) {
      const raw = part.slice(target.length);
      try {
        return decodeURIComponent(raw);
      } catch {
        return raw;
      }
    }
  }
  return undefined;
}

function deleteBrowserCookie(key) {
  if (typeof document === 'undefined') return;
  document.cookie = `${encodeURIComponent(key)}=; expires=Thu, 01 Jan 1970 00:00:00 GMT; path=/`;
}

export function setCookies(string) {
  if (typeof string !== 'string' || !string) return;
  const cookies = string.split(';;');
  cookies.forEach(cookie => {
    const trimmed = cookie.trim();
    if (!trimmed) return;
    document.cookie = trimmed;
    const firstPair = trimmed.split(';')[0];
    const eqIdx = firstPair.indexOf('=');
    if (eqIdx <= 0) return;
    const key = firstPair.slice(0, eqIdx).trim();
    const val = firstPair.slice(eqIdx + 1);
    if (key) {
      localStorage.setItem(`cookie-${key}`, val);
    }
  });
  authRevision.value++;
}

export function buildSessionCookie() {
  const pairs = [];
  for (const key of ['MUSIC_U', '__csrf', 'NMTID', 'JSESSIONID-WYYY']) {
    const val = getCookie(key);
    if (val) pairs.push(`${key}=${val}`);
  }
  return pairs.join('; ');
}

export function getCookie(key) {
  const val = readBrowserCookie(key) ?? localStorage.getItem(`cookie-${key}`);
  return val || undefined;
}

export function removeCookie(key) {
  deleteBrowserCookie(key);
  localStorage.removeItem(`cookie-${key}`);
}

// MUSIC_U 只有在账户登录的情况下才有
export function isLoggedIn() {
  return getCookie('MUSIC_U') !== undefined;
}

// 账号登录
export function isAccountLoggedIn() {
  return (
    getCookie('MUSIC_U') !== undefined &&
    store.state.data.loginMode === 'account'
  );
}

// 用户名搜索（用户数据为只读）
export function isUsernameLoggedIn() {
  return store.state.data.loginMode === 'username';
}

// 账户登录或者用户名搜索都判断为登录，宽松检查
export function isLooseLoggedIn() {
  return isAccountLoggedIn() || isUsernameLoggedIn();
}

export function doLogout() {
  logout().catch(() => {});
  removeCookie('MUSIC_U');
  removeCookie('__csrf');
  removeCookie('NMTID');
  removeCookie('JSESSIONID-WYYY');
  authRevision.value++;
  // 更新状态仓库中的用户信息
  store.commit('updateData', { key: 'user', value: {} });
  // 更新状态仓库中的登录状态
  store.commit('updateData', { key: 'loginMode', value: null });
}
