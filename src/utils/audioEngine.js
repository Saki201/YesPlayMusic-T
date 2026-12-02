/**
 * 10 段 Web Audio API 均衡器引擎
 *
 * 仅在用户开启均衡器时挂载到 HTML5 <audio> 节点，关闭时保持直通零开销。
 */

export const EQ_BANDS = [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];

export const EQ_PRESETS = {
  flat: { name: '默认平衡', gains: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0] },
  pop: { name: '流行', gains: [-1, 2, 4, 4, 2, 0, -1, -1, 1, 2] },
  rock: { name: '摇滚', gains: [4, 3, 2, 0, -1, -1, 1, 3, 4, 4] },
  vocal: { name: '人声增强', gains: [-2, -1, 0, 2, 4, 4, 3, 1, 0, -1] },
  bass: { name: '低音增强', gains: [6, 5, 4, 2, 0, 0, 0, 0, 0, 0] },
  classical: { name: '古典', gains: [4, 3, 2, 1, -1, -1, 0, 2, 3, 4] },
  electronic: { name: '电子', gains: [5, 4, 1, 0, -2, 1, 2, 3, 4, 5] },
};

class AudioEqualizerEngine {
  constructor() {
    this.ctx = null;
    this.filters = [];
    this.attachedNodes = new WeakSet();
    this.enabled = false;
    this.gains = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
  }

  _ensureContext() {
    if (this.ctx) return this.ctx;
    const AudioCtx = window.AudioContext || window.webkitAudioContext;
    if (!AudioCtx) return null;
    const ctx = new AudioCtx();
    const filters = EQ_BANDS.map((freq, idx) => {
      const f = ctx.createBiquadFilter();
      if (idx === 0) f.type = 'lowshelf';
      else if (idx === EQ_BANDS.length - 1) f.type = 'highshelf';
      else {
        f.type = 'peaking';
        f.Q.value = 1.4;
      }
      f.frequency.value = freq;
      f.gain.value = 0;
      return f;
    });
    for (let i = 0; i < filters.length - 1; i++) {
      filters[i].connect(filters[i + 1]);
    }
    filters[filters.length - 1].connect(ctx.destination);
    this.ctx = ctx;
    this.filters = filters;
    return ctx;
  }

  attachAudioElement(audioEl, enabled, gains) {
    this.enabled = !!enabled;
    if (Array.isArray(gains) && gains.length === EQ_BANDS.length) {
      this.gains = gains.map(g => Number(g) || 0);
    }
    if (!this.enabled || !audioEl) return false;
    try {
      const ctx = this._ensureContext();
      if (!ctx) return false;
      if (!this.attachedNodes.has(audioEl)) {
        const src = ctx.createMediaElementSource(audioEl);
        src.connect(this.filters[0]);
        this.attachedNodes.add(audioEl);
      }
      if (ctx.state === 'suspended') {
        ctx.resume().catch(() => {});
      }
      this._applyGains();
      return true;
    } catch (e) {
      console.warn('[audioEngine] EQ 挂载失败，降级直通播放:', e);
      return false;
    }
  }

  update(enabled, gains) {
    this.enabled = !!enabled;
    if (Array.isArray(gains) && gains.length === EQ_BANDS.length) {
      this.gains = gains.map(g => Number(g) || 0);
    }
    this._applyGains();
  }

  _applyGains() {
    if (!this.filters.length) return;
    if (this.ctx && this.ctx.state === 'suspended' && this.enabled) {
      this.ctx.resume().catch(() => {});
    }
    for (let i = 0; i < this.filters.length; i++) {
      const target = this.enabled
        ? Math.max(-12, Math.min(12, this.gains[i] || 0))
        : 0;
      this.filters[i].gain.value = target;
    }
  }
}

export default new AudioEqualizerEngine();
