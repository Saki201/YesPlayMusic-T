// 只生成位移、旋转、缩放与透明度动画。元素离开或热切换时释放在途动画。
const playing = new WeakMap();
function stop(element) {
  playing.get(element)?.cancel();
  playing.delete(element);
}
export function timeline(node) {
  const start = element => {
    stop(element);
    if (
      !element?.animate ||
      globalThis.matchMedia?.('(prefers-reduced-motion: reduce)').matches
    )
      return;
    const frames = node.frames.map(
      ({ x = 0, y = 0, rotate = 0, scale = 100, opacity = 100 }) => ({
        transform:
          'translate(' +
          x +
          'px,' +
          y +
          'px) rotate(' +
          rotate +
          'deg) scale(' +
          scale / 100 +
          ')',
        opacity: opacity / 100,
      })
    );
    const animation = element.animate(frames, {
      duration: node.durationMs ?? 260,
      delay: node.delayMs ?? 0,
      easing: node.curve || 'ease',
      fill: 'backwards',
    });
    playing.set(element, animation);
    animation.onfinish = () => {
      if (playing.get(element) === animation) playing.delete(element);
    };
  };
  const hooks = { onVnodeBeforeUnmount: vnode => stop(vnode.el) };
  if (node.trigger === 'press')
    hooks.onPointerdown = e => start(e.currentTarget);
  else if (node.trigger === 'hover')
    hooks.onPointerenter = e => start(e.currentTarget);
  else hooks.onVnodeMounted = vnode => start(vnode.el);
  return hooks;
}
