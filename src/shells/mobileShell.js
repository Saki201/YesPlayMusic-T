import { defineAsyncComponent } from 'vue';
import '@/assets/css/mobile.scss';
import MobileTabBar from '@/components/MobileTabBar.vue';
import MobileTopBar from '@/components/mobile/MobileTopBar.vue';
import MobileSearchOverlay from '@/components/mobile/MobileSearchOverlay.vue';
import MobilePlayerBar from '@/components/mobile/MobilePlayerBar.vue';
import MobileHome from '@/views/mobile/MobileHome.vue';

// Android 移动端首屏外壳、首页与 mobile.scss 同步加载（零首帧瀑布流、零 FOUC）；
// 非首屏移动视图与桌面组件保持懒加载，移动端零加载桌面代码。
export {
  MobileTabBar,
  MobileTopBar,
  MobileSearchOverlay,
  MobilePlayerBar,
  MobileHome,
};

export const MobileExplore = defineAsyncComponent(
  () => import('@/views/mobile/MobileExplore.vue')
);
export const MobileLibrary = defineAsyncComponent(
  () => import('@/views/mobile/MobileLibrary.vue')
);
export const MobileLyrics = defineAsyncComponent(
  () => import('@/components/mobile/MobileLyrics.vue')
);

export const Scrollbar = defineAsyncComponent(
  () => import('@/components/Scrollbar.vue')
);
export const Navbar = defineAsyncComponent(
  () => import('@/components/Navbar.vue')
);
export const Player = defineAsyncComponent(
  () => import('@/components/Player.vue')
);
export const Lyrics = defineAsyncComponent(() => import('@/views/lyrics.vue'));
export const HomeView = defineAsyncComponent(() => import('@/views/home.vue'));
export const ExploreView = defineAsyncComponent(
  () => import('@/views/explore.vue')
);
export const LibraryView = defineAsyncComponent(
  () => import('@/views/library.vue')
);
