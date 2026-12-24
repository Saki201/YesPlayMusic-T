import { afterEach, describe, expect, it, vi } from 'vitest';
import { receiveOsdTheme, startOsdTheme } from '@/extensions/osdTheme';
import {
  applyOsdPresentation,
  defaultOsd,
  osdMessage,
  osdMetrics,
  readOsdMessage,
  validateOsd,
} from '@/extensions/osdPresentation';

describe('桌面歌词外观协议', () => {
  afterEach(() => vi.unstubAllGlobals());

  it('主题退出时恢复用户的双行和对齐设置', () => {
    const customized = readOsdMessage({
      osd: { layout: 'single', sizePercent: 120, align: 'left' },
    });
    const restored = readOsdMessage({});
    const compact = osdMetrics(customized.osd, 30, 'double', 'right');
    const original = osdMetrics(restored.osd, 30, 'double', 'right');
    expect(compact).toMatchObject({
      primary: 36,
      align: 'left',
      layout: 'single',
    });
    expect(original).toMatchObject({
      primary: 30,
      align: 'right',
      layout: 'double',
    });
    expect(compact.height).toBeLessThan(original.height);
  });

  it('跨窗更新可去重，拒绝无效模板，取消订阅后无残留', () => {
    const channels = [];
    class Channel {
      onmessage = null;
      postMessage = vi.fn();
      close = vi.fn();
      constructor() {
        channels.push(this);
      }
    }
    let observe;
    const body = { dataset: { theme: 'light' } };
    vi.stubGlobal('window', {
      BroadcastChannel: Channel,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
    });
    vi.stubGlobal('document', { body });
    vi.stubGlobal('BroadcastChannel', Channel);
    vi.stubGlobal(
      'MutationObserver',
      class {
        constructor(handler) {
          observe = handler;
        }
        observe() {}
        disconnect() {}
      }
    );
    const host = startOsdTheme();
    const apply = vi.fn();
    const dispose = receiveOsdTheme(apply);
    const [sender, receiver] = channels;
    const tokens = { 'osd.start': '#112233', 'dark.osd.start': '#445566' };
    const osd = { gap: 12 };
    host.update(tokens, osd);
    host.update(tokens, osd);
    expect(sender.postMessage).toHaveBeenCalledTimes(1);
    expect(() => host.update({}, { gap: -1 })).toThrow();
    osd.gap = 99;
    body.dataset.theme = 'dark';
    observe();
    expect(sender.postMessage).toHaveBeenLastCalledWith({
      start: '#445566',
      osd: { gap: 12 },
    });
    sender.onmessage({ data: 'request' });
    expect(sender.postMessage).toHaveBeenCalledTimes(3);
    receiver.onmessage({ data: { osd: { motion: 'url(x)' } } });
    expect(apply).not.toHaveBeenCalled();
    receiver.onmessage({ data: sender.postMessage.mock.calls.at(-1)[0] });
    expect(apply).toHaveBeenCalledWith(
      ['#445566'],
      '',
      expect.objectContaining({ gap: 12 })
    );
    host.update({});
    expect(sender.postMessage).toHaveBeenLastCalledWith({});
    dispose();
    dispose();
    host.dispose();
    host.dispose();
    expect(sender.close).toHaveBeenCalledTimes(1);
    expect(receiver.close).toHaveBeenCalledTimes(1);
    expect(sender.onmessage).toBeNull();
    expect(receiver.onmessage).toBeNull();
  });
  it('使用公开默认模板计算尺寸和顺序', () => {
    expect(defaultOsd.layout).toBe('user');
    expect(osdMetrics(defaultOsd, 30, 'double', 'center')).toMatchObject({
      align: 'center',
      layout: 'double',
      primary: 30,
      secondary: 17,
    });
    const values = new Map();
    const root = {
      dataset: {},
      style: {
        gap: '',
        setProperty(name, value) {
          values.set(name, value);
        },
        removeProperty(name) {
          values.delete(name);
        },
        getPropertyValue(name) {
          return values.get(name) || '';
        },
      },
    };
    applyOsdPresentation(root, {
      ...defaultOsd,
      order: 'secondary-first',
      motion: 'rise',
      sizePercent: 120,
    });
    expect(root.dataset.motion).toBe('rise');
    expect(root.style.getPropertyValue('--osd-main-order')).toBe('1');
    expect(root.style.getPropertyValue('--osd-sub-order')).toBe('0');
    expect(root.style.getPropertyValue('--osd-main-weight')).toBe('700');
  });

  it('拒绝任意代码、未知字段和越界值', () => {
    expect(() => validateOsd({ unknown: true })).toThrow(/桌面歌词/);
    expect(() => validateOsd({ motion: 'javascript' })).toThrow();
    expect(() => validateOsd({ sizePercent: 151 })).toThrow();
    expect(() => validateOsd({ base: 'url(x)' })).toThrow();
    expect(() => validateOsd({ durationMs: -1 })).toThrow();
    expect(() => validateOsd({ curve: 'cubic-bezier(0,0,1,1)' })).toThrow();
  });

  it('保留旧 osd token，同时传递经过校验的 v3 模板', () => {
    const message = osdMessage(
      {
        'dark.osd.start': '#112233',
        'dark.osd.end': '#334455',
        'dark.osd.font': 'mono',
      },
      true,
      { ...defaultOsd, start: '#abcdef', layout: 'single' }
    );
    expect(message.start).toBe('#112233');
    expect(message.end).toBe('#334455');
    expect(message.font).toBe('mono');
    expect(message.osd.layout).toBe('single');
    const parsed = readOsdMessage(message);
    expect(parsed.colors).toEqual(['#abcdef', '#334455']);
    expect(parsed.osd.layout).toBe('single');
  });

  it('收到非法窗口消息时保持安全默认值', () => {
    expect(readOsdMessage({ osd: { base: 'expression(1)' } })).toBeNull();
    expect(readOsdMessage(null)).toBeNull();
    expect(readOsdMessage({ osd: { motion: 'fade' } }).osd).toMatchObject({
      motion: 'fade',
      sizePercent: 100,
    });
  });
});
