import { createIdempotentDisposer } from '@/utils/platformAdapter';

/**
 * 在指定 DisposableScope 中注册一次性定时器。
 * 返回幂等取消函数，同时在 scope 释放时自动清理。
 *
 * @param {import('@/utils/platformAdapter').DisposableScope | null | undefined} scope
 * @param {() => void} callback
 * @param {number} delayMs
 * @returns {import('@/utils/platformAdapter').Disposer}
 */
export function registerTimeout(scope, callback, delayMs) {
  let active = true;
  let detach = null;
  const id = setTimeout(() => {
    if (!active) return;
    active = false;
    detach?.();
    callback();
  }, delayMs);
  const cancel = createIdempotentDisposer(() => {
    active = false;
    clearTimeout(id);
  });
  detach = scope ? scope.add(cancel) : null;
  return detach || cancel;
}

/**
 * 在指定 DisposableScope 中注册周期定时器。
 * 返回幂等取消函数，同时在 scope 释放时自动清理。
 *
 * @param {import('@/utils/platformAdapter').DisposableScope | null | undefined} scope
 * @param {() => void} callback
 * @param {number} intervalMs
 * @returns {import('@/utils/platformAdapter').Disposer}
 */
export function registerInterval(scope, callback, intervalMs) {
  let active = true;
  const id = setInterval(() => {
    if (!active) return;
    callback();
  }, intervalMs);
  const cancel = createIdempotentDisposer(() => {
    active = false;
    clearInterval(id);
  });
  return scope ? scope.add(cancel) : cancel;
}
