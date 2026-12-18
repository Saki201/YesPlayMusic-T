const SETTINGS_MUTATIONS = new Set([
  'updateSettings',
  'changeLang',
  'changeMusicQuality',
  'changeLyricFontSize',
  'changeOutputDevice',
  'togglePlaylistCategory',
  'updateShortcut',
  'restoreDefaultShortcuts',
]);

export default store => {
  let settingsDirty = false;
  let dataDirty = false;
  let timer = null;

  const flush = () => {
    if (timer) {
      clearTimeout(timer);
      timer = null;
    }
    if (localStorage.getItem('appVersion') === null) return;
    const state = store.state;
    if (settingsDirty) {
      settingsDirty = false;
      localStorage.setItem('settings', JSON.stringify(state.settings));
    }
    if (dataDirty) {
      dataDirty = false;
      localStorage.setItem('data', JSON.stringify(state.data));
    }
  };

  if (typeof window !== 'undefined') {
    window.addEventListener('beforeunload', flush);
  }

  store.subscribe(mutation => {
    if (SETTINGS_MUTATIONS.has(mutation.type)) {
      settingsDirty = true;
    } else if (mutation.type === 'updateData') {
      dataDirty = true;
    } else {
      return;
    }
    if (!timer) {
      timer = setTimeout(flush, 250);
    }
  });
};
