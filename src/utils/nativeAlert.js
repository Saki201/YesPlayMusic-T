/**
 * Returns an alert-like function that fits current runtime environment
 *
 * @returns { (message:string) => void }
 */
const nativeAlert = (() => {
  if (process.env.IS_ELECTRON === true && window.require) {
    try {
      const { dialog } = window.require('electron');
      if (dialog && typeof dialog.showMessageBoxSync === 'function') {
        return message => {
          dialog.showMessageBoxSync(null, {
            type: 'warning',
            message,
          });
        };
      }
    } catch (_) {
      /* fallback to browser alert */
    }
  }
  return alert;
})();

export default nativeAlert;
