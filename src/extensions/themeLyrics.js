import { createLyricProgress } from '@/utils/lyrics';
import { createLyricFollow } from './themeSpring';

let serial = 0;

// 每个歌词视图独立标识，防止主播放页和其他已挂载槽位写入同一个逐词节点。
export function lyricPrefix() {
  return 'theme-lyrics-' + ++serial + '-';
}

function createWordClock(vm) {
  // 和内置歌词页共用播放时钟、逐词填充算法及 32ms 更新预算。
  return createLyricProgress(
    {
      player: {
        get playing() {
          return vm.ctx.snapshot.playing;
        },
        seek() {
          return (vm.ctx.readPositionMs?.() ?? vm.ctx.positionMs) / 1000;
        },
      },
      get lyricProgressVisible() {
        return vm.ctx.visible && vm.wordHighlight && !vm.reducedMotion;
      },
      get lyricToShow() {
        return vm.ctx.lyrics.lines;
      },
      get highlightLyricIndex() {
        return vm.wordIndex;
      },
      set highlightLyricIndex(index) {
        vm.wordIndex = index;
      },
      $nextTick: fn => vm.$nextTick(fn),
      scrollToCurrentLyric() {
        // 跟随由下方的视图级控制器统一处理。
      },
    },
    vm.linePrefix
  );
}

export function watchThemeLyrics(vm, preference) {
  const viewport = vm.$refs.lyricsViewport;
  const follow = createLyricFollow(viewport);
  const clock = createWordClock(vm);
  function syncWords() {
    vm.wordIndex = null;
    clock.refresh();
  }
  function center(immediate = false) {
    if (
      document.hidden ||
      !vm.ctx.visible ||
      vm.activeIndex < 0 ||
      !vm.node.follow
    ) {
      follow.reset();
      return;
    }
    follow.focus(vm.ctx.motion, immediate || vm.reducedMotion);
  }
  function reset() {
    vm.reducedMotion = Boolean(preference?.matches);
    syncWords();
    center(true);
  }
  const resize =
    typeof ResizeObserver !== 'undefined'
      ? new ResizeObserver(() => center(true))
      : null;
  resize?.observe(viewport);
  preference?.addEventListener('change', reset);
  document.addEventListener('visibilitychange', reset);
  vm.$watch(
    () => vm.activeIndex,
    (index, prev) =>
      center(prev == null || prev < 0 || Math.abs(index - prev) > 1),
    { flush: 'post' }
  );
  vm.$watch(() => vm.ctx.lyrics.lines, reset, { flush: 'post' });
  vm.$watch(
    () =>
      vm.wordHighlight && vm.ctx.visible
        ? vm.ctx.snapshot.playing
          ? 'playing'
          : vm.ctx.positionMs
        : false,
    syncWords,
    { flush: 'post' }
  );
  vm.$watch(
    () => vm.ctx.visible,
    () => center(true),
    { flush: 'post' }
  );
  reset();
  return () => {
    preference?.removeEventListener('change', reset);
    document.removeEventListener('visibilitychange', reset);
    resize?.disconnect();
    clock.dispose();
    follow.reset();
  };
}
