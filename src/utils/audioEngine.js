/**
 * 10 段 Web Audio API 均衡器 + 响度归一化（音量均衡）引擎
 *
 * 仅在用户开启均衡器或音量均衡时挂载到 HTML5 <audio> 节点，两者均关闭时保持直通零开销。
 * 管线：MediaElementSource -> GainNode(响度均衡) -> 10x BiquadFilter(EQ) -> DynamicsCompressor(防削波) -> destination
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

export const NORMALIZATION_MODES = ['off', 'track', 'album', 'smart'];

/**
 * 计算单曲响度补偿增益（单位 dB，安全区间 [-14, +6] dB）：
 * - 本地曲目优先使用 lofty 提取的 REPLAYGAIN_TRACK_GAIN / REPLAYGAIN_ALBUM_GAIN；
 * - 网易云曲目复用元数据自带的 vd（Volume Delta，单位 0.0001 dB，负值表示原曲响度高于标准，需要衰减）；
 * - smart 模式在按专辑顺序播放时优先专辑增益，以保留专辑原有轻重对比。
 */
export function computeTrackNormalizationDb(
  track,
  mode = 'off',
  { isAlbumContext = false, activeLevel = '' } = {}
) {
  if (!track || !mode || mode === 'off') return 0;

  // 1. 本地曲目 ReplayGain 标签
  if (track._local) {
    const trackDb = Number.isFinite(Number(track._replayGainTrackDb))
      ? Number(track._replayGainTrackDb)
      : null;
    const albumDb = Number.isFinite(Number(track._replayGainAlbumDb))
      ? Number(track._replayGainAlbumDb)
      : null;
    const preferAlbum =
      mode === 'album' || (mode === 'smart' && isAlbumContext);
    const chosen = preferAlbum ? (albumDb ?? trackDb) : (trackDb ?? albumDb);
    if (chosen === null) return 0;
    return Math.max(-14, Math.min(6, chosen));
  }

  // 2. 网易云曲目元数据 vd（10000 对应 1 dB）
  const lvl = String(activeLevel || '').toLowerCase();
  const candidates = [];
  if (lvl === 'hires' || lvl === 'jymaster' || lvl === 'sky') {
    candidates.push(
      track.hr?.vd,
      track.sq?.vd,
      track.h?.vd,
      track.m?.vd,
      track.l?.vd
    );
  } else if (lvl === 'lossless') {
    candidates.push(
      track.sq?.vd,
      track.hr?.vd,
      track.h?.vd,
      track.m?.vd,
      track.l?.vd
    );
  } else if (lvl === 'exhigh') {
    candidates.push(track.h?.vd, track.sq?.vd, track.m?.vd, track.l?.vd);
  } else {
    candidates.push(
      track.sq?.vd,
      track.h?.vd,
      track.hr?.vd,
      track.m?.vd,
      track.l?.vd
    );
  }

  let vd = null;
  for (const v of candidates) {
    const num = Number(v);
    if (Number.isFinite(num) && num !== 0) {
      vd = num;
      break;
    }
  }
  if (vd === null) return 0;

  // 网易云 vd 基准偏严（流行常在 -70000 ~ -90000），适当补 +2 dB 使目标响度贴近现代 -14 LUFS 舒适听感
  const rawDb = vd / 10000 + 2;
  // 专辑/智能专辑模式下将增益幅度折半柔和化，保留同一张专辑内的动态层次
  const scaled =
    mode === 'album' || (mode === 'smart' && isAlbumContext)
      ? rawDb * 0.65
      : rawDb;
  return Math.max(-14, Math.min(6, Math.round(scaled * 100) / 100));
}

class AudioEqualizerEngine {
  constructor() {
    this.ctx = null;
    this.gainNode = null;
    this.limiter = null;
    this.filters = [];
    this.attachedNodes = new WeakMap();
    this.enabled = false;
    this.gains = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    this.normMode = 'off';
    this.normGainDb = 0;
  }

  get isActive() {
    return this.enabled || this.normMode !== 'off';
  }

  _ensureContext() {
    if (this.ctx) return this.ctx;
    const AudioCtx = window.AudioContext || window.webkitAudioContext;
    if (!AudioCtx) return null;
    const ctx = new AudioCtx();

    const gainNode = ctx.createGain();
    gainNode.gain.value = 1;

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

    const limiter = ctx.createDynamicsCompressor();
    limiter.threshold.value = -1.5;
    limiter.knee.value = 6;
    limiter.ratio.value = 12;
    limiter.attack.value = 0.003;
    limiter.release.value = 0.12;

    gainNode.connect(filters[0]);
    for (let i = 0; i < filters.length - 1; i++) {
      filters[i].connect(filters[i + 1]);
    }
    filters[filters.length - 1].connect(limiter);
    limiter.connect(ctx.destination);

    this.ctx = ctx;
    this.gainNode = gainNode;
    this.limiter = limiter;
    this.filters = filters;
    return ctx;
  }

  attachAudioElement(audioEl, enabled, gains, normMode, normGainDb) {
    this.enabled = !!enabled;
    if (Array.isArray(gains) && gains.length === EQ_BANDS.length) {
      this.gains = gains.map(g => Number(g) || 0);
    }
    if (normMode !== undefined) {
      this.normMode = NORMALIZATION_MODES.includes(normMode) ? normMode : 'off';
    }
    if (normGainDb !== undefined && Number.isFinite(Number(normGainDb))) {
      this.normGainDb = Number(normGainDb);
    }
    if (!this.isActive || !audioEl) return false;
    try {
      const ctx = this._ensureContext();
      if (!ctx) return false;
      let source = this.attachedNodes.get(audioEl);
      if (!source) {
        source = ctx.createMediaElementSource(audioEl);
        this.attachedNodes.set(audioEl, source);
      }
      source.connect(this.gainNode);
      this._applyAll();
      return true;
    } catch (e) {
      console.warn('[audioEngine] 音频处理链挂载失败，降级直通播放:', e);
      return false;
    }
  }

  // 复用现有音效链的输出。直通元素仅旁路采样，绝不为可视化改接播放输出。
  openVisualization(audioEl) {
    if (!audioEl) return null;
    const attached = this.attachedNodes.has(audioEl);
    let stream;
    let context;
    let source;
    let analyser;
    let disposed = false;
    const dispose = () => {
      if (disposed) return;
      disposed = true;
      try {
        if (source && analyser) source.disconnect(analyser);
      } catch {
        // 元素卸载时连接可能已经断开。
      }
      for (const track of stream?.getTracks() || []) track.stop();
      if (!attached && context) context.close().catch(() => {});
    };
    try {
      if (attached) {
        context = this.ctx;
        source = this.limiter;
      } else {
        if (!audioEl.captureStream) return null;
        const url = new URL(
          audioEl.currentSrc || audioEl.src,
          window.location.href
        );
        if (url.origin !== window.location.origin && !audioEl.crossOrigin)
          return null;
        stream = audioEl.captureStream();
        if (!stream.getAudioTracks().length) {
          dispose();
          return null;
        }
        context = new window.AudioContext();
        source = context.createMediaStreamSource(stream);
        if (context.state === 'suspended') context.resume().catch(() => {});
      }
      analyser = context.createAnalyser();
      analyser.fftSize = 1024;
      analyser.minDecibels = -80;
      analyser.maxDecibels = 0;
      analyser.smoothingTimeConstant = 0.3;
      source.connect(analyser);
      const bins = new Uint8Array(analyser.frequencyBinCount);
      const pcm = new Float32Array(analyser.fftSize);
      const features = new Uint8Array(65);
      return {
        dispose,
        read() {
          if (disposed || context.state !== 'running') return null;
          analyser.getByteFrequencyData(bins);
          analyser.getFloatTimeDomainData(pcm);
          features.fill(0);
          let energy = 0;
          let lo = 1;
          for (let b = 1; b <= 32; b++) {
            const hi = 1 + b + Math.floor(((bins.length - 33) * b * b) / 1024);
            for (; lo < hi; lo++) features[b] = Math.max(features[b], bins[lo]);
            let peak = 0;
            for (let i = (b - 1) * 32; i < b * 32; i++) {
              energy += pcm[i] * pcm[i];
              peak = Math.max(peak, Math.abs(pcm[i]));
            }
            features[32 + b] = Math.min(255, Math.round(peak * 255));
          }
          features[0] = Math.min(
            255,
            Math.round(Math.sqrt(energy / pcm.length) * 255)
          );
          return features;
        },
      };
    } catch {
      dispose();
      return null;
    }
  }

  detachAudioElement(audioEl) {
    this.attachedNodes.get(audioEl)?.disconnect();
  }

  suspend() {
    if (this.ctx?.state === 'running') this.ctx.suspend().catch(() => {});
  }

  resume(audioEl) {
    if (this.attachedNodes.has(audioEl)) this.ctx?.resume().catch(() => {});
  }

  update(enabled, gains) {
    this.enabled = !!enabled;
    if (Array.isArray(gains) && gains.length === EQ_BANDS.length) {
      this.gains = gains.map(g => Number(g) || 0);
    }
    this._applyAll();
  }

  updateNormalization(mode, gainDb = 0) {
    this.normMode = NORMALIZATION_MODES.includes(mode) ? mode : 'off';
    this.normGainDb = Number.isFinite(Number(gainDb)) ? Number(gainDb) : 0;
    this._applyAll();
  }

  _applyAll() {
    if (!this.ctx) return;
    if (this.gainNode) {
      const db =
        this.normMode !== 'off'
          ? Math.max(-14, Math.min(6, this.normGainDb || 0))
          : 0;
      const linear = Math.pow(10, db / 20);
      try {
        this.gainNode.gain.setTargetAtTime(linear, this.ctx.currentTime, 0.04);
      } catch (_) {
        this.gainNode.gain.value = linear;
      }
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
