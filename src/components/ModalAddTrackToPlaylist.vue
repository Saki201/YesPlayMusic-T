<template>
  <Modal
    class="add-track-to-playlist-modal"
    :show="show"
    :close="close"
    :show-footer="false"
    :click-outside-hide="true"
    :title="modalTitle"
    width="25vw"
  >
    <template #default>
      <div class="new-playlist-button" @click="newPlaylist"
        ><svg-icon icon-class="plus" />新建歌单</div
      >
      <div
        v-for="playlist in ownPlaylists"
        :key="playlist.id"
        class="playlist"
        :class="{ disabled: submitting }"
        @click="addTrackToPlaylist(playlist.id)"
      >
        <img
          decoding="async"
          :src="$filters.resizeImage(playlist.coverImgUrl, 224)"
          loading="lazy"
        />
        <div class="info">
          <div class="title">{{ playlist.name }}</div>
          <div class="track-count">{{ playlist.trackCount }} 首</div>
        </div>
      </div>
    </template>
  </Modal>
</template>

<script>
import { mapActions, mapMutations, mapState } from 'vuex';
import Modal from '@/components/Modal.vue';
import locale from '@/locale';
import { addOrRemoveTrackFromPlaylist } from '@/api/playlist';
import {
  clearAddToPlaylistCallback,
  notifyAddToPlaylistSubmitted,
} from '@/utils/downloadClient';

export default {
  name: 'ModalAddTrackToPlaylist',
  components: {
    Modal,
  },
  data() {
    return {
      playlists: [],
      submitting: false,
    };
  },
  computed: {
    ...mapState(['modals', 'data', 'liked']),
    show: {
      get() {
        return this.modals.addTrackToPlaylistModal.show;
      },
      set(value) {
        this.updateModal({
          modalName: 'addTrackToPlaylistModal',
          key: 'show',
          value,
        });
        if (value) {
          this.$store.commit('enableScrolling', false);
        } else {
          this.$store.commit('enableScrolling', true);
        }
      },
    },
    targetTrackIds() {
      const m = this.modals.addTrackToPlaylistModal || {};
      if (Array.isArray(m.selectedTrackIDs) && m.selectedTrackIDs.length > 0) {
        return m.selectedTrackIDs
          .map(id => String(id ?? '').trim())
          .filter(Boolean);
      }
      if (m.selectedTrackID) {
        return String(m.selectedTrackID)
          .split(',')
          .map(s => s.trim())
          .filter(Boolean);
      }
      return [];
    },
    modalTitle() {
      return this.targetTrackIds.length > 1
        ? `添加 ${this.targetTrackIds.length} 首歌曲到歌单`
        : '添加到歌单';
    },
    ownPlaylists() {
      return (this.liked.playlists || []).filter(
        p =>
          p.creator.userId === this.data.user.userId &&
          p.id !== this.data.likedSongPlaylistID
      );
    },
  },
  methods: {
    ...mapMutations(['updateModal']),
    ...mapActions(['showToast', 'fetchLikedPlaylist']),
    resetSelection() {
      this.updateModal({
        modalName: 'addTrackToPlaylistModal',
        key: 'selectedTrackID',
        value: 0,
      });
      this.updateModal({
        modalName: 'addTrackToPlaylistModal',
        key: 'selectedTrackIDs',
        value: [],
      });
    },
    close() {
      clearAddToPlaylistCallback();
      this.show = false;
      this.resetSelection();
    },
    async addTrackToPlaylist(playlistID) {
      if (this.submitting) return;
      const ids = this.targetTrackIds;
      if (!ids.length) {
        this.showToast('没有可添加的歌曲');
        return;
      }
      this.submitting = true;
      try {
        const data = await addOrRemoveTrackFromPlaylist({
          op: 'add',
          pid: playlistID,
          tracks: ids.join(','),
        });
        const code = data?.body?.code ?? data?.code;
        if (code === 200) {
          this.show = false;
          this.resetSelection();
          notifyAddToPlaylistSubmitted();
          this.fetchLikedPlaylist();
          this.showToast(
            ids.length > 1
              ? `已将 ${ids.length} 首歌曲添加到歌单`
              : locale.t('toast.savedToPlaylist')
          );
        } else {
          this.showToast(
            data?.body?.message || data?.message || '添加到歌单失败'
          );
        }
      } catch (err) {
        this.showToast(
          err?.response?.data?.message || err?.message || '添加到歌单失败'
        );
      } finally {
        this.submitting = false;
      }
    },
    newPlaylist() {
      const ids = this.targetTrackIds;
      this.updateModal({
        modalName: 'newPlaylistModal',
        key: 'afterCreateAddTrackID',
        value: ids.length ? ids.join(',') : 0,
      });
      this.show = false;
      this.resetSelection();
      this.updateModal({
        modalName: 'newPlaylistModal',
        key: 'show',
        value: true,
      });
    },
  },
};
</script>

<style lang="scss" scoped>
.new-playlist-button {
  display: flex;
  justify-content: center;
  align-items: center;
  font-size: 16px;
  font-weight: 500;
  color: var(--color-text);
  background: var(--color-secondary-bg-for-transparent);
  border-radius: 8px;
  height: 48px;
  margin-bottom: 16px;
  margin-right: 6px;
  margin-left: 6px;
  cursor: pointer;
  transition: 0.2s;
  .svg-icon {
    width: 16px;
    height: 16px;
    margin-right: 8px;
  }
  &:hover {
    color: var(--color-primary);
    background: var(--color-primary-bg-for-transparent);
  }
}
.playlist {
  display: flex;
  padding: 6px;
  border-radius: 8px;
  cursor: pointer;
  &.disabled {
    opacity: 0.55;
    pointer-events: none;
  }
  &:hover {
    background: var(--color-secondary-bg-for-transparent);
  }
  img {
    border-radius: 8px;
    height: 42px;
    width: 42px;
    margin-right: 12px;
    border: 1px solid rgba(0, 0, 0, 0.04);
  }
  .info {
    display: flex;
    flex-direction: column;
    justify-content: center;
  }
  .title {
    font-size: 16px;
    font-weight: 500;
    color: var(--color-text);
    padding-right: 16px;
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 1;
    overflow: hidden;
    word-break: break-all;
  }
  .track-count {
    margin-top: 2px;
    font-size: 13px;
    opacity: 0.68;
    color: var(--color-text);
  }
}
</style>
