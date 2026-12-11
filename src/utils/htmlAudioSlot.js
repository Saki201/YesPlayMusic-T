import { markRaw } from 'vue';

function clampVolume(v) {
  const n = Number(v);
  if (!Number.isFinite(n)) return 1;
  return Math.max(0, Math.min(1, n));
}

/**
 * 轻量原生 HTML5 `<audio>` 槽位适配器（替代 Howler.js 及其私有 API 猴补丁）。
 *
 * 每个实例独占一个干净 `<audio>` 元素，在赋值 `src` 之前按需设置 `crossOrigin='anonymous'`，
 * 避免连接池复用污染；使用 `canplay` 判定就绪态以适配 206 Range 与慢速无损流。
 */
export class HtmlAudioSlot {
  constructor({ src, volume = 1, preload = true, needsCors = false } = {}) {
    const audio = new Audio();
    if (needsCors) {
      audio.crossOrigin = 'anonymous';
    }
    audio.preload = preload ? 'auto' : 'none';
    audio.volume = clampVolume(volume);

    this.node = audio;
    // 兼容现有 audioEngine / setSinkId / seeking 访问路径
    this._sounds = [{ _id: 1, _node: audio }];
    this._state = 'loading'; // 'loading' | 'loaded' | 'unloaded'
    this._playing = false;
    this._volume = audio.volume;
    this._pendingSeek = null;
    this._fadeTimer = null;
    this._listeners = new Map();
    this._playToken = 0;

    this._onReady = () => {
      if (this._state === 'unloaded') return;
      const wasLoading = this._state !== 'loaded';
      this._state = 'loaded';
      this._flushPendingSeek();
      if (wasLoading) {
        this._emit('load', 1);
      }
    };

    this._onMetadata = () => {
      if (this._state === 'unloaded') return;
      this._flushPendingSeek();
    };

    this._onEnded = () => {
      if (this._state === 'unloaded') return;
      this._cancelFade();
      this._playing = false;
      this._emit('end', 1);
    };

    this._onError = () => {
      if (this._state === 'unloaded') return;
      this._cancelFade();
      this._playing = false;
      const code = audio.error?.code || 4;
      this._emit('loaderror', 1, code);
    };

    audio.addEventListener('canplay', this._onReady);
    audio.addEventListener('loadedmetadata', this._onMetadata);
    audio.addEventListener('ended', this._onEnded);
    audio.addEventListener('error', this._onError);

    const url = Array.isArray(src) ? src[0] : src;
    if (url) {
      audio.src = url;
      if (preload) {
        audio.load();
      }
    }
  }

  _flushPendingSeek() {
    if (this._pendingSeek === null || this._state === 'unloaded') return;
    if (this.node.readyState < 1) return;
    const target = this._pendingSeek;
    this._pendingSeek = null;
    try {
      const dur = this.duration();
      this.node.currentTime =
        dur > 0 ? Math.max(0, Math.min(target, dur)) : Math.max(0, target);
    } catch (_) {
      /* ignore */
    }
  }

  _cancelFade() {
    if (this._fadeTimer !== null) {
      clearInterval(this._fadeTimer);
      this._fadeTimer = null;
    }
  }

  _emit(event, ...args) {
    const list = this._listeners.get(event);
    if (!list || list.length === 0) return;
    const snapshot = list.slice();
    for (const entry of snapshot) {
      if (entry.once) {
        this.off(event, entry.fn);
      }
      try {
        entry.fn(...args);
      } catch (err) {
        console.error(`[HtmlAudioSlot] listener(${event}) error`, err);
      }
    }
  }

  on(event, fn) {
    if (typeof fn !== 'function') return this;
    let list = this._listeners.get(event);
    if (!list) {
      list = [];
      this._listeners.set(event, list);
    }
    list.push({ fn, once: false });
    return this;
  }

  once(event, fn) {
    if (typeof fn !== 'function') return this;
    let list = this._listeners.get(event);
    if (!list) {
      list = [];
      this._listeners.set(event, list);
    }
    list.push({ fn, once: true });
    return this;
  }

  off(event, fn) {
    if (!event) {
      this._listeners.clear();
      return this;
    }
    const list = this._listeners.get(event);
    if (!list) return this;
    if (!fn) {
      this._listeners.delete(event);
    } else {
      const next = list.filter(item => item.fn !== fn);
      if (next.length) this._listeners.set(event, next);
      else this._listeners.delete(event);
    }
    return this;
  }

  state() {
    return this._state;
  }

  playing() {
    if (this._state === 'unloaded') return false;
    return this._playing && !this.node.ended;
  }

  duration() {
    if (this._state === 'unloaded') return 0;
    const d = this.node.duration;
    return Number.isFinite(d) && d > 0 ? d : 0;
  }

  volume(val) {
    if (val === undefined) return this._volume;
    this._cancelFade();
    const clamped = clampVolume(val);
    this._volume = clamped;
    if (this._state !== 'unloaded') {
      this.node.volume = clamped;
    }
    return this;
  }

  fade(from, to, durationMs) {
    if (this._state === 'unloaded') return this;
    this._cancelFade();
    const startVol = clampVolume(from);
    const endVol = clampVolume(to);
    const ms = Math.max(0, Number(durationMs) || 0);
    this._volume = startVol;
    this.node.volume = startVol;

    if (ms === 0 || Math.abs(endVol - startVol) < 0.001) {
      this._volume = endVol;
      this.node.volume = endVol;
      this._emit('fade', 1);
      return this;
    }

    const startAt = performance.now();
    this._fadeTimer = setInterval(() => {
      if (this._state === 'unloaded') {
        this._cancelFade();
        return;
      }
      const ratio = Math.min(1, (performance.now() - startAt) / ms);
      const cur = clampVolume(startVol + (endVol - startVol) * ratio);
      this._volume = cur;
      this.node.volume = cur;
      if (ratio >= 1) {
        this._cancelFade();
        this._emit('fade', 1);
      }
    }, 16);
    return this;
  }

  seek(pos) {
    if (pos === undefined || pos === null) {
      if (this._pendingSeek !== null) return this._pendingSeek;
      const cur = this.node.currentTime;
      return Number.isFinite(cur) ? cur : 0;
    }
    const target = Math.max(0, Number(pos) || 0);
    if (this._state === 'unloaded') return this;
    if (this.node.readyState >= 1) {
      this._pendingSeek = null;
      try {
        const dur = this.duration();
        this.node.currentTime = dur > 0 ? Math.min(target, dur) : target;
      } catch (_) {
        this._pendingSeek = target;
      }
    } else {
      this._pendingSeek = target;
    }
    return this;
  }

  play() {
    if (this._state === 'unloaded') return 1;
    this._cancelFade();
    this._flushPendingSeek();
    this._playing = true;
    const token = ++this._playToken;
    const promise = this.node.play();
    if (promise && typeof promise.then === 'function') {
      promise
        .then(() => {
          if (
            this._state === 'unloaded' ||
            !this._playing ||
            token !== this._playToken
          ) {
            return;
          }
          this._emit('play', 1);
        })
        .catch(err => {
          if (
            this._state === 'unloaded' ||
            !this._playing ||
            token !== this._playToken
          ) {
            return;
          }
          // 切歌或紧接 pause() 触发的 AbortError 不视为真实播放失败
          if (err?.name === 'AbortError') return;
          this._playing = false;
          this._emit('playerror', 1, err?.message || err?.name || 'playerror');
        });
    } else {
      this._emit('play', 1);
    }
    return 1;
  }

  pause() {
    if (this._state === 'unloaded') return this;
    this._cancelFade();
    this._playToken += 1;
    this._playing = false;
    try {
      this.node.pause();
    } catch (_) {
      /* ignore */
    }
    return this;
  }

  stop() {
    this.pause();
    this.seek(0);
    return this;
  }

  unload() {
    if (this._state === 'unloaded') return this;
    this._state = 'unloaded';
    this._playing = false;
    this._playToken += 1;
    this._pendingSeek = null;
    this._cancelFade();
    this._listeners.clear();
    try {
      this.node.removeEventListener('canplay', this._onReady);
      this.node.removeEventListener('loadedmetadata', this._onMetadata);
      this.node.removeEventListener('ended', this._onEnded);
      this.node.removeEventListener('error', this._onError);
      this.node.pause();
      this.node.removeAttribute('src');
      this.node.load();
    } catch (_) {
      /* ignore */
    }
    return this;
  }
}

export function createAudioSlot(options, needsWebAudio = false) {
  return markRaw(
    new HtmlAudioSlot({
      ...options,
      needsCors: Boolean(needsWebAudio),
    })
  );
}
