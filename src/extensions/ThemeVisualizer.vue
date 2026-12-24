<template>
  <div
    class="theme-visualizer"
    :class="[
      effect,
      { running: playing && node.source !== 'spectrum', spectrum },
    ]"
    :style="{ '--played': progress + '%' }"
    aria-hidden="true"
  >
    <template v-if="effect !== 'ring'">
      <i
        v-for="n in count"
        :key="n"
        :class="{ elapsed: (n - 1) / count < progress / 100 }"
        :style="{ '--beat': n, height: spectrum ? '100%' : height(n) }"
      />
    </template>
  </div>
</template>

<script>
import {
  renderVisualization,
  subscribeVisualization,
} from './audioVisualization';

export default {
  name: 'ThemeVisualizer',
  props: {
    node: { type: Object, required: true },
    ctx: { type: Object, required: true },
  },
  data() {
    return { inView: true, active: true };
  },
  computed: {
    spectrum() {
      return this.node.source === 'spectrum' && this.ctx.canReadSpectrum;
    },
    sampling() {
      return (
        this.spectrum &&
        this.active &&
        this.inView &&
        this.playing &&
        !this.ctx.snapshot.muted &&
        this.ctx.snapshot.volume !== 0
      );
    },
    effect() {
      return ['ring', 'wave'].includes(this.node.variant)
        ? this.node.variant
        : 'bars';
    },
    count() {
      return Number.isInteger(this.node.count)
        ? Math.min(64, Math.max(8, this.node.count))
        : 32;
    },
    playing() {
      return this.ctx.visible && this.ctx.snapshot.playing;
    },
    progress() {
      const duration = this.ctx.snapshot.durationMs;
      return duration > 0
        ? Math.max(0, Math.min(100, (this.ctx.positionMs * 100) / duration))
        : 0;
    },
  },
  watch: {
    sampling: 'syncSampling',
    effect: 'syncSampling',
    spectrum: 'observe',
  },
  mounted() {
    this.observe();
    this.syncSampling();
  },
  activated() {
    this.active = true;
  },
  deactivated() {
    this.active = false;
  },
  beforeUnmount() {
    this.observer?.disconnect();
    this.stopSampling?.();
  },
  methods: {
    observe() {
      this.observer?.disconnect();
      if (this.spectrum && window.IntersectionObserver) {
        this.inView = false;
        this.observer = new window.IntersectionObserver(entries => {
          this.inView = entries[entries.length - 1]?.isIntersecting === true;
        });
        this.observer.observe(this.$el);
      } else {
        this.inView = true;
      }
    },
    syncSampling() {
      this.stopSampling?.();
      this.stopSampling = null;
      const el = this.$el;
      if (!el) return;
      el.style.transform = '';
      renderVisualization(el, 'bars', null);
      const player = this.$store?.state?.player;
      if (this.sampling && player)
        this.stopSampling = subscribeVisualization(player, frame =>
          renderVisualization(el, this.effect, frame)
        );
    },
    height(n) {
      const phase =
        this.effect === 'wave' ? (n * 3 * Math.PI) / this.count : n * 7.74;
      return 20 + 80 * Math.abs(Math.sin(phase)) + '%';
    },
  },
};
</script>

<style scoped>
.theme-visualizer {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 3px;
  height: 36px;
  width: min(100%, 420px);
  color: var(--ypm-plugin-text, var(--color-text));
  pointer-events: none;
}
i {
  flex: 1;
  max-width: 6px;
  background: currentColor;
  opacity: 0.32;
  border-radius: 10px;
}
i.elapsed {
  opacity: 1;
  color: var(--ypm-plugin-accent, var(--color-primary));
}
.bars {
  align-items: flex-end;
}
.bars i {
  transform-origin: center bottom;
}
.spectrum i {
  transform: scaleY(0.06);
}
.ring {
  width: 64px;
  height: 64px;
  flex: none;
  border-radius: 50%;
  background: conic-gradient(
    var(--ypm-plugin-accent, var(--color-primary)) var(--played),
    color-mix(in srgb, currentColor 24%, transparent) 0
  );
  mask-image: radial-gradient(closest-side, transparent 82%, black 86%);
}
@media (prefers-reduced-motion: no-preference) {
  .spectrum i,
  .spectrum.ring {
    transition: transform 90ms ease-out;
  }
  .running i {
    animation: pulse 780ms ease-in-out infinite alternate;
    animation-delay: calc(-117ms * var(--beat));
  }
  .running.wave i {
    animation-delay: calc(-45ms * var(--beat));
  }
}
@keyframes pulse {
  to {
    transform: scaleY(0.34);
  }
}
</style>
