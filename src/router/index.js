import {
  createRouter,
  createWebHashHistory,
  createWebHistory,
} from 'vue-router';
import { isLooseLoggedIn, isAccountLoggedIn } from '@/utils/auth';
import { mobileState } from '@/utils/mobile';

// 首页 / 发现 / 音乐库由 App.vue 常驻面板（content-visibility: hidden）直管，
// 切页零 DOM 拆装、零纹理重建；路由表仅提供空占位避免重复实例化。
const PrimaryTabPlaceholder = {
  name: 'PrimaryTabPlaceholder',
  render: () => null,
};

const routes = [
  {
    path: '/',
    name: 'home',
    component: PrimaryTabPlaceholder,
    meta: {
      keepAlive: true,
      savePosition: true,
    },
  },
  {
    path: '/login',
    name: 'login',
    component: () => import('@/views/login.vue'),
  },
  {
    path: '/login/username',
    name: 'loginUsername',
    component: () => import('@/views/loginUsername.vue'),
  },
  {
    path: '/login/account',
    name: 'loginAccount',
    component: () => import('@/views/loginAccount.vue'),
  },
  {
    path: '/playlist/:id',
    name: 'playlist',
    component: () =>
      mobileState.isMobile
        ? import('@/views/mobile/MobilePlaylist.vue')
        : import('@/views/playlist.vue'),
    meta: {
      keepAlive: true,
      savePosition: true,
    },
  },
  {
    path: '/album/:id',
    name: 'album',
    component: () =>
      mobileState.isMobile
        ? import('@/views/mobile/MobileAlbum.vue')
        : import('@/views/album.vue'),
    meta: {
      keepAlive: true,
      savePosition: true,
    },
  },
  {
    path: '/artist/:id',
    name: 'artist',
    component: () =>
      mobileState.isMobile
        ? import('@/views/mobile/MobileArtist.vue')
        : import('@/views/artist.vue'),
    meta: {
      keepAlive: true,
      savePosition: true,
    },
  },
  {
    path: '/artist/:id/mv',
    name: 'artistMV',
    component: () => import('@/views/artistMV.vue'),
    meta: {
      keepAlive: true,
      savePosition: true,
    },
  },
  {
    path: '/mv/:id',
    name: 'mv',
    component: () => import('@/views/mv.vue'),
  },
  {
    path: '/search/:keywords?',
    name: 'search',
    component: () =>
      mobileState.isMobile
        ? import('@/views/mobile/MobileSearch.vue')
        : import('@/views/search.vue'),
    meta: {
      keepAlive: true,
      savePosition: true,
    },
  },
  {
    path: '/search/:keywords/:type',
    name: 'searchType',
    component: () =>
      mobileState.isMobile
        ? import('@/views/mobile/MobileSearch.vue')
        : import('@/views/searchType.vue'),
  },
  {
    path: '/new-album',
    name: 'newAlbum',
    component: () => import('@/views/newAlbum.vue'),
  },
  {
    path: '/explore',
    name: 'explore',
    component: PrimaryTabPlaceholder,
    meta: {
      keepAlive: true,
      savePosition: true,
    },
  },
  {
    path: '/library',
    name: 'library',
    component: PrimaryTabPlaceholder,
    meta: {
      requireLogin: true,
      keepAlive: true,
      savePosition: true,
    },
  },
  {
    path: '/library/liked-songs',
    name: 'likedSongs',
    component: () =>
      mobileState.isMobile
        ? import('@/views/mobile/MobilePlaylist.vue')
        : import('@/views/playlist.vue'),
    meta: {
      requireLogin: true,
      keepAlive: true,
      savePosition: true,
    },
  },
  {
    path: '/settings',
    name: 'settings',
    component: () => import('@/views/settings.vue'),
  },
  {
    path: '/daily/songs',
    name: 'dailySongs',
    component: () =>
      mobileState.isMobile
        ? import('@/views/mobile/MobileDailyTracks.vue')
        : import('@/views/dailyTracks.vue'),
    meta: {
      requireAccountLogin: true,
      keepAlive: true,
      savePosition: true,
    },
  },
  {
    path: '/lastfm/callback',
    name: 'lastfmCallback',
    component: () => import('@/views/lastfmCallback.vue'),
  },
];

// 必须早于 createRouter 注册 popstate，确保在 Vue Router 触发 beforeEach 之前感知前进/后退
let pendingPopNavigation = false;
let lastNavigationWasPop = false;
if (typeof window !== 'undefined') {
  window.addEventListener('popstate', () => {
    pendingPopNavigation = true;
  });
}

export function isPopNavigation() {
  return lastNavigationWasPop;
}

const router = createRouter({
  history: process.env.IS_ELECTRON
    ? createWebHashHistory()
    : createWebHistory(),
  routes,
});

router.beforeEach((to, from, next) => {
  lastNavigationWasPop = pendingPopNavigation;
  pendingPopNavigation = false;
  if (to.meta.requireAccountLogin) {
    if (isAccountLoggedIn()) {
      next();
    } else {
      next({ path: '/login/account' });
    }
    return;
  }
  if (to.meta.requireLogin) {
    if (isLooseLoggedIn()) {
      next();
    } else {
      if (process.env.IS_ELECTRON === true) {
        next({ path: '/login/account' });
      } else {
        next({ path: '/login' });
      }
    }
  } else {
    next();
  }
});

export default router;
