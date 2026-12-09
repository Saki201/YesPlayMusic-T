// 速度按 CSS 像素/秒计算，保留不足一个像素的位移以适配高刷新率。
export function createDragAutoScroll(edge, maxSpeed, gradual = false) {
  let frame = 0;
  let host;
  let speed = 0;
  let previousTime = 0;
  let remainder = 0;

  function stop() {
    cancelAnimationFrame(frame);
    frame = 0;
    speed = 0;
    remainder = 0;
    host = null;
  }

  function step(now) {
    const elapsed = Math.max(0, Math.min(now - previousTime, 50));
    previousTime = now;
    const distance = remainder + (speed * elapsed) / 1000;
    const pixels = Math.trunc(distance);
    remainder = distance - pixels;
    if (pixels) {
      const before = host.scrollTop;
      host.scrollTop += pixels;
      if (host.scrollTop === before) {
        stop();
        return;
      }
    }
    frame = requestAnimationFrame(step);
  }

  function update(container, pointerY) {
    if (!container) return stop();
    const { top, bottom } = container.getBoundingClientRect();
    const band = Math.min(edge, (bottom - top) / 2);
    const offset =
      Math.min(0, pointerY - top - band) +
      Math.max(0, pointerY - bottom + band);
    if (!offset || band <= 0) return stop();
    const direction = Math.sign(offset);
    if (container !== host || direction !== Math.sign(speed)) stop();
    host = container;
    speed = direction * maxSpeed;
    if (gradual) speed *= Math.min(1, Math.abs(offset) / band);
    if (!frame) {
      previousTime = performance.now();
      frame = requestAnimationFrame(step);
    }
  }

  return { update, stop };
}
