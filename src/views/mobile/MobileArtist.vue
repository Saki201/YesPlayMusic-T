<template>
  <div class="mobile-artist">
    <!-- 46vh 全出血艺人画报头图（底缘羽化 + 柔和拉伸倒影溶色，彻底消除硬切边） -->
    <header class="artist-hero">
      <div
        v-if="heroImageUrl"
        class="hero-photo"
        :style="{ backgroundImage: `url(${heroImageUrl})` }"
      ></div>
      <div v-else class="hero-photo fallback"></div>
      <div
        v-if="heroImageUrl"
        class="hero-reflection"
        :style="{ backgroundImage: `url(${heroImageUrl})` }"
        aria-hidden="true"
      ></div>
      <div class="hero-top-scrim"></div>
      <div class="hero-bottom-fade"></div>

      <div class="hero-overlay">
        <div v-if="aliasLabel" class="hero-alias">{{ aliasLabel }}</div>
        <h1 class="hero-name">{{ artist.name || '艺人' }}</h1>
        <div class="hero-stats">
          <span v-if="artist.musicSize">{{ artist.musicSize }} 首单曲</span>
          <span v-if="artist.albumSize">· {{ artist.albumSize }} 张专辑</span>
          <span v-if="artist.mvSize">· {{ artist.mvSize }} 个 MV</span>
        </div>

        <div class="hero-actions">
          <button
            class="hero-btn primary"
            :disabled="!popularTracks.length"
            @click="playPopular"
          >
            <svg-icon icon-class="play" />
            <span>播放热门</span>
          </button>
          <button
            class="hero-btn glass"
            :class="{ followed: artist.followed }"
            @click="toggleFollow"
          >
            {{ artist.followed ? '已关注' : '+ 关注' }}
          </button>
        </div>
      </div>
    </header>

    <div v-if="loading && !artist.id" class="loading-state">
      正在加载艺人主页…
    </div>

    <div v-else class="artist-body">
      <!-- 歌手百科 · 杂志式摘要卡（点击滑出 78vh 原生阅读底部抽屉，彻底告别 PC 弹窗） -->
      <section v-if="artist.briefDesc" class="bio-card" @click="openBioSheet">
        <div class="bio-head">
          <span class="bio-kicker">ARTIST BIO · 歌手百科</span>
          <span class="bio-more">阅读全部 ›</span>
        </div>
        <p class="bio-excerpt">{{ artist.briefDesc }}</p>
      </section>

      <!-- 热门单曲（Apple Music 缩进 0.5px 发丝线列表） -->
      <section v-if="popularTracks.length" class="section">
        <div class="section-head">
          <h2>热门单曲</h2>
          <button
            v-if="popularTracks.length > 5"
            class="text-action"
            @click="showAllPopular = !showAllPopular"
          >
            {{
              showAllPopular ? '收起' : `查看全部 ${popularTracks.length} 首`
            }}
          </button>
        </div>

        <div class="track-rows">
          <div
            v-for="(track, idx) in displayedPopularTracks"
            :key="track.id"
            class="track-row"
            :class="{ playing: isPlayingTrack(track.id) }"
            @click="playTrackFromPopular(track.id)"
          >
            <div class="row-cover">
              <img
                decoding="async"
                :src="trackCoverOf(track)"
                loading="lazy"
                alt=""
              />
              <div v-if="isPlayingTrack(track.id)" class="m-eq-cover-mask">
                <span
                  class="m-eq-bars"
                  :class="{ paused: !player.playing }"
                  aria-hidden="true"
                  ><i></i><i></i><i></i
                ></span>
              </div>
            </div>
            <div class="row-info">
              <div class="row-title">
                <span class="row-idx">{{ idx + 1 }}</span>
                <span class="row-name">{{ track.name }}</span>
              </div>
              <div class="row-sub">
                {{ track.al?.name || artist.name }}
              </div>
            </div>
            <button
              class="row-more-btn"
              aria-label="歌曲操作"
              @click.stop="openTrackSheet(track)"
            >
              <svg viewBox="0 0 24 24" fill="currentColor">
                <circle cx="12" cy="5.5" r="1.6" />
                <circle cx="12" cy="12" r="1.6" />
                <circle cx="12" cy="18.5" r="1.6" />
              </svg>
            </button>
          </div>
        </div>
      </section>

      <!-- 最新发行 -->
      <section v-if="latestRelease" class="section">
        <div class="section-head">
          <h2>最新发行</h2>
        </div>
        <div class="latest-card" @click="openAlbum(latestRelease.id)">
          <img
            decoding="async"
            :src="coverOf(latestRelease, 260)"
            class="latest-cover"
            loading="lazy"
            alt=""
          />
          <div class="latest-meta">
            <span class="latest-tag">{{
              formatReleaseDate(latestRelease.publishTime)
            }}</span>
            <div class="latest-title">{{ latestRelease.name }}</div>
            <div class="latest-sub">
              {{ latestRelease.type || '专辑' }} ·
              {{ latestRelease.size || 0 }} 首歌曲
            </div>
          </div>
          <span class="latest-arrow">›</span>
        </div>
      </section>

      <!-- 专辑与 EP -->
      <section v-if="albums.length" class="section">
        <div class="section-head">
          <h2>专辑与单曲</h2>
          <span class="section-count">{{ albums.length }} 张</span>
        </div>
        <div class="h-carousel">
          <div
            v-for="al in albums"
            :key="al.id"
            class="album-card"
            @click="openAlbum(al.id)"
          >
            <div class="album-cover">
              <img
                decoding="async"
                :src="coverOf(al, 320)"
                loading="lazy"
                alt=""
              />
            </div>
            <div class="album-name">{{ al.name }}</div>
            <div class="album-sub">
              {{ formatYear(al.publishTime) }} · {{ al.type || '专辑' }}
            </div>
          </div>
        </div>
      </section>

      <!-- 音乐视频 MV -->
      <section v-if="mvs.length" class="section">
        <div class="section-head">
          <h2>音乐视频</h2>
        </div>
        <div class="h-carousel">
          <div
            v-for="mv in mvs"
            :key="mv.id"
            class="mv-card"
            @click="openMv(mv.id)"
          >
            <div class="mv-cover">
              <img
                decoding="async"
                :src="mvCoverOf(mv)"
                loading="lazy"
                alt=""
              />
            </div>
            <div class="mv-name">{{ mv.name }}</div>
            <div class="mv-sub">{{ mv.publishTime || '' }}</div>
          </div>
        </div>
      </section>

      <!-- 相似艺人 -->
      <section v-if="simiArtists.length" class="section">
        <div class="section-head">
          <h2>相似艺人</h2>
        </div>
        <div class="h-carousel">
          <div
            v-for="sim in simiArtists"
            :key="sim.id"
            class="sim-card"
            @click="openArtist(sim.id)"
          >
            <div class="sim-avatar">
              <img
                decoding="async"
                :src="coverOf(sim, 220)"
                loading="lazy"
                alt=""
              />
            </div>
            <div class="sim-name">{{ sim.name }}</div>
          </div>
        </div>
      </section>
    </div>

    <!-- 歌手百科 · 原生 78vh 底部阅读抽屉 -->
    <teleport to="body">
      <transition name="sheet-fade">
        <div
          v-if="showBioSheet"
          class="bottom-sheet-mask"
          @click.self="closeBioSheet"
        >
          <div class="bottom-sheet bio-sheet">
            <div class="sheet-grab" @click="closeBioSheet"></div>
            <div class="sheet-header">
              <div class="sheet-title-group">
                <span class="sheet-kicker">ARTIST BIOGRAPHY</span>
                <h3>{{ artist.name }} · 歌手百科</h3>
              </div>
              <button
                class="sheet-close"
                aria-label="关闭"
                @click="closeBioSheet"
              >
                ✕
              </button>
            </div>

            <div class="bio-sheet-body">
              <div class="bio-profile-strip">
                <img
                  v-if="heroImageUrl"
                  decoding="async"
                  :src="heroImageUrl"
                  class="bio-avatar"
                  alt=""
                />
                <div class="bio-profile-meta">
                  <div class="bp-name">{{ artist.name }}</div>
                  <div v-if="aliasLabel" class="bp-alias">{{ aliasLabel }}</div>
                  <div class="bp-counts">
                    {{ artist.musicSize || 0 }} 首歌曲 ·
                    {{ artist.albumSize || 0 }} 张专辑 ·
                    {{ artist.mvSize || 0 }} 个 MV
                  </div>
                </div>
              </div>

              <div class="bio-paragraphs">
                <p v-for="(para, i) in bioParagraphs" :key="i">{{ para }}</p>
              </div>
            </div>
          </div>
        </div>
      </transition>
    </teleport>

    <!-- 歌曲操作底部抽屉 -->
    <teleport to="body">
      <transition name="sheet-fade">
        <div
          v-if="activeTrackMenu"
          class="bottom-sheet-mask"
          @click.self="closeTrackSheet"
        >
          <div class="bottom-sheet action-sheet">
            <div class="sheet-grab" @click="closeTrackSheet"></div>
            <div class="action-track-head">
              <img
                decoding="async"
                :src="trackCoverOf(activeTrackMenu)"
                alt=""
              />
              <div class="at-meta">
                <div class="at-name">{{ activeTrackMenu.name }}</div>
                <div class="at-sub">
                  {{
                    (activeTrackMenu.ar || []).map(a => a.name).join(' / ') ||
                    artist.name
                  }}
                </div>
              </div>
            </div>
            <div class="action-list">
              <button
                class="action-item"
                @click="playNextTrack(activeTrackMenu)"
              >
                <span>下一首播放</span>
              </button>
              <button
                class="action-item"
                @click="toggleLikeTrack(activeTrackMenu)"
              >
                <span>{{
                  isTrackLiked(activeTrackMenu.id) ? '取消喜欢' : '添加到我喜欢'
                }}</span>
              </button>
              <button
                class="action-item"
                @click="addTrackToPlaylist(activeTrackMenu)"
              >
                <span>收藏到歌单</span>
              </button>
              <button
                v-if="activeTrackMenu.al?.id"
                class="action-item"
                @click="goAlbumFromSheet(activeTrackMenu.al.id)"
              >
                <span>查看专辑：{{ activeTrackMenu.al.name }}</span>
              </button>
            </div>
          </div>
        </div>
      </transition>
    </teleport>
  </div>
</template>

<script>
import { mapState, mapMutations, mapActions } from 'vuex';
import {
  getArtist,
  getArtistAlbum,
  artistMv,
  followAArtist,
  similarArtists,
} from '@/api/artist';
import { isAccountLoggedIn } from '@/utils/auth';
import { mobileState, setMobileHeader, triggerHaptic } from '@/utils/mobile';
import locale from '@/locale';

export default {
  name: 'MobileArtist',
  data() {
    return {
      loading: true,
      artist: {},
      popularTracks: [],
      albums: [],
      mvs: [],
      simiArtists: [],
      showAllPopular: false,
      showBioSheet: false,
      activeTrackMenu: null,
      loadSeq: 0,
    };
  },
  computed: {
    ...mapState(['player', 'liked']),
    heroImageUrl() {
      const raw = this.artist?.img1v1Url || this.artist?.picUrl || '';
      if (!raw) return '';
      if (raw.startsWith('/')) return raw;
      return `${raw.replace(/^http:/, 'https:')}?param=800y800`;
    },
    aliasLabel() {
      const alias = this.artist?.alias || this.artist?.transNames || [];
      return Array.isArray(alias) && alias.length
        ? alias.slice(0, 2).join(' · ')
        : '';
    },
    displayedPopularTracks() {
      return this.showAllPopular
        ? this.popularTracks
        : this.popularTracks.slice(0, 5);
    },
    latestRelease() {
      return this.albums[0] || null;
    },
    bioParagraphs() {
      const raw = String(this.artist?.briefDesc || '').trim();
      if (!raw) return ['暂无艺人简介'];
      return raw
        .split(/\n+/)
        .map(s => s.trim())
        .filter(Boolean);
    },
  },
  watch: {
    '$route.params.id': {
      immediate: true,
      handler(id) {
        if (id) this.loadArtist(id);
      },
    },
  },
  mounted() {
    setMobileHeader({
      immersive: true,
      lightOnHero: true,
      scrolled: false,
      title: this.artist?.name || '',
    });
  },
  beforeUnmount() {
    this.clearOverlayRegistration();
    setMobileHeader({
      immersive: false,
      lightOnHero: false,
      scrolled: false,
      title: '',
    });
  },
  methods: {
    ...mapMutations(['updateModal']),
    ...mapActions(['showToast', 'likeATrack']),
    clearOverlayRegistration() {
      if (
        mobileState.closeTopOverlay === this.closeBioSheet ||
        mobileState.closeTopOverlay === this.closeTrackSheet
      ) {
        mobileState.closeTopOverlay = null;
      }
    },
    loadArtist(id) {
      const seq = ++this.loadSeq;
      this.loading = true;
      this.showAllPopular = false;
      this.closeBioSheet();
      this.closeTrackSheet();

      setMobileHeader({
        immersive: true,
        lightOnHero: true,
        scrolled: false,
        title: '',
      });

      getArtist(id)
        .then(data => {
          if (seq !== this.loadSeq) return;
          this.artist = data?.artist || {};
          this.popularTracks = data?.hotSongs || [];
          setMobileHeader({
            immersive: true,
            lightOnHero: true,
            title: this.artist.name || '艺人',
          });
        })
        .catch(() => {})
        .finally(() => {
          if (seq === this.loadSeq) this.loading = false;
        });

      getArtistAlbum({ id, limit: 30, offset: 0 })
        .then(data => {
          if (seq !== this.loadSeq) return;
          this.albums = data?.hotAlbums || [];
        })
        .catch(() => {});

      artistMv({ id, limit: 12, offset: 0 })
        .then(data => {
          if (seq !== this.loadSeq) return;
          this.mvs = data?.mvs || [];
        })
        .catch(() => {});

      similarArtists(id)
        .then(data => {
          if (seq !== this.loadSeq) return;
          this.simiArtists = (data?.artists || []).slice(0, 12);
        })
        .catch(() => {});
    },
    coverOf(item, size = 300) {
      const raw = item?.picUrl || item?.img1v1Url || item?.coverImgUrl || '';
      if (!raw) return '';
      if (raw.startsWith('/')) return raw;
      return `${raw.replace(/^http:/, 'https:')}?param=${size}y${size}`;
    },
    trackCoverOf(track) {
      const raw = track?.al?.picUrl || '';
      if (!raw) return '';
      if (raw.startsWith('/')) return raw;
      return `${raw.replace(/^http:/, 'https:')}?param=120y120`;
    },
    mvCoverOf(mv) {
      const raw = mv?.imgurl16v9 || mv?.imgurl || '';
      if (!raw) return '';
      if (raw.startsWith('/')) return raw;
      return `${raw.replace(/^http:/, 'https:')}?param=464y260`;
    },
    formatYear(ts) {
      if (!ts) return '';
      return new Date(ts).getFullYear();
    },
    formatReleaseDate(ts) {
      if (!ts) return '最新发行';
      const d = new Date(ts);
      const y = d.getFullYear();
      const m = String(d.getMonth() + 1).padStart(2, '0');
      const day = String(d.getDate()).padStart(2, '0');
      return `${y}.${m}.${day}`;
    },
    isPlayingTrack(id) {
      return String(this.player?.currentTrack?.id) === String(id);
    },
    isTrackLiked(id) {
      return (this.liked?.songs || []).includes(id);
    },
    playPopular() {
      const ids = this.popularTracks.map(t => t.id);
      if (!ids.length) return;
      triggerHaptic('medium');
      this.player.replacePlaylist(ids, this.artist.id, 'artist', ids[0]);
    },
    playTrackFromPopular(trackId) {
      const ids = this.popularTracks.map(t => t.id);
      if (!ids.length) return;
      triggerHaptic('light');
      this.player.replacePlaylist(ids, this.artist.id, 'artist', trackId);
    },
    toggleFollow() {
      if (!isAccountLoggedIn()) {
        this.showToast(locale.t('toast.needToLogin'));
        return;
      }
      triggerHaptic('light');
      const nextFollow = !this.artist.followed;
      followAArtist({ id: this.artist.id, t: nextFollow ? 1 : 0 })
        .then(res => {
          if (res?.code === 200) {
            this.artist = { ...this.artist, followed: nextFollow };
            this.showToast(nextFollow ? '已关注该艺人' : '已取消关注');
          }
        })
        .catch(() => {
          this.showToast('操作失败');
        });
    },
    openBioSheet() {
      triggerHaptic('light');
      this.showBioSheet = true;
      mobileState.closeTopOverlay = this.closeBioSheet;
    },
    closeBioSheet() {
      const wasOpen = this.showBioSheet;
      this.showBioSheet = false;
      if (mobileState.closeTopOverlay === this.closeBioSheet) {
        mobileState.closeTopOverlay = null;
      }
      return wasOpen;
    },
    openTrackSheet(track) {
      triggerHaptic('light');
      this.activeTrackMenu = track;
      mobileState.closeTopOverlay = this.closeTrackSheet;
    },
    closeTrackSheet() {
      const wasOpen = Boolean(this.activeTrackMenu);
      this.activeTrackMenu = null;
      if (mobileState.closeTopOverlay === this.closeTrackSheet) {
        mobileState.closeTopOverlay = null;
      }
      return wasOpen;
    },
    playNextTrack(track) {
      this.player.addTrackToPlayNext(track.id);
      this.showToast('已添加到下一首播放');
      this.closeTrackSheet();
    },
    toggleLikeTrack(track) {
      this.likeATrack(track.id);
      this.closeTrackSheet();
    },
    addTrackToPlaylist(track) {
      this.closeTrackSheet();
      if (!isAccountLoggedIn()) {
        this.showToast(locale.t('toast.needToLogin'));
        return;
      }
      this.$store.dispatch('fetchLikedPlaylist');
      this.updateModal({
        modalName: 'addTrackToPlaylistModal',
        key: 'show',
        value: true,
      });
      this.updateModal({
        modalName: 'addTrackToPlaylistModal',
        key: 'selectedTrackID',
        value: track.id,
      });
    },
    goAlbumFromSheet(albumId) {
      this.closeTrackSheet();
      this.openAlbum(albumId);
    },
    openAlbum(id) {
      triggerHaptic('light');
      this.$router.push(`/album/${id}`);
    },
    openMv(id) {
      triggerHaptic('light');
      this.$router.push(`/mv/${id}`);
    },
    openArtist(id) {
      triggerHaptic('light');
      this.$router.push(`/artist/${id}`);
    },
  },
};
</script>

<style lang="scss" scoped>
.mobile-artist {
  color: var(--color-text);
  user-select: none;
  -webkit-tap-highlight-color: transparent;
}

.artist-hero {
  position: relative;
  width: 100%;
  height: 46vh;
  min-height: 332px;
  max-height: 416px;
  overflow: hidden;
  display: flex;
  align-items: flex-end;
  background: #141720;

  .hero-photo {
    position: absolute;
    inset: 0;
    background-size: cover;
    background-position: center 22%;
    transform: scale(1.03);
    -webkit-mask-image: linear-gradient(
      180deg,
      #000 0%,
      #000 56%,
      rgba(0, 0, 0, 0.45) 78%,
      transparent 100%
    );
    mask-image: linear-gradient(
      180deg,
      #000 0%,
      #000 56%,
      rgba(0, 0, 0, 0.45) 78%,
      transparent 100%
    );

    &.fallback {
      background: linear-gradient(135deg, #273755 0%, #111520 100%);
    }
  }

  /* 艺人头图底缘拉伸倒影溶色层：柔和延展头图主色并自然羽化融入画布 */
  .hero-reflection {
    position: absolute;
    left: -12%;
    right: -12%;
    bottom: -14%;
    height: 54%;
    background-size: cover;
    background-position: center 78%;
    transform: scaleY(-1.32) scaleX(1.08);
    filter: blur(26px) saturate(140%);
    opacity: 0.56;
    -webkit-mask-image: linear-gradient(
      180deg,
      transparent 0%,
      rgba(0, 0, 0, 0.82) 34%,
      rgba(0, 0, 0, 0.35) 74%,
      transparent 100%
    );
    mask-image: linear-gradient(
      180deg,
      transparent 0%,
      rgba(0, 0, 0, 0.82) 34%,
      rgba(0, 0, 0, 0.35) 74%,
      transparent 100%
    );
    pointer-events: none;
  }

  .hero-top-scrim {
    position: absolute;
    top: 0;
    left: 0;
    right: 0;
    height: 112px;
    background: linear-gradient(
      180deg,
      rgba(10, 12, 18, 0.45) 0%,
      rgba(10, 12, 18, 0) 100%
    );
    pointer-events: none;
  }

  .hero-bottom-fade {
    position: absolute;
    inset: 0;
    background: linear-gradient(
      180deg,
      rgba(10, 12, 18, 0.02) 22%,
      rgba(10, 12, 18, 0.36) 58%,
      rgba(10, 12, 18, 0.12) 82%,
      var(--m-canvas) 100%
    );
    pointer-events: none;
  }

  .hero-overlay {
    position: relative;
    z-index: 2;
    width: 100%;
    padding: 0 20px 18px;
    box-sizing: border-box;
  }

  .hero-alias {
    font-size: 12px;
    font-weight: 600;
    letter-spacing: 0.04em;
    color: rgba(255, 255, 255, 0.74);
    margin-bottom: 3px;
  }

  .hero-name {
    margin: 0;
    font-size: 31px;
    font-weight: 800;
    line-height: 1.12;
    letter-spacing: -0.025em;
    color: #ffffff;
    text-shadow: 0 2px 16px rgba(0, 0, 0, 0.28);
  }

  .hero-stats {
    margin-top: 6px;
    display: flex;
    flex-wrap: wrap;
    gap: 5px;
    font-size: 12.5px;
    font-weight: 500;
    color: rgba(255, 255, 255, 0.76);
    text-shadow: 0 1px 8px rgba(0, 0, 0, 0.28);
  }

  .hero-actions {
    margin-top: 15px;
    display: flex;
    gap: 10px;
  }

  .hero-btn {
    height: 40px;
    border-radius: 999px;
    padding: 0 18px;
    font-size: 13.5px;
    font-weight: 700;
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: 7px;
    border: none;
    transition: transform 0.14s ease;

    &:active {
      transform: scale(0.95);
    }

    &.primary {
      background: var(--m-accent);
      color: #ffffff;
      box-shadow: 0 6px 18px rgba(58, 99, 181, 0.34);

      .svg-icon {
        width: 13px;
        height: 13px;
      }
    }

    &.glass {
      background: rgba(17, 20, 26, 0.42);
      color: #ffffff;
      border: 0.5px solid rgba(255, 255, 255, 0.22);

      &.followed {
        background: rgba(255, 255, 255, 0.92);
        color: #11141a;
        border-color: transparent;
      }
    }
  }
}

.loading-state {
  padding: 56px 20px;
  text-align: center;
  font-size: 13.5px;
  color: var(--m-ink-secondary);
}

.artist-body {
  padding: 6px 16px 12px;
}

/* ===== 歌手百科 · 无盒杂志导语（融入画布，告别白框卡片感） ===== */
.bio-card {
  padding: 2px 2px 16px;
  border-bottom: 0.5px solid var(--m-hairline);
  margin-bottom: 22px;
  transition: opacity 0.14s ease;

  &:active {
    opacity: 0.72;
  }

  .bio-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-bottom: 6px;
  }

  .bio-kicker {
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.08em;
    color: var(--m-ink-secondary);
  }

  .bio-more {
    font-size: 12.5px;
    font-weight: 500;
    color: var(--m-accent);
  }

  .bio-excerpt {
    margin: 0;
    font-size: 13.5px;
    line-height: 1.58;
    color: var(--m-ink-secondary);
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    overflow: hidden;
  }
}

.section {
  margin-bottom: 26px;
}

.section-head {
  display: flex;
  align-items: baseline;
  justify-content: space-between;
  margin-bottom: 12px;

  h2 {
    margin: 0;
    font-size: 20px;
    font-weight: 700;
    letter-spacing: -0.025em;
  }

  .text-action {
    border: none;
    background: transparent;
    padding: 0;
    color: var(--m-accent);
    font-size: 13px;
    font-weight: 500;
  }

  .section-count {
    font-size: 12.5px;
    color: var(--m-ink-secondary);
  }
}

/* ===== 热门单曲缩进发丝线行 ===== */
.track-rows {
  display: flex;
  flex-direction: column;
}

.track-row {
  position: relative;
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 8px 2px;
  border-radius: 10px;
  transition: opacity 0.14s ease;

  &::after {
    content: '';
    position: absolute;
    left: 58px;
    right: 2px;
    bottom: 0;
    height: 0.5px;
    background: var(--m-hairline);
    pointer-events: none;
  }

  &:last-child::after {
    display: none;
  }

  &.playing {
    background: transparent;

    .row-name,
    .row-idx {
      color: var(--m-accent);
      font-weight: 600;
    }
  }

  &:active {
    opacity: 0.7;
  }

  .row-cover {
    position: relative;
    width: 44px;
    height: 44px;
    border-radius: 8px;
    overflow: hidden;
    flex-shrink: 0;
    background: var(--m-surface-muted);

    img {
      width: 100%;
      height: 100%;
      object-fit: cover;
      display: block;
    }
  }

  .row-info {
    flex: 1;
    min-width: 0;
  }

  .row-title {
    display: flex;
    align-items: baseline;
    gap: 6px;
    font-size: 15.5px;
    font-weight: 500;
    letter-spacing: -0.01em;

    .row-idx {
      font-size: 12px;
      font-weight: 500;
      color: var(--m-ink-secondary);
      font-variant-numeric: tabular-nums;
      flex-shrink: 0;
    }

    .row-name {
      white-space: nowrap;
      overflow: hidden;
      text-overflow: ellipsis;
    }
  }

  .row-sub {
    margin-top: 2px;
    font-size: 12.5px;
    color: var(--m-ink-secondary);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .row-more-btn {
    width: 44px;
    height: 44px;
    margin-right: -10px;
    border: none;
    border-radius: 50%;
    background: transparent;
    color: var(--m-label-muted);
    display: flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;

    svg {
      width: 18px;
      height: 18px;
    }
  }
}

/* ===== 最新发行聚焦卡（去外框线，软底+封面阴影） ===== */
.latest-card {
  display: flex;
  align-items: center;
  gap: 14px;
  padding: 12px;
  border-radius: 16px;
  background: var(--m-surface-muted);

  &:active {
    transform: scale(0.98);
  }

  .latest-cover {
    width: 78px;
    height: 78px;
    border-radius: 10px;
    object-fit: cover;
    flex-shrink: 0;
    box-shadow: var(--m-cover-shadow);
    background: var(--m-surface-muted);
  }

  .latest-meta {
    flex: 1;
    min-width: 0;
  }

  .latest-tag {
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.04em;
    color: var(--m-accent);
  }

  .latest-title {
    margin-top: 3px;
    font-size: 15.5px;
    font-weight: 600;
    line-height: 1.3;
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    overflow: hidden;
  }

  .latest-sub {
    margin-top: 3px;
    font-size: 12.5px;
    color: var(--m-ink-secondary);
  }

  .latest-arrow {
    font-size: 20px;
    opacity: 0.28;
    padding-right: 4px;
  }
}

/* ===== 横向纯净画廊 ===== */
.h-carousel {
  display: flex;
  gap: 13px;
  overflow-x: auto;
  margin: 0 -16px;
  padding: 0 16px 4px;
  scrollbar-width: none;

  &::-webkit-scrollbar {
    display: none;
  }
}

.album-card {
  width: 140px;
  flex-shrink: 0;

  &:active {
    transform: scale(0.96);
  }

  .album-cover {
    width: 140px;
    height: 140px;
    border-radius: 10px;
    overflow: hidden;
    border: 0.5px solid var(--m-cover-rim);
    background: var(--m-surface-muted);

    img {
      width: 100%;
      height: 100%;
      object-fit: cover;
      display: block;
    }
  }

  .album-name {
    margin-top: 7px;
    font-size: 13.5px;
    font-weight: 600;
    line-height: 1.3;
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 2;
    overflow: hidden;
  }

  .album-sub {
    margin-top: 2px;
    font-size: 11.5px;
    opacity: 0.5;
  }
}

.mv-card {
  width: 210px;
  flex-shrink: 0;

  .mv-cover {
    width: 210px;
    aspect-ratio: 16 / 9;
    border-radius: 10px;
    overflow: hidden;
    border: 0.5px solid var(--m-cover-rim);
    background: var(--m-surface-muted);

    img {
      width: 100%;
      height: 100%;
      object-fit: cover;
      display: block;
    }
  }

  .mv-name {
    margin-top: 7px;
    font-size: 13.5px;
    font-weight: 600;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .mv-sub {
    margin-top: 2px;
    font-size: 11.5px;
    opacity: 0.5;
  }
}

.sim-card {
  width: 82px;
  flex-shrink: 0;
  display: flex;
  flex-direction: column;
  align-items: center;
  text-align: center;

  .sim-avatar {
    width: 78px;
    height: 78px;
    border-radius: 50%;
    overflow: hidden;
    border: 0.5px solid var(--m-cover-rim);
    background: var(--m-surface-muted);

    img {
      width: 100%;
      height: 100%;
      object-fit: cover;
      display: block;
    }
  }

  .sim-name {
    margin-top: 7px;
    width: 100%;
    font-size: 12.5px;
    font-weight: 600;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
}

/* ===== 原生底部抽屉（歌手百科 + 歌曲菜单） ===== */
.bottom-sheet-mask {
  position: fixed;
  inset: 0;
  z-index: 300;
  background: rgba(8, 10, 16, 0.48);
  display: flex;
  align-items: flex-end;
}

.bottom-sheet {
  width: 100%;
  background: var(--m-surface);
  color: var(--color-text);
  border-radius: 22px 22px 0 0;
  border-top: 0.5px solid var(--m-hairline);
  display: flex;
  flex-direction: column;
  padding-bottom: calc(var(--safe-bottom, 0px) + 12px);
  overflow: hidden;
  box-shadow: 0 -14px 40px rgba(0, 0, 0, 0.24);

  .sheet-grab {
    width: 36px;
    height: 4px;
    border-radius: 999px;
    background: rgba(128, 128, 128, 0.3);
    margin: 10px auto 6px;
    flex-shrink: 0;
  }
}

.bio-sheet {
  max-height: 78vh;

  .sheet-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 6px 20px 14px;
    border-bottom: 0.5px solid var(--m-hairline);

    .sheet-kicker {
      display: block;
      font-size: 10px;
      font-weight: 700;
      letter-spacing: 0.1em;
      color: var(--m-accent);
      margin-bottom: 2px;
    }

    h3 {
      margin: 0;
      font-size: 17px;
      font-weight: 800;
    }

    .sheet-close {
      width: 30px;
      height: 30px;
      border: none;
      border-radius: 50%;
      background: var(--m-surface-muted);
      color: var(--color-text);
      font-size: 13px;
    }
  }

  .bio-sheet-body {
    flex: 1;
    overflow-y: auto;
    padding: 18px 20px 24px;
  }

  .bio-profile-strip {
    display: flex;
    align-items: center;
    gap: 13px;
    padding-bottom: 16px;
    margin-bottom: 16px;
    border-bottom: 0.5px solid var(--m-hairline);

    .bio-avatar {
      width: 56px;
      height: 56px;
      border-radius: 50%;
      object-fit: cover;
      border: 0.5px solid var(--m-cover-rim);
      flex-shrink: 0;
    }

    .bp-name {
      font-size: 16.5px;
      font-weight: 800;
    }

    .bp-alias {
      font-size: 12px;
      opacity: 0.56;
      margin-top: 2px;
    }

    .bp-counts {
      font-size: 12px;
      opacity: 0.5;
      margin-top: 3px;
    }
  }

  .bio-paragraphs {
    p {
      margin: 0 0 14px;
      font-size: 14.5px;
      line-height: 1.78;
      opacity: 0.86;
      user-select: text;

      &:last-child {
        margin-bottom: 0;
      }
    }
  }
}

.action-sheet {
  .action-track-head {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 8px 20px 14px;
    border-bottom: 0.5px solid var(--m-hairline);

    img {
      width: 44px;
      height: 44px;
      border-radius: 8px;
      object-fit: cover;
      border: 0.5px solid var(--m-cover-rim);
      flex-shrink: 0;
    }

    .at-meta {
      min-width: 0;
      flex: 1;
    }

    .at-name {
      font-size: 15px;
      font-weight: 700;
      white-space: nowrap;
      overflow: hidden;
      text-overflow: ellipsis;
    }

    .at-sub {
      font-size: 12px;
      opacity: 0.54;
      margin-top: 2px;
      white-space: nowrap;
      overflow: hidden;
      text-overflow: ellipsis;
    }
  }

  .action-list {
    padding: 6px 12px 6px;
    display: flex;
    flex-direction: column;
  }

  .action-item {
    border: none;
    background: transparent;
    color: var(--color-text);
    text-align: left;
    padding: 13px 12px;
    border-radius: 10px;
    font-size: 15px;
    font-weight: 600;

    &:active {
      background: var(--m-surface-muted);
    }
  }
}

.sheet-fade-enter-active,
.sheet-fade-leave-active {
  transition: opacity 0.2s ease;
  .bottom-sheet {
    transition: transform 0.26s cubic-bezier(0.22, 1, 0.36, 1);
  }
}
.sheet-fade-enter-from,
.sheet-fade-leave-to {
  opacity: 0;
  .bottom-sheet {
    transform: translateY(100%);
  }
}
</style>
