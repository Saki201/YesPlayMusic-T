<template>
  <div :data-page-layout="layout ? name : undefined" :style="layout?.style">
    <div
      v-for="(style, index) in layout?.frames"
      :key="index"
      aria-hidden="true"
      class="page-frame"
      :style="style"
    />
    <slot :regions="layout?.regions || {}" />
  </div>
</template>

<script>
import { extensionManager } from './manager';
import { PLUGIN_CONTRACT } from './contract';

// 各页区域沿用 clientRegions 的顺序。主题只写部分区域时，其余功能仍然可达。
function completeLayout(root, names) {
  const remaining = new Set(names);
  function prune(node) {
    if (node.type === 'Region')
      return remaining.delete(node.name) ? node : null;
    const children = node.children.map(prune).filter(Boolean);
    return children.length ? { ...node, children } : null;
  }
  const tree = prune(root);
  if (!remaining.size) return tree;
  const missing = Array.from(remaining, name => ({ type: 'Region', name }));
  return { type: 'Column', children: tree ? [tree, ...missing] : missing };
}

function bounded(value, min, max, fallback) {
  return Number.isInteger(value)
    ? Math.min(max, Math.max(min, value))
    : fallback;
}

// 把嵌套行列映射到同一个网格。只更新区域位置，不重建输入框、虚拟列表或设置面板。
function pageGrid(tree) {
  const boundaries = new Set([0, 1]);
  const cells = [];
  const frames = [];
  const regions = {};
  function visit(node, left, right, top, margin) {
    const framed = node.type === 'Card';
    const padding = bounded(node.padding, 0, 48, framed ? 16 : 0);
    const cell = { node, left, right, top, margin, padding, bottom: top + 1 };
    cells.push(cell);
    if (node.type === 'Region') return cell.bottom;
    const row = node.type === 'Row';
    const weights = node.children.map(child => bounded(child.weight, 1, 12, 1));
    const total = weights.reduce((sum, part) => sum + part, 0);
    const halfGap = bounded(node.gap, 0, 80, 24) / 2;
    const inset = margin.map(side => side + padding);
    let x = left;
    let y = top;
    for (const [index, child] of node.children.entries()) {
      const last = index === weights.length - 1;
      const next =
        row && !last ? x + ((right - left) * weights[index]) / total : right;
      boundaries.add(next);
      const edges = [...inset];
      if (index > 0) edges[row ? 3 : 0] = halfGap;
      if (!last) edges[row ? 1 : 2] = halfGap;
      const end = visit(child, x, next, row ? top : y, edges);
      y = Math.max(y, end);
      if (row) x = next;
    }
    cell.bottom = y;
    return y;
  }
  visit(tree, 0, 1, 1, [0, 0, 0, 0]);
  const lines = [...boundaries].sort((a, b) => a - b);
  const columns = lines
    .slice(1)
    .map((x, i) => 'minmax(0, ' + (x - lines[i]) + 'fr)');
  for (const { node, left, right, top, bottom, margin, padding } of cells) {
    const style = {
      gridColumn: `${lines.indexOf(left) + 1} / ${lines.indexOf(right) + 1}`,
      gridRow: `${top} / ${bottom}`,
      margin: margin.map(side => side + 'px').join(' '),
    };
    if (node.tone === 'accent') style.background = 'var(--color-primary-bg)';
    if (node.tone === 'muted') style.background = 'var(--color-secondary-bg)';
    if (Number.isInteger(node.radius))
      style.borderRadius = bounded(node.radius, 0, 48, 0) + 'px';
    if (node.type === 'Region') {
      if (padding) style.padding = padding + 'px';
      style.order = Object.keys(regions).length;
      regions[node.name] = {
        style,
        'data-page-region': node.name,
        'data-full-width': left === 0 && right === 1,
      };
    } else if (node.type === 'Card' || style.background) {
      frames.push(style);
    }
  }
  return {
    regions,
    frames,
    style: { gridTemplateColumns: columns.join(' '), gap: 0 },
  };
}

export default {
  name: 'PageLayout',
  props: {
    name: { type: String, required: true },
    inactive: { type: [Array, String], default: '' },
  },
  emits: ['reflow'],
  computed: {
    layout() {
      if (extensionManager.currentPlatform !== 'desktop') return null;
      const { view } = extensionManager.resolveSlot('desktop', this.name);
      if (!view) return null;
      const inactive = Array.isArray(this.inactive)
        ? this.inactive
        : [this.inactive];
      const names = PLUGIN_CONTRACT.clientRegions[this.name].filter(
        name => !inactive.includes(name)
      );
      const tree = completeLayout(view, names);
      return tree ? pageGrid(tree) : null;
    },
  },
  watch: {
    layout: {
      flush: 'post',
      handler() {
        this.$emit('reflow');
      },
    },
  },
};
</script>

<style lang="scss">
#app [data-page-layout] {
  display: grid;
  align-items: start;
  min-width: 0;
  isolation: isolate;
  .page-frame {
    pointer-events: none;
    z-index: -1;
    align-self: stretch;
    border: 1px solid var(--ypm-plugin-border, var(--color-popup-border));
    border-radius: var(--ypm-plugin-radius, 20px);
    background: var(--ypm-plugin-surface, var(--color-secondary-bg));
  }
  [data-page-region] {
    min-width: 0;
    max-width: 100%;
    box-sizing: border-box;
    overflow-wrap: anywhere;
  }
  .page-group {
    display: contents;
  }
  .playlist-info {
    width: auto;
    flex-wrap: wrap;
    gap: 28px;
    .cover {
      width: min(288px, 100%);
    }
    .cover-container img {
      width: 100% !important;
      height: auto !important;
    }
    .info {
      margin-left: 0;
      flex: 1 1 300px;
      min-width: 0;
    }
    .buttons {
      flex-wrap: wrap;
      row-gap: 10px;
    }
  }
  .settings-sidebar {
    width: auto;
    &[data-full-width='true'] {
      position: static;
      .sidebar-nav {
        flex-flow: row wrap;
      }
      .nav-item {
        width: auto;
      }
    }
  }
  .tabs-row {
    flex-wrap: wrap;
    gap: 12px;
  }
  .liked-songs {
    min-height: 176px;
    align-self: stretch;
  }
  &.search-page {
    margin-top: 28px;
  }
}
@media (max-width: 1049px) {
  #app [data-page-layout] {
    display: flex;
    flex-direction: column;
    align-items: stretch;
    gap: 20px !important;
    .page-frame {
      display: none;
    }
    [data-page-region] {
      flex: none;
      margin: 0 !important;
    }
    .settings-sidebar {
      position: static;
      .sidebar-nav {
        flex-flow: row wrap;
      }
      .nav-item {
        width: auto;
      }
    }
  }
}
</style>
