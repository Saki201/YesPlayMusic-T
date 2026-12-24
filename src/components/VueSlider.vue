<template>
  <div
    ref="slider"
    class="vue-slider vue-slider-ltr"
    :class="{ 'vue-slider-dragging': dragging }"
    :style="sliderStyle"
    @pointerdown="onPointerDown"
    @pointerenter="hovering = true"
    @pointerleave="hovering = false"
  >
    <div class="vue-slider-rail">
      <InterfaceLayout name="slider.rail" :values="{ dragging, hovering }">
        <template #progress>
          <div class="vue-slider-process" :style="processStyle"></div>
        </template>
        <template #thumb>
          <div class="vue-slider-dot" :style="dotStyle">
            <InterfaceLayout
              name="slider.thumb"
              :values="{ dragging, hovering, tooltipVisible: showTooltip }"
            >
              <template #handle>
                <div class="vue-slider-dot-handle"></div>
              </template>
              <template #tooltip>
                <div
                  v-if="tooltip !== 'none'"
                  class="vue-slider-dot-tooltip vue-slider-dot-tooltip-top"
                >
                  <div
                    class="vue-slider-dot-tooltip-wrapper"
                    :class="{
                      'vue-slider-dot-tooltip-wrapper-show': showTooltip,
                    }"
                  >
                    <div class="vue-slider-dot-tooltip-inner">
                      {{ formattedTooltip }}
                    </div>
                  </div>
                </div>
              </template>
            </InterfaceLayout>
          </div>
        </template>
      </InterfaceLayout>
    </div>
  </div>
</template>

<script>
import InterfaceLayout from '@/extensions/interface/InterfaceLayout.vue';
export default {
  name: 'VueSlider',
  components: { InterfaceLayout },
  props: {
    modelValue: {
      type: Number,
      default: 0,
    },
    min: {
      type: Number,
      default: 0,
    },
    max: {
      type: Number,
      default: 100,
    },
    interval: {
      type: Number,
      default: 1,
    },
    height: {
      type: Number,
      default: 4,
    },
    dotSize: {
      type: Number,
      default: 12,
    },
    tooltip: {
      type: String,
      default: 'active',
    },
    tooltipFormatter: {
      type: [Function, String],
      default: null,
    },
    dragOnClick: {
      type: Boolean,
      default: true,
    },
    lazy: {
      type: Boolean,
      default: false,
    },
    duration: {
      type: Number,
      default: 0,
    },
    silent: {
      type: Boolean,
      default: true,
    },
  },
  emits: ['update:modelValue', 'change', 'drag-start', 'drag-end'],
  data() {
    return {
      dragging: false,
      hovering: false,
      dragValue: this.modelValue,
      activePointerId: null,
    };
  },
  computed: {
    displayValue() {
      const raw = this.dragging ? this.dragValue : this.modelValue;
      return this.clamp(Number(raw) || 0);
    },
    percent() {
      const span = this.max - this.min;
      if (span <= 0) return 0;
      const pct = ((this.displayValue - this.min) / span) * 100;
      return Math.max(0, Math.min(100, pct));
    },
    sliderStyle() {
      return {
        height: `${this.height}px`,
        padding: `${Math.max(5, Math.ceil((this.dotSize - this.height) / 2) + 2)}px 0`,
      };
    },
    processStyle() {
      return {
        width: `${this.percent}%`,
        left: '0%',
      };
    },
    dotStyle() {
      return {
        left: `${this.percent}%`,
        width: `${this.dotSize}px`,
        height: `${this.dotSize}px`,
      };
    },
    showTooltip() {
      if (this.tooltip === 'none') return false;
      if (this.tooltip === 'always') return true;
      return this.dragging || this.hovering;
    },
    formattedTooltip() {
      const val = this.displayValue;
      if (typeof this.tooltipFormatter === 'function') {
        return this.tooltipFormatter(val);
      }
      if (typeof this.tooltipFormatter === 'string') {
        return this.tooltipFormatter.replace(/\{value\}/g, String(val));
      }
      return String(val);
    },
  },
  beforeUnmount() {
    this.detachListeners();
  },
  methods: {
    clamp(val) {
      if (!Number.isFinite(val)) return this.min;
      if (this.max <= this.min) return this.min;
      const clamped = Math.max(this.min, Math.min(this.max, val));
      const step = this.interval > 0 ? this.interval : 1;
      const decimals = (String(step).split('.')[1] || '').length;
      const stepped = Math.round((clamped - this.min) / step) * step + this.min;
      return Number(
        Math.max(this.min, Math.min(this.max, stepped)).toFixed(decimals)
      );
    },
    valueFromClientX(clientX) {
      const el = this.$refs.slider;
      if (!el || this.max <= this.min) return this.min;
      const rect = el.getBoundingClientRect();
      if (rect.width <= 0) return this.min;
      const ratio = Math.max(
        0,
        Math.min(1, (clientX - rect.left) / rect.width)
      );
      return this.clamp(this.min + ratio * (this.max - this.min));
    },
    emitValue(val) {
      this.$emit('update:modelValue', val);
      this.$emit('change', val);
    },
    onPointerDown(e) {
      if (e.button !== 0) return;
      e.preventDefault();
      e.stopPropagation();
      const val = this.valueFromClientX(e.clientX);
      this.dragValue = val;
      this.dragging = true;
      this.$emit('drag-start', val);
      if (!this.lazy) {
        this.emitValue(val);
      }
      if (this.dragOnClick) {
        this.activePointerId = e.pointerId;
        try {
          this.$refs.slider?.setPointerCapture?.(e.pointerId);
        } catch (_) {
          /* ignore */
        }
        window.addEventListener('pointermove', this.onPointerMove);
        window.addEventListener('pointerup', this.onPointerUp);
        window.addEventListener('pointercancel', this.onPointerUp);
      } else {
        this.emitValue(val);
        this.dragging = false;
        this.$emit('drag-end', val);
      }
    },
    onPointerMove(e) {
      if (!this.dragging) return;
      if (
        this.activePointerId !== null &&
        e.pointerId !== undefined &&
        e.pointerId !== this.activePointerId
      ) {
        return;
      }
      const val = this.valueFromClientX(e.clientX);
      this.dragValue = val;
      if (!this.lazy) {
        this.emitValue(val);
      }
    },
    onPointerUp(e) {
      if (!this.dragging) return;
      if (
        this.activePointerId !== null &&
        e.pointerId !== undefined &&
        e.pointerId !== this.activePointerId
      ) {
        return;
      }
      // pointercancel 在部分 WebView2 场景下 clientX 为 0，保留最近一次有效拖拽值防跳回 0:00
      const val =
        e.type === 'pointercancel'
          ? this.dragValue
          : this.valueFromClientX(e.clientX);
      this.dragValue = val;
      this.releaseCapture();
      this.detachListeners();
      // 先同步提交 modelValue（更新 player._progress），再结束 dragging，确保松手瞬间零回弹
      if (this.lazy) {
        this.emitValue(val);
      }
      this.dragging = false;
      this.$emit('drag-end', val);
    },
    releaseCapture() {
      if (this.activePointerId === null) return;
      try {
        this.$refs.slider?.releasePointerCapture?.(this.activePointerId);
      } catch (_) {
        /* ignore */
      }
      this.activePointerId = null;
    },
    detachListeners() {
      this.releaseCapture();
      window.removeEventListener('pointermove', this.onPointerMove);
      window.removeEventListener('pointerup', this.onPointerUp);
      window.removeEventListener('pointercancel', this.onPointerUp);
    },
  },
};
</script>

<style scoped>
.vue-slider {
  position: relative;
  box-sizing: content-box;
  user-select: none;
  cursor: pointer;
  touch-action: none;
}
.vue-slider-rail {
  position: relative;
  width: 100%;
  height: 100%;
}
.vue-slider-process {
  position: absolute;
  top: 0;
  bottom: 0;
  left: 0;
}
.vue-slider-dot {
  position: absolute;
  top: 50%;
  transform: translate(-50%, -50%);
  z-index: 5;
}
.vue-slider-dot-tooltip {
  position: absolute;
  left: 50%;
  bottom: 100%;
  transform: translateX(-50%);
  margin-bottom: 10px;
  pointer-events: none;
}
</style>
