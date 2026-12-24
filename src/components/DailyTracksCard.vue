<template>
  <div v-if="banner" class="daily-banner" @click="goToDailyTracks">
    <b aria-hidden="true">{{ date.getMonth() + 1 }}/{{ date.getDate() }}</b>
    <div class="daily-summary">
      <small
        >{{ date.getMonth() + 1 }}月{{ date.getDate() }}日
        {{ '周' + '日一二三四五六'[date.getDay()] }} · 每天 6:00 更新</small
      >
      <router-link to="/daily/songs" @click.stop>每日推荐</router-link>
      <span>{{ dailySummary }}</span>
      <button type="button" @click.stop="playDailyTracks"
        ><svg-icon icon-class="play" />播放</button
      >
    </div>
    <ol>
      <li v-for="(line, i) in preview" :key="i"
        ><span>0{{ i + 1 }}</span
        >{{ line }}</li
      >
    </ol>
    <div class="daily-art"
      ><img
        v-for="(pic, i) in art"
        :key="i"
        :src="$filters.resizeImage(pic, 256)"
        alt=""
    /></div>
  </div>
  <div
    v-else
    class="daily-recommend-card"
    :class="{ 'is-paused': !active || lyricsOverlayActive }"
    @click="goToDailyTracks"
  >
    <img :src="coverUrl" loading="lazy" decoding="async" />
    <div class="container">
      <div class="title-box">
        <div class="title">
          <span>每</span>
          <span>日</span>
          <span>推</span>
          <span>荐</span>
        </div>
      </div>
    </div>
    <button class="play-button" @click.stop="playDailyTracks">
      <svg-icon icon-class="play" />
    </button>
  </div>
</template>

<script>
import locale from '@/locale';
import { mapMutations, mapState, mapActions } from 'vuex';
import { dailyRecommendTracks } from '@/api/playlist';
import { isAccountLoggedIn } from '@/utils/auth';

const defaultCovers = [
  'https://p2.music.126.net/0-Ybpa8FrDfRgKYCTJD8Xg==/109951164796696795.jpg',
  'https://p2.music.126.net/QxJA2mr4hhb9DZyucIOIQw==/109951165422200291.jpg',
  'https://p1.music.126.net/AhYP9TET8l-VSGOpWAKZXw==/109951165134386387.jpg',
];

export default {
  name: 'DailyTracksCard',
  props: {
    banner: Boolean,
    date: { type: Date, default: () => new Date() },
    active: { type: Boolean, default: true },
  },
  computed: {
    dailySummary() {
      const artists = [
        ...new Set(
          this.dailyTracks
            .slice(0, 8)
            .map(track => track.ar?.[0]?.name)
            .filter(Boolean)
        ),
      ];
      return artists.length
        ? artists.slice(0, 3).join('、') +
            ' 等 ' +
            this.dailyTracks.length +
            ' 首'
        : '根据你的音乐口味每日定制';
    },
    preview() {
      return this.dailyTracks.length
        ? this.dailyTracks
            .slice(0, 3)
            .map(t =>
              [t.name, t.ar?.map(a => a.name).join(' / ')]
                .filter(Boolean)
                .join(' - ')
            )
        : [
            '登录网易云查看今日专属推荐',
            '探索为你定制的新鲜旋律',
            '点击即可一键播放全部',
          ];
    },
    art() {
      return [1, 0].map(
        i => this.dailyTracks[i]?.al?.picUrl || defaultCovers[i]
      );
    },
    ...mapState(['dailyTracks', 'lyricsOverlayActive']),
    coverUrl() {
      const fallback =
        defaultCovers[Math.floor(Math.random() * defaultCovers.length)];
      return `${this.dailyTracks[0]?.al.picUrl || fallback}?param=512y512`;
    },
  },
  created() {
    if (this.dailyTracks.length === 0) this.loadDailyTracks();
  },
  methods: {
    ...mapActions(['showToast']),
    ...mapMutations(['updateDailyTracks']),
    loadDailyTracks() {
      if (!isAccountLoggedIn()) return;
      dailyRecommendTracks()
        .then(result => {
          this.updateDailyTracks(result.data.dailySongs);
        })
        .catch(() => {});
    },
    goToDailyTracks() {
      this.$router.push({ name: 'dailySongs' });
    },
    playDailyTracks() {
      if (!isAccountLoggedIn()) {
        this.showToast(locale.t('toast.needToLogin'));
        return;
      }
      if (!this.dailyTracks.length) return this.goToDailyTracks();
      let trackIDs = this.dailyTracks.map(t => t.id);
      this.$store.state.player.replacePlaylist(
        trackIDs,
        '/daily/songs',
        'url',
        this.dailyTracks[0].id
      );
    },
  },
};
</script>

<style lang="scss" scoped>
.daily-recommend-card {
  border-radius: 1rem;
  height: 198px;
  cursor: pointer;
  position: relative;
  overflow: hidden;
  z-index: 1;
}

.daily-recommend-card img {
  position: absolute;
  top: 0;
  left: 0;
  width: 100%;
  animation: move 38s infinite;
  animation-direction: alternate;
  will-change: transform;
  z-index: -1;
}

.container {
  background: linear-gradient(to left, rgba(0, 0, 0, 0), rgba(0, 0, 0, 0.28));
  height: 198px;
  width: 50%;
  display: flex;
  align-items: center;
  border-radius: 0.94rem;
}

.title-box {
  height: 148px;
  width: 148px;
  color: white;
  display: flex;
  justify-content: center;
  align-items: center;
  margin-left: 25px;
  user-select: none;
  .title {
    height: 100%;
    width: 100%;
    font-weight: 600;
    font-size: 64px;
    line-height: 48px;
    opacity: 0.96;
    display: grid;
    grid-template-columns: 1fr 1fr;
    justify-items: center;
    place-items: center;
  }
}

.daily-recommend-card.is-paused img {
  animation-play-state: paused;
}

.play-button {
  border: 1px solid rgba(255, 255, 255, 0.16);
  color: white;
  position: absolute;
  right: 1.6rem;
  bottom: 1.4rem;
  background: rgba(255, 255, 255, 0.24);
  border-radius: 50%;
  margin-bottom: 2px;
  display: flex;
  justify-content: center;
  align-items: center;
  height: 44px;
  width: 44px;
  transition:
    background-color 0.18s ease,
    transform 0.16s ease;
  cursor: default;

  .svg-icon {
    margin-left: 4px;
    height: 16px;
    width: 16px;
  }

  &:hover {
    background: rgba(255, 255, 255, 0.44);
  }
  &:active {
    transform: scale(0.94);
  }
}

@keyframes move {
  0% {
    transform: translateY(0);
  }
  100% {
    transform: translateY(-50%);
  }
}
</style>
