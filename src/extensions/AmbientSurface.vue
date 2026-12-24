<template>
  <div
    class="app-bg-layer ambient-surface"
    aria-hidden="true"
    :style="{
      '--fade-time': (options.durationMs ?? 420) + 'ms',
      opacity: options.opacity ?? 0.42,
    }"
  >
    <img
      v-for="(frame, i) in frames"
      :key="i"
      :src="frame || undefined"
      :class="{ current: i === active }"
      alt=""
    />
  </div>
</template>
<script>
import { getBlurredImage } from '@/utils/blurImage';

// 仅处理宿主生成的小图。取左右两组色样，控制明暗主题下的叠色强度。
function tint(image) {
  const canvas = document.createElement('canvas');
  canvas.width = 2;
  canvas.height = 1;
  const ctx = canvas.getContext('2d');
  if (!ctx) return [];
  ctx.drawImage(image, 0, 0, 2, 1);
  const pixels = ctx.getImageData(0, 0, 2, 1).data;
  return [0, 4].map(
    start => 'rgba(' + pixels.slice(start, start + 3).join(',') + ',0.16)'
  );
}

export default {
  name: 'AmbientSurface',
  props: {
    src: { type: String, required: true },
    options: { type: Object, required: true },
  },
  data() {
    return { frames: [null, null], active: 0, revision: 0 };
  },
  computed: {
    request() {
      return [this.src, this.options.saturation];
    },
  },
  watch: {
    request: 'load',
  },
  mounted() {
    this.owner = this.$el.parentElement;
    this.media = window.matchMedia?.(
      '(prefers-reduced-transparency:reduce), (forced-colors:active)'
    );
    this.media?.addEventListener('change', this.load);
    document.addEventListener('visibilitychange', this.load);
    this.load();
  },
  beforeUnmount() {
    this.revision++;
    document.removeEventListener('visibilitychange', this.load);
    this.media?.removeEventListener('change', this.load);
    this.clearTints();
  },
  methods: {
    clearTints() {
      this.owner?.style.removeProperty('--ypm-panel-tint');
      this.owner?.style.removeProperty('--ypm-control-tint');
    },
    async load() {
      const revision = ++this.revision;
      if (this.media?.matches) {
        this.frames = [null, null];
        this.clearTints();
        return;
      }
      if (document.hidden || !this.owner) return;
      const extraFilter = 'saturate(' + (this.options.saturation ?? 1.45) + ')';
      try {
        const source = await getBlurredImage(this.src, {
          size: 192,
          blur: 24,
          extraFilter,
        });
        if (revision !== this.revision) return;
        if (!source) throw new Error('封面无法取样');
        if (source === this.frames[this.active]) return;
        const img = new Image();
        img.src = source;
        await img.decode();
        if (revision !== this.revision) return;
        const [left, right] = tint(img);
        this.clearTints();
        if (left) {
          this.owner.style.setProperty('--ypm-panel-tint', left);
          this.owner.style.setProperty('--ypm-control-tint', right);
        }
        const next = 1 - this.active;
        this.frames[next] = source;
        this.active = next;
      } catch {
        if (revision === this.revision) {
          this.frames = [null, null];
          this.clearTints();
        }
      }
    },
  },
};
</script>
<style scoped>
.ambient-surface img {
  position: absolute;
  width: 100%;
  height: 100%;
  object-fit: cover;
  transform: scale(1.08);
  opacity: 0;
}
.ambient-surface .current {
  opacity: 1;
}
@media (prefers-reduced-motion: no-preference) {
  .ambient-surface img {
    transition: opacity var(--fade-time) ease-in-out;
  }
}
@media (prefers-reduced-transparency: reduce), (forced-colors: active) {
  .ambient-surface {
    display: none;
  }
}
</style>
