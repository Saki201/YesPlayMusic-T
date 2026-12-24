<template>
  <dialog
    ref="dialog"
    class="surface-preferences"
    aria-labelledby="surface-prefs-title"
    @click.self="close"
  >
    <div class="prefs-card">
      <header>
        <div
          ><h2 id="surface-prefs-title">偏好设置</h2
          ><small
            >{{ brand }} · {{ surface.preferences || '主题设置' }}</small
          ></div
        >
        <button title="关闭设置（Esc）" aria-label="关闭设置" @click="close"
          >✕</button
        >
      </header>
      <div class="prefs-scroll">
        <h3>主题外观</h3>
        <section>
          <div v-if="palettes.length" class="swatches">
            <button
              v-for="p of palettes"
              :key="p.name"
              :aria-pressed="selected === p"
              @click="choose(p)"
            >
              <i :style="{ background: p.background, '--dot': p.accent }"></i>
              <b>{{ p.name }}</b><small>{{ p.note }}</small>
            </button>
          </div>
          <small
            >当前方案 · {{ selected?.name || '跟随主题' }} ·
            配色会同步切换客户端明暗模式</small
          >
          <label
            >玻璃效果强度<select
              :value="quality"
              @change="setQuality($event.target.value)"
            >
              <option value="theme">跟随主题</option
              ><option value="off">关闭</option
              ><option value="standard">标准</option
              ><option value="high">强 · 实时折射</option>
            </select></label
          >
          <label
            >毛玻璃透明度<input
              v-model.number="options.opacity"
              type="range"
              min="10"
              max="100"
              :disabled="quality === 'off'"
            /><output>{{ options.opacity }}%</output></label
          >
          <label
            >封面氛围透出主页<input v-model="options.ambient" type="checkbox"
          /></label>
          <label
            >非当前歌词渐进景深模糊<input
              v-model="options.depth"
              type="checkbox"
          /></label>
        </section>
        <h3>播放与账号</h3>
        <section>
          <button class="more" @click="navigate('/settings')"
            >全部设置 · 播放、音质与插件 <span>›</span></button
          >
          <button class="more" @click="navigate('/library')"
            >音乐库与账号 <span>›</span></button
          >
        </section>
        <button class="reset" @click="reset">跟随主题与系统外观</button>
      </div>
    </div>
  </dialog>
</template>
<script>
import { changeAppearance } from '@/utils/common';
import { preferenceKey } from './surface';
import { extensionManager } from './manager';

const defaults = surface => ({
  name: '',
  opacity: Math.max(10, surface.opacity ?? 100),
  ambient: true,
  depth: false,
});
function readOptions(key, palettes, surface) {
  const options = defaults(surface);
  try {
    const saved = JSON.parse(localStorage.getItem(key));
    if (saved && typeof saved === 'object') {
      if (palettes.some(p => p.name === saved.name)) options.name = saved.name;
      if (
        Number.isInteger(saved.opacity) &&
        saved.opacity >= 10 &&
        saved.opacity <= 100
      )
        options.opacity = saved.opacity;
      options.ambient = saved.ambient !== false;
      options.depth = saved.depth === true;
    }
  } catch {
    /* 存储受限时仍可临时调整。 */
  }
  return options;
}
export default {
  name: 'SurfacePreferences',
  props: {
    surface: { type: Object, required: true },
    brand: { type: String, required: true },
    pluginId: { type: String, required: true },
  },
  emits: ['options'],
  data() {
    const key = preferenceKey(extensionManager.state.profile, this.pluginId);
    return {
      key,
      options: readOptions(key, this.surface.palettes || [], this.surface),
    };
  },
  computed: {
    palettes() {
      return (this.surface.palettes || []).map(p => ({
        ...p,
        background: 'linear-gradient(135deg,' + p.colors.join(',') + ')',
      }));
    },
    quality() {
      return extensionManager.state.glassQuality;
    },
    selected() {
      return this.palettes.find(p => p.name === this.options.name);
    },
    presentation() {
      const p = this.selected;
      const style = {
        '--surface-opacity': this.options.opacity + '%',
        '--lyric-depth': this.options.depth
          ? (this.surface.depth ?? 1) + 'px'
          : '0px',
      };
      if (p)
        Object.assign(style, {
          '--color-primary': p.accent,
          '--color-primary-bg': p.accent + '1c',
          '--color-track-playing-bg': p.accent + '17',
          '--surface-bg': p.background,
        });
      return { style, ambient: this.options.ambient };
    },
  },
  watch: {
    selected: {
      immediate: true,
      handler(p, previous) {
        if (p || previous)
          changeAppearance(p?.mode ?? this.$store.state.settings.appearance);
      },
    },
    '$store.state.settings.appearance'() {
      this.options.name = '';
    },
    presentation: {
      immediate: true,
      handler(value) {
        this.$emit('options', value);
      },
    },
    options: {
      deep: true,
      handler(value) {
        try {
          localStorage.setItem(this.key, JSON.stringify(value));
        } catch {
          /* 仅本次会话生效。 */
        }
      },
    },
    '$route.fullPath'() {
      this.close();
    },
  },
  beforeUnmount() {
    if (this.selected) changeAppearance(this.$store.state.settings.appearance);
  },
  methods: {
    open() {
      this.$refs.dialog.showModal();
    },
    close() {
      this.$refs.dialog?.close();
    },
    navigate(path) {
      this.close();
      this.$router.push(path);
    },
    setQuality(value) {
      extensionManager.setGlassQuality(value);
    },
    choose(p) {
      this.options.name = p.name;
      this.options.ambient = !!p.ambient;
    },
    reset() {
      this.options = defaults(this.surface);
      this.setQuality('theme');
    },
  },
};
</script>
