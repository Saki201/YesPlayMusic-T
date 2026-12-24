import { osdMessage, readOsdMessage } from './osdPresentation';
export { validateOsd } from './osdPresentation';

// 保持旧窗口可读的配色、字体字段。新版布局随同一条主题消息更新。
const channelName = 'ypm.osd.theme.v1';

export function startOsdTheme() {
  if (
    typeof window === 'undefined' ||
    typeof document === 'undefined' ||
    !window.BroadcastChannel ||
    !document.body
  )
    return null;
  const channel = new BroadcastChannel(channelName);
  let tokens = {};
  let osd;
  let last = '';
  let disposed = false;
  function publish(force = false, next = tokens, presentation = osd) {
    if (disposed) return;
    const theme = osdMessage(
      next,
      document.body.dataset.theme === 'dark',
      presentation
    );
    tokens = next;
    osd = theme.osd;
    const serialized = JSON.stringify(theme);
    if (force || serialized !== last) channel.postMessage(theme);
    last = serialized;
  }
  channel.onmessage = event => {
    if (event.data === 'request') publish(true);
  };
  const observer = new MutationObserver(() => publish());
  observer.observe(document.body, {
    attributes: true,
    attributeFilter: ['data-theme'],
  });
  return {
    update(next, presentation) {
      publish(false, next || {}, presentation ?? null);
    },
    dispose() {
      if (disposed) return;
      disposed = true;
      observer.disconnect();
      channel.onmessage = null;
      channel.postMessage({});
      channel.close();
    },
  };
}

export function receiveOsdTheme(apply) {
  if (!window.BroadcastChannel) return;
  const channel = new BroadcastChannel(channelName);
  channel.onmessage = ({ data }) => {
    const message = readOsdMessage(data);
    if (message) apply(message.colors, message.font, message.osd);
  };
  channel.postMessage('request');
  function dispose() {
    if (!channel.onmessage) return;
    channel.onmessage = null;
    window.removeEventListener('pagehide', dispose);
    channel.close();
  }
  window.addEventListener('pagehide', dispose, { once: true });
  return dispose;
}
