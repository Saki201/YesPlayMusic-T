import initLocalStorage from '@/store/initLocalStorage.js';
import pkg from '../../package.json';

const updateSetting = () => {
  const parsedSettings = JSON.parse(localStorage.getItem('settings'));
  const settings = {
    ...initLocalStorage.settings,
    ...parsedSettings,
  };

  if (Array.isArray(settings.shortcuts)) {
    // 清理可能残留的空条目并补齐新增默认快捷键
    settings.shortcuts = settings.shortcuts.filter(s => s && s.id);
    const oldShortcutsId = settings.shortcuts.map(s => s.id);
    const missingShortcuts = initLocalStorage.settings.shortcuts.filter(
      s => !oldShortcutsId.includes(s.id)
    );
    missingShortcuts.forEach(item => {
      settings.shortcuts.push({ ...item });
    });
  } else {
    settings.shortcuts = initLocalStorage.settings.shortcuts.map(s => ({
      ...s,
    }));
  }

  if (localStorage.getItem('appVersion') === '"0.3.9"') {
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

const updateData = () => {
  const parsedData = JSON.parse(localStorage.getItem('data'));
  const data = {
    ...parsedData,
  };
  localStorage.setItem('data', JSON.stringify(data));
};

const updatePlayer = () => {
  let parsedData = JSON.parse(localStorage.getItem('player'));
  let appVersion = localStorage.getItem('appVersion');
  if (appVersion === `"0.2.5"`) parsedData = {}; // 0.2.6版本重构了player
  const data = {
    ...parsedData,
  };
  localStorage.setItem('player', JSON.stringify(data));
};

const removeOldStuff = () => {
  // remove old indexedDB databases created by localforage
  indexedDB.deleteDatabase('tracks');
};

export default function () {
  updateSetting();
  updateData();
  updatePlayer();
  removeOldStuff();
  localStorage.setItem('appVersion', JSON.stringify(pkg.version));
}
