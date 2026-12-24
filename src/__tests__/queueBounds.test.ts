import { afterEach, describe, expect, it, vi } from 'vitest';
import { observeQueueBounds, queueBounds } from '@/utils/queueBounds';

const { invoke, capabilities } = vi.hoisted(() => ({
  invoke: vi.fn(),
  capabilities: { isDesktopTauri: true, hasTauriCore: true },
}));
vi.mock('@/utils/platformAdapter', () => ({
  getPlatformAdapter: () => ({ capabilities, ipc: { invoke } }),
}));
const drawer = {
  offsetLeft: 1086,
  offsetTop: 50,
  offsetWidth: 340,
  offsetHeight: 706,
};

afterEach(() => {
  vi.unstubAllGlobals();
  invoke.mockReset();
  capabilities.isDesktopTauri = true;
});

describe('悬浮队列的桌面歌词避让', () => {
  it('按客户区尺寸归一化，忽略入场位移与无效视口', () => {
    expect(queueBounds(drawer, 1440, 846)).toEqual([
      1086 / 1440,
      50 / 846,
      1426 / 1440,
      756 / 846,
    ]);
    expect(queueBounds(drawer, 0, 846)).toBeNull();
    expect(queueBounds({ ...drawer, offsetHeight: 0 }, 1440, 846)).toBeNull();
  });

  it('浏览器或移动端不安装窗口监听', () => {
    capabilities.isDesktopTauri = false;
    expect(observeQueueBounds(drawer)).toBeNull();
    expect(invoke).not.toHaveBeenCalled();
  });

  it('去重重复尺寸，切到后台时恢复，重新聚焦后继续避让，退出时释放一次', async () => {
    const win = Object.assign(new EventTarget(), {
      innerWidth: 1440,
      innerHeight: 846,
    });
    const doc = Object.assign(new EventTarget(), {
      hidden: false,
      hasFocus: () => true,
    });
    const disconnect = vi.fn();
    let refresh: () => void;
    vi.stubGlobal('window', win);
    vi.stubGlobal('document', doc);
    vi.stubGlobal(
      'ResizeObserver',
      class {
        constructor(callback: () => void) {
          refresh = callback;
        }
        observe() {}
        disconnect = disconnect;
      }
    );
    invoke.mockRejectedValueOnce(new Error('临时失败'));
    const stop = observeQueueBounds(drawer);
    refresh!();
    win.dispatchEvent(new Event('resize'));
    doc.hidden = true;
    doc.dispatchEvent(new Event('visibilitychange'));
    doc.hidden = false;
    win.dispatchEvent(new Event('focus'));
    win.dispatchEvent(new Event('pagehide'));
    stop();
    refresh!();
    win.dispatchEvent(new Event('resize'));
    await new Promise(resolve => setTimeout(resolve, 0));
    const rect = queueBounds(drawer, 1440, 846);
    expect(invoke.mock.calls).toEqual(
      [rect, null, rect, null].map(r => ['osdQueueBounds', r])
    );
    expect(disconnect).toHaveBeenCalledOnce();
  });
});
