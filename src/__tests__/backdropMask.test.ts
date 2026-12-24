import { afterEach, expect, it, vi } from 'vitest';
import {
  observeBackdropCutout,
  refreshBackdropMask,
  setBackdropMaskHost,
  unobserveBackdropCutout,
} from '@/utils/backdropMask';

function elementAt(left: number, top: number, width: number, height: number) {
  return {
    isConnected: true,
    getBoundingClientRect: () => ({
      left,
      top,
      width,
      height,
      right: left + width,
      bottom: top + height,
    }),
  };
}

afterEach(() => {
  setBackdropMaskHost(null);
  unobserveBackdropCutout('dialog');
  unobserveBackdropCutout('drawer');
  vi.unstubAllGlobals();
});

it.each(['mica', 'acrylic', 'tabbed'])(
  '%s 只裁剪独立浮层下的页面，不会裁掉页面内的简介弹窗',
  mode => {
    const dialog = elementAt(200, 180, 400, 240);
    const drawer = elementAt(700, 0, 300, 800);
    let inside = true;
    const main = {
      ...elementAt(0, 0, 1000, 800),
      style: { clipPath: '' },
      contains: el => inside && el === dialog,
    };
    vi.stubGlobal('document', {
      documentElement: {
        getAttribute: key => (key === 'data-backdrop' ? mode : 'false'),
      },
    });
    setBackdropMaskHost(main);
    observeBackdropCutout('dialog', dialog);
    expect(main.style.clipPath).toBe('');

    observeBackdropCutout('drawer', drawer);
    const drawerMask = main.style.clipPath;
    expect(drawerMask).toContain('path(evenodd');
    inside = false;
    refreshBackdropMask(true);
    expect(main.style.clipPath).not.toBe(drawerMask);
    unobserveBackdropCutout('dialog');
    expect(main.style.clipPath).toBe(drawerMask);
    unobserveBackdropCutout('drawer');
    expect(main.style.clipPath).toBe('');
  }
);
