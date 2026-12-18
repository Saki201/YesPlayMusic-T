import { markRaw } from 'vue';

// 单次定位确认上限（与后端交接阶段预算一致），避免无 seeked 时永久挂起且不引入周期轮询。
const SEEK_TIMEOUT_MS = 10000;

function clampVolume(v) {
  const n = Number(v);
  if (!Number.isFinite(n)) return 1;
  return Math.max(0, Math.min(1, n));
}

// 每个槽位独占音频元素。只有当前播放请求可以确认起播或触发失败恢复。
export class HtmlAudioSlot {
  constructor({ src, volume = 1, needsCors = false }) {
    const audio = new Audio();
    if (needsCors) {
      audio.crossOrigin = 'anonymous';
    }
    audio.preload = 'auto';
    audio.volume = clampVolume(volume);

    this.node = audio;
    this._state = 'loading'; // 'loading' | 'loaded' | 'unloaded'
    this._playing = false;
    this._pendingSeek = null;
    this._seekWaiter = null;
    this._fadeTimer = null;
    this._playToken = 0;

    audio.oncanplay = () => {
      if (this._state !== 'loading') return;
      this._state = 'loaded';
      this._flushPendingSeek();
      this.onReady?.();
    };
    audio.onloadedmetadata = () => {
      if (this._state === 'unloaded') return;
      this._flushPendingSeek();
    };
    audio.onended = () => {
      // 定位完成前的旧曲尾事件不能触发队列前进。
      if (this._state === 'unloaded' || audio.seeking) return;
      this._cancelFade();
      this._playing = false;
      this.onEnd?.();
    };
    audio.onerror = () => {
      if (this._state === 'unloaded') return;
      this._cancelFade();
      this._seekWaiter?.(new Error('SEEK_FAILED'));
      this._playing = false;
      this.onError?.(audio.error?.code || 4);
    };
    audio.src = src;
    audio.load();
  }

  _flushPendingSeek() {
    if (this._pendingSeek !== null && this.node.readyState >= 1) {
      this.seek(this._pendingSeek);
    }
  }

  _cancelFade() {
    if (this._fadeTimer !== null) {
      clearInterval(this._fadeTimer);
      this._fadeTimer = null;
    }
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
    if (val === undefined) return this.node.volume;
    this._cancelFade();
    const clamped = clampVolume(val);
    if (this._state !== 'unloaded') {
      this.node.volume = clamped;
    }
    return this;
  }

  fade(from, to, durationMs, onComplete) {
    if (this._state === 'unloaded') return this;
    this._cancelFade();
    const startVol = clampVolume(from);
    const endVol = clampVolume(to);
    const ms = Math.max(0, Number(durationMs) || 0);
    this.node.volume = startVol;

    if (ms === 0 || Math.abs(endVol - startVol) < 0.001) {
      this.node.volume = endVol;
      onComplete?.();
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
      this.node.volume = cur;
      if (ratio >= 1) {
        this._cancelFade();
        onComplete?.();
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
    this._seekWaiter?.(new Error('SUPERSEDED'));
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

  seekConfirmed(targetMs) {
    if (this._state !== 'loaded') {
      this._seekWaiter?.(new Error('STALE_SESSION'));
      return Promise.reject(new Error('STALE_SESSION'));
    }
    this._seekWaiter?.(new Error('SUPERSEDED'));
    const audio = this.node;
    if (audio.error || audio.readyState < 1)
      return Promise.reject(new Error('SEEK_FAILED'));
    const target = Math.max(0, Number(targetMs) || 0) / 1000;
    const duration = this.duration();
    const landed = duration > 0 ? Math.min(target, duration) : target;
    this._pendingSeek = null;
    const initial = audio.currentTime;
    if (!audio.seeking && Math.abs(initial - landed) < 0.05)
      return Promise.resolve(Math.round(initial * 1000));

    return new Promise((resolve, reject) => {
      let settled = false;
      let timer = null;
      const finish = (error, position) => {
        if (settled) return;
        settled = true;
        if (timer !== null) {
          clearTimeout(timer);
          timer = null;
        }
        audio.removeEventListener('seeked', onSeeked);
        audio.removeEventListener('ended', onSeeked);
        audio.removeEventListener('error', onFail);
        audio.removeEventListener('abort', onFail);
        audio.removeEventListener('emptied', onFail);
        if (this._seekWaiter === finish) this._seekWaiter = null;
        if (error) reject(error);
        else resolve(Math.round(position * 1000));
      };
      const isActive = () => !settled && this._seekWaiter === finish;
      const onSeeked = () => {
        if (!isActive()) return;
        if (this._state !== 'loaded') {
          finish(
            new Error(
              this._state === 'unloaded' ? 'CANCELLED' : 'STALE_SESSION'
            )
          );
          return;
        }
        if (this.node !== audio || audio.error || audio.readyState < 1) {
          finish(new Error('SEEK_FAILED'));
          return;
        }
        if (audio.seeking) return;
        const current = audio.currentTime;
        if (Math.abs(current - landed) < 0.05) finish(null, current);
        else finish(new Error('SEEK_FAILED'));
      };
      const onFail = () => {
        if (!isActive()) return;
        finish(new Error('SEEK_FAILED'));
      };
      this._seekWaiter = finish;
      try {
        audio.addEventListener('seeked', onSeeked);
        audio.addEventListener('ended', onSeeked);
        audio.addEventListener('error', onFail);
        audio.addEventListener('abort', onFail);
        audio.addEventListener('emptied', onFail);
        audio.currentTime = landed;
      } catch (error) {
        finish(error);
        return;
      }
      if (!isActive()) return;
      if (this.node !== audio || audio.error || audio.readyState < 1) {
        finish(new Error('SEEK_FAILED'));
        return;
      }
      const current = audio.currentTime;
      if (!audio.seeking && Math.abs(current - landed) < 0.05) {
        finish(null, current);
        return;
      }
      timer = setTimeout(() => {
        if (isActive()) finish(new Error('SEEK_FAILED'));
      }, SEEK_TIMEOUT_MS);
    });
  }

  async play(onStarted) {
    if (this._playing || this._state === 'unloaded') return;
    this._cancelFade();
    this._flushPendingSeek();
    this._playing = true;
    const token = ++this._playToken;
    try {
      await this.node.play();
    } catch (error) {
      if (token !== this._playToken || !this._playing) return;
      this._playing = false;
      if (error?.name === 'AbortError') this.onInterrupted?.();
      else this.onError?.('play');
      return;
    }
    if (token === this._playToken && this._playing) onStarted?.();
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

  release() {
    this.pause();
    if (!this.node.paused) throw new Error('PAUSE_FAILED');
    const positionMs = Math.round(this.seek() * 1000);
    this.unload();
    return { silent: true, positionMs };
  }

  dispose() {
    this.unload();
  }

  unload() {
    if (this._state === 'unloaded') return this;
    this._state = 'unloaded';
    this._playing = false;
    this._playToken += 1;
    this._pendingSeek = null;
    this._seekWaiter?.(new Error('CANCELLED'));
    this._cancelFade();
    const audio = this.node;
    audio.oncanplay = audio.onloadedmetadata = null;
    audio.onended = audio.onerror = audio.onpause = null;
    audio.onwaiting = audio.onplaying = audio.onseeked = null;
    this.onReady = this.onError = this.onEnd = this.onInterrupted = null;
    try {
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
