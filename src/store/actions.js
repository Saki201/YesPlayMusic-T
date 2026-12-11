// import store, { state, dispatch, commit } from "@/store";
import { isAccountLoggedIn, isLooseLoggedIn } from '@/utils/auth';
import { likeATrack } from '@/api/track';
import { getPlaylistDetail } from '@/api/playlist';
import { getTrackDetail } from '@/api/track';
import {
  userPlaylist,
  userPlayHistory,
  userLikedSongsIDs,
  likedAlbums,
  likedArtists,
  likedMVs,
  cloudDisk,
  userAccount,
} from '@/api/user';

const likeRequestSeq = new Map();
let likedDetailsDebounceTimer = null;

function scheduleLikedSongsWithDetailsRefresh(dispatch) {
  if (likedDetailsDebounceTimer) clearTimeout(likedDetailsDebounceTimer);
  likedDetailsDebounceTimer = setTimeout(() => {
    likedDetailsDebounceTimer = null;
    dispatch('fetchLikedSongsWithDetails');
  }, 1200);
}

export default {
  showToast({ state, commit }, text) {
    if (state.toast.timer !== null) {
      clearTimeout(state.toast.timer);
      commit('updateToast', { show: false, text: '', timer: null });
    }
    commit('updateToast', {
      show: true,
      text,
      timer: setTimeout(() => {
        commit('updateToast', {
          show: false,
          text: state.toast.text,
          timer: null,
        });
      }, 3200),
    });
  },
  likeATrack({ state, commit, dispatch }, id) {
    if (!isAccountLoggedIn()) {
      dispatch('showToast', '此操作需要登录网易云账号');
      return;
    }
    const wasLiked = state.liked.songsSet
      ? state.liked.songsSet.has(id)
      : state.liked.songs.includes(id);
    const like = !wasLiked;
    const seq = (likeRequestSeq.get(id) || 0) + 1;
    likeRequestSeq.set(id, seq);

    // 乐观更新：首帧立即翻转红心状态，网络失败时按最新序号安全回滚
    commit('setLikedSong', { id, like });

    return likeATrack({ id, like })
      .then(res => {
        if (res && res.code !== undefined && res.code !== 200) {
          throw new Error(res.msg || res.message || `code=${res.code}`);
        }
        if (likeRequestSeq.get(id) === seq) {
          scheduleLikedSongsWithDetailsRefresh(dispatch);
        }
      })
      .catch(() => {
        if (likeRequestSeq.get(id) === seq) {
          commit('setLikedSong', { id, like: wasLiked });
          dispatch('showToast', '操作失败，专辑下架或版权锁定');
        }
      });
  },
  fetchLikedSongs: ({ state, commit }) => {
    if (!isLooseLoggedIn()) return;
    if (isAccountLoggedIn()) {
      const uid = state.data.user?.userId;
      if (!uid) return;
      return userLikedSongsIDs(uid).then(result => {
        if (result?.ids) {
          commit('updateLikedXXX', {
            name: 'songs',
            data: result.ids,
          });
        }
      });
    }
  },
  fetchLikedSongsWithDetails: ({ state, commit }) => {
    const playlistId = state.data.likedSongPlaylistID;
    if (!playlistId) return Promise.resolve();
    return getPlaylistDetail(playlistId, true).then(result => {
      const trackIds = result?.playlist?.trackIds;
      if (!Array.isArray(trackIds) || trackIds.length === 0) {
        return;
      }
      return getTrackDetail(
        trackIds
          .slice(0, 12)
          .map(t => t.id)
          .join(',')
      ).then(detailResult => {
        if (detailResult?.songs) {
          commit('updateLikedXXX', {
            name: 'songsWithDetails',
            data: detailResult.songs,
          });
        }
      });
    });
  },
  fetchLikedPlaylist: ({ state, commit }) => {
    if (!isLooseLoggedIn()) return;
    if (isAccountLoggedIn()) {
      return userPlaylist({
        uid: state.data.user?.userId,
        limit: 2000, // 最多只加载2000个歌单（等有用户反馈问题再修）
        timestamp: new Date().getTime(),
      }).then(result => {
        if (Array.isArray(result?.playlist)) {
          commit('updateLikedXXX', {
            name: 'playlists',
            data: result.playlist,
          });
          // 更新用户”喜欢的歌曲“歌单ID
          if (result.playlist[0]?.id !== undefined) {
            commit('updateData', {
              key: 'likedSongPlaylistID',
              value: result.playlist[0].id,
            });
          }
        }
      });
    }
  },
  fetchLikedAlbums: ({ commit }) => {
    if (!isAccountLoggedIn()) return;
    return likedAlbums({ limit: 2000 }).then(result => {
      if (result.data) {
        commit('updateLikedXXX', {
          name: 'albums',
          data: result.data,
        });
      }
    });
  },
  fetchLikedArtists: ({ commit }) => {
    if (!isAccountLoggedIn()) return;
    return likedArtists({ limit: 2000 }).then(result => {
      if (result.data) {
        commit('updateLikedXXX', {
          name: 'artists',
          data: result.data,
        });
      }
    });
  },
  fetchLikedMVs: ({ commit }) => {
    if (!isAccountLoggedIn()) return;
    return likedMVs({ limit: 1000 }).then(result => {
      if (result.data) {
        commit('updateLikedXXX', {
          name: 'mvs',
          data: result.data,
        });
      }
    });
  },
  fetchCloudDisk: ({ commit }) => {
    if (!isAccountLoggedIn()) return;
    // FIXME: #1242
    return cloudDisk({ limit: 1000 }).then(result => {
      if (result.data) {
        commit('updateLikedXXX', {
          name: 'cloudDisk',
          data: result.data,
        });
      }
    });
  },
  fetchPlayHistory: ({ state, commit }) => {
    if (!isAccountLoggedIn()) return;
    return Promise.all([
      userPlayHistory({ uid: state.data.user?.userId, type: 0 }),
      userPlayHistory({ uid: state.data.user?.userId, type: 1 }),
    ]).then(result => {
      const data = {};
      const dataType = { 0: 'allData', 1: 'weekData' };
      if (result[0] && result[1]) {
        for (let i = 0; i < result.length; i++) {
          const list = result[i]?.[dataType[i]];
          if (!Array.isArray(list)) continue;
          const songData = list.map(item => ({
            ...item.song,
            playCount: item.playCount,
          }));
          data[dataType[i]] = songData;
        }
        commit('updateLikedXXX', {
          name: 'playHistory',
          data: data,
        });
      }
    });
  },
  fetchUserProfile: ({ commit }) => {
    if (!isAccountLoggedIn()) return;
    return userAccount().then(result => {
      if (result.code === 200) {
        commit('updateData', { key: 'user', value: result.profile });
      }
    });
  },
};
