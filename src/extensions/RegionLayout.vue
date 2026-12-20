<template>
  <div
    class="region-layout"
    :class="{ horizontal: node.type === 'Row', framed: node.type === 'Card' }"
    :style="dimensions"
  >
    <slot v-if="node.type === 'Region'" :region="node" />
    <RegionLayout
      v-for="(child, index) in node.children"
      :key="index"
      :node="child"
    >
      <template #default="props"><slot v-bind="props" /></template>
    </RegionLayout>
  </div>
</template>

<script>
// 只把尺寸写入受限数值属性，页面数据和组件均由插槽所在的宿主提供。
export default {
  name: 'RegionLayout',
  props: { node: { type: Object, required: true } },
  computed: {
    dimensions() {
      const { gap, padding, weight } = this.node;
      const style = {};
      if (Number.isInteger(gap))
        style.gap = Math.min(80, Math.max(0, gap)) + 'px';
      if (Number.isInteger(padding))
        style.padding = Math.min(48, Math.max(0, padding)) + 'px';
      if (Number.isInteger(weight))
        style.flexGrow = Math.min(12, Math.max(1, weight));
      if (Number.isInteger(this.node.radius))
        style.borderRadius = Math.min(48, Math.max(0, this.node.radius)) + 'px';
      if (this.node.tone === 'accent')
        style.background = 'var(--color-primary-bg)';
      if (this.node.tone === 'muted')
        style.background = 'var(--color-secondary-bg)';
      return style;
    },
  },
};
</script>

<style scoped>
.region-layout {
  display: flex;
  flex-direction: column;
  min-width: 0;
  box-sizing: border-box;
  gap: var(--ypm-plugin-gap, 12px);
}
.horizontal {
  flex-direction: row;
  flex-wrap: wrap;
}
.region-layout:empty {
  display: none;
}
.horizontal > .region-layout {
  flex: 1 1 var(--region-min, 280px);
}
.framed {
  background: var(--ypm-plugin-surface, var(--color-secondary-bg));
  border: 1px solid var(--ypm-plugin-border, var(--color-popup-border));
  border-radius: var(--ypm-plugin-radius, 20px);
  padding: 16px;
  backdrop-filter: blur(var(--ypm-plugin-blur, 16px));
}
</style>
