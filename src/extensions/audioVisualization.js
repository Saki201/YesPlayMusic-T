// 每个播放器只保留一个采样器，多视图共享同一帧。特征仅供宿主绘制，脚本无读取接口。
const feeds = new WeakMap();
const PERIOD = 50;

function createFeed(player) {
  const listeners = new Set();
  let source = null;
  let timer;
  let generation = 0;
  let emptyFrames = 0;
  const reduced = window.matchMedia?.('(prefers-reduced-motion: reduce)');

  function publish(frame) {
    for (const listener of listeners) {
      try {
        listener(frame);
      } catch {
        // 已卸载的视图不得中断其他订阅。
      }
    }
  }

  function release() {
    source?.dispose?.();
    source = null;
    emptyFrames = 0;
  }

  async function sample(id) {
    let delay = PERIOD;
    try {
      if (!source?.current()) {
        release();
        source = player.openVisualizationSource?.();
        // 新订阅先交替一次原生缓冲，避免显示上一轮缓存的旧窗口。
        if (source) {
          delay = source.period || PERIOD;
          await source.read();
        } else delay = 1000;
        if (id === generation) publish(null);
      } else {
        const frame = await source.read();
        if (id !== generation) return;
        const valid =
          source.current() &&
          (Array.isArray(frame) || frame instanceof Uint8Array) &&
          frame.length === 65 &&
          (frame instanceof Uint8Array ||
            frame.every(
              value => Number.isInteger(value) && value >= 0 && value <= 255
            ));
        publish(valid ? frame : null);
        if (valid) {
          emptyFrames = 0;
          delay = source.period || PERIOD;
        } else {
          // 硬件卸载或无 PCM 的直通模式不持续轮询。
          delay = ++emptyFrames < 3 ? 100 : 1000;
        }
      }
    } catch {
      if (id !== generation) return;
      release();
      publish(null);
      delay = 1000;
    }
    if (id === generation) timer = setTimeout(() => sample(id), delay);
  }

  function sync() {
    generation++;
    clearTimeout(timer);
    release();
    if (listeners.size && !document.hidden && !reduced?.matches)
      void sample(generation);
    else publish(null);
  }

  return listener => {
    listeners.add(listener);
    if (listeners.size === 1) {
      document.addEventListener('visibilitychange', sync);
      reduced?.addEventListener?.('change', sync);
      sync();
    }
    return () => {
      if (!listeners.delete(listener) || listeners.size) return;
      document.removeEventListener('visibilitychange', sync);
      reduced?.removeEventListener?.('change', sync);
      sync();
      feeds.delete(player);
    };
  };
}

export function subscribeVisualization(player, listener) {
  let subscribe = feeds.get(player);
  if (!subscribe) {
    subscribe = createFeed(player);
    feeds.set(player, subscribe);
  }
  return subscribe(listener);
}

// 频谱是低到高的 32 个区间；波形为同一窗口 32 段绝对峰值包络。
export function renderVisualization(el, variant, frame) {
  if (!el) return;
  const count = el.childElementCount;
  if (variant === 'ring') {
    el.style.transform = frame
      ? 'scale(' + (1 + Math.min(0.12, frame[0] / 750)) + ')'
      : '';
    return;
  }
  const first = variant === 'wave' ? 33 : 1;
  for (let i = 0; i < count; i++) {
    const item = el.children[i];
    if (!frame) {
      item.style.transform = '';
      continue;
    }
    const at = (i * 31) / (count - 1);
    const low = Math.floor(at);
    const next = Math.min(31, low + 1);
    const value =
      frame[first + low] +
      (at - low) * (frame[first + next] - frame[first + low]);
    const normalized = Math.sqrt(Math.min(1, Math.max(0, value / 255)));
    item.style.transform =
      'scaleY(' + (0.06 + normalized * 0.94).toFixed(3) + ')';
  }
}
