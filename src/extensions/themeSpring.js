// 弹簧状态仅留在动效控制器中。重新定位目标时沿用速度，避免逐帧写入 Vue 状态。
export function advanceSpring(state, target, elapsed, spring) {
  const { stiffness = 180, damping = 22 } = spring || {};
  // 单帧最多追赶 64ms，子步限制在 1/240 秒以内以适配不同刷新率。
  const dt = Math.min(elapsed, 0.064);
  const steps = Math.ceil(dt * 240);
  const h = dt / Math.max(steps, 1);
  for (let i = 0; i < steps; i++) {
    state.v += ((target - state.x) * stiffness - state.v * damping) * h;
    state.x += state.v * h;
  }
  if (Math.abs(state.x - target) > 0.025 || Math.abs(state.v) > 0.15)
    return true;
  state.x = target;
  state.v = 0;
  return false;
}

export function frameLoop(draw) {
  let handle = null;
  let last;
  function tick(time) {
    handle = null;
    const dt = Math.max(0, (time - last) / 1000);
    last = time;
    if (draw(dt)) handle = requestAnimationFrame(tick);
  }
  return {
    start() {
      if (handle !== null) return;
      last = performance.now();
      handle = requestAnimationFrame(tick);
    },
    stop() {
      if (handle !== null) cancelAnimationFrame(handle);
      handle = null;
    },
  };
}

// 先让文档流到达目标位置，再用旧行坐标补偿窗口裁剪带来的跳动。
// 滚动层仅在切句或尺寸变化时测量，逐帧只更新仍在运动的行。
export function createLyricFollow(viewport) {
  let rows = new Map();
  function paint(el, row) {
    el.style.transform = row.x ? `translateY(${row.x}px)` : '';
  }
  const loop = frameLoop(dt => {
    let active = false;
    for (const [el, row] of rows) {
      if (row.x === 0 && row.v === 0) continue;
      const wait = Math.min(row.delay, dt);
      row.delay -= wait;
      if (advanceSpring(row, 0, dt - wait, row.spring)) active = true;
      paint(el, row);
    }
    return active;
  });
  function reset() {
    loop.stop();
    for (const el of rows.keys()) el.style.transform = '';
    rows.clear();
  }
  function focus(motion, immediate) {
    const current = viewport.querySelector('.is-active');
    const height = viewport.clientHeight;
    if (!current || !height) {
      reset();
      return;
    }
    const list = current.parentElement;
    const anchor = height * (motion.lyricAnchor ?? 0.46);
    const from = Math.max(0, anchor - list.firstElementChild.offsetHeight / 2);
    const to = Math.max(
      0,
      height - anchor - list.lastElementChild.offsetHeight / 2
    );
    list.style.paddingBlock = `${from}px ${to}px`;
    viewport.scrollTop = current.offsetTop + current.offsetHeight / 2 - anchor;
    const scroll = viewport.scrollTop;
    const elements = Array.from(list.children);
    const index = elements.indexOf(current);
    const next = new Map();
    let active = false;
    for (const [i, el] of elements.entries()) {
      const y = el.offsetTop + el.offsetHeight / 2 - scroll;
      const prev = rows.get(el);
      const row = { y, v: 0, x: 0, delay: 0, spring: motion.spring };
      if (prev && !immediate && motion.spring) {
        row.x = Math.max(-height, Math.min(height, prev.y + prev.x - y));
        row.v = prev.v;
        if (Math.abs(row.v) < 1)
          row.delay = Math.min(
            0.24,
            (Math.abs(i - index) * (motion.staggerMs || 0)) / 1000
          );
        if (row.x || row.v) active = true;
      }
      next.set(el, row);
    }
    rows = next;
    for (const [el, row] of rows) paint(el, row);
    if (active) loop.start();
    else loop.stop();
  }
  return { focus, reset };
}

// 只变换新封面本身，不复制图片或创建另一份可交互控件。
export function flyCover(cover, from) {
  if (!cover?.animate || !from?.width || !from?.height) return null;
  const to = cover.getBoundingClientRect();
  if (!to.width || !to.height) return null;
  const dx = from.left - to.left + (from.width - to.width) / 2;
  const dy = from.top - to.top + (from.height - to.height) / 2;
  const sx = from.width / to.width;
  const sy = from.height / to.height;
  return cover.animate(
    [
      { transform: `translate(${dx}px,${dy}px) scale(${sx},${sy})` },
      { transform: 'none' },
    ],
    { duration: 410, easing: 'cubic-bezier(0.2,0.8,0.19,1)' }
  );
}

// 使用侧栏内部坐标，因此滚动时选中背景与条目一起移动，不需要 scroll 监听。
export function createSelectionLens(dock, lens, spring) {
  const preference = window.matchMedia?.('(prefers-reduced-motion: reduce)');
  const y = { x: 0, v: 0 };
  let target;
  function paint() {
    lens.style.transform = `translateY(${y.x}px)`;
  }
  const loop = frameLoop(dt => {
    const moving = advanceSpring(y, target, dt, spring());
    paint();
    return moving;
  });
  function sync() {
    const current = dock.querySelector('a.router-link-exact-active');
    if (!current?.offsetHeight || !dock.clientWidth || preference?.matches) {
      loop.stop();
      target = null;
      lens.style.visibility = 'hidden';
      lens.removeAttribute('data-active');
      return;
    }
    const frame = dock.getBoundingClientRect();
    const rect = current.getBoundingClientRect();
    const top = rect.top - frame.top + dock.scrollTop - dock.clientTop;
    const radius = getComputedStyle(current).borderRadius;
    Object.assign(lens.style, {
      visibility: 'visible',
      borderRadius: radius,
      left: rect.left - frame.left + dock.scrollLeft - dock.clientLeft + 'px',
      width: rect.width + 'px',
      height: rect.height + 'px',
    });
    lens.setAttribute('data-active', '');
    if (target == null) {
      y.x = top;
      y.v = 0;
      paint();
    } else if (target !== top) {
      loop.start();
    }
    target = top;
  }
  const observer =
    typeof ResizeObserver !== 'undefined' ? new ResizeObserver(sync) : null;
  observer?.observe(dock);
  const regions = dock.querySelector('.region-layout');
  if (regions) observer?.observe(regions);
  preference?.addEventListener('change', sync);
  sync();
  return {
    sync,
    dispose() {
      loop.stop();
      observer?.disconnect();
      preference?.removeEventListener('change', sync);
    },
  };
}
