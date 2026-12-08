import { isAccountLoggedIn } from './auth';
import { refreshCookie } from '@/api/auth';
import { refreshBackdropMask } from '@/utils/backdropMask';
import { isAndroidEnv, syncAndroidStatusBar } from '@/utils/mobile';
import dayjs from 'dayjs';
import store from '@/store';

export function isTrackPlayable(track) {
  let result = {
    playable: true,
    reason: '',
  };
  if (track?.privilege?.pl > 0) {
    return result;
  }
  // cloud storage judgement logic
  if (isAccountLoggedIn() && track?.privilege?.cs) {
    return result;
  }
  if (track.fee === 1 || track.privilege?.fee === 1) {
    if (isAccountLoggedIn() && store.state.data.user.vipType === 11) {
      result.playable = true;
    } else {
      result.playable = false;
      result.reason = 'VIP Only';
    }
  } else if (track.fee === 4 || track.privilege?.fee === 4) {
    result.playable = false;
    result.reason = '付费专辑';
  } else if (
    track.noCopyrightRcmd !== null &&
    track.noCopyrightRcmd !== undefined
  ) {
    result.playable = false;
    result.reason = '无版权';
  } else if (track.privilege?.st < 0 && isAccountLoggedIn()) {
    result.playable = false;
    result.reason = '已下架';
  }
  return result;
}

export function mapTrackPlayableStatus(tracks, privileges = []) {
  if (!Array.isArray(tracks)) return [];
  const privilegeById = new Map();
  for (const item of Array.isArray(privileges) ? privileges : []) {
    if (item && !privilegeById.has(item.id)) privilegeById.set(item.id, item);
  }
  return tracks.map(t => {
    if (!t) return t;
    const privilege = privilegeById.get(t.id) || {};
    if (t.privilege) {
      Object.assign(t.privilege, privilege);
    } else {
      t.privilege = privilege;
    }
    let result = isTrackPlayable(t);
    t.playable = result.playable;
    t.reason = result.reason;
    return t;
  });
}

export const trackCollator = new Intl.Collator('zh-Hans-CN');

export function freezeTracks(tracks) {
  return Object.freeze(
    (Array.isArray(tracks) ? tracks : []).filter(Boolean).map(Object.freeze)
  );
}

export function randomNum(minNum, maxNum) {
  switch (arguments.length) {
    case 1:
      return parseInt(Math.random() * minNum + 1, 10);
    case 2:
      return parseInt(Math.random() * (maxNum - minNum + 1) + minNum, 10);
    default:
      return 0;
  }
}

export function shuffleAList(list) {
  let sortsList = list.map(t => t.sort);
  for (let i = 1; i < sortsList.length; i++) {
    const random = Math.floor(Math.random() * (i + 1));
    [sortsList[i], sortsList[random]] = [sortsList[random], sortsList[i]];
  }
  let newSorts = {};
  list.map(track => {
    newSorts[track.id] = sortsList.pop();
  });
  return newSorts;
}

export function throttle(fn, time) {
  let isRun = false;
  return function () {
    if (isRun) return;
    isRun = true;
    fn.apply(this, arguments);
    setTimeout(() => {
      isRun = false;
    }, time);
  };
}

export function updateHttps(url) {
  if (!url) return '';
  return url.replace(/^http:/, 'https:');
}

export function dailyTask() {
  let lastDate = store.state.data.lastRefreshCookieDate;
  if (
    isAccountLoggedIn() &&
    (lastDate === undefined || lastDate !== dayjs().date())
  ) {
    console.debug('[debug][common.js] execute dailyTask');
    refreshCookie().then(() => {
      console.debug('[debug][common.js] 刷新cookie');
      store.commit('updateData', {
        key: 'lastRefreshCookieDate',
        value: dayjs().date(),
      });
    });
  }
}

const DEFAULT_APP_FONT_STACK =
  "'Barlow', ui-sans-serif, system-ui, -apple-system, BlinkMacSystemFont, Helvetica Neue, 'Apple SD Gothic Neo', 'Malgun Gothic', 'Noto Sans KR', 'Hiragino Sans', 'Yu Gothic UI', 'Meiryo', 'Noto Sans JP', 'PingFang SC', 'Microsoft YaHei', 'Source Han Sans SC', 'Noto Sans CJK SC', 'WenQuanYi Micro Hei', 'Segoe UI', 'Leelawadee UI', 'Tahoma', 'Arial', sans-serif, 'microsoft uighur'";

export function sanitizeFontFamily(raw) {
  const cleaned = String(raw ?? '')
    .replace(/[;{}<>\\]/g, '')
    .trim();
  if (!cleaned) return '';
  if (cleaned.includes(',')) {
    return cleaned
      .split(',')
      .map(s => s.trim())
      .filter(Boolean)
      .join(', ');
  }
  if (
    (cleaned.startsWith("'") && cleaned.endsWith("'")) ||
    (cleaned.startsWith('"') && cleaned.endsWith('"'))
  ) {
    return cleaned;
  }
  return `'${cleaned.replace(/'/g, '')}'`;
}

export function applyAppFontFamily(fontFamily) {
  const settings = store?.state?.settings;
  const raw = fontFamily !== undefined ? fontFamily : settings?.appFontFamily;
  const safe = sanitizeFontFamily(raw);
  const stack = safe
    ? `${safe}, ${DEFAULT_APP_FONT_STACK}`
    : DEFAULT_APP_FONT_STACK;
  document.documentElement.style.setProperty('--app-font-family', stack);
}

export function applyBackgroundAppearance(overrides = {}) {
  const settings = store?.state?.settings || {};
  const rawMode = overrides.windowBackdrop ?? settings.windowBackdrop ?? 'none';
  const mode = isAndroidEnv() ? 'none' : rawMode;
  const customUrl = String(
    overrides.customBackgroundUrl ?? settings.customBackgroundUrl ?? ''
  ).trim();
  const hasCustomBg = Boolean(customUrl);
  const hasSystemBackdrop = ['mica', 'acrylic', 'tabbed'].includes(mode);

  const rawOpacity =
    overrides.backgroundOpacity ?? settings.backgroundOpacity ?? 45;
  const opacityPct = Math.max(
    0,
    Math.min(85, Number.isFinite(Number(rawOpacity)) ? Number(rawOpacity) : 45)
  );
  const t = opacityPct / 100;

  const rawBlur = overrides.backgroundBlur ?? settings.backgroundBlur ?? 8;
  const blurPx = Math.max(
    0,
    Math.min(40, Number.isFinite(Number(rawBlur)) ? Number(rawBlur) : 8)
  );

  const root = document.documentElement;
  root.setAttribute('data-backdrop', mode);
  root.setAttribute('data-custom-bg', hasCustomBg ? 'true' : 'false');
  root.style.setProperty('--custom-bg-blur', `${blurPx}px`);

  if (hasCustomBg) {
    // 自定义壁纸：单层遮罩控制文字对比度，顶栏/底栏仅叠轻薄层次，浮层/预选框/抽屉同步壁纸通透度与模糊度
    const veilAlpha = (1 - t).toFixed(3);
    const barAlpha = Math.max(0.06, (1 - t) * 0.24).toFixed(3);
    const surfaceAlpha = Math.max(0.28, (1 - t) * 0.72).toFixed(3);
    const popupAlpha = Math.max(
      0.38,
      Math.min(0.86, (1 - t) * 0.76 + 0.14)
    ).toFixed(3);
    const drawerAlpha = Math.max(
      0.44,
      Math.min(0.88, (1 - t) * 0.78 + 0.16)
    ).toFixed(3);
    const popupBlur = Math.max(18, Math.min(40, blurPx + 18));
    root.style.setProperty('--bg-veil-alpha', veilAlpha);
    root.style.setProperty('--bg-bar-alpha', barAlpha);
    root.style.setProperty('--bg-surface-alpha', surfaceAlpha);
    root.style.setProperty('--bg-popup-alpha', popupAlpha);
    root.style.setProperty('--bg-drawer-alpha', drawerAlpha);
    root.style.setProperty('--bg-popup-blur', `${popupBlur}px`);
  } else if (hasSystemBackdrop) {
    // Win11 Mica / Mica Alt / Acrylic：DWM 自身已带浅/深色调，大幅减轻前端遮罩与顶/底栏叠加，
    // 浮层预选框、右键菜单与抽屉按透明度滑块同步透出系统材质
    const veilAlpha = ((1 - t) * 0.26).toFixed(3);
    const barAlpha = ((1 - t) * 0.08).toFixed(3);
    const surfaceAlpha = Math.max(0.24, (1 - t) * 0.56).toFixed(3);
    const popupAlpha = Math.max(
      0.24,
      Math.min(0.68, (1 - t) * 0.58 + 0.14)
    ).toFixed(3);
    const drawerAlpha = Math.max(
      0.28,
      Math.min(0.74, (1 - t) * 0.62 + 0.16)
    ).toFixed(3);
    root.style.setProperty('--bg-veil-alpha', veilAlpha);
    root.style.setProperty('--bg-bar-alpha', barAlpha);
    root.style.setProperty('--bg-surface-alpha', surfaceAlpha);
    root.style.setProperty('--bg-popup-alpha', popupAlpha);
    root.style.setProperty('--bg-drawer-alpha', drawerAlpha);
    root.style.setProperty('--bg-popup-blur', '24px');
  } else {
    root.style.setProperty('--bg-veil-alpha', '1');
    root.style.setProperty('--bg-bar-alpha', '0.96');
    root.style.setProperty('--bg-surface-alpha', '1');
    root.style.setProperty('--bg-popup-alpha', '0.94');
    root.style.setProperty('--bg-drawer-alpha', '0.92');
    root.style.setProperty('--bg-popup-blur', '20px');
  }
  refreshBackdropMask(true);
}

export function applyWindowBackdrop(backdrop, appearance) {
  const settings = store?.state?.settings;
  const mode = backdrop || settings?.windowBackdrop || 'none';
  let resolvedTheme = appearance || settings?.appearance || 'auto';
  if (resolvedTheme === 'auto') {
    resolvedTheme = window.matchMedia('(prefers-color-scheme: dark)').matches
      ? 'dark'
      : 'light';
  }
  applyBackgroundAppearance({ windowBackdrop: mode });
  if (process.env.IS_TAURI && window.require) {
    try {
      window
        .require('electron')
        .ipcRenderer.send('setWindowBackdrop', mode, resolvedTheme === 'dark');
    } catch (_) {
      /* ignore */
    }
  }
}

export function changeAppearance(appearance, windowBackdrop) {
  if (appearance === 'auto' || appearance === undefined) {
    appearance = window.matchMedia('(prefers-color-scheme: dark)').matches
      ? 'dark'
      : 'light';
  }
  document.body.setAttribute('data-theme', appearance);
  document
    .querySelector('meta[name="theme-color"]')
    ?.setAttribute('content', appearance === 'dark' ? '#222' : '#fff');
  syncAndroidStatusBar(appearance === 'dark');
  applyWindowBackdrop(
    windowBackdrop ?? store?.state?.settings?.windowBackdrop,
    appearance
  );
  applyAppFontFamily();
}

export function splitSoundtrackAlbumTitle(title) {
  let keywords = [
    'Music from the Original Motion Picture Score',
    'The Original Motion Picture Soundtrack',
    'Original MGM Motion Picture Soundtrack',
    'Complete Original Motion Picture Score',
    'Original Music From The Motion Picture',
    'Music From The Disney+ Original Movie',
    'Original Music From The Netflix Film',
    'Original Score to the Motion Picture',
    'Original Motion Picture Soundtrack',
    'Soundtrack from the Motion Picture',
    'Original Television Soundtrack',
    'Original Motion Picture Score',
    'Music From the Motion Picture',
    'Music From The Motion Picture',
    'Complete Motion Picture Score',
    'Music from the Motion Picture',
    'Original Videogame Soundtrack',
    'La Bande Originale du Film',
    'Music from the Miniseries',
    'Bande Originale du Film',
    'Die Original Filmmusik',
    'Original Soundtrack',
    'Complete Score',
    'Original Score',
  ];
  for (let keyword of keywords) {
    if (title.includes(keyword) === false) continue;
    return {
      title: title
        .replace(`(${keyword})`, '')
        .replace(`: ${keyword}`, '')
        .replace(`[${keyword}]`, '')
        .replace(`- ${keyword}`, '')
        .replace(`${keyword}`, ''),
      subtitle: keyword,
    };
  }
  return {
    title: title,
    subtitle: '',
  };
}

export function splitAlbumTitle(title) {
  let keywords = [
    'Bonus Tracks Edition',
    'Complete Edition',
    'Deluxe Edition',
    'Deluxe Version',
    'Tour Edition',
  ];
  for (let keyword of keywords) {
    if (title.includes(keyword) === false) continue;
    return {
      title: title
        .replace(`(${keyword})`, '')
        .replace(`: ${keyword}`, '')
        .replace(`[${keyword}]`, '')
        .replace(`- ${keyword}`, '')
        .replace(`${keyword}`, ''),
      subtitle: keyword,
    };
  }
  return {
    title: title,
    subtitle: '',
  };
}

export function bytesToSize(bytes) {
  let marker = 1024; // Change to 1000 if required
  let decimal = 2; // Change as required
  let kiloBytes = marker;
  let megaBytes = marker * marker;
  let gigaBytes = marker * marker * marker;

  let lang = store.state.settings.lang;

  if (bytes < kiloBytes) return bytes + (lang === 'en' ? ' Bytes' : '字节');
  else if (bytes < megaBytes)
    return (bytes / kiloBytes).toFixed(decimal) + ' KB';
  else if (bytes < gigaBytes)
    return (bytes / megaBytes).toFixed(decimal) + ' MB';
  else return (bytes / gigaBytes).toFixed(decimal) + ' GB';
}

export function formatTrackTime(value) {
  if (!value) return '';
  let min = ~~(value / 60);
  let sec = (~~(value % 60)).toString().padStart(2, '0');
  return `${min}:${sec}`;
}

export function getTrackSubTitle(track, preferAlias = false) {
  if (!track) return '';
  const name = String(track.name || '').trim();
  const tns = track.tns || track.transNames;
  const alia = track.alia || track.alias;
  const rawTn =
    Array.isArray(tns) && tns.length > 0 ? String(tns[0] || '').trim() : '';
  const rawAlia =
    Array.isArray(alia) && alia.length > 0 ? String(alia[0] || '').trim() : '';
  const tn = rawTn && rawTn !== name ? rawTn : '';
  const al = rawAlia && rawAlia !== name ? rawAlia : '';
  return preferAlias ? al || tn : tn || al;
}
