<template>
  <svg width="0" height="0" aria-hidden="true" class="ypm-lens-defs">
    <defs>
      <filter
        :id="id"
        x="0%"
        y="0%"
        width="100%"
        height="100%"
        color-interpolation-filters="sRGB"
      >
        <feImage
          ref="field"
          x="0"
          y="0"
          preserveAspectRatio="none"
          result="field"
        />
        <template v-for="c in channels" :key="c.name">
          <feDisplacementMap
            in="SourceGraphic"
            in2="field"
            xChannelSelector="R"
            yChannelSelector="G"
            :scale="c.scale"
            :result="'offset' + c.name"
          />
          <feColorMatrix
            v-if="channels.length > 1"
            :in="'offset' + c.name"
            :values="c.matrix"
            :result="c.name"
          />
        </template>
        <template v-if="channels.length > 1">
          <feBlend in="red" in2="green" mode="screen" result="rg" />
          <feBlend in="rg" in2="blue" mode="screen" />
        </template>
      </filter>
    </defs>
  </svg>
</template>

<script>
import { paintDisplacement } from './glassMaterial';

let serial = 0;
const masks = [
  '1 0 0 0 0  0 0 0 0 0  0 0 0 0 0  0 0 0 1 0',
  '0 0 0 0 0  0 1 0 0 0  0 0 0 0 0  0 0 0 1 0',
  '0 0 0 0 0  0 0 0 0 0  0 0 1 0 0  0 0 0 1 0',
];

export default {
  name: 'GlassLens',
  props: { material: { type: Object, required: true }, vertical: Boolean },
  data() {
    return { id: 'ypm-lens-' + ++serial, height: 0 };
  },
  computed: {
    channels() {
      const bend = this.material.strength ?? 0.045;
      const spread = this.material.dispersion ?? 0.008;
      return (spread ? ['red', 'green', 'blue'] : ['green']).map((name, i) => ({
        name,
        matrix: masks[i],
        scale: 2 * this.height * (bend * 2.6 + spread * 2.2 * (1 - i)),
      }));
    },
  },
  watch: {
    material: 'schedule',
  },
  mounted() {
    if (
      !window.ResizeObserver ||
      !window.CSS?.supports('backdrop-filter', 'url(#lens)') ||
      !window.SVGFEDisplacementMapElement
    )
      return;
    this.host = this.$el.parentElement;
    this.media = window.matchMedia(
      '(prefers-reduced-transparency:reduce), (forced-colors:active)'
    );
    this.media.addEventListener('change', this.schedule);
    document.addEventListener('visibilitychange', this.schedule);
    this.observer = new ResizeObserver(this.schedule);
    this.observer.observe(this.host);
    this.schedule();
  },
  beforeUnmount() {
    this.observer?.disconnect();
    this.media?.removeEventListener('change', this.schedule);
    document.removeEventListener('visibilitychange', this.schedule);
    clearTimeout(this.pending);
    this.resetLens();
    this.host = null;
  },
  methods: {
    resetLens() {
      this.host?.style.removeProperty('--ypm-lens');
      this.$refs.field?.removeAttribute('href');
    },
    schedule() {
      if (!this.host) return;
      clearTimeout(this.pending);
      this.resetLens();
      if (document.hidden || this.media.matches) return;
      // 连续拉伸窗口时先退到毛玻璃，稳定后再生成一次。
      this.pending = setTimeout(this.draw, 85);
    },
    draw() {
      if (!this.host) return;
      const w = this.host.offsetWidth,
        h = this.host.offsetHeight;
      if (
        !w ||
        !h ||
        w * h > (this.vertical ? 420000 : 240000) ||
        (this.vertical ? w > 320 : h > 180)
      )
        return;
      try {
        const canvas = document.createElement('canvas');
        canvas.width = w;
        canvas.height = h;
        const ctx = canvas.getContext('2d');
        if (!ctx) return;
        const data = ctx.createImageData(w, h);
        paintDisplacement(
          data.data,
          w,
          h,
          this.material.radius ?? 34,
          this.material.bevel ?? 16
        );
        ctx.putImageData(data, 0, 0);
        const field = this.$refs.field;
        this.height = this.vertical ? Math.min(w, 72) : h;
        field.setAttribute('width', w);
        field.setAttribute('height', h);
        field.setAttribute('href', canvas.toDataURL());
        this.host.style.setProperty('--ypm-lens', 'url(#' + this.id + ')');
      } catch {
        this.resetLens();
      }
    },
  },
};
</script>

<style scoped>
.ypm-lens-defs {
  position: absolute;
  pointer-events: none;
}
</style>
