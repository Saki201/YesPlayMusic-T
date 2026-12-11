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

export function getSendSettingsPlugin() {
  const electron = window.require('electron');
  const ipcRenderer = electron.ipcRenderer;
  return store => {
    let timer = null;
    const flush = () => {
      if (timer !== null) {
        clearTimeout(timer);
        timer = null;
      }
      ipcRenderer.send('settings', store.state.settings);
    };

    store.subscribe(mutation => {
      if (!SETTINGS_MUTATIONS.has(mutation.type)) return;
      if (timer !== null) clearTimeout(timer);
      timer = setTimeout(flush, 300);
    });

    if (typeof window !== 'undefined') {
      const flushIfPending = () => {
        if (timer !== null) flush();
      };
      window.addEventListener('beforeunload', flushIfPending);
      window.addEventListener('pagehide', flushIfPending);
    }
  };
}
