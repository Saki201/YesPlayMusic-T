// 在主窗口页面脚本之前安装。沿用 Tauri 的消息鉴权、命令处理和一次性回调。
(() => {
  if (window.top !== window || location.origin !== '__YPM_ORIGIN__') return;
  const webview = window.chrome?.webview;
  const ipc = window.__TAURI_INTERNALS__;
  if (!webview?.postMessage || !ipc?.transformCallback || !ipc.unregisterCallback)
    return;

  // 密钥只出现在初始化闭包内。固定原生发送端和序列化器，勿经页面钩子转发。
  const key = '__YPM_KEY__';
  const send = webview.postMessage.bind(webview);
  const encode = JSON.stringify;
  const { transformCallback, unregisterCallback, invoke } = ipc;

  function invokeAudio(cmd, payload = {}) {
    if (
      cmd !== 'audio_prepare' &&
      cmd !== 'audio_cancel_prepare' &&
      cmd !== 'audio_preopen' &&
      cmd !== 'audio_cancel_preopen' &&
      cmd !== 'audio_start' &&
      cmd !== 'audio_pause' &&
      cmd !== 'audio_read_clock' &&
      cmd !== 'audio_seek'
    ) {
      return invoke(cmd, payload);
    }
    return new Promise((resolve, reject) => {
      let callback, error;
      try {
        callback = transformCallback(value => {
          unregisterCallback(error);
          resolve(value);
        }, true);
        error = transformCallback(reason => {
          unregisterCallback(callback);
          reject(reason);
        }, true);
        send(encode({
          __proto__: null,
          cmd,
          callback,
          error,
          payload,
          __TAURI_INVOKE_KEY__: key,
        }));
      } catch (reason) {
        if (callback !== undefined) unregisterCallback(callback);
        if (error !== undefined) unregisterCallback(error);
        // 已送出的播放操作不能自动重发。
        reject(reason);
      }
    });
  }
  Object.defineProperty(ipc, 'invokeAudio', { value: invokeAudio });
})();
