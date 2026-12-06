<template>
  <div
    ref="box"
    class="mobile-marquee"
    :class="{ 'is-overflow': isOverflow, 'is-paused': !active }"
    :style="boxStyle"
  >
    <div class="marquee-track" :style="trackStyle">
      <span ref="measure" class="marquee-item">{{ text }}</span>
      <span v-if="isOverflow" class="marquee-item" aria-hidden="true">{{
        text
      }}</span>
    </div>
  </div>
</template>

<script>
export default {
  name: 'MobileMarquee',
  props: {
    text: { type: String, default: '' },
    speed: { type: Number, default: 34 },
    gap: { type: Number, default: 42 },
    active: { type: Boolean, default: true },
  },
  data() {
    return {
      isOverflow: false,
      shiftPx: 0,
      durationSec: 10,
      ro: null,
    };
  },
  computed: {
    boxStyle() {
      if (!this.isOverflow) return {};
      return {
        '--mq-dur': `${this.durationSec}s`,
      };
    },
    trackStyle() {
      if (!this.isOverflow) return {};
      return {
        '--mq-gap': `${this.gap}px`,
        '--mq-shift': `-${this.shiftPx}px`,
        '--mq-dur': `${this.durationSec}s`,
      };
    },
  },
  watch: {
    text() {
      this.$nextTick(() => this.measure());
    },
    active(val) {
      if (val) this.$nextTick(() => this.measure());
    },
  },
  mounted() {
    this.$nextTick(() => this.measure());
    if (typeof ResizeObserver !== 'undefined' && this.$refs.box) {
      this.ro = new ResizeObserver(() => this.measure());
      this.ro.observe(this.$refs.box);
    }
  },
  beforeUnmount() {
    if (this.ro) {
      this.ro.disconnect();
      this.ro = null;
    }
  },
  methods: {
    measure() {
      const box = this.$refs.box;
      const item = this.$refs.measure;
      if (!box || !item) return;
      const boxW = box.clientWidth || 0;
      const textW = Math.ceil(item.scrollWidth || 0);
      if (boxW <= 0 || textW <= boxW + 2) {
        this.isOverflow = false;
        return;
      }
      const shift = textW + this.gap;
      this.shiftPx = shift;
      // 含起跑停顿 + 匀速滑行，视觉从容不急促
      this.durationSec = Math.max(
        6,
        Number((shift / this.speed + 2.4).toFixed(2))
      );
      this.isOverflow = true;
    },
  },
};
</script>

<style lang="scss" scoped>
.mobile-marquee {
  position: relative;
  width: 100%;
  min-width: 0;
  overflow: hidden;

  &.is-overflow {
    /* 双层羽化遮罩：起跑停顿期首字贴左保持锐利、右侧柔化；开始滑行后左缘同步羽化 */
    -webkit-mask-image:
      linear-gradient(90deg, #000 0%, #000 calc(100% - 16px), transparent 100%),
      linear-gradient(90deg, transparent 0px, #000 14px, #000 100%);
    mask-image:
      linear-gradient(90deg, #000 0%, #000 calc(100% - 16px), transparent 100%),
      linear-gradient(90deg, transparent 0px, #000 14px, #000 100%);
    -webkit-mask-size:
      100% 100%,
      calc(100% + 14px) 100%;
    mask-size:
      100% 100%,
      calc(100% + 14px) 100%;
    -webkit-mask-position:
      0 0,
      -14px 0;
    mask-position:
      0 0,
      -14px 0;
    -webkit-mask-repeat: no-repeat, no-repeat;
    mask-repeat: no-repeat, no-repeat;
    -webkit-mask-composite: source-in;
    mask-composite: intersect;
    animation: mobile-marquee-left-feather var(--mq-dur, 10s) linear infinite;

    .marquee-track {
      gap: var(--mq-gap, 42px);
      animation: mobile-marquee-glide var(--mq-dur, 10s) linear infinite;
      will-change: transform;
    }
  }

  &.is-paused,
  &.is-paused .marquee-track {
    animation-play-state: paused;
  }
}

.marquee-track {
  display: inline-flex;
  align-items: baseline;
  white-space: nowrap;
}

.marquee-item {
  display: inline-block;
  flex-shrink: 0;
  white-space: nowrap;
}

@keyframes mobile-marquee-glide {
  0%,
  16% {
    transform: translate3d(0, 0, 0);
  }
  100% {
    transform: translate3d(var(--mq-shift, -120px), 0, 0);
  }
}

@keyframes mobile-marquee-left-feather {
  0%,
  16% {
    -webkit-mask-position:
      0 0,
      -14px 0;
    mask-position:
      0 0,
      -14px 0;
  }
  20%,
  95% {
    -webkit-mask-position:
      0 0,
      0 0;
    mask-position:
      0 0,
      0 0;
  }
  100% {
    -webkit-mask-position:
      0 0,
      -14px 0;
    mask-position:
      0 0,
      -14px 0;
  }
}

@media (prefers-reduced-motion: reduce) {
  .mobile-marquee.is-overflow,
  .mobile-marquee.is-overflow .marquee-track {
    animation: none;
  }
}
</style>
