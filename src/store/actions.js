// import store, { state, dispatch, commit } from "@/store";
import { authRevision, isAccountLoggedIn } from '@/utils/auth';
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
  userAccount,
} from '@/api/user';

const likeRequestSeq = new Map();
let likedDetailsDebounceTimer = null;

function scheduleLikedSongsWithDetailsRefresh(dispatch, state, liked) {
  if (likedDetailsDebounceTimer) clearTimeout(likedDetailsDebounceTimer);
  likedDetailsDebounceTimer = setTimeout(() => {
    likedDetailsDebounceTimer = null;
    if (state.liked === liked) dispatch('fetchLikedSongsWithDetails');
  }, 1200);
}

function fetchCollection(name, fetch, limit) {
  return async ({ state, commit }) => {
    if (!isAccountLoggedIn()) return;
    const liked = state.liked;
    const { data } = await fetch({ limit });
    if (state.liked === liked && data) commit('updateLikedXXX', { name, data });
  };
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
    const liked = state.liked;
    const wasLiked = state.liked.songsSet
      ? state.liked.songsSet.has(id)
      : state.liked.songs.includes(id);
    const like = !wasLiked;
    const seq = Symbol();
    likeRequestSeq.set(id, seq);

    // 乐观更新：首帧立即翻转红心状态，网络失败时按最新序号安全回滚
    commit('setLikedSong', { id, like });

    return likeATrack({ id, like })
      .then(res => {
        if (res && res.code !== undefined && res.code !== 200) {
          throw new Error(res.msg || res.message || `code=${res.code}`);
        }
        if (state.liked === liked && likeRequestSeq.get(id) === seq) {
          scheduleLikedSongsWithDetailsRefresh(dispatch, state, liked);
        }
      })
      .catch(() => {
        if (state.liked === liked && likeRequestSeq.get(id) === seq) {
          commit('setLikedSong', { id, like: wasLiked });
          dispatch('showToast', '操作失败，专辑下架或版权锁定');
        }
      })
      .finally(() => {
        if (likeRequestSeq.get(id) === seq) likeRequestSeq.delete(id);
      });
  },
  fetchLikedSongs: ({ state, commit }) => {
    if (!isAccountLoggedIn()) return;
    const liked = state.liked;
    const uid = state.data.user?.userId;
    if (!uid) return;
    return userLikedSongsIDs(uid).then(result => {
      if (state.liked === liked && result?.ids) {
        commit('updateLikedXXX', {
          name: 'songs',
          data: result.ids,
        });
      }
    });
  },
  fetchLikedSongsWithDetails: ({ state, commit }) => {
    const liked = state.liked;
    const playlistId = state.data.likedSongPlaylistID;
    if (!playlistId) return Promise.resolve();
    return getPlaylistDetail(playlistId, true).then(result => {
      if (state.liked !== liked) return;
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
        if (state.liked === liked && detailResult?.songs) {
          commit('updateLikedXXX', {
            name: 'songsWithDetails',
            data: detailResult.songs,
          });
        }
      });
    });
  },
  fetchLikedPlaylist: ({ state, commit }) => {
    if (!isAccountLoggedIn()) return;
    const liked = state.liked;
    const uid = state.data.user?.userId;
    if (!uid) return;
    return userPlaylist({
      uid,
      limit: 2000, // 最多只加载2000个歌单（等有用户反馈问题再修）
      timestamp: new Date().getTime(),
    }).then(result => {
      if (state.liked === liked && Array.isArray(result?.playlist)) {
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
  },
  fetchLikedAlbums: fetchCollection('albums', likedAlbums, 2000),
  fetchLikedArtists: fetchCollection('artists', likedArtists, 2000),
  fetchLikedMVs: fetchCollection('mvs', likedMVs, 1000),
  fetchPlayHistory: ({ state, commit }) => {
    if (!isAccountLoggedIn()) return;
    const liked = state.liked;
    return Promise.all([
      userPlayHistory({ uid: state.data.user?.userId, type: 0 }),
      userPlayHistory({ uid: state.data.user?.userId, type: 1 }),
    ]).then(result => {
      if (state.liked !== liked) return;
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
    const revision = authRevision.value;
    return userAccount().then(result => {
      if (result.code === 200 && revision === authRevision.value) {
        commit('updateData', { key: 'user', value: result.profile });
      }
    });
  },
};
