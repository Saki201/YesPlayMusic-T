<template>
  <div class="cover-row" :style="rowStyles">
    <div
      v-for="item in items"
      :key="item.id"
      class="item"
      :class="{ artist: type === 'artist' }"
      @contextmenu.prevent="openCardMenu($event, item)"
    >
      <InterfaceLayout
        name="cover.card"
        :values="{ title: item.name, kind: type, playCount: item.playCount }"
        :actions="{ open: () => $router.push(getTitleLink(item)) }"
      >
        <template #art>
          <Cover
            :id="item.id"
            :image-url="getImageUrl(item)"
            :type="type"
            :play-button-size="type === 'artist' ? 26 : playButtonSize"
          />
        </template>
        <template #caption>
          <div class="text">
            <InterfaceLayout
              name="cover.caption"
              :values="{
                title: item.name,
                kind: type,
                playCount: item.playCount,
              }"
            >
              <template #count>
                <div v-if="showPlayCount" class="info">
                  <span class="play-count"
                    ><svg-icon icon-class="play" />{{
                      $filters.formatPlayCount(item.playCount)
                    }}
                  </span>
                </div>
              </template>
              <template #title>
                <div class="title" :style="{ fontSize: subTextFontSize }">
                  <span v-if="isExplicit(item)" class="explicit-symbol"
                    ><ExplicitSymbol
                  /></span>
                  <span v-if="isPrivacy(item)" class="lock-icon">
                    <svg-icon icon-class="lock"
                  /></span>
                  <router-link :to="getTitleLink(item)">{{
                    item.name
                  }}</router-link>
                </div>
              </template>
              <template #subtitle>
                <div
                  v-if="type !== 'artist' && subText !== 'none'"
                  class="info"
                >
                  <router-link
                    v-if="getArtistSubLink(item)"
                    :to="getArtistSubLink(item).to"
                    >{{ getArtistSubLink(item).name }}</router-link
                  >
                  <span v-else>{{ getSubText(item) }}</span>
                </div>
              </template>
            </InterfaceLayout>
          </div>
        </template>
      </InterfaceLayout>
    </div>

    <ContextMenu ref="cardMenu">
      <InterfaceLayout
        name="cover.menu"
        :values="{ title: menuItem?.name, kind: type, liked: isCardLiked }"
        :actions="{
          play: playCard,
          enqueue: enqueueCard,
          open: openCardDetail,
        }"
      >
        <template #summary>
          <div v-if="menuItem" class="item-info">
            <img :src="getImageUrl(menuItem)" loading="lazy" />
            <div class="info">
              <div class="title">{{ menuItem.name }}</div>
              <div class="subtitle">{{ menuTypeLabel }}</div>
            </div>
          </div>
        </template>
        <template #summaryDivider>
          <hr />
        </template>
        <template #play>
          <div class="item" @click="playCard">立即播放</div>
        </template>
        <template #enqueue>
          <div class="item" @click="enqueueCard">添加到播放队列</div>
        </template>
        <template #details>
          <div class="item" @click="openCardDetail">打开详情页</div>
        </template>
        <template #actionsDivider>
          <hr />
        </template>
        <template #like>
          <div v-if="canToggleLikeCard" class="item" @click="toggleLikeCard">
            {{ isCardLiked ? '取消收藏' : '收藏到音乐库' }}
          </div>
        </template>
        <template #copyLink>
          <div class="item" @click="copyCardLink">复制链接</div>
        </template>
        <template #deletePlaylist>
          <div
            v-if="isOwnCustomPlaylist"
            class="item danger"
            @click="deleteOwnPlaylist"
          >
            删除歌单
          </div>
        </template>
      </InterfaceLayout>
    </ContextMenu>
  </div>
</template>

<script>
import InterfaceLayout from '@/extensions/interface/InterfaceLayout.vue';
import { mapActions, mapState } from 'vuex';
import Cover from '@/components/Cover.vue';
import ExplicitSymbol from '@/components/ExplicitSymbol.vue';
import ContextMenu from '@/components/ContextMenu.vue';
import {
  deletePlaylist,
  getPlaylistDetail,
  subscribePlaylist,
} from '@/api/playlist';
import { getAlbum, likeAAlbum } from '@/api/album';
import { followAArtist, getArtist } from '@/api/artist';
import { isAccountLoggedIn } from '@/utils/auth';
import { mobileState } from '@/utils/mobile';
import locale from '@/locale';

export default {
  name: 'CoverRow',
  components: { InterfaceLayout, Cover, ExplicitSymbol, ContextMenu },
  props: {
    items: { type: Array, required: true },
    type: { type: String, required: true },
    subText: { type: String, default: 'none' },
    subTextFontSize: { type: String, default: '16px' },
    showPlayCount: { type: Boolean, default: false },
    columnNumber: { type: Number, default: 5 },
    gap: { type: String, default: '44px 24px' },
    playButtonSize: { type: Number, default: 22 },
  },
  data() {
    return {
      menuItem: null,
    };
  },
  computed: {
    ...mapState(['player', 'data', 'liked']),
    rowStyles() {
      if (mobileState.isMobile) {
        const cols = this.columnNumber >= 6 ? 3 : 2;
        return {
          'grid-template-columns': `repeat(${cols}, minmax(0, 1fr))`,
          gap: '18px 14px',
        };
      }
      return {
        'grid-template-columns': `repeat(${this.columnNumber}, 1fr)`,
        gap: this.gap,
      };
    },
    menuTypeLabel() {
      if (this.type === 'playlist') return '歌单';
      if (this.type === 'album') return '专辑';
      if (this.type === 'artist') return '艺人';
      return '';
    },
    isOwnCustomPlaylist() {
      if (this.type !== 'playlist' || !this.menuItem) return false;
      const uid = this.data?.user?.userId;
      return (
        Boolean(uid) &&
        this.menuItem.creator?.userId === uid &&
        this.menuItem.id !== this.data?.likedSongPlaylistID
      );
    },
    canToggleLikeCard() {
      if (!this.menuItem) return false;
      if (this.type === 'playlist') {
        const uid = this.data?.user?.userId;
        return !uid || this.menuItem.creator?.userId !== uid;
      }
      return this.type === 'album' || this.type === 'artist';
    },
    isCardLiked() {
      if (!this.menuItem) return false;
      const id = this.menuItem.id;
      if (this.type === 'playlist') {
        return (this.liked?.playlists || []).some(p => p.id === id);
      }
      if (this.type === 'album') {
        return (this.liked?.albums || []).some(a => a.id === id);
      }
      if (this.type === 'artist') {
        return (this.liked?.artists || []).some(a => a.id === id);
      }
      return false;
    },
  },
  methods: {
    ...mapActions(['showToast']),
    openCardMenu(e, item) {
      if (!item?.id) return;
      this.menuItem = item;
      this.$refs.cardMenu?.openMenu(e);
    },
    playCard() {
      const item = this.menuItem;
      if (!item?.id) return;
      if (this.type === 'playlist') {
        this.player.playPlaylistByID(item.id);
      } else if (this.type === 'album') {
        this.player.playAlbumByID(item.id);
      } else if (this.type === 'artist') {
        this.player.playArtistByID(item.id);
      }
    },
    async enqueueCard() {
      const item = this.menuItem;
      if (!item?.id) return;
      try {
        let ids = [];
        if (this.type === 'playlist') {
          const data = await getPlaylistDetail(item.id, true);
          ids = (data?.playlist?.trackIds || []).slice(0, 200).map(t => t.id);
        } else if (this.type === 'album') {
          const data = await getAlbum(item.id);
          ids = (data?.songs || []).map(s => s.id);
        } else if (this.type === 'artist') {
          const data = await getArtist(item.id);
          ids = (data?.hotSongs || []).map(s => s.id);
        }
        if (!ids.length) {
          this.showToast('未获取到可加入队列的歌曲');
          return;
        }
        for (const id of ids) {
          this.player.addTrackToPlayNext(id, false);
        }
        this.showToast(`已将 ${ids.length} 首歌曲加入播放队列`);
      } catch (_) {
        this.showToast('添加到播放队列失败');
      }
    },
    openCardDetail() {
      if (!this.menuItem?.id) return;
      this.$router.push(this.getTitleLink(this.menuItem));
    },
    async toggleLikeCard() {
      const item = this.menuItem;
      if (!item?.id) return;
      if (!isAccountLoggedIn()) {
        this.showToast(locale.t('toast.needToLogin'));
        return;
      }
      const nextLike = !this.isCardLiked;
      const t = nextLike ? 1 : 2;
      try {
        if (this.type === 'playlist') {
          const res = await subscribePlaylist({ id: item.id, t });
          if (res?.code === 200) {
            this.$store.dispatch('fetchLikedPlaylist');
            this.showToast(nextLike ? '已收藏歌单' : '已取消收藏歌单');
          }
        } else if (this.type === 'album') {
          const res = await likeAAlbum({ id: item.id, t });
          if (res?.code === 200) {
            this.$store.dispatch('fetchLikedAlbums');
            this.showToast(nextLike ? '已收藏专辑' : '已取消收藏专辑');
          }
        } else if (this.type === 'artist') {
          const res = await followAArtist({ id: item.id, t });
          if (res?.code === 200) {
            this.$store.dispatch('fetchLikedArtists');
            this.showToast(nextLike ? '已收藏艺人' : '已取消收藏艺人');
          }
        }
      } catch (_) {
        this.showToast('操作失败，请稍后重试');
      }
    },
    copyCardLink() {
      const item = this.menuItem;
      if (!item?.id) return;
      const url = `https://music.163.com/#/${this.type}?id=${item.id}`;
      navigator.clipboard
        ?.writeText(url)
        .then(() => this.showToast('已复制链接'))
        .catch(() => this.showToast('复制链接失败'));
    },
    async deleteOwnPlaylist() {
      const item = this.menuItem;
      if (!item?.id || !this.isOwnCustomPlaylist) return;
      if (!isAccountLoggedIn()) {
        this.showToast(locale.t('toast.needToLogin'));
        return;
      }
      if (!confirm(`确定要删除歌单「${item.name}」吗？`)) return;
      try {
        const res = await deletePlaylist(item.id);
        if (res?.code === 200) {
          this.$store.dispatch('fetchLikedPlaylist');
          this.showToast(`已删除歌单 ${item.name}`);
        } else {
          this.showToast(res?.message || '删除歌单失败');
        }
      } catch (_) {
        this.showToast('删除歌单失败');
      }
    },
    getArtistSubLink(item) {
      if (this.subText !== 'artist') return null;
      if (item.artist !== undefined) {
        return { to: `/artist/${item.artist.id}`, name: item.artist.name };
      }
      if (Array.isArray(item.artists) && item.artists.length > 0) {
        return {
          to: `/artist/${item.artists[0].id}`,
          name: item.artists[0].name,
        };
      }
      return null;
    },
    getSubText(item) {
      if (this.subText === 'copywriter') return item.copywriter;
      if (this.subText === 'description') return item.description;
      if (this.subText === 'updateFrequency') return item.updateFrequency;
      if (this.subText === 'creator')
        return item.creator?.nickname ? 'by ' + item.creator.nickname : '';
      if (this.subText === 'releaseYear')
        return new Date(item.publishTime).getFullYear();
      if (this.subText === 'albumType+releaseYear') {
        let albumType = item.type;
        if (item.type === 'EP/Single') {
          albumType = item.size === 1 ? 'Single' : 'EP';
        } else if (item.type === 'Single') {
          albumType = 'Single';
        } else if (item.type === '专辑') {
          albumType = 'Album';
        }
        return `${albumType} · ${new Date(item.publishTime).getFullYear()}`;
      }
      if (this.subText === 'appleMusic') return 'by Apple Music';
      return '';
    },
    isPrivacy(item) {
      return this.type === 'playlist' && item.privacy === 10;
    },
    isExplicit(item) {
      return this.type === 'album' && (item.mark & 1048576) === 1048576;
    },
    getTitleLink(item) {
      return `/${this.type}/${item.id}`;
    },
    getImageUrl(item) {
      if (item.img1v1Url) {
        let img1v1ID = item.img1v1Url.split('/');
        img1v1ID = img1v1ID[img1v1ID.length - 1];
        if (img1v1ID === '5639395138885805.jpg') {
          // 没有头像的歌手，网易云返回的img1v1Url并不是正方形的 😅😅😅
          return 'https://p2.music.126.net/VnZiScyynLG7atLIZ2YPkw==/18686200114669622.jpg?param=360y360';
        }
      }
      let img = item.img1v1Url || item.picUrl || item.coverImgUrl;
      return `${img?.replace('http://', 'https://')}?param=360y360`;
    },
  },
};
</script>

<style lang="scss" scoped>
.cover-row {
  display: grid;
}

.item {
  color: var(--color-text);
  .text {
    margin-top: 8px;
    .title {
      font-size: 16px;
      font-weight: 600;
      line-height: 20px;
      display: -webkit-box;
      -webkit-box-orient: vertical;
      -webkit-line-clamp: 2;
      overflow: hidden;
      word-break: break-all;
    }
    .info {
      font-size: 12px;
      opacity: 0.68;
      line-height: 18px;
      display: -webkit-box;
      -webkit-box-orient: vertical;
      -webkit-line-clamp: 2;
      overflow: hidden;
      word-break: break-word;
    }
  }
}

.item.artist {
  display: flex;
  flex-direction: column;
  text-align: center;
  .cover {
    display: flex;
  }
  .title {
    margin-top: 4px;
  }
}

@media (max-width: 834px) {
  .item .text .title {
    font-size: 14px;
  }
}

.explicit-symbol {
  opacity: 0.28;
  color: var(--color-text);
  float: right;
  .svg-icon {
    margin-bottom: -3px;
  }
}

.lock-icon {
  opacity: 0.28;
  color: var(--color-text);
  margin-right: 4px;
  .svg-icon {
    height: 12px;
    width: 12px;
  }
}

.play-count {
  font-weight: 600;
  opacity: 0.58;
  color: var(--color-text);
  font-size: 12px;
  .svg-icon {
    margin-right: 3px;
    height: 8px;
    width: 8px;
  }
}
</style>
