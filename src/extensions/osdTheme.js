// 桌面歌词与主窗口同源。只交换当前配色和字体，不写入用户的歌词偏好。
const channelName = 'ypm.osd.theme.v1';
const fontFamilies = {
  serif: 'Georgia, SimSun, serif',
  system: 'system-ui, sans-serif',
  mono: 'Consolas, monospace',
  sans: 'Barlow, "Microsoft YaHei", sans-serif',
  rounded: 'ui-rounded, "Microsoft YaHei", sans-serif',
};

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
  let last = '';
  function publish(force = false) {
    const dark = document.body.dataset.theme === 'dark';
    const get = key =>
      (dark ? tokens['dark.osd.' + key] : null) ?? tokens['osd.' + key];
    const theme = { start: get('start'), end: get('end'), font: get('font') };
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
    update(next) {
      tokens = next;
      publish();
    },
    dispose() {
      observer.disconnect();
      channel.postMessage({});
      channel.close();
    },
  };
}

export function receiveOsdTheme(apply) {
  if (!window.BroadcastChannel) return;
  const channel = new BroadcastChannel(channelName);
  channel.onmessage = ({ data }) => {
    if (!data || typeof data !== 'object') return;
    const colors = [data.start, data.end].filter(
      c => typeof c === 'string' && /^#[a-f0-9]{6}$/i.test(c)
    );
    const font = Object.hasOwn(fontFamilies, data.font)
      ? fontFamilies[data.font]
      : '';
    apply(colors, font);
  };
  channel.postMessage('request');
  window.addEventListener('pagehide', () => channel.close(), { once: true });
}
