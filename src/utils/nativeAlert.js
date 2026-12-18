/**
 * Returns an alert-like function that fits current runtime environment
 *
 * @returns { (message:string) => void }
 */
const nativeAlert = message => {
  if (typeof alert === 'function') {
    alert(message);
  }
};

export default nativeAlert;
