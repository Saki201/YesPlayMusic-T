<template>
  <div class="audio-engine-panel">
    <div class="item">
      <div class="left">
        <div class="title">{{ engineTitle }}</div>
        <div class="description">{{ engineDescription }}</div>
      </div>
      <div class="right">
        <select
          :value="selectedBackend"
          :disabled="switching"
          @change="onSelectBackend($event.target.value)"
        >
          <option value="html">HTML 兼容引擎（默认）</option>
          <option value="native" :disabled="!caps.available">
            {{ nativeOptionLabel }}
          </option>
        </select>
      </div>
    </div>

    <div class="signal-chain-card">
      <div class="signal-head">
        <span class="signal-title">实时音频信号链诊断</span>
        <div class="signal-badges">
          <span class="signal-pill" :class="{ 'is-native': isNativeActive }">
            {{ isNativeActive ? nativeBadgeLabel : 'HTML System Audio' }}
          </span>
          <button type="button" class="signal-refresh" @click="refresh">
            刷新
          </button>
        </div>
      </div>

      <div v-if="statusNotice" class="signal-notice">{{ statusNotice }}</div>
      <div
        v-if="profilePersistenceNotice"
        class="signal-notice"
        role="status"
        aria-live="polite"
      >
        {{ profilePersistenceNotice }}
      </div>

      <div v-if="chain" class="signal-grid">
        <div class="signal-row">
          <span class="signal-k">音源输入</span>
          <span class="signal-v">
            {{ chain.input.container }} / {{ chain.input.codec }} · 来源
            {{ chain.input.sourceKind }}
            <template v-if="chain.input.quality">
              · {{ chain.input.quality }}
            </template>
          </span>
        </div>
        <div class="signal-row">
          <span class="signal-k">原生解码</span>
          <span class="signal-v">
            {{ formatHz(chain.decode.sampleRateHz) }} ·
            {{
              chain.decode.bitDepth
                ? `${chain.decode.bitDepth} bit`
                : '未知位深'
            }}
            · {{ chain.decode.channels }} ch
          </span>
        </div>
        <div class="signal-row">
          <span class="signal-k">音频处理</span>
          <span class="signal-v">
            {{ chain.processing.dspOrder.join(' → ') || '直通' }} · 缓冲延迟约
            {{ chain.processing.estimatedLatencyMs }} ms
          </span>
        </div>
        <div class="signal-row">
          <span class="signal-k">输出设备</span>
          <span class="signal-v">
            {{ chain.output.actualDeviceName }} ·
            {{ formatHz(chain.output.sampleRateHz) }} /
            {{ chain.output.bitDepth }} bit
            {{ chain.output.isFloat ? 'Float' : 'PCM' }} · 欠载
            {{ chain.output.underruns }} 次
          </span>
        </div>
        <div class="signal-row">
          <span class="signal-k">验证状态</span>
          <span class="signal-v">{{ chain.verification.notes }}</span>
        </div>
      </div>

      <div v-else class="signal-empty">
        {{
          isNativeActive
            ? activeEmptyHint
            : '当前使用 HTML 兼容后端（浏览器/系统混音格式不可观测，已按规范标为未知）。切换至原生引擎即可查看完整 PCM 信号链。'
        }}
      </div>
    </div>
  </div>
</template>

<script>
import { isAndroidEnv } from '@/utils/mobile';
import {
  getNativeAudioCapabilities,
  getNativeSignalChain,
} from '@/playback/native/nativeAudioSlot';
import {
  getAndroidNativeCapabilities,
  getAndroidNativeSignalChain,
} from '@/playback/native/androidAudioSlot';

export default {
  name: 'AudioSignalPanel',
  data() {
    return {
      caps: { backend: 'unavailable', available: false },
      activeBackend: 'html',
      chain: null,
      switching: false,
      statusNotice: '',
      profileFailureOperation: '',
    };
  },
  computed: {
    isAndroid() {
      return isAndroidEnv();
    },
    engineTitle() {
      return this.isAndroid
        ? '播放引擎（Android Media3 原型）'
        : '播放引擎（Windows 原生原型）';
    },
    engineDescription() {
      return this.isAndroid
        ? '默认使用 HTML 兼容引擎；切换至 Android Media3 / ExoPlayer 原生后台服务可脱离 WebView 独立锁屏切歌、统一系统焦点与拔耳机防外放，切换失败自动回退。'
        : '默认使用 HTML 兼容引擎；切换至 Windows Rust 原生引擎（WASAPI 共享模式）可启用原生 Symphonia 解码、10 段原生 DSP、硬件输出时钟与设备拔出自动暂停，切换失败自动回退。';
    },
    nativeOptionLabel() {
      return this.isAndroid
        ? 'Media3 原生（ExoPlayer · 原型）'
        : 'Rust 原生（WASAPI 共享）';
    },
    nativeBadgeLabel() {
      return this.isAndroid ? 'Media3 · ExoPlayer' : 'WASAPI Shared';
    },
    activeEmptyHint() {
      return this.isAndroid
        ? '当前无活动 Media3 播放流；开始播放后此处将展示 ExoPlayer 真实解码规格、输出设备与 AudioTrack 混音状态。'
        : '当前无活动原生解码流；开始播放后此处将展示真实解码规格、重采样状态与 WASAPI 混音参数。';
    },
    selectedBackend() {
      return this.$store.state.settings.audioBackend || 'html';
    },
    isNativeActive() {
      return this.activeBackend === 'native';
    },
    profilePersistenceNotice() {
      if (this.caps.unavailableReason !== 'PROFILE_PERSIST_FAILED') return '';
      if (this.profileFailureOperation === 'revoke') {
        return 'Android 账号档案撤权失败，原生播放已暂停。账号状态同步完成前请勿恢复原生后端。（PROFILE_PERSIST_FAILED）';
      }
      if (this.profileFailureOperation === 'save') {
        return 'Android 账号档案保存失败，原生播放已暂停。重新登录或重启应用后请检查账号状态。（PROFILE_PERSIST_FAILED）';
      }
      return 'Android 账号档案保存或撤权失败，原生播放已暂停。请重试账号同步后再恢复原生后端。（PROFILE_PERSIST_FAILED）';
    },
  },
  mounted() {
    this._profileStatusListener = event => this.onAndroidProfileStatus(event);
    window.addEventListener(
      'ypm:android-profile-status',
      this._profileStatusListener
    );
    const player = this.$store.state.player;
    this.activeBackend = player?.activeBackend || 'html';
    if (player?.session?.subscribe) {
      this._unsubSession = player.session.subscribe(snapshot => {
        const nextBackend = snapshot?.activeBackend || 'html';
        const changed = nextBackend !== this.activeBackend;
        this.activeBackend = nextBackend;
        if (changed || nextBackend === 'native') {
          void this.refreshChain();
        }
      });
    }
    void this.refresh();
  },
  beforeUnmount() {
    window.removeEventListener(
      'ypm:android-profile-status',
      this._profileStatusListener
    );
    this._profileStatusListener = null;
    this._unsubSession?.();
    this._unsubSession = null;
  },
  methods: {
    onAndroidProfileStatus(event) {
      const { code, operation } = event?.detail || {};
      if (code !== 'PROFILE_PERSIST_FAILED') return;
      this.profileFailureOperation = operation === 'revoke' ? 'revoke' : 'save';
      this.caps = { ...this.caps, unavailableReason: code, available: false };
    },
    formatHz(hz) {
      if (!hz) return '未知采样率';
      return hz >= 1000
        ? `${(hz / 1000).toFixed(hz % 1000 === 0 ? 0 : 1)} kHz`
        : `${hz} Hz`;
    },
    async refreshChain() {
      const player = this.$store.state.player;
      this.activeBackend = player?.activeBackend || 'html';
      if (!this.isNativeActive) {
        this.chain = null;
        return;
      }
      const fetched = this.isAndroid
        ? getAndroidNativeSignalChain()
        : await getNativeSignalChain();
      this.chain = fetched || player?.signalChain || null;
    },
    async refresh() {
      this.caps = this.isAndroid
        ? getAndroidNativeCapabilities()
        : await getNativeAudioCapabilities();
      if (this.caps.available) this.profileFailureOperation = '';
      await this.refreshChain();
    },
    async onSelectBackend(target) {
      if (this.switching || target === this.selectedBackend) return;
      this.switching = true;
      this.statusNotice = '正在执行后端交接事务…';
      try {
        const res = await this.$store.state.player.switchAudioBackend(target);
        if (res?.ok) {
          this.$store.commit('updateSettings', {
            key: 'audioBackend',
            value: target,
          });
          this.statusNotice =
            target === 'native'
              ? this.isAndroid
                ? '已切换至 Android Media3 原生后台服务（ExoPlayer）'
                : '已切换至 Windows Rust 原生引擎（WASAPI 共享）'
              : '已安全回切至 HTML 兼容引擎';
        } else {
          this.statusNotice = `后端切换未完成（${res?.error || 'HANDOFF_FAILED'}），已保持原引擎`;
        }
      } catch (err) {
        this.statusNotice = `后端切换失败：${err?.message || err}`;
      } finally {
        this.switching = false;
        await this.refresh();
      }
    },
  },
};
</script>

<style lang="scss" scoped>
.audio-engine-panel {
  display: flex;
  flex-direction: column;
  gap: 12px;
  margin: 16px 0 18px;
}
.item {
  margin: 4px 0;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
  color: var(--color-text);

  .left {
    flex: 1;
    min-width: 0;
  }
  .right {
    flex-shrink: 0;
  }
  .title {
    font-size: 15px;
    font-weight: 500;
    opacity: 0.85;
  }
  .description {
    font-size: 13px;
    margin-top: 4px;
    opacity: 0.62;
    line-height: 1.45;
  }
  select {
    min-width: 192px;
    max-width: 400px;
    font-weight: 600;
    border: none;
    padding: 8px 12px;
    border-radius: 8px;
    color: var(--color-text);
    background: var(--color-secondary-bg);
    appearance: none;
    cursor: pointer;
    &:focus {
      outline: none;
      color: var(--color-primary);
      background: var(--color-primary-bg);
    }
    &:disabled {
      opacity: 0.55;
      cursor: not-allowed;
    }
    option {
      color: var(--color-text);
      background: var(--color-solid-bg);
    }
  }
}
.signal-chain-card {
  padding: 14px 16px;
  border-radius: 12px;
  background: var(--color-secondary-bg);
  border: 1px solid var(--color-popup-border);
  display: flex;
  flex-direction: column;
  gap: 10px;
}
.signal-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
}
.signal-title {
  font-size: 13.5px;
  font-weight: 700;
  color: var(--color-text);
}
.signal-badges {
  display: flex;
  align-items: center;
  gap: 8px;
}
.signal-pill {
  font-size: 11px;
  font-weight: 600;
  padding: 3px 9px;
  border-radius: 999px;
  background: var(--color-secondary-bg-for-transparent);
  color: var(--color-text);
  opacity: 0.78;
  &.is-native {
    opacity: 1;
    background: var(--color-primary-bg);
    color: var(--color-primary);
  }
}
.signal-refresh {
  border: 1px solid var(--color-popup-border);
  background: var(--color-body-bg);
  color: var(--color-text);
  font-size: 11.5px;
  font-weight: 600;
  padding: 4px 10px;
  border-radius: 7px;
  cursor: pointer;
  transition: opacity 0.16s ease;
  &:hover {
    opacity: 0.85;
  }
}
.signal-notice {
  font-size: 12px;
  font-weight: 500;
  padding: 6px 10px;
  border-radius: 8px;
  background: var(--color-primary-bg);
  color: var(--color-primary);
}
.signal-grid {
  display: flex;
  flex-direction: column;
  gap: 7px;
}
.signal-row {
  display: flex;
  align-items: baseline;
  gap: 12px;
  font-size: 12.5px;
  line-height: 1.5;
}
.signal-k {
  width: 68px;
  flex-shrink: 0;
  font-weight: 600;
  color: var(--color-text);
  opacity: 0.64;
}
.signal-v {
  color: var(--color-text);
  word-break: break-word;
  font-variant-numeric: tabular-nums;
}
.signal-empty {
  font-size: 12.5px;
  color: var(--color-text);
  opacity: 0.68;
  line-height: 1.55;
}
[data-theme='dark'] .signal-pill.is-native {
  background: rgba(115, 155, 255, 0.18);
  color: #8cb0ff;
  border: 1px solid rgba(140, 175, 255, 0.24);
}
[data-theme='dark'] .signal-notice {
  background: rgba(115, 155, 255, 0.14);
  color: #a9c4ff;
  border: 1px solid rgba(140, 175, 255, 0.22);
}
[data-theme='dark'] .item select:focus {
  background: rgba(115, 155, 255, 0.18);
  color: #8cb0ff;
}

/* 移动端严格隔离：贴合 mobile.scss 卡片规范，桌面端零影响 */
html[data-mobile='true'] .audio-engine-panel {
  margin: 0 0 8px;
  gap: 0;
}
html[data-mobile='true'] .item .right {
  width: 100%;
}
html[data-mobile='true'] .item select {
  width: 100%;
  max-width: 100%;
}
html[data-mobile='true'] .signal-chain-card {
  background: var(--m-surface, var(--color-secondary-bg));
  border: 0.5px solid var(--m-hairline, var(--color-popup-border));
  border-radius: 14px;
  padding: 13px 15px;
}
html[data-mobile='true'] .signal-head {
  flex-wrap: wrap;
  gap: 8px;
}
html[data-mobile='true'] .signal-refresh {
  background: var(--m-surface-muted, var(--color-body-bg));
  border: 0.5px solid var(--m-hairline, var(--color-popup-border));
  border-radius: 8px;
  padding: 4px 10px;
}
html[data-mobile='true'] .signal-row {
  gap: 8px;
  font-size: 12px;
}
html[data-mobile='true'] .signal-k {
  width: 56px;
}
</style>
