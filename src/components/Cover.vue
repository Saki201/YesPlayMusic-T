<template>
  <div
    class="cover"
    :class="{ 'cover-hover': coverHover }"
    @mouseover="focus = true"
    @mouseleave="focus = false"
    @click="clickCoverToPlay ? play() : goTo()"
  >
    <div class="cover-container">
      <InterfaceLayout
        name="cover.art"
        :values="{ focused: focus, kind: type }"
        :actions="{ play, open: goTo }"
      >
        <template #shade>
          <div class="shade">
            <button
              v-if="focus"
              class="play-button"
              :style="playButtonStyles"
              @click.stop="play()"
              ><svg-icon icon-class="play" />
            </button>
          </div>
        </template>
        <template #image>
          <img
            :src="imageUrl"
            :style="imageStyles"
            loading="lazy"
            decoding="async"
          />
        </template>
        <template #shadow>
          <transition v-if="coverHover || alwaysShowShadow" name="fade">
            <div
              v-if="focus || alwaysShowShadow"
              class="shadow"
              :class="{ 'is-preblurred': Boolean(preblurredShadowUrl) }"
              :style="shadowStyles"
            ></div>
          </transition>
        </template>
      </InterfaceLayout>
    </div>
  </div>
</template>

<script>
import InterfaceLayout from '@/extensions/interface/InterfaceLayout.vue';
import { getBlurredImage, peekBlurredImage } from '@/utils/blurImage';

export default {
  components: { InterfaceLayout },
  props: {
    id: { type: Number, required: true },
    type: { type: String, required: true },
    imageUrl: { type: String, required: true },
    fixedSize: { type: Number, default: 0 },
    playButtonSize: { type: Number, default: 22 },
    coverHover: { type: Boolean, default: true },
    alwaysShowPlayButton: { type: Boolean, default: true },
    alwaysShowShadow: { type: Boolean, default: false },
    clickCoverToPlay: { type: Boolean, default: false },
    playAction: Function,
    shadowMargin: { type: Number, default: 12 },
    radius: { type: Number, default: 12 },
  },
  data() {
    return {
      focus: false,
      preblurredShadowUrl: '',
      shadowBlurSeq: 0,
    };
  },
  computed: {
    imageStyles() {
      let styles = {};
      if (this.fixedSize !== 0) {
        styles.width = this.fixedSize + 'px';
        styles.height = this.fixedSize + 'px';
      }
      if (this.type === 'artist') styles.borderRadius = '50%';
      return styles;
    },
    playButtonStyles() {
      let styles = {};
      styles.width = this.playButtonSize + '%';
      styles.height = this.playButtonSize + '%';
      return styles;
    },
    shadowSourceUrl() {
      return (
        this.imageUrl?.replace(
          /([?&]param=)\d+y\d+/i,
          (_, prefix) => `${prefix}128y128`
        ) || ''
      );
    },
    shadowStyles() {
      let styles = {};
      const url = this.preblurredShadowUrl || this.shadowSourceUrl;
      styles.backgroundImage = url ? `url(${url})` : 'none';
      if (this.type === 'artist') styles.borderRadius = '50%';
      return styles;
    },
  },
  watch: {
    shadowSourceUrl: {
      immediate: true,
      handler(url) {
        if (!this.alwaysShowShadow || !url) {
          this.preblurredShadowUrl = '';
          return;
        }
        const seq = ++this.shadowBlurSeq;
        const cached = peekBlurredImage(url, {
          size: 128,
          blur: 8,
          mode: 'shadow',
        });
        if (cached !== undefined) {
          this.preblurredShadowUrl = cached || '';
          return;
        }
        this.preblurredShadowUrl = '';
        getBlurredImage(url, { size: 128, blur: 8, mode: 'shadow' }).then(
          blurred => {
            if (seq !== this.shadowBlurSeq) return;
            this.preblurredShadowUrl = blurred || '';
          }
        );
      },
    },
  },
  methods: {
    play() {
      if (this.playAction) return this.playAction();
      const player = this.$store.state.player;
      const playActions = {
        album: player.playAlbumByID,
        playlist: player.playPlaylistByID,
        artist: player.playArtistByID,
      };
      playActions[this.type].bind(player)(this.id);
    },
    goTo() {
      this.$router.push({ name: this.type, params: { id: this.id } });
    },
  },
};
</script>

<style lang="scss" scoped>
.cover {
  position: relative;
}
.cover-container {
  position: relative;
}
img {
  border-radius: 0.75em;
  width: 100%;
  user-select: none;
  aspect-ratio: 1 / 1;
  border: 1px solid rgba(0, 0, 0, 0.04);
}

.cover-hover {
  &:hover {
    cursor: pointer;
    /* transform: scale(1.02); */
  }
}

.shade {
  position: absolute;
  top: 0;
  height: calc(100% - 3px);
  width: 100%;
  background: transparent;
  display: flex;
  justify-content: center;
  align-items: center;
}
.play-button {
  display: flex;
  justify-content: center;
  align-items: center;
  color: white;
  backdrop-filter: blur(8px);
  background: rgba(255, 255, 255, 0.14);
  border: 1px solid rgba(255, 255, 255, 0.08);
  height: 22%;
  width: 22%;
  border-radius: 50%;
  cursor: default;
  transition:
    background-color 0.18s ease,
    transform 0.16s ease,
    opacity 0.18s ease;
  .svg-icon {
    width: 50%;
    margin: {
      left: 4px;
    }
  }
  &:hover {
    background: rgba(255, 255, 255, 0.28);
  }
  &:active {
    transform: scale(0.94);
  }
}

.shadow {
  position: absolute;
  top: 12px;
  height: 100%;
  width: 100%;
  filter: blur(16px) opacity(0.6);
  transform: scale(0.92, 0.96);
  z-index: -1;
  background-size: cover;
  border-radius: 0.75em;
  aspect-ratio: 1 / 1;

  &.is-preblurred {
    top: calc(-16% + 12px);
    left: -16%;
    height: 132%;
    width: 132%;
    filter: none;
    opacity: 0.62;
    transform: scale(0.92, 0.96);
    border-radius: 0;
  }
}

.fade-enter-active,
.fade-leave-active {
  transition: opacity 0.3s;
}
.fade-enter-from, .fade-leave-to /* .fade-leave-active below version 2.1.8 */ {
  opacity: 0;
}
</style>
