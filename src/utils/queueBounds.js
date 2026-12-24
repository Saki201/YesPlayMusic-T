import { getPlatformAdapter } from './platformAdapter';

// 按顺序提交，关闭后迟到的尺寸消息不能重新遮住歌词。
let pending = Promise.resolve();
function publish(ipc, rect) {
  pending = pending
    .then(() => ipc.invoke('osdQueueBounds', rect))
    .catch(() => {});
}

// 忽略入场动画的 translate，按视口比例上报布局位置。跨屏与 DPI 换算由宿主完成。
export function queueBounds(el, width, height) {
  if (!width || !height || !el.offsetWidth || !el.offsetHeight) return null;
  const { offsetLeft: x, offsetTop: y, offsetWidth: w, offsetHeight: h } = el;
  return [x / width, y / height, (x + w) / width, (y + h) / height].map(n =>
    Math.max(0, Math.min(1, n))
  );
}

export function observeQueueBounds(drawer) {
  const { capabilities, ipc } = getPlatformAdapter();
  if (!capabilities.isDesktopTauri || !capabilities.hasTauriCore) return null;
  let disposed = false;
  let last;
  const sync = () => {
    if (disposed) return;
    const rect =
      document.hasFocus() && !document.hidden
        ? queueBounds(drawer, window.innerWidth, window.innerHeight)
        : null;
    if (rect ? !rect.every((value, i) => value === last?.[i]) : last) {
      last = rect;
      publish(ipc, rect);
    }
  };
  const observer = new ResizeObserver(sync);
  observer.observe(drawer);
  window.addEventListener('resize', sync);
  window.addEventListener('focus', sync);
  window.addEventListener('blur', sync);
  document.addEventListener('visibilitychange', sync);
  window.addEventListener('pagehide', dispose);
  sync();
  function dispose() {
    if (disposed) return;
    disposed = true;
    observer.disconnect();
    window.removeEventListener('resize', sync);
    window.removeEventListener('focus', sync);
    window.removeEventListener('blur', sync);
    document.removeEventListener('visibilitychange', sync);
    window.removeEventListener('pagehide', dispose);
    if (last) publish(ipc, null);
  }
  return dispose;
}
