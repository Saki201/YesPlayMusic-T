<template>
  <div
    class="track"
    :class="trackClass"
    :style="trackStyle"
    :title="showUnavailableSongInGreyStyle ? track.reason : ''"
  >
    <InterfaceLayout
      name="track.row"
      :values="rowValues"
      :actions="{ play: playAvailableTrack, openAlbum: goToAlbum }"
    >
      <template #selection>
        <div v-if="selectionMode" class="select-col">
          <span
            class="select-box"
            :class="{ checked: selected, disabled: !selectable }"
            :title="selectable ? '' : '本地曲目无需下载'"
          >
            <svg
              v-if="selected"
              viewBox="0 0 16 16"
              fill="none"
              stroke="currentColor"
              stroke-width="2.3"
              stroke-linecap="round"
              stroke-linejoin="round"
            >
              <path d="M3.5 8.2 6.6 11.3 12.5 5" />
            </svg>
          </span>
        </div>
      </template>
      <template #cover>
        <div v-if="!isAlbum" class="cover-box" @click="goToAlbum($event)">
          <img :src="imgUrl" loading="lazy" decoding="async" />
          <div
            v-if="isLoading"
            class="row-loading-overlay"
            title="正在加载音源…"
          >
            <span class="row-spinner"></span>
          </div>
        </div>
      </template>
      <template #number>
        <div v-if="showOrderNumber" class="no">
          <span
            v-if="isLoading"
            class="row-spinner inline"
            title="正在加载音源…"
          ></span>
          <template v-else>
            <button
              v-if="playable && !isPlaying"
              class="hover-play"
              @click.stop="playTrack"
            >
              <svg-icon
                icon-class="play"
                style="height: 14px; width: 14px"
              ></svg-icon>
            </button>
            <span v-show="!isPlaying" :class="{ 'hide-on-focus': playable }">{{
              trackNo
            }}</span>
            <button v-show="isPlaying">
              <svg-icon
                icon-class="volume"
                style="height: 16px; width: 16px"
              ></svg-icon>
            </button>
          </template>
        </div>
      </template>
      <template #metadata>
        <div class="title-and-artist">
          <div class="container">
            <InterfaceLayout name="track.metadata" :values="rowValues">
              <template #title>
                <div class="title">
                  {{ track.name }}
                  <span v-if="isSubTitle" :title="subTitle" class="sub-title">
                    ({{ subTitle }})
                  </span>
                  <span v-if="isAlbum" class="featured">
                    <ArtistsInLine
                      :artists="track.ar"
                      :exclude="$parent.albumObject.artist.name"
                      prefix="-"
                  /></span>
                  <span
                    v-if="isAlbum && (track.mark & 1048576) === 1048576"
                    class="explicit-symbol"
                    ><ExplicitSymbol
                  /></span>
                </div>
              </template>
              <template #artist>
                <div v-if="!isAlbum" class="artist">
                  <span
                    v-if="(track.mark & 1048576) === 1048576"
                    class="explicit-symbol before-artist"
                    ><ExplicitSymbol :size="15"
                  /></span>
                  <ArtistsInLine :artists="artists" />
                </div>
              </template>
            </InterfaceLayout>
          </div>
          <div></div>
        </div>
      </template>

      <template #album>
        <div v-if="showAlbumName" class="album">
          <router-link v-if="album && album.id" :to="`/album/${album.id}`">{{
            album.name
          }}</router-link>
          <div></div>
        </div>
      </template>

      <template #like>
        <div v-if="showLikeButton" class="actions">
          <button @click.stop="likeThisSong">
            <svg-icon
              v-if="isLiked"
              class="heart-solid-icon"
              :class="{ 'just-liked': justLiked }"
              icon-class="heart-solid"
            ></svg-icon>
            <svg-icon v-else class="hover-heart" icon-class="heart"></svg-icon>
          </button>
        </div>
      </template>
      <template #duration>
        <div v-if="showTrackTime" class="time">
          {{ rowValues.duration }}
        </div>
      </template>

      <template #count>
        <div v-if="track.playCount" class="count"> {{ track.playCount }}</div>
      </template>
      <template #mobileMore>
        <button
          v-if="isMobile"
          class="mobile-more-btn"
          aria-label="更多操作"
          @click.stop="openMobileMenu"
        >
          ⋮
        </button>
      </template>
    </InterfaceLayout>
  </div>
</template>

<script>
import InterfaceLayout from '@/extensions/interface/InterfaceLayout.vue';
import ArtistsInLine from '@/components/ArtistsInLine.vue';
import ExplicitSymbol from '@/components/ExplicitSymbol.vue';
import { mapState } from 'vuex';
import { mobileState } from '@/utils/mobile';

export default {
  name: 'TrackListItem',
  components: { InterfaceLayout, ArtistsInLine, ExplicitSymbol },

  props: {
    trackProp: Object,
    trackNo: Number,
    highlightPlayingTrack: {
      type: Boolean,
      default: true,
    },
    selectionMode: {
      type: Boolean,
      default: false,
    },
    selected: {
      type: Boolean,
      default: false,
    },
    selectable: {
      type: Boolean,
      default: true,
    },
  },

  data() {
    return {
      trackStyle: {},
      justLiked: false,
      justLikedTimer: null,
    };
  },

  computed: {
    ...mapState(['settings']),
    track() {
      return this.trackProp;
    },
    playable() {
      return this.track?.privilege?.pl > 0 || this.track?.playable;
    },
    imgUrl() {
      let image =
        this.track?.al?.picUrl ||
        this.track?.album?.picUrl ||
        'https://p2.music.126.net/UeTuwE7pvjBpypWLudqukA==/3132508627578625.jpg';
      if (image.startsWith('/')) return image;
      return image + '?param=112y112';
    },
    artists() {
      const ar = this.track?.ar;
      const artists = this.track?.artists;
      if (ar != null) return ar;
      if (artists != null) return artists;
      return [];
    },
    album() {
      return this.track.album || this.track.al;
    },
    subTitle() {
      let tn = undefined;
      if (
        this.track?.tns?.length > 0 &&
        this.track.name !== this.track.tns[0]
      ) {
        tn = this.track.tns[0];
      }

      //优先显示alia
      if (this.$store.state.settings.subTitleDefault) {
        return this.track?.alia?.length > 0 ? this.track.alia[0] : tn;
      } else {
        return tn === undefined ? this.track?.alia?.[0] : tn;
      }
    },
    type() {
      return this.$parent.type;
    },
    isAlbum() {
      return this.type === 'album';
    },
    isSubTitle() {
      return (
        (this.track?.tns?.length > 0 &&
          this.track.name !== this.track.tns[0]) ||
        this.track?.alia?.length > 0
      );
    },
    isPlaylist() {
      return this.type === 'playlist';
    },
    isLiked() {
      const liked = this.$store.state.liked;
      void liked?.songsRev;
      if (liked?.songsSet) {
        return liked.songsSet.has(this.track?.id);
      }
      return liked?.songs?.includes(this.track?.id) === true;
    },
    isPlaying() {
      // currentTrack 可能尚未初始化为完整对象
      return this.$store.state.player?.currentTrack?.id === this.track?.id;
    },
    isLoading() {
      const p = this.$store.state.player;
      return (
        p?.loading === true &&
        p?.pendingTrackId != null &&
        String(p.pendingTrackId) === String(this.track?.id)
      );
    },
    rowValues() {
      return {
        kind: this.type,
        number: this.trackNo,
        title: this.track.name,
        subtitle: this.subTitle || '',
        artist: this.artists[0]?.name || '',
        artists: this.artists.slice(0, 32).map(a => a?.name || ''),
        album: this.album?.name || '',
        duration: this.$filters.formatTime(this.track.dt),
        playing: this.isPlaying,
        loading: this.isLoading,
        playable: Boolean(this.playable),
        liked: this.showLikeButton && this.isLiked,
        selecting: this.selectionMode,
        selected: this.selected,
      };
    },
    trackClass() {
      let trackClass = [this.type];
      if (!this.playable && this.showUnavailableSongInGreyStyle)
        trackClass.push('disable');
      if (this.isPlaying && this.highlightPlayingTrack)
        trackClass.push('playing');
      if (this.isLoading && !this.isPlaying && this.highlightPlayingTrack)
        trackClass.push('loading');
      if (this.isMenuOpened) trackClass.push('focus');
      else if (!this.$parent.rightClickedTrack?.id)
        trackClass.push('hover-enabled');
      if (this.selectionMode) trackClass.push('selecting');
      if (this.selectionMode && this.selected) trackClass.push('selected');
      if (this.selectionMode && !this.selectable)
        trackClass.push('unselectable');
      return trackClass;
    },
    isMenuOpened() {
      return this.$parent.rightClickedTrack?.id === this.track?.id;
    },
    showUnavailableSongInGreyStyle() {
      return process.env.IS_ELECTRON
        ? !this.$store.state.settings.enableUnblockNeteaseMusic
        : true;
    },
    showLikeButton() {
      return this.type !== 'tracklist' && this.type !== 'cloudDisk';
    },
    showOrderNumber() {
      return this.type === 'album';
    },
    showAlbumName() {
      return this.type !== 'album' && this.type !== 'tracklist';
    },
    showTrackTime() {
      return this.type !== 'tracklist';
    },
    isMobile() {
      return mobileState.isMobile;
    },
  },

  beforeUnmount() {
    if (this.justLikedTimer) {
      clearTimeout(this.justLikedTimer);
      this.justLikedTimer = null;
    }
  },

  methods: {
    openMobileMenu(e) {
      if (typeof this.$parent?.openMenu === 'function') {
        this.$parent.openMenu(e, this.trackProp, (this.trackNo || 1) - 1);
      }
    },
    goToAlbum(e) {
      if (this.selectionMode || e?.ctrlKey || e?.metaKey) return;
      if (!this.track?.al?.id) return;
      e?.stopPropagation?.();
      this.$router.push({ path: '/album/' + this.track.al.id });
    },
    playAvailableTrack() {
      if (this.playable) this.playTrack();
    },
    playTrack() {
      if (this.selectionMode) return;
      this.$parent.playThisList(this.track.id, this.trackNo - 1);
    },
    likeThisSong() {
      if (!this.isLiked) {
        this.justLiked = true;
        if (this.justLikedTimer) clearTimeout(this.justLikedTimer);
        this.justLikedTimer = setTimeout(() => {
          this.justLiked = false;
          this.justLikedTimer = null;
        }, 240);
      }
      this.$parent.likeATrack(this.track.id);
    },
  },
};
</script>

<style lang="scss" scoped>
button {
  display: flex;
  justify-content: center;
  align-items: center;
  padding: 8px;
  background: transparent;
  border-radius: 25%;
  transition: transform 0.2s;
  .svg-icon {
    height: 16px;
    width: 16px;
    color: var(--color-primary);
  }
  .heart-solid-icon.just-liked {
    animation: track-heart-pop 0.22s cubic-bezier(0.22, 1, 0.36, 1);
  }
  &:hover {
    transform: scale(1.12);
  }
  &:active {
    transform: scale(0.96);
  }
}

@keyframes track-heart-pop {
  0% {
    transform: scale(0.84);
  }
  55% {
    transform: scale(1.26);
  }
  100% {
    transform: scale(1);
  }
}

.track {
  display: flex;
  align-items: center;
  padding: 8px;
  border-radius: 12px;
  user-select: none;
  cursor: pointer;
  transition: background-color 0.14s ease;

  .no {
    display: flex;
    justify-content: center;
    align-items: center;
    border-radius: 8px;
    margin: 0 20px 0 10px;
    width: 12px;
    color: var(--color-text);
    cursor: default;
    span {
      opacity: 0.58;
    }
  }

  .explicit-symbol {
    opacity: 0.28;
    color: var(--color-text);
    :deep(.svg-icon) {
      margin-bottom: -3px;
    }
  }

  .explicit-symbol.before-artist {
    :deep(.svg-icon) {
      margin-bottom: -3px;
    }
  }

  .cover-box {
    position: relative;
    height: 46px;
    width: 46px;
    margin-right: 20px;
    border-radius: 8px;
    overflow: hidden;
    flex-shrink: 0;
    border: 1px solid rgba(0, 0, 0, 0.04);
    cursor: pointer;

    img {
      height: 100%;
      width: 100%;
      margin-right: 0;
      border-radius: 0;
      border: none;
      object-fit: cover;
      display: block;
    }

    .row-loading-overlay {
      position: absolute;
      inset: 0;
      display: flex;
      align-items: center;
      justify-content: center;
      background: rgba(0, 0, 0, 0.52);
    }
  }

  .row-spinner {
    width: 18px;
    height: 18px;
    border-radius: 50%;
    border: 2px solid rgba(255, 255, 255, 0.3);
    border-top-color: #fff;
    animation: track-row-spin 0.72s linear infinite;

    &.inline {
      width: 14px;
      height: 14px;
      border-color: rgba(51, 94, 234, 0.25);
      border-top-color: var(--color-primary);
    }
  }

  .title-and-artist {
    flex: 1;
    display: flex;
    .container {
      display: flex;
      flex-direction: column;
    }
    .title {
      font-size: 18px;
      font-weight: 600;
      color: var(--color-text);
      cursor: default;
      padding-right: 16px;
      display: -webkit-box;
      -webkit-box-orient: vertical;
      -webkit-line-clamp: 1;
      overflow: hidden;
      word-break: break-all;
      .featured {
        margin-right: 2px;
        font-weight: 500;
        font-size: 14px;
        opacity: 0.72;
      }
      .sub-title {
        color: #7a7a7a;
        opacity: 0.7;
        margin-left: 4px;
      }
    }
    .artist {
      margin-top: 2px;
      font-size: 13px;
      opacity: 0.68;
      color: var(--color-text);
      display: -webkit-box;
      -webkit-box-orient: vertical;
      -webkit-line-clamp: 1;
      overflow: hidden;
      a {
        span {
          margin-right: 3px;
          opacity: 0.8;
        }
        &:hover {
          text-decoration: underline;
          cursor: pointer;
        }
      }
    }
  }
  .album {
    flex: 1;
    display: flex;
    font-size: 16px;
    opacity: 0.88;
    color: var(--color-text);
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    overflow: hidden;
  }
  .time,
  .count {
    font-size: 16px;
    width: 50px;
    cursor: default;
    display: flex;
    justify-content: flex-end;
    margin-right: 10px;
    font-variant-numeric: tabular-nums;
    opacity: 0.88;
    color: var(--color-text);
  }
  .count {
    font-weight: bold;
    font-size: 22px;
    line-height: 22px;
  }
}

.track {
  .hover-play {
    display: none;
  }
  .hover-heart {
    visibility: hidden;
  }
  &:is(.focus, .hover-enabled:hover) {
    background: var(--color-track-hover-bg, var(--color-secondary-bg));
    .hover-play {
      display: flex;
    }
    .hover-heart {
      visibility: visible;
    }
    .hide-on-focus {
      display: none;
    }
  }
}

.select-col {
  display: flex;
  align-items: center;
  justify-content: center;
  margin: 0 12px 0 4px;
  flex-shrink: 0;
}

.select-box {
  width: 18px;
  height: 18px;
  border-radius: 5px;
  border: 1.5px solid rgba(128, 128, 128, 0.48);
  background: var(--color-solid-bg, #ffffff);
  color: #fff;
  display: inline-flex;
  align-items: center;
  justify-content: center;
  transition:
    background 0.14s ease,
    border-color 0.14s ease,
    transform 0.12s ease;
  svg {
    width: 12px;
    height: 12px;
  }
  &.checked {
    border-color: var(--color-primary);
    background: var(--color-primary);
  }
  &.disabled {
    opacity: 0.28;
    cursor: not-allowed;
  }
}

.track.selecting {
  cursor: pointer;
  a,
  .actions {
    pointer-events: none;
  }
  .actions {
    opacity: 0.3;
  }
  &.unselectable {
    cursor: not-allowed;
  }
}

.track.selected {
  background: var(--color-track-playing-bg, rgba(51, 94, 234, 0.11));
  box-shadow: inset 0 0 0 1px
    var(--color-track-playing-border, rgba(51, 94, 234, 0.24));
  &:is(.focus, .hover-enabled:hover) {
    background: var(--color-track-playing-hover-bg, rgba(51, 94, 234, 0.16));
  }
}

.track.playlist,
.track.cloudDisk {
  height: 64px;
  box-sizing: border-box;
}

.track.playlist {
  contain: layout style paint;
}

.track.disable {
  img {
    filter: grayscale(1) opacity(0.6);
  }
  .title,
  .artist,
  .album,
  .time,
  .no,
  .featured {
    opacity: 0.28 !important;
  }
  &:hover {
    background: none;
  }
}

.track.tracklist {
  &.single-column {
    box-sizing: border-box;
    height: 54px;
  }
  .cover-box {
    height: 36px;
    width: 36px;
    border-radius: 6px;
    margin-right: 14px;
  }
  .title {
    font-size: 16px;
  }
  .artist {
    font-size: 12px;
  }
}

.track.album {
  box-sizing: border-box;
  height: 48px;
}

.actions {
  width: 80px;
  display: flex;
  justify-content: flex-end;
}

.track.loading {
  background: var(--color-track-hover-bg, rgba(51, 94, 234, 0.08));
  box-shadow: inset 0 0 0 1px
    var(--color-track-playing-border, rgba(51, 94, 234, 0.16));
}

.track.playing {
  background: var(--color-track-playing-bg, rgba(51, 94, 234, 0.12));
  box-shadow:
    inset 0 0 0 1px var(--color-track-playing-border, rgba(51, 94, 234, 0.16)),
    inset 0 1px 0
      var(--color-track-playing-highlight, rgba(255, 255, 255, 0.35));
  color: var(--color-primary);
  &:is(.focus, .hover-enabled:hover) {
    background: var(--color-track-playing-hover-bg, rgba(51, 94, 234, 0.18));
  }
  .title,
  .album,
  .time,
  .title-and-artist .sub-title {
    color: var(--color-primary);
  }
  .title .featured,
  .artist,
  .explicit-symbol,
  .count {
    color: var(--color-primary);
    opacity: 0.88;
  }
  .no span {
    color: var(--color-primary);
    opacity: 0.78;
  }
}

@keyframes track-row-spin {
  to {
    transform: rotate(360deg);
  }
}

.mobile-more-btn {
  flex-shrink: 0;
  width: 34px;
  height: 34px;
  padding: 0;
  margin-left: 2px;
  border-radius: 50%;
  font-size: 18px;
  line-height: 1;
  color: var(--color-text);
  opacity: 0.56;
  &:active {
    opacity: 1;
    background: var(--color-secondary-bg-for-transparent);
  }
}
</style>
