import { afterEach, describe, expect, it, vi } from 'vitest';
import { nativeAudioInvoke } from '@/playback/native/nativeAudioSlot';

// 直接加载主窗口的初始化脚本，使用模板占位符模拟本地来源。
async function install(origin = '__YPM_ORIGIN__', topLevel = true) {
  const callbacks = new Map<number, (value: unknown) => void>();
  let sequence = 0;
  const invoke = vi.fn(async () => 'standard');
  const postMessage = vi.fn((_body: string) => {});
  const ipc = {
    invoke,
    transformCallback(fn: (value: unknown) => void, once: boolean) {
      const id = ++sequence;
      callbacks.set(id, value => {
        if (once) callbacks.delete(id);
        fn(value);
      });
      return id;
    },
    unregisterCallback: (id: number) => callbacks.delete(id),
  };
  const page = {
    __TAURI__: { core: { invoke } },
    __TAURI_INTERNALS__: ipc,
    chrome: { webview: { postMessage } },
    top: {} as object,
  };
  if (topLevel) page.top = page;
  vi.stubGlobal('window', page);
  vi.stubGlobal('location', { origin });
  vi.stubEnv('IS_TAURI', 'true');
  await import('../../src-tauri/src/audio/webview.js');
  return { invoke, postMessage, callbacks, send: nativeAudioInvoke() };
}

afterEach(() => {
  vi.unstubAllGlobals();
  vi.unstubAllEnvs();
  vi.resetModules();
});

describe('Windows 音频消息通道', () => {
  it.each([
    ['other', true],
    ['__YPM_ORIGIN__', false],
  ] as const)('仅对本地主文档安装，来源 %s 顶层 %s', async (origin, top) => {
    const { send, invoke } = await install(origin, top);
    expect(send).toBe(invoke);
  });

  it('并发请求乱序完成时两组成功与失败回调均能释放', async () => {
    const { send, invoke, postMessage, callbacks } = await install();
    expect(String(send)).not.toContain('__YPM_KEY__');
    const first = send('audio_prepare', { req: { requestId: 1 } });
    const second = send('audio_read_clock', { slotId: 's' });
    const [a, b] = postMessage.mock.calls.map(([body]) => JSON.parse(body));
    expect(a.payload.req.requestId).toBe(1);
    expect(b.cmd).toBe('audio_read_clock');
    expect(callbacks.size).toBe(4);
    callbacks.get(b.callback)?.({ positionMs: 500 });
    await expect(second).resolves.toEqual({ positionMs: 500 });
    expect(callbacks.size).toBe(2);
    callbacks.get(a.error)?.('SUPERSEDED');
    await expect(first).rejects.toBe('SUPERSEDED');
    expect(callbacks.size).toBe(0);
    expect(invoke).not.toHaveBeenCalled();
    await expect(send('audio_list_devices')).resolves.toBe('standard');
    expect(postMessage).toHaveBeenCalledTimes(2);
  });

  it('发送异常时回收回调且不重发起播命令', async () => {
    const { send, invoke, postMessage, callbacks } = await install();
    postMessage.mockImplementationOnce(() => {
      throw new Error('发送失败');
    });
    await expect(send('audio_start', { slotId: 's' })).rejects.toThrow(
      '发送失败'
    );
    expect(callbacks.size).toBe(0);
    expect(postMessage).toHaveBeenCalledOnce();
    expect(invoke).not.toHaveBeenCalled();
  });
});
