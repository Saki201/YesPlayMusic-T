<script>
import { h, Fragment, reactive, onBeforeUnmount } from 'vue';
import { timeline } from './timeline';
import { extensionManager } from '../manager';
import {
  defaultInterface,
  pathValue,
  allowedValues,
  allowedAction,
} from './runtime';
import { glassQuality } from '../glassMaterial';
import GlassLens from '../GlassLens.vue';

const scalar = value =>
  ['number', 'string', 'boolean'].includes(typeof value) ? String(value) : '';
function menuItems(nodes) {
  return nodes.flatMap(v =>
    v.type === Fragment && Array.isArray(v.children)
      ? menuItems(v.children)
      : [v]
  );
}
function renderPart(node, slots) {
  const children = slots[node.name]?.() || [];
  if (node.index === undefined) return children;
  const items = menuItems(children);
  if (node.index < items.length) items.unshift(...items.splice(node.index, 1));
  return items;
}

export default {
  name: 'InterfaceLayout',
  inheritAttrs: false,
  props: {
    name: { type: String, required: true },
    values: { type: Object, default: () => ({}) },
    actions: { type: Object, default: () => ({}) },
    manager: { type: Object, default: () => extensionManager },
  },
  setup(props, { slots }) {
    let local,
      previous,
      live = true;
    onBeforeUnmount(() => {
      live = false;
      previous = null;
    });
    return () => {
      const name = props.name;
      const source = props.manager.activeInterface;
      if (previous !== source) {
        previous = source;
        local = null;
      }
      const external = source?.view.templates[name];
      const nodes = external || defaultInterface.templates[name];
      // 默认部件直接返回原始 VNode，保留宿主的 refs、事件和子代选择器。
      const renderDefaults = () =>
        defaultInterface.templates[name].flatMap(p => renderPart(p, slots));
      if (nodes.every(n => n.type === 'Part'))
        return nodes.flatMap(n => renderPart(n, slots));
      const permissions = source.plugin.grantedPermissions;
      const values = allowedValues(name, permissions, props.values);
      const active = () => live && source === props.manager.activeInterface;
      local ??= reactive(Object.create(null));
      function run(key) {
        if (!active()) return;
        const fn = allowedAction(name, permissions, props.actions, key);
        if (fn) return fn();
      }
      let budget = 512;
      function render(items, scope, prefix = '') {
        return items.flatMap((n, index) => {
          if (--budget < 0) throw new Error('界面模板展开过大');
          if (n.type === 'Part') return renderPart(n, slots);
          if (n.type === 'Omit') return [];
          const binding = n.bind ? pathValue(scope, n.bind) : null;
          if (n.type === 'When')
            return Boolean(binding) !== Boolean(n.reverse)
              ? render(n.children, scope, prefix + index + '.')
              : [];
          if (n.type === 'Each')
            return Array.isArray(binding)
              ? binding
                  .slice(0, 64)
                  .flatMap((item, i) =>
                    render(
                      n.children,
                      { ...scope, item, index: i },
                      prefix + index + '.'
                    )
                  )
              : [];
          const style = {
            gap: n.gap == null ? undefined : n.gap + 'px',
            borderRadius: n.radius == null ? undefined : n.radius + 'px',
            fontSize: n.size == null ? undefined : n.size + 'px',
            color: n.color,
          };
          if (n.motion)
            Object.assign(style, {
              '--if-duration': (n.durationMs ?? 260) + 'ms',
              '--if-delay': (n.delayMs ?? 0) + 'ms',
              '--if-curve': n.curve || 'ease',
            });
          const attrs = {
            class: ['ypm-interface-node', n.className],
            style,
            'data-node': n.type,
            key:
              source.instanceKey +
              ':' +
              prefix +
              index +
              ':' +
              (scope.index ?? '') +
              ':' +
              n.type +
              ':' +
              (n.className || ''),
            'data-motion': n.motion,
            'data-trigger': n.motion ? n.trigger || 'enter' : undefined,
          };
          if (n.frames) Object.assign(attrs, timeline(n));
          if (n.swipeLeft || n.swipeRight) {
            const press = attrs.onPointerdown;
            let down;
            attrs.onPointerdown = e => {
              press?.(e);
              down = { id: e.pointerId, x: e.clientX, y: e.clientY };
            };
            attrs.onPointercancel = () => {
              down = null;
            };
            attrs.onPointerup = e => {
              if (!down || down.id !== e.pointerId) return;
              const dx = e.clientX - down.x,
                dy = e.clientY - down.y;
              down = null;
              if (Math.abs(dx) >= 48 && Math.abs(dx) > Math.abs(dy) * 2)
                return run(dx < 0 ? n.swipeLeft : n.swipeRight);
            };
          }
          const label = scalar(binding) || n.label || '';
          if (n.type === 'Text') return [h('span', attrs, label)];
          if (n.type === 'Spacer')
            return [h('span', { ...attrs, 'aria-hidden': 'true' })];
          if (n.type === 'Icon')
            return [
              h(
                'svg',
                {
                  ...attrs,
                  class: [attrs.class, 'svg-icon'],
                  'data-icon': n.icon || n.name,
                  'aria-hidden': 'true',
                },
                [h('use', { href: '#icon-' + (n.icon || n.name) })]
              ),
            ];
          if (n.type === 'Button')
            return [
              h(
                'button',
                {
                  ...attrs,
                  type: 'button',
                  disabled:
                    !n.toggle &&
                    !allowedAction(name, permissions, props.actions, n.action),
                  'aria-pressed': n.toggle ? !!local[n.toggle] : undefined,
                  onClick: e => {
                    e.stopPropagation();
                    if (!active()) return;
                    if (n.toggle) local[n.toggle] = !local[n.toggle];
                    return run(n.action);
                  },
                },
                label
              ),
            ];
          const children = render(n.children, scope);
          if (n.type === 'Glass') {
            const material = source.plugin.themeEngine?.material;
            const quality = glassQuality(
              material,
              props.manager.state.glassQuality,
              'desktop'
            );
            if (quality !== 'off') {
              style.backdropFilter =
                'blur(' +
                (material.blur ?? 15) +
                'px) saturate(' +
                (material.saturation ?? 1.35) +
                ') var(--ypm-lens, )';
              style.background =
                'color-mix(in srgb,var(--color-solid-bg) ' +
                (material.opacity ?? 0.8) * 100 +
                '%,transparent)';
              if (
                quality === 'high' &&
                !/^(track|cover|queue.row|download.row|lyrics.line)/.test(name)
              )
                children.unshift(
                  h(GlassLens, { material, key: 'lens' + index })
                );
            }
          }
          return [h('div', attrs, children)];
        });
      }
      try {
        return render(nodes, { ...values, state: local });
      } catch (error) {
        queueMicrotask(() => {
          if (active())
            props.manager.reportSlotFailure(
              'desktop',
              'client.interface',
              source.plugin.id,
              error
            );
        });
        return renderDefaults();
      }
    };
  },
};
</script>

<style>
.ypm-interface-node[data-node='Row'],
.ypm-interface-node[data-node='Column'] {
  display: flex;
  min-width: 0;
}
.ypm-interface-node[data-node='Column'] {
  flex-direction: column;
}
.ypm-interface-node[data-node='Spacer'] {
  flex: 1;
}
.ypm-interface-node[data-node='Glass'] {
  background: var(--color-solid-bg);
  position: relative;
}
.ypm-interface-node[data-node='Icon'] {
  width: 1em;
  height: 1em;
  fill: currentColor;
}
@media (prefers-reduced-motion: no-preference) {
  .ypm-interface-node[data-motion='fade'] {
    --if-opacity: 0.2;
  }
  .ypm-interface-node[data-motion='rise'] {
    --if-transform: translateY(14px);
  }
  .ypm-interface-node[data-motion='zoom'] {
    --if-transform: scale(0.9);
  }
  .ypm-interface-node[data-motion='slide'] {
    --if-transform: translateX(24px);
  }
  .ypm-interface-node[data-motion='lift'] {
    --if-transform: translateY(-5px);
  }
  .ypm-interface-node[data-motion='pulse'] {
    --if-transform: scale(1.08);
  }
  .ypm-interface-node[data-trigger='enter'] {
    animation: ypm-interface-enter var(--if-duration) var(--if-curve)
      var(--if-delay) backwards;
  }
  .ypm-interface-node:is([data-trigger='hover'], [data-trigger='press']) {
    transition:
      transform var(--if-duration) var(--if-curve) var(--if-delay),
      opacity var(--if-duration) var(--if-curve) var(--if-delay);
  }
  .ypm-interface-node[data-trigger='hover']:hover,
  .ypm-interface-node[data-trigger='press']:active {
    transform: var(--if-transform, none);
    opacity: var(--if-opacity, 1);
  }
}
@keyframes ypm-interface-enter {
  from {
    opacity: 0;
    transform: var(--if-transform, none);
  }
}
@media (prefers-reduced-transparency: reduce), (forced-colors: active) {
  .ypm-interface-node[data-node='Glass'] {
    backdrop-filter: none !important;
    background: var(--color-solid-bg) !important;
  }
}
</style>
