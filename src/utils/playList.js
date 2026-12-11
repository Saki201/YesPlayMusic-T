import router from '../router';
import store from '@/store';
import {
  recommendPlaylist,
  dailyRecommendPlaylist,
  getPlaylistDetail,
} from '@/api/playlist';
import { isAccountLoggedIn } from '@/utils/auth';

export function hasListSource() {
  const player = store.state.player;
  return !player.isPersonalFM && player.playlistSource.id !== 0;
}

export function goToListSource() {
  router.push({ path: getListSourcePath() });
}

export function getListSourcePath() {
  const player = store.state.player;
  if (player.playlistSource.id === store.state.data.likedSongPlaylistID) {
    return '/library/liked-songs';
  } else if (player.playlistSource.type === 'url') {
    return player.playlistSource.id;
  } else if (player.playlistSource.type === 'cloudDisk') {
    return '/library';
  } else {
    return `/${player.playlistSource.type}/${player.playlistSource.id}`;
  }
}

export async function getRecommendPlayList(limit, removePrivateRecommand) {
  if (isAccountLoggedIn()) {
    const playlists = await Promise.all([
      dailyRecommendPlaylist(),
      recommendPlaylist({ limit }),
    ]);
    let recommend = playlists[0].recommend ?? [];
    if (recommend.length) {
      if (removePrivateRecommand) recommend = recommend.slice(1);
      await replaceRecommendResult(recommend);
    }
    return recommend.concat(playlists[1].result).slice(0, limit);
  } else {
    const response = await recommendPlaylist({ limit });
    return response.result;
  }
}

async function replaceRecommendResult(recommend) {
  const targets = recommend.filter(r => specialPlaylist.includes(r.id));
  if (!targets.length) return;
  await Promise.all(
    targets.map(async r => {
      try {
        const data = await getPlaylistDetail(r.id, true);
        const playlist = data?.playlist;
        if (playlist) {
          r.name = playlist.name;
          r.picUrl = playlist.coverImgUrl;
        }
      } catch {
        /* 单个精选歌单刷新失败不阻断首页 */
      }
    })
  );
}

const specialPlaylist = [3136952023, 2829883282, 2829816518, 2829896389];
