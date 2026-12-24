import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createSSRApp } from 'vue';
import { renderToString } from 'vue/server-renderer';
import DeclarativeNode from '@/extensions/DeclarativeNode.vue';
import {
  advanceSpring,
  createLyricFollow,
  createSelectionLens,
  flyCover,
} from '@/extensions/themeSpring';
import { watchThemeLyrics } from '@/extensions/themeLyrics';

vi.mock('@/extensions/ThemeVisualizer.vue', () => ({ default: {} }));

const spring = { stiffness: 180, damping: 22 };
const motion = {
  spring,
  lyricAnchor: 0.46,
  staggerMs: 32,
  wordHighlight: true,
};

describe('主题 v2 动效', () => {
  const raf = new Map<number, FrameRequestCallback>();
  let frameId = 0;
  let time = 0;
  function frame() {
    time += 16;
    const callbacks = [...raf.values()];
    raf.clear();
    callbacks.forEach(fn => fn(time));
  }
  beforeEach(() => {
    time = performance.now();
    vi.stubGlobal('requestAnimationFrame', (fn: FrameRequestCallback) => {
      raf.set(++frameId, fn);
      return frameId;
    });
    vi.stubGlobal('cancelAnimationFrame', (id: number) => raf.delete(id));
  });
  afterEach(() => {
    raf.clear();
    vi.unstubAllGlobals();
  });

  it('高低刷新率下的弹簧位置接近，快速切换目标不会丢失在途速度', () => {
    const fast = { x: 0, v: 0 };
    const slow = { x: 0, v: 0 };
    for (let i = 0; i < 12; i++) advanceSpring(fast, 150, 1 / 120, spring);
    for (let i = 0; i < 3; i++) advanceSpring(slow, 150, 1 / 30, spring);
    expect(fast.x).toBeCloseTo(slow.x, 6);
    const previous = fast.x;
    advanceSpring(fast, -150, 1 / 240, spring);
    expect(fast.x).toBeGreaterThan(previous);
    for (let i = 0; i < 150; i++) advanceSpring(fast, -150, 1 / 60, spring);
    expect(fast).toEqual({ x: -150, v: 0 });
  });

  it('逐行跟随补偿滚动，减少动态效果时立即定位并取消所有帧', () => {
    const lines = Array.from({ length: 4 }, (_, i) => ({
      offsetTop: 100 + i * 60,
      offsetHeight: 50,
      style: { transform: '' },
      parentElement: null as unknown,
    }));
    const list = {
      children: lines,
      firstElementChild: lines[0],
      lastElementChild: lines[3],
      style: {},
    };
    for (const line of lines) line.parentElement = list;
    let active = 0;
    const viewport = {
      querySelector: () => lines[active],
      clientHeight: 200,
      scrollTop: 0,
    };
    const follow = createLyricFollow(viewport);
    follow.focus(motion, true);
    expect(viewport.scrollTop).toBe(33);
    active = 1;
    follow.focus(motion, false);
    expect(viewport.scrollTop).toBe(93);
    expect(lines[0].style.transform).toBe('translateY(60px)');
    frame();
    frame();
    expect(lines[1].style.transform).not.toBe(lines[3].style.transform);
    active = 2;
    follow.focus(motion, false);
    expect(raf.size).toBe(1);
    follow.focus(motion, true);
    expect(raf.size).toBe(0);
    expect(lines.every(l => l.style.transform === '')).toBe(true);
    follow.reset();
  });

  it('共享封面根据前后中心点和尺寸生成逆变换，空尺寸不播放', () => {
    const animate = vi.fn();
    const cover = {
      animate,
      getBoundingClientRect: () => ({
        left: 100,
        top: 200,
        width: 200,
        height: 200,
      }),
    };
    flyCover(cover, { left: 40, top: 60, width: 100, height: 100 });
    expect(animate.mock.calls[0][0][0].transform).toBe(
      'translate(-110px,-190px) scale(0.5,0.5)'
    );
    expect(flyCover(cover, { width: 0, height: 0 })).toBeNull();
  });

  it('侧栏选中框校准内部滚动坐标，按需启动并在降低动效和卸载时释放', () => {
    const pref = new EventTarget() as EventTarget & { matches: boolean };
    pref.matches = false;
    vi.stubGlobal('window', { matchMedia: () => pref });
    vi.stubGlobal('getComputedStyle', () => ({ borderRadius: '16px' }));
    let top = 32;
    const link = {
      offsetHeight: 45,
      getBoundingClientRect: () => ({ top, left: 25, width: 170, height: 45 }),
    };
    const dock = {
      querySelector: () => link,
      clientWidth: 195,
      scrollTop: 5,
      scrollLeft: 0,
      clientLeft: 1,
      clientTop: 1,
      getBoundingClientRect: () => ({ top: 16, left: 10 }),
    };
    const lens = {
      style: {} as CSSStyleDeclaration,
      setAttribute: vi.fn(),
      removeAttribute: vi.fn(),
    };
    const watcher = createSelectionLens(dock, lens, () => spring);
    expect(lens.style.transform).toBe('translateY(20px)');
    top += 90;
    watcher.sync();
    expect(raf.size).toBe(1);
    for (let i = 0; i < 120; i++) frame();
    expect(lens.style.transform).toBe('translateY(110px)');
    expect(raf.size).toBe(0);
    top += 45;
    watcher.sync();
    pref.matches = true;
    pref.dispatchEvent(new Event('change'));
    expect(lens.style.visibility).toBe('hidden');
    expect(raf.size).toBe(0);
    watcher.dispose();
    pref.matches = false;
    pref.dispatchEvent(new Event('change'));
    expect(lens.style.visibility).toBe('hidden');
  });

  it('逐词时钟使用本地播放秒数并响应后台、暂停及销毁', () => {
    const doc = new EventTarget() as EventTarget & {
      hidden: boolean;
      getElementById: () => any;
    };
    const setProperty = vi.fn();
    doc.getElementById = () => ({
      getElementsByClassName: () => [{ style: { setProperty } }],
    });
    vi.stubGlobal('document', doc);
    const vm = {
      linePrefix: 'line-test-',
      wordHighlight: true,
      wordIndex: null,
      $refs: { lyricsViewport: {} },
      $watch: vi.fn(),
      $nextTick: (fn: () => void) => fn(),
      node: { follow: false },
      ctx: {
        snapshot: { playing: true },
        visible: true,
        readPositionMs: () => 1500,
        lyrics: { lines: [{ time: 1, words: [{ t: 1, end: 2, txt: '听' }] }] },
      },
    };
    const dispose = watchThemeLyrics(vm);
    expect(setProperty).toHaveBeenCalledWith('--wp', '50%');
    expect(raf.size).toBe(1);
    doc.hidden = true;
    doc.dispatchEvent(new Event('visibilitychange'));
    expect(raf.size).toBe(0);
    vm.ctx.snapshot.playing = false;
    doc.hidden = false;
    doc.dispatchEvent(new Event('visibilitychange'));
    expect(raf.size).toBe(0);
    dispose();
    vm.ctx.snapshot.playing = true;
    doc.dispatchEvent(new Event('visibilitychange'));
    expect(raf.size).toBe(0);
  });

  it('只有已授权视图渲染词时节点，旧模板继续展示纯文本，Glass 复用受控布局', async () => {
    async function render(allow: boolean, engine = true) {
      const app = createSSRApp(DeclarativeNode, {
        node: {
          type: 'Glass',
          children: [{ type: 'LyricsView', follow: true }],
        },
        ctx: {
          motion: engine ? motion : null,
          canReadPlayback: allow,
          canReadLyrics: true,
          lyrics: {
            activeIndex: 0,
            lines: [{ content: '晴空', words: [{ txt: '晴' }, { txt: '空' }] }],
          },
        },
      });
      app.component('SvgIcon', { render: () => null });
      return renderToString(app);
    }
    const result = await render(true);
    expect(result).toContain('ext-glass');
    expect(result.match(/class="yrc-word"/g)).toHaveLength(2);
    expect(await render(false)).not.toContain('yrc-word');
    expect(await render(true, false)).toContain('晴空');
  });
});
