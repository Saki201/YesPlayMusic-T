import { defineAsyncComponent } from 'vue';
import Scrollbar from '@/components/Scrollbar.vue';
import Navbar from '@/components/Navbar.vue';
import Player from '@/components/Player.vue';
import HomeView from '@/views/home.vue';

// 桌面端首屏外壳与首页同步加载（零首帧瀑布流、零空白毛玻璃停顿）；
// 非首屏主视图与全部移动端组件保持按需懒加载，桌面端零加载移动端代码。
export { Scrollbar, Navbar, Player, HomeView };

export const ExploreView = defineAsyncComponent(
  () => import('@/views/explore.vue')
);
export const LibraryView = defineAsyncComponent(
  () => import('@/views/library.vue')
);
export const Lyrics = defineAsyncComponent(() => import('@/views/lyrics.vue'));

export const MobileTabBar = defineAsyncComponent(
  () => import('@/components/MobileTabBar.vue')
);
export const MobileTopBar = defineAsyncComponent(
  () => import('@/components/mobile/MobileTopBar.vue')
);
export const MobileSearchOverlay = defineAsyncComponent(
  () => import('@/components/mobile/MobileSearchOverlay.vue')
);
export const MobilePlayerBar = defineAsyncComponent(
  () => import('@/components/mobile/MobilePlayerBar.vue')
);
export const MobileLyrics = defineAsyncComponent(
  () => import('@/components/mobile/MobileLyrics.vue')
);
export const MobileHome = defineAsyncComponent(
  () => import('@/views/mobile/MobileHome.vue')
);
export const MobileExplore = defineAsyncComponent(
  () => import('@/views/mobile/MobileExplore.vue')
);
export const MobileLibrary = defineAsyncComponent(
  () => import('@/views/mobile/MobileLibrary.vue')
);
