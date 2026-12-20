<template>
  <div
    class="theme-visualizer"
    :class="[effect, { running: playing }]"
    :style="{ '--played': progress + '%' }"
    aria-hidden="true"
  >
    <template v-if="effect !== 'ring'">
      <i
        v-for="n in count"
        :key="n"
        :class="{ elapsed: (n - 1) / count < progress / 100 }"
        :style="{ '--beat': n, height: height(n) }"
      />
    </template>
  </div>
</template>

<script>
// 使用已有播放进度绘制时间轴。律动仅由 CSS 驱动，暂停时停止。
export default {
  name: 'ThemeVisualizer',
  props: {
    node: { type: Object, required: true },
    ctx: { type: Object, required: true },
  },
  computed: {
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
  methods: {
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
