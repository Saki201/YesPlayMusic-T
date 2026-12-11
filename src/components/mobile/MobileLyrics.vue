<template>
  <div
    class="mobile-lyrics-page"
    :class="{ 'is-dragging-down': dragDownY > 0 }"
    :style="pageDragStyle"
    data-theme="dark"
  >
    <!-- Pear Wall 封面取色流体网格背景（四色柔雾光团缓慢流动，暂停/隐藏自动停转省电） -->
    <div
      class="ambient-bg"
      :class="{ 'is-paused': !player.playing || !showLyrics }"
      :style="{ backgroundColor: activePalette.base }"
      aria-hidden="true"
    >
      <div
        v-if="paletteA"
        class="mesh-layer"
        :class="{ visible: activeBgLayer === 'a' }"
        :style="meshStyleOf(paletteA)"
      >
        <div class="mesh-blob blob-1"></div>
        <div class="mesh-blob blob-2"></div>
        <div class="mesh-blob blob-3"></div>
        <div class="mesh-blob blob-4"></div>
      </div>
      <div
        v-if="paletteB"
        class="mesh-layer"
        :class="{ visible: activeBgLayer === 'b' }"
        :style="meshStyleOf(paletteB)"
      >
        <div class="mesh-blob blob-1"></div>
        <div class="mesh-blob blob-2"></div>
        <div class="mesh-blob blob-3"></div>
        <div class="mesh-blob blob-4"></div>
      </div>
      <div class="bg-scrim"></div>
    </div>

    <!-- 顶部拖动把手与导航栏 -->
    <header
      class="player-header"
      @touchstart.passive="onDismissTouchStart"
      @touchmove="onDismissTouchMove"
      @touchend="onDismissTouchEnd"
      @touchcancel="onDismissTouchCancel"
    >
      <div class="grab-pill" @click="toggleLyrics"></div>
      <div class="header-row">
        <button
          class="hdr-btn"
          :aria-label="viewMode === 'lyrics' ? '返回播放封面' : '收起播放页'"
          @click="onHeaderLeftClick"
        >
          <svg
            v-if="viewMode === 'lyrics'"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="2.3"
            stroke-linecap="round"
            stroke-linejoin="round"
          >
            <path d="m15 18-6-6 6-6" />
          </svg>
          <svg
            v-else
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="2.3"
            stroke-linecap="round"
            stroke-linejoin="round"
          >
            <path d="m6 9 6 6 6-6" />
          </svg>
        </button>

        <div
          class="hdr-center"
          @click="viewMode = viewMode === 'cover' ? 'lyrics' : 'cover'"
        >
          <span class="hdr-sub">{{ headerSubLabel }}</span>
          <div class="mode-dots">
            <span class="dot" :class="{ active: viewMode === 'cover' }"></span>
            <span class="dot" :class="{ active: viewMode === 'lyrics' }"></span>
          </div>
        </div>

        <button class="hdr-btn" aria-label="更多操作" @click="openMoreMenu">
          <svg viewBox="0 0 24 24" fill="currentColor">
            <circle cx="12" cy="5.5" r="1.8" />
            <circle cx="12" cy="12" r="1.8" />
            <circle cx="12" cy="18.5" r="1.8" />
          </svg>
        </button>
      </div>
    </header>

    <!-- 主舞台：封面模式 vs 全屏歌词模式 -->
    <div
      v-show="viewMode === 'cover'"
      class="cover-stage"
      @touchstart.passive="onStageTouchStart"
      @touchmove="onStageTouchMove"
      @touchend="onStageTouchEnd"
      @touchcancel="onStageTouchCancel"
    >
      <!-- 封面区（点击进入歌词页，左右滑动切歌，暂停微缩） -->
      <div class="art-zone">
        <div
          class="art-card"
          :class="{
            'is-paused': !player.playing,
            'is-swiping': artSwipeX !== 0,
          }"
          :style="artSwipeStyle"
          @click="onCoverTap"
        >
          <img
            v-if="imageUrl"
            decoding="async"
            :src="imageUrl"
            alt=""
            loading="eager"
          />
          <div v-else class="art-fallback">♪</div>
          <div v-if="player.loading" class="art-loading">
            <span class="art-spinner"></span>
            <span>{{ player.loadingStage || '正在缓冲…' }}</span>
          </div>
        </div>
      </div>

      <!-- 曲目信息 + 喜欢（超长曲目名自动左右羽化跑马灯） -->
      <div class="meta-row">
        <div class="meta-text">
          <div class="song-title">
            <MobileMarquee
              :text="fullTitleText"
              :speed="32"
              :active="showLyrics && viewMode === 'cover'"
            />
          </div>
          <div class="song-artist" @click="goToArtist">
            <MobileMarquee
              :text="artistText"
              :speed="30"
              :active="showLyrics && viewMode === 'cover'"
            />
          </div>
        </div>
        <button
          class="heart-btn"
          :class="{ liked: player.isCurrentTrackLiked }"
          :aria-label="player.isCurrentTrackLiked ? '取消喜欢' : '喜欢'"
          @click="toggleLike"
        >
          <svg
            v-if="player.isCurrentTrackLiked"
            viewBox="0 0 24 24"
            fill="currentColor"
            class="opt-ico"
          >
            <path
              d="M12 20.6c-.34 0-.68-.12-.96-.35C7.18 17.04 3.5 13.78 3.5 9.35 3.5 6.46 5.74 4.3 8.5 4.3c1.54 0 2.98.72 3.5 1.85.52-1.13 1.96-1.85 3.5-1.85 2.76 0 5 2.16 5 5.05 0 4.43-3.68 7.69-7.54 10.9-.28.23-.62.35-.96.35z"
            />
          </svg>
          <svg
            v-else
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.95"
            stroke-linecap="round"
            stroke-linejoin="round"
            class="opt-ico"
          >
            <path
              d="M12 20.2c-.3 0-.6-.11-.85-.32C7.42 16.78 4 13.66 4 9.4 4 6.82 6 4.8 8.55 4.8c1.56 0 2.9.8 3.45 2.02.55-1.22 1.89-2.02 3.45-2.02C18 4.8 20 6.82 20 9.4c0 4.26-3.42 7.38-7.15 10.48-.25.21-.55.32-.85.32z"
            />
          </svg>
        </button>
      </div>

      <!-- 隐形呼吸进度条（静置无凸起白球，触碰拖拽平滑膨胀发光）+ 音质微标 -->
      <div class="scrub-section" :class="{ scrubbing: isScrubbing }">
        <div
          ref="scrubTrack"
          class="scrub-hit"
          :class="{ scrubbing: isScrubbing }"
          @touchstart.prevent="onScrubStart"
          @touchmove.prevent="onScrubMove"
          @touchend="onScrubEnd"
          @touchcancel="onScrubEnd"
          @mousedown.prevent="onScrubStart"
        >
          <div class="scrub-rail">
            <div
              class="scrub-fill"
              :style="{ transform: `scaleX(${displayProgressPct / 100})` }"
            ></div>
          </div>
        </div>
        <div class="time-row">
          <span class="time-cur">{{
            formatTrackTime(displayProgressSec) || '0:00'
          }}</span>
          <button
            class="quality-chip"
            :class="{ hires: isHiResQuality }"
            @click="openQualityMenu"
          >
            <span>{{ qualityLabel }}</span>
          </button>
          <span class="time-dur">{{
            formatTrackTime(player.currentTrackDuration) || '0:00'
          }}</span>
        </div>
      </div>

      <!-- 核心播控 5 键（统一光学圆润符号语言） -->
      <div class="transport-row">
        <button
          class="t-btn secondary"
          :class="{ active: playModeKind !== 'order' }"
          :aria-label="playModeTitle"
          @click="cyclePlayMode"
        >
          <svg
            v-if="playModeKind === 'shuffle'"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.95"
            stroke-linecap="round"
            stroke-linejoin="round"
            class="opt-ico"
          >
            <path d="M16 3h5v5" />
            <path d="M4 20 21 3" />
            <path d="M21 16v5h-5" />
            <path d="M15 15 21 21" />
            <path d="M4 4 9 9" />
          </svg>
          <svg
            v-else-if="playModeKind === 'repeat-1'"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.95"
            stroke-linecap="round"
            stroke-linejoin="round"
            class="opt-ico"
          >
            <path d="m17 2 4 4-4 4" />
            <path d="M3 11v-1a4 4 0 0 1 4-4h14" />
            <path d="m7 22-4-4 4-4" />
            <path d="M21 13v1a4 4 0 0 1-4 4H3" />
            <path d="M11 10.5 12.2 9.5v5" />
          </svg>
          <svg
            v-else
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.95"
            stroke-linecap="round"
            stroke-linejoin="round"
            class="opt-ico"
          >
            <path d="m17 2 4 4-4 4" />
            <path d="M3 11v-1a4 4 0 0 1 4-4h14" />
            <path d="m7 22-4-4 4-4" />
            <path d="M21 13v1a4 4 0 0 1-4 4H3" />
          </svg>
        </button>

        <button
          v-if="!player.isPersonalFM"
          class="t-btn"
          aria-label="上一首"
          @click="handlePrev"
        >
          <svg viewBox="0 0 24 24" fill="currentColor" class="opt-ico skip-ico">
            <rect x="4" y="5.5" width="2.4" height="13" rx="1.2" />
            <path
              d="M19.2 6.55c0-1.12-1.22-1.82-2.18-1.24l-8.46 5.1c-.92.55-.92 1.88 0 2.43l8.46 5.1c.96.58 2.18-.12 2.18-1.24V6.55z"
            />
          </svg>
        </button>
        <button v-else class="t-btn" aria-label="不喜欢" @click="handleFMTrash">
          <svg
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.95"
            stroke-linecap="round"
            stroke-linejoin="round"
            class="opt-ico"
          >
            <path
              d="M10 15v4a3 3 0 0 0 3 3l4-9V2H5.72a2 2 0 0 0-2 1.7l-1.38 9a2 2 0 0 0 2 2.3H10z"
            />
            <path
              d="M17 2h2.67A2.31 2.31 0 0 1 22 4v7a2.31 2.31 0 0 1-2.33 2H17"
            />
          </svg>
        </button>

        <button
          class="t-btn play-main"
          :aria-label="player.playing ? '暂停' : '播放'"
          @click="handlePlayPause"
        >
          <svg
            v-if="player.playing"
            viewBox="0 0 24 24"
            fill="currentColor"
            class="opt-ico play-glyph"
          >
            <rect x="5.8" y="4" width="4.6" height="16" rx="2.3" />
            <rect x="13.6" y="4" width="4.6" height="16" rx="2.3" />
          </svg>
          <svg
            v-else
            viewBox="0 0 24 24"
            fill="currentColor"
            class="opt-ico play-glyph is-play"
          >
            <path
              d="M7.2 4.85c0-1.2 1.3-1.95 2.34-1.34l11.24 6.55c1.02.6 1.02 2.08 0 2.68L9.54 19.3c-1.04.6-2.34-.14-2.34-1.34V4.85z"
            />
          </svg>
        </button>

        <button class="t-btn" aria-label="下一首" @click="handleNext">
          <svg viewBox="0 0 24 24" fill="currentColor" class="opt-ico skip-ico">
            <rect x="17.6" y="5.5" width="2.4" height="13" rx="1.2" />
            <path
              d="M4.8 6.55c0-1.12 1.22-1.82 2.18-1.24l8.46 5.1c.92.55.92 1.88 0 2.43l-8.46 5.1c-.96.58-2.18-.12-2.18-1.24V6.55z"
            />
          </svg>
        </button>

        <button
          class="t-btn secondary"
          :class="{ disabled: player.isPersonalFM }"
          aria-label="播放队列"
          @click="openQueue"
        >
          <svg
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.95"
            stroke-linecap="round"
            stroke-linejoin="round"
            class="opt-ico"
          >
            <path d="M4 6h12" />
            <path d="M4 11h12" />
            <path d="M4 16h8" />
            <path d="M17 14v5" />
            <circle
              cx="15.5"
              cy="19"
              r="1.5"
              fill="currentColor"
              stroke="none"
            />
            <path d="M17 14l3-1" />
          </svg>
        </button>
      </div>
    </div>

    <!-- 全屏歌词舞台（Apple Music 左对齐渐变遮罩大歌词） -->
    <div
      v-show="viewMode === 'lyrics'"
      class="lyrics-stage"
      @touchstart.passive="onLyricsSwipeStart"
      @touchmove.passive="onLyricsSwipeMove"
      @touchend="onLyricsSwipeEnd"
      @touchcancel="onLyricsSwipeCancel"
    >
      <div class="lyrics-mini-head" @click="onMiniHeadTap">
        <img
          v-if="thumbImageUrl"
          decoding="async"
          :src="thumbImageUrl"
          class="mini-art"
        />
        <div v-else class="mini-art fallback">♪</div>
        <div class="mini-info">
          <div class="mini-name">
            <MobileMarquee
              :text="currentTrack.name || ''"
              :speed="30"
              :active="showLyrics && viewMode === 'lyrics'"
            />
          </div>
          <div class="mini-ar">{{ artistText }}</div>
        </div>
        <button
          v-if="isShowLyricTypeSwitch && settings.showLyricsTranslation"
          class="mini-lang-btn"
          :aria-label="lyricType === 'translation' ? '切换音译' : '切换翻译'"
          @click.stop="switchLyricType"
        >
          <span class="mini-lang-pill">{{
            lyricType === 'translation' ? '译' : '音'
          }}</span>
        </button>
        <button
          class="mini-heart"
          :class="{ liked: player.isCurrentTrackLiked }"
          :aria-label="player.isCurrentTrackLiked ? '取消喜欢' : '喜欢'"
          @click.stop="toggleLike"
        >
          <svg
            v-if="player.isCurrentTrackLiked"
            viewBox="0 0 24 24"
            fill="currentColor"
            class="opt-ico"
          >
            <path
              d="M12 20.6c-.34 0-.68-.12-.96-.35C7.18 17.04 3.5 13.78 3.5 9.35 3.5 6.46 5.74 4.3 8.5 4.3c1.54 0 2.98.72 3.5 1.85.52-1.13 1.96-1.85 3.5-1.85 2.76 0 5 2.16 5 5.05 0 4.43-3.68 7.69-7.54 10.9-.28.23-.62.35-.96.35z"
            />
          </svg>
          <svg
            v-else
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.95"
            stroke-linecap="round"
            stroke-linejoin="round"
            class="opt-ico"
          >
            <path
              d="M12 20.2c-.3 0-.6-.11-.85-.32C7.42 16.78 4 13.66 4 9.4 4 6.82 6 4.8 8.55 4.8c1.56 0 2.9.8 3.45 2.02.55-1.22 1.89-2.02 3.45-2.02C18 4.8 20 6.82 20 9.4c0 4.26-3.42 7.38-7.15 10.48-.25.21-.55.32-.85.32z"
            />
          </svg>
        </button>
      </div>

      <div
        v-if="!lyricLoading && noLyric"
        class="empty-lyric"
        @click="switchToCover"
      >
        暂无歌词 · 轻触返回封面
      </div>

      <div
        v-else
        ref="lyricsScroller"
        class="lyrics-scroller"
        :class="{ 'is-scrolling': isUserScrollingLyrics }"
        @click="onLyricsBlankTap"
        @touchmove.passive="onUserLyricScroll"
        @wheel.passive="onUserLyricScroll"
      >
        <div class="lyric-spacer top"></div>
        <div
          v-for="(line, idx) in lyricToShow"
          :id="`m-lyric-${idx}`"
          :key="idx"
          v-memo="[
            highlightLyricIndex === idx,
            line.contents[0],
            line.contents[1],
            line.words && line.words.length,
            settings.showLyricsTranslation,
          ]"
          class="lyric-line"
          :class="{ active: highlightLyricIndex === idx }"
          @click.stop="onLyricLineTap(line.time)"
        >
          <div class="main-text">
            <span
              v-if="
                highlightLyricIndex === idx && line.words && line.words.length
              "
              class="yrc-line"
            >
              <span v-for="(w, wi) in line.words" :key="wi" class="yrc-word">{{
                w.txt
              }}</span>
            </span>
            <span v-else>{{ line.contents[0] }}</span>
          </div>
          <div
            v-if="line.contents[1] && settings.showLyricsTranslation"
            class="trans-text"
          >
            {{ line.contents[1] }}
          </div>
        </div>
        <div class="lyric-spacer bottom"></div>
      </div>

      <transition name="fade-pill">
        <button
          v-if="isUserScrollingLyrics && !noLyric"
          class="back-current-pill"
          @click="resumeAutoScroll"
        >
          回到当前
        </button>
      </transition>

      <div class="lyrics-controls-bar">
        <button
          class="lc-chip icon-only cover-back-btn"
          aria-label="返回封面"
          @click="switchToCover"
        >
          <svg
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.9"
            stroke-linecap="round"
            stroke-linejoin="round"
          >
            <rect x="4" y="4" width="16" height="16" rx="3" />
            <circle cx="12" cy="12" r="3.2" />
          </svg>
        </button>
        <div class="lc-mid">
          <button
            v-show="!player.isPersonalFM"
            class="lc-btn"
            aria-label="上一首"
            @click="handlePrev"
          >
            <svg
              viewBox="0 0 24 24"
              fill="currentColor"
              class="opt-ico skip-ico"
            >
              <rect x="4" y="5.5" width="2.4" height="13" rx="1.2" />
              <path
                d="M19.2 6.55c0-1.12-1.22-1.82-2.18-1.24l-8.46 5.1c-.92.55-.92 1.88 0 2.43l8.46 5.1c.96.58 2.18-.12 2.18-1.24V6.55z"
              />
            </svg>
          </button>
          <button
            class="lc-btn play"
            :aria-label="player.playing ? '暂停' : '播放'"
            @click="handlePlayPause"
          >
            <svg
              v-if="player.playing"
              viewBox="0 0 24 24"
              fill="currentColor"
              class="opt-ico play-glyph"
            >
              <rect x="5.8" y="4" width="4.6" height="16" rx="2.3" />
              <rect x="13.6" y="4" width="4.6" height="16" rx="2.3" />
            </svg>
            <svg
              v-else
              viewBox="0 0 24 24"
              fill="currentColor"
              class="opt-ico play-glyph is-play"
            >
              <path
                d="M7.2 4.85c0-1.2 1.3-1.95 2.34-1.34l11.24 6.55c1.02.6 1.02 2.08 0 2.68L9.54 19.3c-1.04.6-2.34-.14-2.34-1.34V4.85z"
              />
            </svg>
          </button>
          <button class="lc-btn" aria-label="下一首" @click="handleNext">
            <svg
              viewBox="0 0 24 24"
              fill="currentColor"
              class="opt-ico skip-ico"
            >
              <rect x="17.6" y="5.5" width="2.4" height="13" rx="1.2" />
              <path
                d="M4.8 6.55c0-1.12 1.22-1.82 2.18-1.24l8.46 5.1c.92.55.92 1.88 0 2.43l-8.46 5.1c-.96.58-2.18-.12-2.18-1.24V6.55z"
              />
            </svg>
          </button>
        </div>
        <button
          class="lc-chip icon-only"
          aria-label="评论"
          @click="openCommentsSheet"
        >
          <svg
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            stroke-width="1.9"
            stroke-linecap="round"
            stroke-linejoin="round"
          >
            <path
              d="M21 11.5a8.38 8.38 0 0 1-.9 3.8 8.5 8.5 0 0 1-7.6 4.7 8.38 8.38 0 0 1-3.8-.9L3 21l1.9-5.7a8.38 8.38 0 0 1-.9-3.8 8.5 8.5 0 0 1 4.7-7.6 8.38 8.38 0 0 1 3.8-.9h.5a8.48 8.48 0 0 1 8 8v.5z"
            />
          </svg>
        </button>
      </div>
    </div>

    <!-- 底部极简纯图标功能条（去文字标签，仅封面页展示） -->
    <footer v-show="viewMode === 'cover'" class="utility-footer">
      <button class="util-btn" aria-label="歌词" @click="switchToLyrics">
        <svg
          viewBox="0 0 24 24"
          class="util-svg"
          fill="none"
          stroke="currentColor"
          stroke-width="1.85"
          stroke-linecap="round"
          stroke-linejoin="round"
        >
          <path d="M4 6h16" />
          <path d="M4 11h11" />
          <path d="M4 16h14" />
          <path d="M4 20h7" />
        </svg>
      </button>
      <button class="util-btn" aria-label="评论" @click="openCommentsSheet">
        <svg
          viewBox="0 0 24 24"
          class="util-svg"
          fill="none"
          stroke="currentColor"
          stroke-width="1.85"
          stroke-linecap="round"
          stroke-linejoin="round"
        >
          <path
            d="M21 11.5a8.38 8.38 0 0 1-.9 3.8 8.5 8.5 0 0 1-7.6 4.7 8.38 8.38 0 0 1-3.8-.9L3 21l1.9-5.7a8.38 8.38 0 0 1-.9-3.8 8.5 8.5 0 0 1 4.7-7.6 8.38 8.38 0 0 1 3.8-.9h.5a8.48 8.48 0 0 1 8 8v.5z"
          />
        </svg>
      </button>
      <button
        class="util-btn"
        :class="{ active: sleepTimer.mode !== 'off' }"
        aria-label="睡眠定时"
        @click="openSleepMenu"
      >
        <svg
          viewBox="0 0 24 24"
          class="util-svg"
          fill="none"
          stroke="currentColor"
          stroke-width="1.85"
          stroke-linecap="round"
          stroke-linejoin="round"
        >
          <circle cx="12" cy="12" r="9" />
          <path d="M12 7v5l3.2 2" />
        </svg>
        <span v-if="sleepTimer.mode !== 'off'" class="util-dot"></span>
      </button>
      <button class="util-btn" aria-label="收藏到歌单" @click="addToPlaylist">
        <svg
          viewBox="0 0 24 24"
          class="util-svg"
          fill="none"
          stroke="currentColor"
          stroke-width="1.85"
          stroke-linecap="round"
          stroke-linejoin="round"
        >
          <path d="M12 5v14M5 12h14" />
        </svg>
      </button>
    </footer>

    <!-- 评论底部抽屉（78vh，替代直接挤占主播放页） -->
    <transition name="sheet-up">
      <div
        v-if="showCommentsSheet"
        class="comments-sheet-wrap"
        @click.self="closeCommentsSheet"
      >
        <div class="comments-sheet">
          <div class="sheet-grab" @click="closeCommentsSheet"></div>
          <div class="sheet-head">
            <div class="sheet-title">
              评论
              <span v-if="commentTotal" class="sheet-count">
                ({{ formatCompactCount(commentTotal) }})
              </span>
            </div>
            <div class="sort-pills">
              <button
                v-for="s in sortOptions"
                :key="s.value"
                :class="{ active: commentSortType === s.value }"
                @click="changeSort(s.value)"
              >
                {{ s.label }}
              </button>
            </div>
            <button class="sheet-close" @click="closeCommentsSheet">✕</button>
          </div>

          <div class="sheet-list">
            <CommentItem
              v-for="c in comments"
              :key="c.commentId"
              :comment="c"
              @like="likeAComment"
              @reply="startReply"
              @seek="seekFromComment"
            >
              <div
                v-if="c.replyCount"
                class="expand-replies"
                @click="toggleReplies(c)"
              >
                {{
                  floorOf(c).open ? '收起回复' : `共 ${c.replyCount} 条回复 ›`
                }}
              </div>
              <div v-if="floorOf(c).open" class="replies">
                <CommentItem
                  v-for="r in floorOf(c).list"
                  :key="r.commentId"
                  :comment="r"
                  is-reply
                  @like="likeAComment"
                  @reply="startReply"
                  @seek="seekFromComment"
                />
                <button
                  v-if="floorOf(c).hasMore && !floorOf(c).loading"
                  class="more-replies"
                  @click="loadFloor(c)"
                >
                  更多回复
                </button>
                <span v-if="floorOf(c).loading" class="more-replies"
                  >加载中…</span
                >
              </div>
            </CommentItem>
            <CommentPageEnd
              v-if="
                showCommentsSheet &&
                showLyrics &&
                hasMoreComments &&
                !commentsLoading &&
                !commentLoadFailed
              "
              @load="loadComments"
            />
            <button
              v-if="commentLoadFailed"
              class="load-more-btn"
              @click="loadComments"
            >
              重新加载评论
            </button>
            <div v-if="commentsLoading" class="sheet-hint">加载评论中…</div>
            <div
              v-if="!commentsLoading && !commentLoadFailed && !comments.length"
              class="sheet-hint"
            >
              暂无评论，来写下第一条吧
            </div>
          </div>

          <div class="comment-compose">
            <div v-if="replyTo" class="reply-banner">
              回复 @{{ replyTo.user.nickname }}
              <button @click="replyTo = null">取消</button>
            </div>
            <div class="compose-row">
              <input
                v-model="commentInput"
                type="text"
                maxlength="140"
                :placeholder="
                  replyTo
                    ? `回复 @${replyTo.user.nickname}：`
                    : '随乐而起，有感而发…'
                "
                @keyup.enter="submitComment"
                @keydown.stop
              />
              <button
                class="send-btn"
                :disabled="!commentInput.trim() || commentPosting"
                @click="submitComment"
              >
                发送
              </button>
            </div>
          </div>
        </div>
      </div>
    </transition>

    <!-- 音质选择底部菜单 -->
    <ContextMenu ref="qualityMenu">
      <div class="item" @click="setQuality('auto')">
        {{ isAutoQualityActive ? '✓ ' : '' }}最高音质优先（自动）
      </div>
      <hr />
      <div
        v-for="q in qualityOptions"
        :key="q.value"
        class="item"
        @click="setQuality(q.value)"
      >
        {{ isQualityOptionActive(q) ? '✓ ' : '' }}{{ q.label }}
      </div>
    </ContextMenu>

    <!-- 睡眠定时底部菜单 -->
    <ContextMenu ref="sleepMenu">
      <div class="item" @click="startSleep(15)">15 分钟后暂停</div>
      <div class="item" @click="startSleep(30)">30 分钟后暂停</div>
      <div class="item" @click="startSleep(45)">45 分钟后暂停</div>
      <div class="item" @click="startSleep(60)">60 分钟后暂停</div>
      <div class="item" @click="startSleepAfterTrack">播完当前歌曲后暂停</div>
      <hr v-if="sleepTimer.mode !== 'off'" />
      <div
        v-if="sleepTimer.mode !== 'off'"
        class="item danger"
        @click="cancelSleep"
      >
        取消睡眠定时
      </div>
    </ContextMenu>

    <!-- 更多操作底部菜单 -->
    <ContextMenu ref="moreMenu">
      <div class="item-info">
        <img
          v-if="thumbImageUrl"
          decoding="async"
          :src="thumbImageUrl"
          loading="lazy"
        />
        <div class="info">
          <div class="title">{{ currentTrack.name }}</div>
          <div class="subtitle">{{ artistText }}</div>
        </div>
      </div>
      <hr />
      <div v-if="artist.id" class="item" @click="goToArtist">
        查看艺人：{{ artist.name }}
      </div>
      <div v-if="album.id" class="item" @click="goToAlbum">
        查看专辑：{{ album.name }}
      </div>
      <div class="item" @click="addToPlaylist">添加到歌单</div>
      <div class="item" @click="openQualityMenu"
        >切换音质（{{ qualityLabel }}）</div
      >
      <div class="item" @click="openSleepMenu">睡眠定时器</div>
      <div class="item" @click="openQueue">打开播放队列</div>
    </ContextMenu>
  </div>
</template>

<script>
import { mapState, mapMutations, mapActions } from 'vuex';
import ContextMenu from '@/components/ContextMenu.vue';
import CommentItem from '@/components/CommentItem.vue';
import CommentPageEnd from '@/components/CommentPageEnd.vue';
import MobileMarquee from '@/components/mobile/MobileMarquee.vue';
import {
  extractCoverPalette,
  getDefaultCoverPalette,
  peekCoverPalette,
} from '@/utils/coverPalette';
import { formatTrackTime, getTrackSubTitle } from '@/utils/common';
import {
  getTrackAvailableQualities,
  isAutoQualitySetting,
} from '@/utils/audioFormat';
import { getLyric, peekLyricCache } from '@/api/track';
import { isLocalTrackId } from '@/utils/Player';
import {
  getMusicCommentsNew,
  getCommentFloor,
  likeComment,
  postComment,
} from '@/api/comment';
import {
  createLyricProgress,
  lyricParser,
  matchSecondaryLyrics,
} from '@/utils/lyrics';
import { isAccountLoggedIn } from '@/utils/auth';
import {
  clearPlayerReturnAnchor,
  mobileState,
  openSubPageFromPlayer,
  syncAndroidStatusBar,
  triggerHaptic,
} from '@/utils/mobile';
import locale from '@/locale';

const USER_SCROLL_RESUME_MS = 4500;

export default {
  name: 'MobileLyrics',
  components: { ContextMenu, CommentItem, CommentPageEnd, MobileMarquee },
  data() {
    return {
      viewMode: 'cover', // 'cover' | 'lyrics'
      showCommentsSheet: false,
      paletteA: getDefaultCoverPalette(),
      paletteB: null,
      activeBgLayer: 'a',
      bgCleanupTimer: null,
      hasCoverPalette: false,
      lastPaletteUrl: '',
      paletteSeq: 0,
      lyric: [],
      tlyric: [],
      romalyric: [],
      lyricLoading: false,
      lyricRequestSeq: 0,
      lyricType: 'translation',
      highlightLyricIndex: -1,
      isUserScrollingLyrics: false,
      userScrollTimer: null,
      // 进度条拖拽
      isScrubbing: false,
      scrubSec: 0,
      // 下拉关闭手势
      dragDownY: 0,
      dismissStartY: 0,
      dismissStartX: 0,
      dismissActive: false,
      // 封面页横向切歌 / 纵向收起手势
      stageStartX: 0,
      stageStartY: 0,
      stageAxis: '',
      artSwipeX: 0,
      suppressArtTapUntil: 0,
      // 歌词页左右滑切歌手势与点击防误触
      lyricSwipeStartX: 0,
      lyricSwipeStartY: 0,
      lyricTouchMoved: false,
      suppressLyricTapUntil: 0,
      playerBackHandler: null,
      // 评论状态
      comments: [],
      commentTotal: 0,
      commentPageNo: 1,
      commentCursor: '',
      commentSortType: 2,
      hasMoreComments: false,
      commentLoadFailed: false,
      commentRequest: null,
      commentRequestSeq: 0,
      floorState: {},
      replyTo: null,
      commentInput: '',
      commentPosting: false,
    };
  },
  computed: {
    ...mapState(['player', 'settings', 'showLyrics', 'sleepTimer']),
    lyricProgressVisible() {
      return (
        mobileState.isMobile &&
        this.showLyrics &&
        this.viewMode === 'lyrics' &&
        !this.showCommentsSheet
      );
    },
    currentTrack() {
      return this.player.currentTrack || {};
    },
    trackSubTitle() {
      return getTrackSubTitle(
        this.currentTrack,
        Boolean(this.settings?.subTitleDefault)
      );
    },
    artist() {
      return this.currentTrack?.ar?.[0] || { id: 0, name: '未知艺人' };
    },
    artistText() {
      const ar = this.currentTrack?.ar || this.currentTrack?.artists || [];
      return (
        ar
          .map(a => a?.name)
          .filter(Boolean)
          .join(' / ') || '未知艺人'
      );
    },
    album() {
      return this.currentTrack?.al || { id: 0, name: '' };
    },
    headerSubLabel() {
      if (this.player.isPersonalFM) return '私人 FM';
      return this.album?.name || '正在播放';
    },
    imageUrl() {
      const pic = this.currentTrack?.al?.picUrl || '';
      if (!pic) return '';
      if (pic.startsWith('/')) return pic;
      return `${pic.replace(/^http:/, 'https:')}?param=512y512`;
    },
    thumbImageUrl() {
      const pic = this.currentTrack?.al?.picUrl || '';
      if (!pic) return '';
      if (pic.startsWith('/')) return pic;
      return `${pic.replace(/^http:/, 'https:')}?param=224y224`;
    },
    pageDragStyle() {
      if (!this.dragDownY) return {};
      const radius = Math.min(28, Math.round(this.dragDownY * 0.25));
      return {
        transform: `translate3d(0, ${this.dragDownY}px, 0)`,
        borderRadius: `${radius}px ${radius}px 0 0`,
      };
    },
    displayProgressSec() {
      return this.isScrubbing
        ? this.scrubSec
        : Number(this.player.progress) || 0;
    },
    displayProgressPct() {
      const dur = Number(this.player.currentTrackDuration) || 0;
      if (dur <= 0) return 0;
      return Math.max(0, Math.min(100, (this.displayProgressSec / dur) * 100));
    },
    playModeKind() {
      if (this.player.shuffle) return 'shuffle';
      if (this.player.repeatMode === 'one') return 'repeat-1';
      if (this.player.repeatMode === 'on') return 'repeat';
      return 'order';
    },
    playModeIcon() {
      if (this.playModeKind === 'shuffle') return 'shuffle';
      if (this.playModeKind === 'repeat-1') return 'repeat-1';
      return 'repeat';
    },
    playModeTitle() {
      return {
        order: '顺序播放',
        repeat: '列表循环',
        'repeat-1': '单曲循环',
        shuffle: '随机播放',
      }[this.playModeKind];
    },
    qualityOptions() {
      return getTrackAvailableQualities(
        this.currentTrack,
        this.player.audioSourceBadge
      );
    },
    activeTrackOverrideLevel() {
      const ov = this.player.trackQualityOverride;
      if (ov && String(ov.trackId) === String(this.currentTrack?.id)) {
        return String(ov.level || '').toLowerCase();
      }
      return '';
    },
    isAutoQualityActive() {
      return (
        isAutoQualitySetting(this.settings.musicQuality ?? 'auto') &&
        !this.activeTrackOverrideLevel
      );
    },
    qualityLabel() {
      const badgeLabel = this.player.audioSourceBadge?.label;
      if (badgeLabel) return badgeLabel;
      const map = {
        auto: '自动',
        128000: '128K',
        192000: '192K',
        320000: '320K',
        flac: 'FLAC',
        999000: 'Hi-Res',
      };
      return map[String(this.settings.musicQuality ?? 'auto')] ?? '自动';
    },
    isHiResQuality() {
      return /FLAC|Hi-Res/i.test(this.qualityLabel);
    },
    sleepShortLabel() {
      if (this.sleepTimer.mode === 'afterTrack') return '本首';
      if (this.sleepTimer.mode === 'countdown') {
        const s = this.sleepTimer.remainingSec || 0;
        const m = Math.ceil(s / 60);
        return `${m}m`;
      }
      return '';
    },
    isShowLyricTypeSwitch() {
      return this.romalyric.length > 0 && this.tlyric.length > 0;
    },
    lyricWithTranslation() {
      const filtered = this.lyric.filter(({ content }) => Boolean(content));
      if (!filtered.length) return [];
      const matched = matchSecondaryLyrics(filtered, this.tlyric);
      return filtered.map((l, idx) => ({
        time: l.time,
        content: l.content,
        words: l.words,
        contents: matched[idx] ? [l.content, matched[idx]] : [l.content],
      }));
    },
    lyricWithRoma() {
      const filtered = this.lyric.filter(({ content }) => Boolean(content));
      if (!filtered.length) return [];
      const matched = matchSecondaryLyrics(filtered, this.romalyric);
      return filtered.map((l, idx) => ({
        time: l.time,
        content: l.content,
        words: l.words,
        contents: matched[idx] ? [l.content, matched[idx]] : [l.content],
      }));
    },
    lyricToShow() {
      return this.lyricType === 'translation'
        ? this.lyricWithTranslation
        : this.lyricWithRoma;
    },
    noLyric() {
      return this.lyric.length === 0;
    },
    activePalette() {
      return (
        (this.activeBgLayer === 'b' && this.paletteB) ||
        this.paletteA ||
        getDefaultCoverPalette()
      );
    },
    fullTitleText() {
      const name = this.currentTrack.name || '未在播放';
      return this.trackSubTitle ? `${name} (${this.trackSubTitle})` : name;
    },
    artSwipeStyle() {
      const glow = this.activePalette?.glow || 'rgba(66, 122, 224, 0.36)';
      const baseStyle = {
        boxShadow: `0 28px 66px rgba(0, 0, 0, 0.46), 0 14px 46px ${glow}`,
      };
      if (!this.artSwipeX) return baseStyle;
      const scale = this.player.playing ? 0.97 : 0.89;
      return {
        ...baseStyle,
        transform: `translate3d(${this.artSwipeX}px, 0, 0) scale(${scale})`,
      };
    },
    commentsLoading() {
      return this.commentRequest !== null;
    },
    sortOptions() {
      return [
        { value: 1, label: '推荐' },
        { value: 2, label: '最热' },
        { value: 3, label: '最新' },
      ];
    },
  },
  watch: {
    lyricProgressVisible(visible) {
      this.lyricProgress?.refresh(visible ? 'auto' : undefined);
    },
    lyricToShow() {
      this.lyricProgress?.refresh('auto', { forceScroll: false });
    },
    'player.playing': 'refreshLyricProgress',
    'player._lastExplicitSeekGrace'(until) {
      if (until > 0) this.lyricProgress?.refresh('auto', { forceScroll: true });
    },
    thumbImageUrl: {
      immediate: true,
      handler(newUrl) {
        if (!newUrl) {
          this.paletteSeq++;
          clearTimeout(this.bgCleanupTimer);
          this.bgCleanupTimer = null;
          this.paletteA = getDefaultCoverPalette();
          this.paletteB = null;
          this.activeBgLayer = 'a';
          this.hasCoverPalette = false;
          this.lastPaletteUrl = '';
          return;
        }
        if (newUrl === this.lastPaletteUrl) return;
        this.lastPaletteUrl = newUrl;
        const seq = ++this.paletteSeq;
        const applyPalette = pal => {
          if (!pal) return;
          clearTimeout(this.bgCleanupTimer);
          if (!this.hasCoverPalette) {
            this.paletteA = pal;
            this.hasCoverPalette = true;
            return;
          }
          const toA = this.activeBgLayer === 'b';
          const incoming = toA ? 'paletteA' : 'paletteB';
          const outgoing = toA ? 'paletteB' : 'paletteA';
          this[incoming] = pal;
          this.$nextTick(() => {
            if (seq !== this.paletteSeq) return;
            this.$el.querySelector('.mesh-layer')?.getBoundingClientRect();
            this.activeBgLayer = toA ? 'a' : 'b';
            this.bgCleanupTimer = setTimeout(() => {
              this[outgoing] = null;
              this.bgCleanupTimer = null;
            }, 1000);
          });
        };
        const cached = peekCoverPalette(newUrl);
        if (cached) {
          applyPalette(cached);
          return;
        }
        extractCoverPalette(newUrl, this.currentTrack?.id || newUrl).then(
          pal => {
            if (seq !== this.paletteSeq) return;
            applyPalette(pal);
          }
        );
      },
    },
    currentTrack(newVal, oldVal) {
      this.getLyric();
      if (newVal?.id !== oldVal?.id) {
        this.clearUserScrollPause();
        this.resetComments();
        if (this.showLyrics && this.showCommentsSheet) {
          this.loadComments();
        }
      }
    },
    viewMode() {
      this.syncPlayerBackHandler();
    },
    showCommentsSheet() {
      this.syncPlayerBackHandler();
    },
    showLyrics(show) {
      this.clearUserScrollPause();
      if (show && mobileState.isMobile) {
        if (isLocalTrackId(this.currentTrack?.id)) this.getLyric(true);
        clearPlayerReturnAnchor();
        this.viewMode = 'cover';
        this.showCommentsSheet = false;
        this.dragDownY = 0;
        syncAndroidStatusBar(true);
      } else {
        this.showCommentsSheet = false;
        this.resetComments();
        const isDarkTheme = document.body.getAttribute('data-theme') === 'dark';
        syncAndroidStatusBar(isDarkTheme);
      }
      this.syncPlayerBackHandler();
    },
  },
  created() {
    this.hydrateLyricFromMemory();
    this.getLyric();
    if (this.showLyrics) {
      syncAndroidStatusBar(true);
      this.syncPlayerBackHandler();
    }
  },
  mounted() {
    this.lyricProgress = createLyricProgress(this, 'm-lyric-');
    document.addEventListener('visibilitychange', this.refreshLyricProgress);
    this.refreshLyricProgress();
  },
  beforeUnmount() {
    document.removeEventListener('visibilitychange', this.refreshLyricProgress);
    this.lyricProgress.dispose();
    this.paletteSeq++;
    clearTimeout(this.bgCleanupTimer);
    this.resetComments();
    if (
      this.playerBackHandler &&
      mobileState.closeTopOverlay === this.playerBackHandler
    ) {
      mobileState.closeTopOverlay = null;
    }
    this.playerBackHandler = null;
    this.clearUserScrollPause();
    window.removeEventListener('mousemove', this.onScrubMove);
    window.removeEventListener('mouseup', this.onScrubEnd);
  },
  methods: {
    ...mapMutations(['toggleLyrics', 'updateModal']),
    ...mapActions(['likeATrack', 'showToast']),
    meshStyleOf(pal) {
      const p = pal || getDefaultCoverPalette();
      return {
        '--mesh-base': p.base,
        '--mesh-c1': p.c1,
        '--mesh-c2': p.c2,
        '--mesh-c3': p.c3,
        '--mesh-c4': p.c4,
      };
    },
    formatTrackTime(v) {
      return formatTrackTime(v);
    },
    formatCompactCount(n) {
      const num = Number(n) || 0;
      if (num >= 10000) return `${(num / 10000).toFixed(1)}w`;
      if (num >= 1000) return `${(num / 1000).toFixed(1)}k`;
      return String(num);
    },
    toggleLike() {
      triggerHaptic('medium');
      this.likeATrack(this.currentTrack.id);
    },
    handlePlayPause() {
      triggerHaptic('medium');
      this.player.playOrPause();
    },
    handlePrev() {
      triggerHaptic('light');
      this.player.playPrevTrack();
    },
    handleNext() {
      triggerHaptic('light');
      if (this.player.isPersonalFM) this.player.playNextFMTrack();
      else this.player.playNextTrack();
    },
    handleFMTrash() {
      triggerHaptic('medium');
      this.player.moveToFMTrash();
    },
    cyclePlayMode() {
      if (this.player.isPersonalFM) return;
      triggerHaptic('light');
      if (this.player.shuffle) {
        this.player.switchShuffle();
        this.player.repeatMode = 'off';
        this.showToast('顺序播放');
      } else if (this.player.repeatMode === 'off') {
        this.player.repeatMode = 'on';
        this.showToast('列表循环');
      } else if (this.player.repeatMode === 'on') {
        this.player.repeatMode = 'one';
        this.showToast('单曲循环');
      } else {
        this.player.repeatMode = 'off';
        this.player.switchShuffle();
        this.showToast('随机播放');
      }
    },
    openQueue() {
      if (this.player.isPersonalFM) return;
      triggerHaptic('light');
      this.$store.commit('toggleQueueDrawer');
    },
    openMoreMenu(e) {
      triggerHaptic('light');
      this.$refs.moreMenu?.openMenu(e);
    },
    openQualityMenu(e) {
      triggerHaptic('light');
      this.$refs.qualityMenu?.openMenu(e);
    },
    openSleepMenu(e) {
      triggerHaptic('light');
      this.$refs.sleepMenu?.openMenu(e);
    },
    isQualityOptionActive(opt) {
      if (this.activeTrackOverrideLevel) {
        return this.activeTrackOverrideLevel === opt.level;
      }
      const actual = String(
        this.player.audioSourceBadge?.level || ''
      ).toLowerCase();
      if (actual) {
        if (
          opt.level === 'hires' &&
          ['hires', 'jymaster', 'sky', 'jyeffect'].includes(actual)
        ) {
          return true;
        }
        return actual === opt.level;
      }
      return String(this.settings.musicQuality) === opt.value;
    },
    setQuality(value) {
      if (value === 'auto') {
        this.$store.commit('changeMusicQuality', 'auto');
        this.player.switchQuality(null);
        this.showToast('已切换为最高音质优先（自动）');
        return;
      }
      const opt = this.qualityOptions.find(q => q.value === value);
      if (isAutoQualitySetting(this.settings.musicQuality ?? 'auto')) {
        this.player.switchQuality(value);
        this.showToast(`当前歌曲已切至 ${opt?.label ?? value}`);
      } else {
        this.$store.commit('changeMusicQuality', value);
        this.player.switchQuality(null);
        this.showToast(`已切换至 ${opt?.label ?? value}`);
      }
    },
    startSleep(mins) {
      this.player.setSleepTimer(mins, 'pause');
      this.showToast(`已设 ${mins} 分钟后暂停播放`);
    },
    startSleepAfterTrack() {
      this.player.setSleepTimerAfterTrack('pause');
      this.showToast('已设播完当前歌曲后暂停');
    },
    cancelSleep() {
      this.player.clearSleepTimer();
      this.showToast('已取消睡眠定时');
    },
    addToPlaylist() {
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
        value: this.currentTrack?.id,
      });
    },
    goToArtist() {
      if (!this.artist?.id) return;
      triggerHaptic('light');
      openSubPageFromPlayer(
        this.$router,
        this.$store,
        `/artist/${this.artist.id}`
      );
    },
    goToAlbum() {
      if (!this.album?.id) return;
      triggerHaptic('light');
      openSubPageFromPlayer(
        this.$router,
        this.$store,
        `/album/${this.album.id}`
      );
    },
    syncPlayerBackHandler() {
      const needsInterceptor =
        this.showLyrics &&
        (this.showCommentsSheet || this.viewMode === 'lyrics');
      if (needsInterceptor) {
        if (!this.playerBackHandler) {
          this.playerBackHandler = () => {
            if (!this.showLyrics) return false;
            if (this.showCommentsSheet) {
              this.showCommentsSheet = false;
              return true;
            }
            if (this.viewMode === 'lyrics') {
              this.switchToCover();
              return true;
            }
            return false;
          };
        }
        mobileState.closeTopOverlay = this.playerBackHandler;
      } else if (
        this.playerBackHandler &&
        mobileState.closeTopOverlay === this.playerBackHandler
      ) {
        mobileState.closeTopOverlay = null;
      }
    },
    onHeaderLeftClick() {
      if (this.viewMode === 'lyrics') {
        this.switchToCover();
        return;
      }
      this.toggleLyrics();
    },
    onMiniHeadTap() {
      if (Date.now() < this.suppressLyricTapUntil) return;
      this.switchToCover();
    },
    onLyricsBlankTap() {
      if (Date.now() < this.suppressLyricTapUntil) return;
      this.switchToCover();
    },
    onLyricLineTap(sec) {
      if (Date.now() < this.suppressLyricTapUntil) return;
      this.seekToLyric(sec);
    },
    onCoverTap() {
      if (Date.now() < this.suppressArtTapUntil) return;
      this.switchToLyrics();
    },
    switchToLyrics() {
      triggerHaptic('light');
      this.viewMode = 'lyrics';
      this.clearUserScrollPause();
      this.$nextTick(() => {
        requestAnimationFrame(() =>
          this.syncHighlightAndScroll('auto', { forceScroll: true })
        );
      });
    },
    switchToCover() {
      triggerHaptic('light');
      this.viewMode = 'cover';
    },
    // ===== 拇指进度条拖拽 =====
    calcScrubTime(clientX) {
      const el = this.$refs.scrubTrack;
      const dur = Number(this.player.currentTrackDuration) || 0;
      if (!el || dur <= 0) return 0;
      const rect = el.getBoundingClientRect();
      const ratio = Math.max(
        0,
        Math.min(1, (clientX - rect.left) / rect.width)
      );
      return Math.round(ratio * dur);
    },
    onScrubStart(e) {
      const clientX = e.touches ? e.touches[0].clientX : e.clientX;
      this.isScrubbing = true;
      this.scrubSec = this.calcScrubTime(clientX);
      triggerHaptic('light');
      if (!e.touches) {
        window.addEventListener('mousemove', this.onScrubMove);
        window.addEventListener('mouseup', this.onScrubEnd);
      }
    },
    onScrubMove(e) {
      if (!this.isScrubbing) return;
      const clientX = e.touches ? e.touches[0].clientX : e.clientX;
      this.scrubSec = this.calcScrubTime(clientX);
    },
    onScrubEnd() {
      if (!this.isScrubbing) return;
      const target = this.scrubSec;
      this.isScrubbing = false;
      window.removeEventListener('mousemove', this.onScrubMove);
      window.removeEventListener('mouseup', this.onScrubEnd);
      this.player.progress = target;
    },
    // ===== 顶部下拉关闭手势 =====
    onDismissTouchStart(e) {
      if (!e.touches?.length) return;
      this.dismissStartY = e.touches[0].clientY;
      this.dismissStartX = e.touches[0].clientX;
      this.dismissActive = true;
    },
    onDismissTouchMove(e) {
      if (!this.dismissActive || !e.touches?.length) return;
      const dy = e.touches[0].clientY - this.dismissStartY;
      if (dy > 8) {
        e.preventDefault();
        this.dragDownY = Math.min(420, dy);
      }
    },
    onDismissTouchEnd() {
      if (!this.dismissActive) return;
      this.dismissActive = false;
      if (this.dragDownY >= 100) {
        triggerHaptic('light');
        this.dragDownY = 0;
        this.toggleLyrics();
      } else {
        this.dragDownY = 0;
      }
    },
    onDismissTouchCancel() {
      this.dismissActive = false;
      this.dragDownY = 0;
    },
    // ===== 封面舞台手势：左滑下一首 / 右滑上一首 / 下拉收起 =====
    onStageTouchStart(e) {
      if (!e.touches?.length) return;
      if (e.target?.closest?.('.scrub-hit, button')) return;
      this.stageStartX = e.touches[0].clientX;
      this.stageStartY = e.touches[0].clientY;
      this.stageAxis = '';
      this.artSwipeX = 0;
    },
    onStageTouchMove(e) {
      if (!e.touches?.length || !this.stageStartX) return;
      const dx = e.touches[0].clientX - this.stageStartX;
      const dy = e.touches[0].clientY - this.stageStartY;
      if (!this.stageAxis) {
        if (Math.abs(dx) < 10 && Math.abs(dy) < 10) return;
        this.stageAxis = Math.abs(dy) > Math.abs(dx) ? 'y' : 'x';
      }
      if (this.stageAxis === 'y' && dy > 10) {
        e.preventDefault();
        this.dragDownY = Math.min(420, dy * 0.85);
      } else if (this.stageAxis === 'x') {
        e.preventDefault();
        if (dx > 0 && this.player.isPersonalFM) {
          this.artSwipeX = Math.min(28, dx * 0.18);
        } else {
          this.artSwipeX = Math.max(-92, Math.min(92, dx * 0.48));
        }
      }
    },
    onStageTouchEnd(e) {
      const startX = this.stageStartX;
      const axis = this.stageAxis;
      this.stageStartX = 0;
      this.stageStartY = 0;
      this.stageAxis = '';
      this.artSwipeX = 0;
      if (axis === 'y') {
        if (this.dragDownY >= 100) {
          triggerHaptic('light');
          this.dragDownY = 0;
          this.toggleLyrics();
        } else {
          this.dragDownY = 0;
        }
        return;
      }
      if (axis === 'x' && startX && e.changedTouches?.length) {
        this.suppressArtTapUntil = Date.now() + 260;
        const dx = e.changedTouches[0].clientX - startX;
        if (dx <= -56) {
          this.handleNext();
        } else if (dx >= 56 && !this.player.isPersonalFM) {
          this.handlePrev();
        }
      }
    },
    onStageTouchCancel() {
      this.stageStartX = 0;
      this.stageAxis = '';
      this.artSwipeX = 0;
      this.dragDownY = 0;
    },
    // ===== 歌词页手势：左滑下一首 / 右滑上一首 =====
    onLyricsSwipeStart(e) {
      if (!e.touches?.length) return;
      if (
        e.target?.closest?.('.lyrics-mini-head, .lyrics-controls-bar, button')
      )
        return;
      this.lyricSwipeStartX = e.touches[0].clientX;
      this.lyricSwipeStartY = e.touches[0].clientY;
      this.lyricTouchMoved = false;
    },
    onLyricsSwipeMove(e) {
      if (!this.lyricSwipeStartX || !e.touches?.length) return;
      const dx = Math.abs(e.touches[0].clientX - this.lyricSwipeStartX);
      const dy = Math.abs(e.touches[0].clientY - this.lyricSwipeStartY);
      if (dx > 10 || dy > 10) {
        this.lyricTouchMoved = true;
      }
    },
    onLyricsSwipeEnd(e) {
      if (!this.lyricSwipeStartX || !e.changedTouches?.length) return;
      const dx = e.changedTouches[0].clientX - this.lyricSwipeStartX;
      const dy = Math.abs(e.changedTouches[0].clientY - this.lyricSwipeStartY);
      const moved = this.lyricTouchMoved;
      this.lyricSwipeStartX = 0;
      this.lyricSwipeStartY = 0;
      this.lyricTouchMoved = false;
      if (moved) {
        this.suppressLyricTapUntil = Date.now() + 260;
      }
      if (Math.abs(dx) >= 64 && Math.abs(dx) > dy * 1.4) {
        this.suppressLyricTapUntil = Date.now() + 300;
        if (dx < 0) {
          this.handleNext();
        } else if (!this.player.isPersonalFM) {
          this.handlePrev();
        }
      }
    },
    onLyricsSwipeCancel() {
      this.lyricSwipeStartX = 0;
      this.lyricSwipeStartY = 0;
      this.lyricTouchMoved = false;
    },
    // ===== 歌词拉取与滚动 =====
    applyParsedLyricData(data) {
      if (!data?.lrc?.lyric && !data?.yrc?.lyric) {
        this.lyric = [];
        this.tlyric = [];
        this.romalyric = [];
        return false;
      }
      let { lyric, tlyric, romalyric } = lyricParser(data);
      lyric = lyric.filter(l => !/^作(词|曲)\s*(:|：)\s*无$/.exec(l.content));
      this.lyric = lyric;
      this.tlyric = tlyric;
      this.romalyric = romalyric;
      this.lyricType =
        tlyric.length > 0 || lyric.length > 0
          ? 'translation'
          : 'romaPronunciation';
      return lyric.length > 0;
    },
    hydrateLyricFromMemory() {
      const id = this.currentTrack?.id;
      if (!id) return false;
      const cached = peekLyricCache(id);
      if (!cached) return false;
      this.applyParsedLyricData(cached);
      this.lyricLoading = false;
      return true;
    },
    getLyric(reloadLocal = false) {
      const seq = ++this.lyricRequestSeq;
      const id = this.currentTrack?.id;
      if (!id) {
        this.lyric = [];
        this.tlyric = [];
        this.romalyric = [];
        this.lyricLoading = false;
        return;
      }
      if (!this.hydrateLyricFromMemory()) {
        this.lyricLoading = true;
      }
      getLyric(id, { reloadLocal })
        .then(data => {
          if (seq !== this.lyricRequestSeq) return;
          const ok = this.applyParsedLyricData(data);
          this.lyricLoading = false;
          if (ok && this.showLyrics && this.viewMode === 'lyrics') {
            this.$nextTick(() => this.syncHighlightAndScroll('auto'));
          }
        })
        .catch(() => {
          if (seq !== this.lyricRequestSeq) return;
          this.lyric = [];
          this.tlyric = [];
          this.romalyric = [];
          this.lyricLoading = false;
        });
    },
    scrollToCurrentLyric(behavior = 'auto') {
      const container = this.$refs.lyricsScroller;
      if (!container || !this.showLyrics || this.viewMode !== 'lyrics') return;
      const el = document.getElementById(`m-lyric-${this.highlightLyricIndex}`);
      if (!el) return;
      const cRect = container.getBoundingClientRect();
      const eRect = el.getBoundingClientRect();
      const targetTop =
        container.scrollTop +
        (eRect.top - cRect.top) -
        container.clientHeight * 0.38 +
        eRect.height / 2;
      container.scrollTo({ top: Math.max(0, targetTop), behavior });
    },
    refreshLyricProgress() {
      this.lyricProgress?.refresh();
    },
    syncHighlightAndScroll(behavior = 'auto', options) {
      this.lyricProgress?.refresh(behavior, options);
    },
    clearUserScrollPause() {
      if (this.userScrollTimer) {
        clearTimeout(this.userScrollTimer);
        this.userScrollTimer = null;
      }
      this.isUserScrollingLyrics = false;
    },
    onUserLyricScroll() {
      if (this.noLyric) return;
      this.isUserScrollingLyrics = true;
      if (this.userScrollTimer) clearTimeout(this.userScrollTimer);
      this.userScrollTimer = setTimeout(() => {
        this.userScrollTimer = null;
        this.isUserScrollingLyrics = false;
        if (
          this.showLyrics &&
          this.viewMode === 'lyrics' &&
          this.player.playing
        ) {
          this.scrollToCurrentLyric('smooth');
        }
      }, USER_SCROLL_RESUME_MS);
    },
    resumeAutoScroll() {
      this.clearUserScrollPause();
      this.syncHighlightAndScroll('smooth');
    },
    seekToLyric(sec) {
      triggerHaptic('light');
      this.clearUserScrollPause();
      this.player.seek(sec);
      if (!this.player.playing) this.player.play();
      this.$nextTick(() =>
        this.syncHighlightAndScroll('smooth', { forceScroll: true })
      );
    },
    switchLyricType() {
      triggerHaptic('light');
      this.lyricType =
        this.lyricType === 'translation' ? 'romaPronunciation' : 'translation';
      this.$nextTick(() => this.scrollToCurrentLyric('auto'));
    },
    // ===== 评论底部抽屉 =====
    openCommentsSheet() {
      triggerHaptic('light');
      this.showCommentsSheet = true;
      if (!this.comments.length && !this.commentsLoading) {
        this.loadComments();
      }
    },
    closeCommentsSheet() {
      this.showCommentsSheet = false;
    },
    resetComments() {
      this.commentRequest = null;
      this.commentLoadFailed = false;
      this.comments = [];
      this.commentTotal = 0;
      this.commentPageNo = 1;
      this.commentCursor = '';
      this.hasMoreComments = false;
      this.floorState = {};
      this.replyTo = null;
    },
    changeSort(sortType) {
      this.commentSortType = sortType;
      this.resetComments();
      this.loadComments();
    },
    async loadComments() {
      const id = this.currentTrack?.id;
      if (!id || this.commentsLoading) return;
      const pageNo = this.commentPageNo;
      const params = {
        id,
        pageNo,
        pageSize: 30,
        sortType: this.commentSortType,
      };
      if (params.sortType === 3 && pageNo > 1) {
        params.cursor = this.commentCursor;
      }
      const reqId = ++this.commentRequestSeq;
      this.commentRequest = reqId;
      this.commentLoadFailed = false;
      try {
        const res = await getMusicCommentsNew(params);
        const data = res?.data;
        if (this.commentRequest !== reqId || this.currentTrack?.id !== id) {
          return;
        }
        if (!Array.isArray(data?.comments)) throw new Error('评论响应缺少列表');
        const page = data.comments;
        this.comments = pageNo === 1 ? page : this.comments.concat(page);
        this.commentTotal = data.totalCount ?? 0;
        this.hasMoreComments = Boolean(data.hasMore && page.length);
        this.commentPageNo = pageNo + 1;
        this.commentCursor =
          this.comments[this.comments.length - 1]?.time ?? '';
      } catch {
        if (this.commentRequest === reqId && this.currentTrack?.id === id) {
          this.commentLoadFailed = true;
          this.showToast('加载评论失败');
        }
      } finally {
        if (this.commentRequest === reqId) this.commentRequest = null;
      }
    },
    likeAComment(comment) {
      if (!isAccountLoggedIn()) {
        this.showToast(locale.t('toast.needToLogin'));
        return;
      }
      const t = comment.liked ? 0 : 1;
      comment.liked = !comment.liked;
      comment.likedCount = (comment.likedCount || 0) + (t === 1 ? 1 : -1);
      likeComment(this.currentTrack.id, comment.commentId, t).catch(() => {
        comment.liked = !comment.liked;
        comment.likedCount = (comment.likedCount || 0) + (t === 1 ? -1 : 1);
      });
    },
    startReply(comment) {
      if (!isAccountLoggedIn()) {
        this.showToast(locale.t('toast.needToLogin'));
        return;
      }
      this.replyTo = comment;
    },
    submitComment() {
      if (!isAccountLoggedIn()) {
        this.showToast(locale.t('toast.needToLogin'));
        return;
      }
      const content = this.commentInput.trim();
      if (!content || this.commentPosting) return;
      this.commentPosting = true;
      const replyTo = this.replyTo;
      const params = replyTo
        ? {
            id: this.currentTrack.id,
            content,
            t: 2,
            commentId: replyTo.commentId,
          }
        : { id: this.currentTrack.id, content, t: 1 };
      postComment(params)
        .then(res => {
          if (res?.code !== 200) {
            this.showToast(res?.msg ?? res?.message ?? '评论失败');
            return;
          }
          this.showToast(replyTo ? '回复成功' : '评论成功');
          this.commentInput = '';
          this.replyTo = null;
          this.changeSort(this.commentSortType);
        })
        .finally(() => {
          this.commentPosting = false;
        });
    },
    floorOf(comment) {
      return (
        this.floorState[comment.commentId] ?? {
          open: false,
          list: [],
          hasMore: false,
          loading: false,
        }
      );
    },
    toggleReplies(comment) {
      const st = this.floorState[comment.commentId];
      if (!st) {
        this.floorState[comment.commentId] = {
          open: true,
          list: [],
          hasMore: false,
          time: undefined,
          loading: false,
        };
        this.loadFloor(comment);
      } else {
        st.open = !st.open;
      }
    },
    loadFloor(comment) {
      const st = this.floorState[comment.commentId];
      if (!st || st.loading) return;
      st.loading = true;
      getCommentFloor({
        parentCommentId: comment.commentId,
        id: this.currentTrack.id,
        limit: 20,
        time: st.time,
      })
        .then(res => {
          const data = res?.data;
          if (!data) return;
          st.list = st.list.concat(data.comments ?? []);
          st.hasMore = data.hasMore ?? false;
          st.time = data.time ?? st.time;
        })
        .finally(() => {
          st.loading = false;
        });
    },
    seekFromComment(seconds) {
      const dur = this.player.currentTrackDuration || 0;
      if (typeof seconds !== 'number' || seconds < 0) return;
      if (dur > 0 && seconds >= dur) return;
      this.player.seek(seconds);
      if (!this.player.playing) this.player.play();
      this.showToast(`已跳转至 ${formatTrackTime(seconds) || '0:00'}`);
    },
  },
};
</script>

<style lang="scss" scoped>
.mobile-lyrics-page {
  position: fixed;
  inset: 0;
  z-index: 200;
  display: flex;
  flex-direction: column;
  background: #101218;
  color: #ffffff;
  overflow: hidden;
  user-select: none;
  -webkit-tap-highlight-color: transparent;
  transition: transform 0.24s cubic-bezier(0.22, 1, 0.36, 1);

  &.is-dragging-down {
    transition: none;
  }
}

.ambient-bg {
  position: absolute;
  inset: 0;
  overflow: hidden;
  pointer-events: none;
  z-index: 0;
  transition: background-color 0.9s ease;

  .mesh-layer {
    position: absolute;
    inset: 0;
    background: var(--mesh-base, #0d1320);
    opacity: 0;
    transition: opacity 0.95s ease;
    transform: translateZ(0);

    &.visible {
      opacity: 1;
    }

    &:not(.visible) .mesh-blob {
      animation-play-state: paused;
    }
  }

  .mesh-blob {
    position: absolute;
    border-radius: 50%;
    will-change: transform;
  }

  .blob-1 {
    width: 118vw;
    height: 118vw;
    top: -30vw;
    left: -26vw;
    background: radial-gradient(
      circle at center,
      var(--mesh-c1) 0%,
      transparent 66%
    );
    animation: pw-flow-1 24s ease-in-out infinite alternate;
  }

  .blob-2 {
    width: 110vw;
    height: 110vw;
    top: 4vh;
    right: -34vw;
    background: radial-gradient(
      circle at center,
      var(--mesh-c2) 0%,
      transparent 66%
    );
    animation: pw-flow-2 30s ease-in-out infinite alternate;
  }

  .blob-3 {
    width: 122vw;
    height: 122vw;
    bottom: -24vw;
    left: -28vw;
    background: radial-gradient(
      circle at center,
      var(--mesh-c3) 0%,
      transparent 68%
    );
    animation: pw-flow-3 28s ease-in-out infinite alternate;
  }

  .blob-4 {
    width: 96vw;
    height: 96vw;
    bottom: 6vh;
    right: -20vw;
    background: radial-gradient(
      circle at center,
      var(--mesh-c4) 0%,
      transparent 66%
    );
    animation: pw-flow-4 34s ease-in-out infinite alternate;
  }

  &.is-paused .mesh-blob {
    animation-play-state: paused;
  }

  .bg-scrim {
    position: absolute;
    inset: 0;
    background: linear-gradient(
      180deg,
      rgba(8, 10, 16, 0.08) 0%,
      rgba(8, 10, 16, 0.02) 48%,
      rgba(6, 8, 14, 0.38) 100%
    );
  }
}

@keyframes pw-flow-1 {
  0% {
    transform: translate3d(0, 0, 0) scale(1);
  }
  50% {
    transform: translate3d(14vw, 10vh, 0) scale(1.12);
  }
  100% {
    transform: translate3d(6vw, 18vh, 0) scale(0.96);
  }
}

@keyframes pw-flow-2 {
  0% {
    transform: translate3d(0, 0, 0) scale(1.04);
  }
  50% {
    transform: translate3d(-16vw, 8vh, 0) scale(0.94);
  }
  100% {
    transform: translate3d(-8vw, -10vh, 0) scale(1.1);
  }
}

@keyframes pw-flow-3 {
  0% {
    transform: translate3d(0, 0, 0) scale(0.98);
  }
  50% {
    transform: translate3d(18vw, -10vh, 0) scale(1.1);
  }
  100% {
    transform: translate3d(8vw, -18vh, 0) scale(1.02);
  }
}

@keyframes pw-flow-4 {
  0% {
    transform: translate3d(0, 0, 0) scale(1.06);
  }
  50% {
    transform: translate3d(-14vw, -12vh, 0) scale(0.94);
  }
  100% {
    transform: translate3d(-4vw, 10vh, 0) scale(1.08);
  }
}

.player-header {
  position: relative;
  z-index: 5;
  padding: calc(var(--safe-top, 0px) + 8px) 12px 4px;
  flex-shrink: 0;

  .grab-pill {
    width: 38px;
    height: 4px;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.34);
    margin: 0 auto 8px;
  }

  .header-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    height: 38px;
  }

  .hdr-btn {
    width: 44px;
    height: 44px;
    border: none;
    border-radius: 50%;
    background: transparent;
    color: rgba(255, 255, 255, 0.88);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 0;

    svg {
      width: 22px;
      height: 22px;
    }

    &:active {
      background: rgba(255, 255, 255, 0.14);
      transform: scale(0.92);
    }
  }

  .hdr-center {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 5px;
    padding: 0 8px;

    .hdr-sub {
      max-width: 100%;
      font-size: 12.5px;
      font-weight: 600;
      color: rgba(255, 255, 255, 0.72);
      white-space: nowrap;
      overflow: hidden;
      text-overflow: ellipsis;
    }

    .mode-dots {
      display: flex;
      gap: 5px;
      .dot {
        width: 5px;
        height: 5px;
        border-radius: 50%;
        background: rgba(255, 255, 255, 0.28);
        transition:
          width 0.2s ease,
          background 0.2s ease;
        &.active {
          width: 14px;
          border-radius: 999px;
          background: rgba(255, 255, 255, 0.92);
        }
      }
    }
  }
}

.cover-stage {
  position: relative;
  z-index: 2;
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
  justify-content: space-evenly;
  padding: 4px 26px 8px;
  box-sizing: border-box;
}

.art-zone {
  display: flex;
  justify-content: center;
  align-items: center;
  padding: 4px 0;
}

.art-card {
  position: relative;
  width: min(82vw, 336px);
  height: min(82vw, 336px);
  max-height: 44vh;
  max-width: 44vh;
  border-radius: 18px;
  overflow: hidden;
  background: rgba(255, 255, 255, 0.06);
  box-shadow:
    0 28px 66px rgba(0, 0, 0, 0.46),
    0 8px 22px rgba(0, 0, 0, 0.24);
  transition: transform 0.34s cubic-bezier(0.22, 1, 0.36, 1);

  &::after {
    content: '';
    position: absolute;
    inset: 0;
    border-radius: inherit;
    box-shadow: inset 0 1px 0 rgba(255, 255, 255, 0.22);
    pointer-events: none;
  }

  &.is-paused {
    transform: scale(0.9);
  }

  &.is-swiping {
    transition: none;
  }

  img,
  .art-fallback {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }

  .art-fallback {
    display: flex;
    align-items: center;
    justify-content: center;
    font-size: 64px;
    opacity: 0.45;
  }

  .art-loading {
    position: absolute;
    inset: 0;
    background: rgba(0, 0, 0, 0.45);
    backdrop-filter: blur(4px);
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 10px;
    font-size: 13px;
    font-weight: 600;
  }

  .art-spinner {
    width: 30px;
    height: 30px;
    border-radius: 50%;
    border: 3px solid rgba(255, 255, 255, 0.25);
    border-top-color: #fff;
    animation: mly-spin 0.72s linear infinite;
  }
}

.meta-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  margin-top: 8px;

  .meta-text {
    flex: 1;
    min-width: 0;
  }

  .song-title {
    font-size: 21px;
    font-weight: 700;
    letter-spacing: -0.02em;
    line-height: 1.28;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;

    .song-sub {
      font-weight: 500;
      opacity: 0.65;
      margin-left: 4px;
    }
  }

  .song-artist {
    font-size: 15px;
    font-weight: 500;
    color: rgba(255, 255, 255, 0.72);
    margin-top: 3px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .heart-btn {
    width: 44px;
    height: 44px;
    margin-right: -8px;
    border: none;
    border-radius: 50%;
    background: transparent;
    color: rgba(255, 255, 255, 0.76);
    display: flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    padding: 0;
    transition:
      transform 0.16s cubic-bezier(0.22, 1, 0.36, 1),
      color 0.16s ease;

    .opt-ico {
      width: 23px;
      height: 23px;
    }

    &.liked {
      color: #ff4d6d;
      filter: drop-shadow(0 2px 10px rgba(255, 77, 109, 0.38));
    }

    &:active {
      transform: scale(0.84);
    }
  }
}

.scrub-section {
  .scrub-hit {
    height: 36px;
    display: flex;
    align-items: center;
    touch-action: none;

    .scrub-rail {
      position: relative;
      width: 100%;
      height: 4.5px;
      border-radius: 999px;
      background: rgba(255, 255, 255, 0.22);
      overflow: hidden;
      transition:
        height 0.2s cubic-bezier(0.22, 1, 0.36, 1),
        background 0.2s ease,
        box-shadow 0.2s ease;
    }

    .scrub-fill {
      position: absolute;
      inset: 0;
      transform-origin: left;
      border-radius: 999px;
      background: rgba(255, 255, 255, 0.88);
      transition: background 0.18s ease;
    }

    &.scrubbing {
      .scrub-rail {
        height: 9px;
        background: rgba(255, 255, 255, 0.28);
        box-shadow:
          0 0 18px rgba(255, 255, 255, 0.2),
          inset 0 0.5px 0 rgba(255, 255, 255, 0.38);
      }
      .scrub-fill {
        background: #ffffff;
      }
    }
  }

  .time-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-size: 12px;
    font-weight: 500;
    font-variant-numeric: tabular-nums;
    color: rgba(255, 255, 255, 0.68);
    margin-top: -2px;

    .time-cur {
      transition:
        color 0.16s ease,
        transform 0.16s ease;
      transform-origin: left center;
    }

    .quality-chip {
      min-height: 28px;
      padding: 0 10px;
      border: none;
      background: transparent;
      color: rgba(255, 255, 255, 0.78);
      display: inline-flex;
      align-items: center;
      justify-content: center;

      span {
        padding: 2.5px 9px;
        border-radius: 999px;
        background: rgba(255, 255, 255, 0.11);
        font-size: 11px;
        font-weight: 600;
        letter-spacing: 0.04em;
      }

      &.hires span {
        color: #fde68a;
        background: rgba(251, 191, 36, 0.16);
      }
    }
  }

  &.scrubbing .time-cur {
    color: #ffffff;
    transform: scale(1.06);
  }
}

.transport-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  margin-top: 2px;

  .t-btn {
    width: 48px;
    height: 48px;
    border: none;
    border-radius: 50%;
    background: transparent;
    color: rgba(255, 255, 255, 0.94);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 0;
    transition:
      transform 0.15s ease,
      background 0.15s ease,
      opacity 0.15s ease;

    .opt-ico {
      width: 22px;
      height: 22px;
    }

    .skip-ico {
      width: 27px;
      height: 27px;
    }

    &.secondary {
      color: rgba(255, 255, 255, 0.6);
      .opt-ico {
        width: 20px;
        height: 20px;
      }
      &.active {
        color: #ffffff;
      }
      &.disabled {
        opacity: 0.24;
      }
    }

    &.play-main {
      width: 66px;
      height: 66px;
      background: transparent;
      color: #ffffff;
      box-shadow: none;

      .play-glyph {
        width: 40px;
        height: 40px;
        filter: drop-shadow(0 6px 20px rgba(0, 0, 0, 0.28));
        &.is-play {
          margin-left: 3px;
        }
      }
    }

    &:active {
      transform: scale(0.86);
      background: rgba(255, 255, 255, 0.12);
    }
  }
}

.utility-footer {
  position: relative;
  z-index: 3;
  display: grid;
  grid-template-columns: repeat(4, 1fr);
  padding: 4px 28px calc(var(--safe-bottom, 0px) + 18px);
  flex-shrink: 0;

  .util-btn {
    position: relative;
    height: 44px;
    border: none;
    border-radius: 50%;
    background: transparent;
    color: rgba(255, 255, 255, 0.68);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 0;
    transition:
      transform 0.14s ease,
      color 0.14s ease;

    &.active {
      color: #93c5fd;
    }

    &:active {
      transform: scale(0.86);
      color: #fff;
    }

    .util-svg {
      width: 21px;
      height: 21px;
    }

    .util-dot {
      position: absolute;
      bottom: 4px;
      width: 4px;
      height: 4px;
      border-radius: 50%;
      background: #93c5fd;
    }
  }
}

/* ===== 全屏歌词舞台（Apple Music 左对齐大歌词） ===== */
.lyrics-stage {
  position: relative;
  z-index: 2;
  flex: 1;
  min-height: 0;
  display: flex;
  flex-direction: column;
}

.lyrics-mini-head {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 6px 20px 10px;
  flex-shrink: 0;
  transition:
    transform 0.14s ease,
    opacity 0.14s ease;

  &:active {
    transform: scale(0.985);
    opacity: 0.84;
  }

  .mini-art {
    width: 44px;
    height: 44px;
    border-radius: 10px;
    object-fit: cover;
    flex-shrink: 0;
    border: 0.5px solid rgba(255, 255, 255, 0.18);
    background: rgba(255, 255, 255, 0.12);
    &.fallback {
      display: flex;
      align-items: center;
      justify-content: center;
    }
  }

  .mini-info {
    flex: 1;
    min-width: 0;
    .mini-name {
      font-size: 15.5px;
      font-weight: 700;
      white-space: nowrap;
      overflow: hidden;
      text-overflow: ellipsis;
    }
    .mini-ar {
      font-size: 12.5px;
      opacity: 0.65;
      margin-top: 2px;
      white-space: nowrap;
      overflow: hidden;
      text-overflow: ellipsis;
    }
  }

  .mini-lang-btn {
    width: 44px;
    height: 44px;
    margin-right: -6px;
    flex-shrink: 0;
    border: none;
    background: transparent;
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 0;

    .mini-lang-pill {
      width: 30px;
      height: 30px;
      border-radius: 50%;
      background: rgba(255, 255, 255, 0.13);
      color: rgba(255, 255, 255, 0.9);
      font-size: 12px;
      font-weight: 600;
      display: flex;
      align-items: center;
      justify-content: center;
      transition:
        transform 0.14s ease,
        background 0.14s ease;
    }

    &:active .mini-lang-pill {
      transform: scale(0.88);
      background: rgba(255, 255, 255, 0.24);
    }
  }

  .mini-heart {
    width: 44px;
    height: 44px;
    margin-right: -8px;
    flex-shrink: 0;
    border: none;
    border-radius: 50%;
    background: transparent;
    color: rgba(255, 255, 255, 0.78);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 0;
    transition:
      transform 0.15s ease,
      color 0.15s ease;

    .opt-ico {
      width: 21px;
      height: 21px;
    }

    &.liked {
      color: #ff4d6d;
      filter: drop-shadow(0 2px 10px rgba(255, 77, 109, 0.36));
    }

    &:active {
      transform: scale(0.86);
    }
  }
}

.empty-lyric {
  flex: 1;
  display: flex;
  align-items: center;
  justify-content: center;
  font-size: 16px;
  font-weight: 600;
  color: rgba(255, 255, 255, 0.56);
}

.lyrics-scroller {
  flex: 1;
  min-height: 0;
  overflow-y: auto;
  padding: 0 24px;
  scrollbar-width: none;
  -webkit-mask-image: linear-gradient(
    to bottom,
    transparent 0%,
    rgba(0, 0, 0, 0.28) 6%,
    #000 16%,
    #000 78%,
    rgba(0, 0, 0, 0.28) 90%,
    transparent 100%
  );
  mask-image: linear-gradient(
    to bottom,
    transparent 0%,
    rgba(0, 0, 0, 0.28) 6%,
    #000 16%,
    #000 78%,
    rgba(0, 0, 0, 0.28) 90%,
    transparent 100%
  );

  &::-webkit-scrollbar {
    display: none;
  }

  .lyric-spacer {
    &.top {
      height: 26vh;
    }
    &.bottom {
      height: 38vh;
    }
  }

  .lyric-line {
    padding: 13px 4px;
    transform-origin: left center;
    transform: scale(0.95);
    opacity: 0.46;
    transition:
      opacity 0.3s ease,
      transform 0.34s cubic-bezier(0.22, 1, 0.36, 1);

    .main-text {
      font-size: 25px;
      font-weight: 700;
      line-height: 1.36;
      letter-spacing: -0.02em;
    }

    .trans-text {
      font-size: 15px;
      font-weight: 500;
      line-height: 1.46;
      margin-top: 5px;
      opacity: 0.82;
    }

    &.active {
      opacity: 1;
      transform: scale(1);
      text-shadow: 0 2px 26px rgba(255, 255, 255, 0.16);
    }

    .yrc-word {
      color: transparent;
      background-image: linear-gradient(
        90deg,
        #ffffff 0%,
        #ffffff var(--wp, 0%),
        rgba(255, 255, 255, 0.38) var(--wp, 0%),
        rgba(255, 255, 255, 0.38) 100%
      );
      -webkit-background-clip: text;
      background-clip: text;
      -webkit-text-fill-color: transparent;
    }
  }
  &.is-scrolling .lyric-line {
    opacity: 0.58;
    &.active {
      opacity: 1;
    }
  }
}

.back-current-pill {
  position: absolute;
  right: 20px;
  bottom: calc(var(--safe-bottom, 0px) + 86px);
  border: none;
  border-radius: 999px;
  padding: 7px 14px;
  background: rgba(255, 255, 255, 0.2);
  backdrop-filter: blur(14px);
  color: #fff;
  font-size: 12.5px;
  font-weight: 700;
}

.lyrics-controls-bar {
  flex-shrink: 0;
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 10px 22px calc(var(--safe-bottom, 0px) + 14px);

  .lc-chip {
    min-width: 44px;
    height: 36px;
    padding: 0 12px;
    border: none;
    border-radius: 999px;
    background: rgba(255, 255, 255, 0.13);
    color: rgba(255, 255, 255, 0.92);
    font-size: 13px;
    font-weight: 600;
    display: inline-flex;
    align-items: center;
    justify-content: center;

    &.icon-only {
      width: 44px;
      min-width: 44px;
      height: 44px;
      padding: 0;
      transition:
        transform 0.14s ease,
        background 0.14s ease;
      svg {
        width: 20px;
        height: 20px;
      }
      &:active {
        transform: scale(0.88);
        background: rgba(255, 255, 255, 0.22);
      }
    }

    &.cover-back-btn {
      background: rgba(255, 255, 255, 0.14);
    }
  }

  .lc-mid {
    display: flex;
    align-items: center;
    gap: 18px;
  }

  .lc-btn {
    width: 44px;
    height: 44px;
    border: none;
    border-radius: 50%;
    background: transparent;
    color: rgba(255, 255, 255, 0.94);
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 0;
    transition:
      transform 0.14s ease,
      background 0.14s ease;

    &:active {
      transform: scale(0.88);
      background: rgba(255, 255, 255, 0.12);
    }

    .skip-ico {
      width: 24px;
      height: 24px;
    }

    &.play {
      width: 54px;
      height: 54px;
      background: transparent;
      color: #ffffff;
      .play-glyph {
        width: 34px;
        height: 34px;
        &.is-play {
          margin-left: 3px;
        }
      }
    }
  }
}

/* ===== 评论底部抽屉 ===== */
.comments-sheet-wrap {
  position: fixed;
  inset: 0;
  z-index: 250;
  background: rgba(0, 0, 0, 0.45);
  display: flex;
  align-items: flex-end;
}

.comments-sheet {
  width: 100%;
  height: 78vh;
  background: var(--color-body-bg);
  color: var(--color-text);
  border-radius: 20px 20px 0 0;
  display: flex;
  flex-direction: column;
  overflow: hidden;
  padding-bottom: var(--safe-bottom, 0px);
  box-shadow: 0 -10px 36px rgba(0, 0, 0, 0.32);

  .sheet-grab {
    width: 36px;
    height: 4px;
    border-radius: 999px;
    background: rgba(128, 128, 128, 0.35);
    margin: 10px auto 4px;
    flex-shrink: 0;
  }

  .sheet-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 8px 16px 12px;
    border-bottom: 0.5px solid rgba(128, 128, 128, 0.16);
    flex-shrink: 0;

    .sheet-title {
      font-size: 17px;
      font-weight: 800;
      .sheet-count {
        font-size: 13px;
        font-weight: 600;
        opacity: 0.56;
        margin-left: 4px;
      }
    }

    .sort-pills {
      display: flex;
      gap: 4px;
      button {
        border: none;
        background: transparent;
        color: var(--color-text);
        opacity: 0.55;
        font-size: 13px;
        font-weight: 600;
        padding: 4px 8px;
        border-radius: 999px;
        &.active {
          opacity: 1;
          background: var(--color-primary-bg-for-transparent);
          color: var(--color-primary);
        }
      }
    }

    .sheet-close {
      width: 30px;
      height: 30px;
      border: none;
      border-radius: 50%;
      background: var(--color-secondary-bg);
      color: var(--color-text);
      font-size: 13px;
    }
  }

  .sheet-list {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 8px 6px 16px;

    .expand-replies {
      font-size: 12.5px;
      font-weight: 600;
      color: var(--color-primary);
      margin-top: 6px;
    }
    .replies {
      margin-top: 6px;
      padding-left: 10px;
      border-left: 2px solid var(--color-secondary-bg);
    }
    .more-replies {
      border: none;
      background: transparent;
      color: var(--color-primary);
      font-size: 12.5px;
      font-weight: 600;
      padding: 6px 0;
    }
    .load-more-btn {
      display: block;
      width: calc(100% - 28px);
      margin: 12px auto 0;
      padding: 10px;
      border: none;
      border-radius: 10px;
      background: var(--color-secondary-bg);
      color: var(--color-text);
      font-size: 13.5px;
      font-weight: 600;
    }
    .sheet-hint {
      text-align: center;
      padding: 28px 0;
      font-size: 13.5px;
      opacity: 0.5;
    }
  }

  .comment-compose {
    padding: 10px 14px 12px;
    border-top: 0.5px solid rgba(128, 128, 128, 0.16);
    flex-shrink: 0;

    .reply-banner {
      display: flex;
      justify-content: space-between;
      font-size: 12px;
      opacity: 0.68;
      margin-bottom: 6px;
      button {
        border: none;
        background: transparent;
        color: var(--color-primary);
        font-weight: 600;
      }
    }

    .compose-row {
      display: flex;
      gap: 8px;

      input {
        flex: 1;
        min-width: 0;
        border: none;
        border-radius: 999px;
        padding: 9px 14px;
        background: var(--color-secondary-bg);
        color: var(--color-text);
        font-size: 14px;
        outline: none;
        user-select: text;
      }

      .send-btn {
        border: none;
        border-radius: 999px;
        padding: 0 18px;
        background: var(--color-primary);
        color: #fff;
        font-size: 14px;
        font-weight: 700;
        &:disabled {
          opacity: 0.36;
        }
      }
    }
  }
}

.sheet-up-enter-active,
.sheet-up-leave-active {
  transition: opacity 0.2s ease;
  .comments-sheet {
    transition: transform 0.26s cubic-bezier(0.22, 1, 0.36, 1);
  }
}
.sheet-up-enter-from,
.sheet-up-leave-to {
  opacity: 0;
  .comments-sheet {
    transform: translateY(100%);
  }
}

.fade-pill-enter-active,
.fade-pill-leave-active {
  transition: opacity 0.18s ease;
}
.fade-pill-enter-from,
.fade-pill-leave-to {
  opacity: 0;
}

@keyframes mly-spin {
  to {
    transform: rotate(360deg);
  }
}
</style>
