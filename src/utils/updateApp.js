import initLocalStorage from '@/store/initLocalStorage.js';
import pkg from '../../package.json';

function safeReadJson(key) {
  try {
    const raw = localStorage.getItem(key);
    return raw ? JSON.parse(raw) : null;
  } catch {
    return null;
  }
}

const updateSetting = prevVersion => {
  const parsedSettings = safeReadJson('settings');
  const settings = {
    ...initLocalStorage.settings,
    ...(parsedSettings && typeof parsedSettings === 'object'
      ? parsedSettings
      : {}),
  };

  if (Array.isArray(settings.shortcuts)) {
    // 清理可能残留的空条目并补齐新增默认快捷键
    settings.shortcuts = settings.shortcuts.filter(s => s && s.id);
    const oldShortcutsId = new Set(settings.shortcuts.map(s => s.id));
    for (const item of initLocalStorage.settings.shortcuts) {
      if (!oldShortcutsId.has(item.id)) {
        settings.shortcuts.push({ ...item });
      }
    }
  } else {
    settings.shortcuts = initLocalStorage.settings.shortcuts.map(s => ({
      ...s,
    }));
  }

  if (prevVersion === '"0.3.9"') {
    settings.lyricsBackground = true;
  }

  // 旧版默认固定 320000，一次性迁移为「最高音质优先（auto）」策略；
  // 迁移后若用户再次手动选择其他固定上限则永久保留其选择。
  if (!parsedSettings?.musicQualityStrategyMigrated) {
    if (
      settings.musicQuality === undefined ||
      settings.musicQuality === null ||
      String(settings.musicQuality) === '320000'
    ) {
      settings.musicQuality = 'auto';
    }
    settings.musicQualityStrategyMigrated = true;
  }

  localStorage.setItem('settings', JSON.stringify(settings));
};

const updatePlayer = prevVersion => {
  if (prevVersion === '"0.2.5"') {
    localStorage.setItem('player', JSON.stringify({}));
  }
};

export default function () {
  const currentTag = JSON.stringify(pkg.version);
  const prevVersion = localStorage.getItem('appVersion');
  if (prevVersion === currentTag && localStorage.getItem('settings') !== null) {
    return;
  }
  updateSetting(prevVersion);
  updatePlayer(prevVersion);
  if (!prevVersion || prevVersion < '"0.4.0"') {
    try {
      indexedDB.deleteDatabase('tracks');
    } catch {
      /* ignore */
    }
  }
  localStorage.setItem('appVersion', currentTag);
}
