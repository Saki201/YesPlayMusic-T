<template>
  <div class="player" @click="handleClick" @mousedown="handleMouseDown">
    <InterfaceLayout
      name="player.bar"
      :values="{
        playing,
        loading: player.playbackState.loading,
        title: currentTrack?.name,
      }"
      :actions="{
        toggle: playOrPause,
        lyrics: toggleLyrics,
        queue: goToNextTracksPage,
      }"
    >
      <template #progress>
        <div
          class="progress-bar"
          :class="{
            nyancat: settings.nyancatStyle,
            'nyancat-stop': settings.nyancatStyle && !playing,
          }"
          @click.stop
          @mousedown.stop
        >
          <vue-slider
            v-model="player.progress"
            :min="0"
            :max="player.currentTrackDuration"
            :interval="1"
            :drag-on-click="true"
            :duration="0"
            :dot-size="12"
            :height="2"
            :tooltip-formatter="formatTrackTime"
            :lazy="true"
            :silent="true"
          ></vue-slider>
        </div>
      </template>
      <template #controls>
        <div class="controls">
          <InterfaceLayout
            name="player.controls"
            :values="{ playing, fm: player.isPersonalFM }"
          >
            <template #track>
              <div class="playing">
                <div class="container" @click.stop>
                  <InterfaceLayout
                    name="player.track"
                    :values="{
                      title: currentTrack?.name,
                      artist: currentTrack?.ar?.[0]?.name,
                      liked: player.isCurrentTrackLiked,
                    }"
                    :actions="{ lyrics: toggleLyrics }"
                  >
                    <template #cover>
                      <div
                        class="cover-wrap"
                        :class="{ 'is-loading': player.playbackState.loading }"
                        :title="
                          player.playbackState.loading
                            ? player.loadingStage || '正在加载音源…'
                            : undefined
                        "
                        @click="handleCoverClick"
                      >
                        <img v-if="coverSrc" :src="coverSrc" loading="eager" />
                        <div v-else class="cover-fallback">♪</div>
                        <div
                          v-if="player.playbackState.loading"
                          class="cover-loading-overlay"
                        >
                          <span class="cover-spinner"></span>
                        </div>
                        <div
                          v-else
                          class="cover-hover-hint"
                          title="查看专辑 / 歌词"
                        >
                          <svg-icon icon-class="arrow-up" />
                        </div>
                      </div>
                    </template>
                    <template #metadata>
                      <div class="track-info" :title="audioSource">
                        <InterfaceLayout
                          name="player.metadata"
                          :values="{
                            title: currentTrack?.name,
                            subtitle: trackSubTitle,
                            artist: currentTrack?.ar?.[0]?.name,
                          }"
                        >
                          <template #heading>
                            <div class="title-row">
                              <InterfaceLayout
                                name="player.title"
                                :values="{
                                  title: currentTrack?.name,
                                  subtitle: trackSubTitle,
                                  quality: qualityBadgeLabel,
                                  loading: player.playbackState.loading,
                                }"
                              >
                                <template #name>
                                  <div
                                    :class="['name', { 'has-list': hasList() }]"
                                    :title="trackFullTitle"
                                    @click="handleTitleClick"
                                  >
                                    {{ currentTrack.name
                                    }}<span
                                      v-if="trackSubTitle"
                                      class="sub-title"
                                      >({{ trackSubTitle }})</span
                                    >
                                  </div>
                                </template>
                                <template #quality>
                                  <button
                                    v-if="qualityBadgeLabel"
                                    class="quality-pill"
                                    :class="{
                                      lx: isLxSource,
                                      unm: isUnmSource,
                                      local: isLocalSource,
                                      hires: isHiResSource,
                                    }"
                                    :title="qualityBadgeTooltip"
                                    @click="openQualityMenu"
                                  >
                                    {{ qualityBadgeLabel }}
                                  </button>
                                </template>
                                <template #loading>
                                  <span
                                    v-if="player.playbackState.loading"
                                    class="loading-pill"
                                    :title="
                                      player.loadingStage || '正在加载音源…'
                                    "
                                  >
                                    {{ loadingPillLabel }}
                                  </span>
                                </template>
                              </InterfaceLayout>
                            </div>
                          </template>
                          <template #subtitle>
                            <div class="sub-row">
                              <InterfaceLayout
                                name="player.subtitle"
                                :values="{
                                  artist: currentTrack?.ar?.[0]?.name,
                                  elapsed: formattedProgress,
                                  duration: formattedDuration,
                                }"
                              >
                                <template #artist>
                                  <div class="artist">
                                    <span
                                      v-for="(ar, index) in currentTrack.ar"
                                      :key="`${ar.id}-${index}`"
                                      @click="ar.id && goToArtist(ar.id)"
                                    >
                                      <span :class="{ ar: ar.id }">
                                        {{ ar.name }} </span><span
                                        v-if="
                                          index !== currentTrack.ar.length - 1
                                        "
                                        >,
                                      </span>
                                    </span>
                                  </div>
                                </template>
                                <template #time>
                                  <span
                                    v-if="
                                      settings.showPlayerTime !== false &&
                                      player.currentTrackDuration > 0
                                    "
                                    class="time-display"
                                  >
                                    {{ formattedProgress }} /
                                    {{ formattedDuration }}
                                  </span>
                                </template>
                              </InterfaceLayout>
                            </div>
                          </template>
                        </InterfaceLayout>
                      </div>
                    </template>
                    <template #like>
                      <div class="like-button">
                        <button-icon
                          :class="{ 'is-liked': player.isCurrentTrackLiked }"
                          :title="
                            player.isCurrentTrackLiked
                              ? $t('player.unlike')
                              : $t('player.like')
                          "
                          @click="likeATrack(player.currentTrack.id)"
                        >
                          <svg-icon
                            v-show="!player.isCurrentTrackLiked"
                            icon-class="heart"
                          ></svg-icon>
                          <svg-icon
                            v-show="player.isCurrentTrackLiked"
                            icon-class="heart-solid"
                          ></svg-icon>
                        </button-icon>
                      </div>
                    </template>
                  </InterfaceLayout>
                </div>
                <div class="blank"></div>
              </div>
            </template>
            <template #transport>
              <div class="middle-control-buttons">
                <div class="blank"></div>
                <div class="container" @click.stop>
                  <InterfaceLayout
                    name="player.transport"
                    :values="{
                      playing: player.playing,
                      fm: player.isPersonalFM,
                    }"
                    :actions="{
                      previous: () => !player.isPersonalFM && playPrevTrack(),
                      toggle: playOrPause,
                      next: playNextTrack,
                    }"
                  >
                    <template #previous>
                      <button-icon
                        v-show="!player.isPersonalFM"
                        class="prev-btn"
                        :title="$t('player.previous')"
                        @click="playPrevTrack"
                        ><svg-icon icon-class="previous"
                      /></button-icon>
                    </template>
                    <template #dislike>
                      <button-icon
                        v-show="player.isPersonalFM"
                        class="fm-trash-btn"
                        title="不喜欢"
                        @click="moveToFMTrash"
                        ><svg-icon icon-class="thumbs-down"
                      /></button-icon>
                    </template>
                    <template #toggle>
                      <button-icon
                        class="play"
                        :title="$t(playing ? 'player.pause' : 'player.play')"
                        @click="playOrPause"
                      >
                        <svg-icon :icon-class="playing ? 'pause' : 'play'"
                      /></button-icon>
                    </template>
                    <template #next>
                      <button-icon
                        class="next-btn"
                        :title="$t('player.next')"
                        @click="playNextTrack"
                        ><svg-icon icon-class="next"
                      /></button-icon>
                    </template>
                  </InterfaceLayout>
                </div>
                <div class="blank"></div>
              </div>
            </template>
            <template #tools>
              <div class="right-control-buttons">
                <div class="blank"></div>
                <div class="container" @click.stop>
                  <InterfaceLayout
                    name="player.tools"
                    :values="{
                      queueOpen: showQueueDrawer,
                      repeat: player.repeatMode,
                      shuffle: player.shuffle,
                      reversed: player.reversed,
                      fm: player.isPersonalFM,
                      volume,
                    }"
                    :actions="{
                      queue: goToNextTracksPage,
                      lyrics: toggleLyrics,
                      mute,
                      repeat: () => !player.isPersonalFM && switchRepeatMode(),
                      shuffle: () => !player.isPersonalFM && switchShuffle(),
                    }"
                  >
                    <template #sleep>
                      <button
                        class="sleep-pill"
                        :class="{ active: sleepTimer.mode !== 'off' }"
                        :title="sleepTimerTooltip"
                        @click="openSleepMenu"
                      >
                        <svg viewBox="0 0 24 24" class="sleep-icon">
                          <path
                            fill="currentColor"
                            d="M12 2a10 10 0 1 0 10 10A10 10 0 0 0 12 2zm0 18a8 8 0 1 1 8-8 8 8 0 0 1-8 8zm.5-13H11v6l5.2 3.1.8-1.2-4.5-2.7z"
                          />
                        </svg>
                        <span v-if="sleepTimerLabel" class="sleep-text">{{
                          sleepTimerLabel
                        }}</span>
                      </button>
                    </template>
                    <template #queue>
                      <button-icon
                        class="queue-btn"
                        :title="$t('player.nextUp')"
                        :class="{
                          active: showQueueDrawer || $route.name === 'next',
                          disabled: player.isPersonalFM,
                        }"
                        @click="goToNextTracksPage"
                        ><svg-icon icon-class="list"
                      /></button-icon>
                    </template>
                    <template #repeat>
                      <button-icon
                        class="repeat-btn"
                        :class="{
                          active: player.repeatMode !== 'off',
                          disabled: player.isPersonalFM,
                        }"
                        :title="
                          player.repeatMode === 'one'
                            ? $t('player.repeatTrack')
                            : $t('player.repeat')
                        "
                        @click="switchRepeatMode"
                      >
                        <svg-icon
                          v-show="player.repeatMode !== 'one'"
                          icon-class="repeat"
                        />
                        <svg-icon
                          v-show="player.repeatMode === 'one'"
                          icon-class="repeat-1"
                        />
                      </button-icon>
                    </template>
                    <template #shuffle>
                      <button-icon
                        class="shuffle-btn"
                        :class="{
                          active: player.shuffle,
                          disabled: player.isPersonalFM,
                        }"
                        :title="$t('player.shuffle')"
                        @click="switchShuffle"
                        ><svg-icon icon-class="shuffle"
                      /></button-icon>
                    </template>
                    <template #reverse>
                      <button-icon
                        v-if="settings.enableReversedMode"
                        class="reversed-btn"
                        :class="{
                          active: player.reversed,
                          disabled: player.isPersonalFM,
                        }"
                        :title="$t('player.reversed')"
                        @click="switchReversed"
                        ><svg-icon icon-class="sort-up"
                      /></button-icon>
                    </template>
                    <template #volume>
                      <div
                        class="volume-control"
                        title="悬停滚轮可微调音量"
                        @wheel.prevent="handleVolumeWheel"
                      >
                        <InterfaceLayout
                          name="player.volume"
                          :values="{ volume }"
                          :actions="{ mute }"
                        >
                          <template #mute>
                            <button-icon
                              :title="$t('player.mute')"
                              @click="mute"
                            >
                              <svg-icon
                                v-show="volume > 0.5"
                                icon-class="volume"
                              />
                              <svg-icon
                                v-show="volume === 0"
                                icon-class="volume-mute"
                              />
                              <svg-icon
                                v-show="volume <= 0.5 && volume !== 0"
                                icon-class="volume-half"
                              />
                            </button-icon>
                          </template>
                          <template #slider>
                            <div class="volume-bar">
                              <vue-slider
                                v-model="volume"
                                :min="0"
                                :max="1"
                                :interval="0.01"
                                :drag-on-click="true"
                                :duration="0"
                                tooltip="none"
                                :dot-size="12"
                              ></vue-slider>
                            </div>
                          </template>
                        </InterfaceLayout>
                      </div>
                    </template>
                    <template #desktopLyrics>
                      <button-icon
                        v-if="isDesktopApp"
                        class="desktop-lyric-btn"
                        :class="{ active: desktopLyricOn }"
                        :title="
                          desktopLyricOn ? '关闭桌面歌词' : '开启桌面歌词'
                        "
                        @click="toggleDesktopLyric"
                      >
                        <svg-icon icon-class="desktop-lyric" />
                      </button-icon>
                    </template>
                    <template #lyrics>
                      <button-icon
                        class="lyrics-button"
                        title="歌词"
                        style="margin-left: 12px"
                        @mousedown.left.prevent.stop="onLyricsBtnMouseDown"
                        @click.stop="onLyricsBtnClick"
                        ><svg-icon icon-class="arrow-up"
                      /></button-icon>
                    </template>
                  </InterfaceLayout>
                </div>
              </div>
            </template>
          </InterfaceLayout>
        </div>
      </template>
    </InterfaceLayout>

    <ContextMenu ref="qualityMenu">
      <div class="item" @click="selectQuality('auto')">
        {{ isAutoQualityActive ? '✓ ' : '' }}最高音质优先（自动）
      </div>
      <hr />
      <div
        v-for="opt in qualityOptions"
        :key="opt.value"
        class="item"
        @click="selectQuality(opt.value)"
      >
        {{ isQualityOptionActive(opt) ? '✓ ' : '' }}{{ opt.label }}
      </div>
    </ContextMenu>

    <ContextMenu ref="sleepMenu">
      <div class="item" @click="startSleepCountdown(15)">15 分钟后</div>
      <div class="item" @click="startSleepCountdown(30)">30 分钟后</div>
      <div class="item" @click="startSleepCountdown(45)">45 分钟后</div>
      <div class="item" @click="startSleepCountdown(60)">60 分钟后</div>
      <div class="item" @click="startSleepAfterTrack">播完当前歌曲</div>
      <hr />
      <div class="item" @click="toggleSleepAction">
        到期动作：{{
          sleepAction === 'exit' ? '退出应用' : '暂停播放'
        }}（点击切换）
      </div>
      <div
        v-if="sleepTimer.mode !== 'off'"
        class="item"
        @click="cancelSleepTimer"
      >
        取消定时
      </div>
    </ContextMenu>
  </div>
</template>

<script>
import InterfaceLayout from '@/extensions/interface/InterfaceLayout.vue';
import { mapState, mapMutations, mapActions } from 'vuex';
import '@/assets/css/slider.css';

import ButtonIcon from '@/components/ButtonIcon.vue';
import ContextMenu from '@/components/ContextMenu.vue';
import VueSlider from '@/components/VueSlider.vue';
import { goToListSource, hasListSource } from '@/utils/playList';
import { formatTrackTime, getTrackSubTitle } from '@/utils/common';
import {
  getTrackAvailableQualities,
  isAutoQualitySetting,
} from '@/utils/audioFormat';
import { isAndroidEnv } from '@/utils/mobile';
import { getPlatformAdapter } from '@/utils/platformAdapter';

export default {
  name: 'Player',
  components: {
    InterfaceLayout,
    ButtonIcon,
    ContextMenu,
    VueSlider,
  },
  data() {
    return {
      mouseDownTarget: null,
      suppressNextLyricsClick: false,
      suppressLyricsClickTimer: null,
      desktopLyricOn: false,
      sleepAction: 'pause',
    };
  },
  computed: {
    ...mapState([
      'player',
      'settings',
      'data',
      'showQueueDrawer',
      'sleepTimer',
    ]),
    currentTrack() {
      return this.player.currentTrack;
    },
    trackSubTitle() {
      return getTrackSubTitle(
        this.currentTrack,
        Boolean(this.settings?.subTitleDefault)
      );
    },
    trackFullTitle() {
      const name = this.currentTrack?.name || '';
      return this.trackSubTitle ? `${name} (${this.trackSubTitle})` : name;
    },
    coverSrc() {
      const pic = this.currentTrack?.al?.picUrl || '';
      if (!pic) return '';
      if (pic.startsWith('/')) return pic;
      return `${pic.replace(/^http:/, 'https:')}?param=128y128`;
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
        isAutoQualitySetting(this.settings.musicQuality) &&
        !this.activeTrackOverrideLevel
      );
    },
    qualityBadgeLabel() {
      const meta = this.player.audioSourceBadge;
      if (meta && meta.label) return meta.label;
      const q = String(this.settings.musicQuality || 'auto');
      const map = {
        auto: '自动',
        128000: '128K',
        192000: '192K',
        320000: '320K',
        flac: 'FLAC',
        999000: 'Hi-Res',
      };
      return map[q] || '自动';
    },
    isLxSource() {
      return (this.player.audioSourceBadge?.source || '').startsWith('lx:');
    },
    isUnmSource() {
      return (this.player.audioSourceBadge?.source || '').startsWith('unm:');
    },
    isLocalSource() {
      return this.player.audioSourceBadge?.source === 'local';
    },
    isHiResSource() {
      return ['FLAC', 'Hi-Res', 'LX·FLAC', 'LX·Hi-Res'].includes(
        this.qualityBadgeLabel
      );
    },
    loadingPillLabel() {
      const s = this.player.loadingStage || '';
      if (s.includes('LX')) return 'LX 解析中';
      if (s.includes('解灰')) return '解灰中';
      if (s.includes('缓冲')) return '缓冲中';
      if (s.includes('降级')) return '降级中';
      if (s.includes('音质')) return '切音质';
      return '加载中';
    },
    qualityBadgeTooltip() {
      const meta = this.player.audioSourceBadge;
      if (this.isLocalSource) {
        return meta?.detail || '本地音频文件';
      }
      if (meta?.detail) {
        return `${meta.detail}（点击切换目标音质）`;
      }
      return `点击切换音质（目标音质：${this.qualityBadgeLabel}）`;
    },
    formattedProgress() {
      return formatTrackTime(Math.floor(this.player.progress || 0)) || '0:00';
    },
    formattedDuration() {
      return (
        formatTrackTime(Math.floor(this.player.currentTrackDuration || 0)) ||
        '0:00'
      );
    },
    sleepTimerLabel() {
      if (this.sleepTimer.mode === 'afterTrack') return '播完本首';
      if (this.sleepTimer.mode === 'countdown') {
        const s = this.sleepTimer.remainingSec || 0;
        const m = Math.floor(s / 60);
        const r = String(s % 60).padStart(2, '0');
        return `${m}:${r}`;
      }
      return '';
    },
    sleepTimerTooltip() {
      if (this.sleepTimer.mode === 'off') return '睡眠定时';
      const act = this.sleepTimer.action === 'exit' ? '退出应用' : '暂停播放';
      return `睡眠定时中：${this.sleepTimerLabel}后${act}（点击调整）`;
    },
    volume: {
      get() {
        return this.player.volume;
      },
      set(value) {
        this.player.volume = value;
      },
    },
    playing() {
      return this.player.playbackState.playing;
    },
    audioSource() {
      return this.player.audioSourceDescription;
    },
    isDesktopApp() {
      return (
        (process.env.IS_ELECTRON === true || process.env.IS_TAURI === true) &&
        !isAndroidEnv()
      );
    },
  },
  mounted() {
    window.addEventListener('focus', this.refreshDesktopLyricState);
    this.refreshDesktopLyricState();
    // 由 Rust osd 窗口开关直接事件推送，消除 1.5s 后台 IPC 轮询
    const ipc = this.getIpc();
    this._unlistenOsdState = ipc?.on?.('osdStateChanged', (_, on) => {
      this.desktopLyricOn = on === true;
    });
  },
  beforeUnmount() {
    this._unlistenOsdState?.();
    this._unlistenOsdState = null;
    window.removeEventListener('focus', this.refreshDesktopLyricState);
    if (this.suppressLyricsClickTimer) {
      clearTimeout(this.suppressLyricsClickTimer);
      this.suppressLyricsClickTimer = null;
    }
  },
  methods: {
    ...mapMutations(['toggleLyrics']),
    ...mapActions(['showToast', 'likeATrack']),
    getIpc() {
      const adapter = getPlatformAdapter();
      return adapter.capabilities.hasIpc ? adapter.ipc : null;
    },
    refreshDesktopLyricState() {
      if (!this.isDesktopApp) return;
      const ipc = this.getIpc();
      if (!ipc?.invoke) return;
      ipc
        .invoke('osdIsOpen')
        .then(on => {
          this.desktopLyricOn = on === true;
        })
        .catch(() => {});
    },
    toggleDesktopLyric() {
      if (!this.isDesktopApp) return;
      const ipc = this.getIpc();
      if (!ipc?.send) return;
      // 乐观更新，避免等托盘/窗口回调
      this.desktopLyricOn = !this.desktopLyricOn;
      ipc.send('osdToggle');
      // 稍后与 Rust 真实状态对齐
      setTimeout(this.refreshDesktopLyricState, 300);
    },
    armSuppressNextLyricsClick() {
      this.suppressNextLyricsClick = true;
      if (this.suppressLyricsClickTimer) {
        clearTimeout(this.suppressLyricsClickTimer);
      }
      this.suppressLyricsClickTimer = setTimeout(() => {
        this.suppressNextLyricsClick = false;
        this.suppressLyricsClickTimer = null;
      }, 400);
    },
    consumeSuppressedLyricsClick() {
      if (!this.suppressNextLyricsClick) return false;
      this.suppressNextLyricsClick = false;
      if (this.suppressLyricsClickTimer) {
        clearTimeout(this.suppressLyricsClickTimer);
        this.suppressLyricsClickTimer = null;
      }
      return true;
    },
    onLyricsBtnMouseDown() {
      this.armSuppressNextLyricsClick();
      this.toggleLyrics();
    },
    onLyricsBtnClick() {
      if (this.consumeSuppressedLyricsClick()) return;
      this.toggleLyrics();
    },
    handleClick(event) {
      if (this.consumeSuppressedLyricsClick()) return;
      if (event.target == this.mouseDownTarget) {
        this.toggleLyrics();
      }
    },
    handleMouseDown(event) {
      this.mouseDownTarget = event.target;
      if (
        event.button === 0 &&
        !event.target?.closest?.('.container, .progress-bar, button, a, input')
      ) {
        this.armSuppressNextLyricsClick();
        this.toggleLyrics();
      }
    },
    playPrevTrack() {
      this.player.playPrevTrack();
    },
    playOrPause() {
      this.player.playOrPause();
    },
    playNextTrack() {
      this.player.playNextTrack();
    },
    goToNextTracksPage() {
      if (this.player.isPersonalFM) return;
      this.$store.commit('toggleQueueDrawer');
    },
    handleCoverClick() {
      if (!this.player.currentTrack?.al?.id) {
        this.toggleLyrics();
        return;
      }
      this.goToAlbum();
    },
    handleTitleClick() {
      if (this.hasList()) this.goToList();
    },
    openQualityMenu(e) {
      if (this.isLocalSource) return;
      this.$refs.qualityMenu.openMenu(e);
    },
    isQualityOptionActive(opt) {
      if (this.activeTrackOverrideLevel) {
        return this.activeTrackOverrideLevel === opt.level;
      }
      const actualLevel = String(
        this.player.audioSourceBadge?.level || ''
      ).toLowerCase();
      if (actualLevel) {
        if (
          opt.level === 'hires' &&
          ['hires', 'jymaster', 'sky', 'jyeffect'].includes(actualLevel)
        ) {
          return true;
        }
        return actualLevel === opt.level;
      }
      return String(this.settings.musicQuality) === opt.value;
    },
    selectQuality(value) {
      if (value === 'auto') {
        if (this.isAutoQualityActive) return;
        this.$store.commit('changeMusicQuality', 'auto');
        this.player.switchQuality(null);
        this.showToast('已切换为最高音质优先（自动匹配）');
        return;
      }
      const opt = this.qualityOptions.find(q => q.value === value);
      if (isAutoQualitySetting(this.settings.musicQuality)) {
        if (this.activeTrackOverrideLevel === opt?.level) return;
        this.player.switchQuality(value);
        this.showToast(
          `当前歌曲已切换至 ${opt?.label ?? value}（全局保持最高音质优先）`
        );
        return;
      }
      if (
        String(this.settings.musicQuality) === value &&
        !this.activeTrackOverrideLevel
      ) {
        return;
      }
      this.$store.commit('changeMusicQuality', value);
      this.player.switchQuality(null);
      this.showToast(`已切换至 ${opt?.label ?? value}`);
    },
    openSleepMenu(e) {
      this.$refs.sleepMenu.openMenu(e);
    },
    startSleepCountdown(minutes) {
      this.player.setSleepTimer(minutes, this.sleepAction);
      this.showToast(
        `已设定时：${minutes} 分钟后${
          this.sleepAction === 'exit' ? '退出应用' : '暂停播放'
        }`
      );
    },
    startSleepAfterTrack() {
      this.player.setSleepTimerAfterTrack(this.sleepAction);
      this.showToast(
        `已设定时：播完当前歌曲后${
          this.sleepAction === 'exit' ? '退出应用' : '暂停播放'
        }`
      );
    },
    toggleSleepAction() {
      this.sleepAction = this.sleepAction === 'pause' ? 'exit' : 'pause';
      if (this.sleepTimer.mode === 'countdown') {
        const leftMin = Math.max(
          1,
          Math.ceil((this.sleepTimer.remainingSec || 60) / 60)
        );
        this.player.setSleepTimer(leftMin, this.sleepAction);
      } else if (this.sleepTimer.mode === 'afterTrack') {
        this.player.setSleepTimerAfterTrack(this.sleepAction);
      }
    },
    cancelSleepTimer() {
      this.player.clearSleepTimer();
      this.showToast('已取消睡眠定时');
    },
    handleVolumeWheel(e) {
      const step = 0.05;
      const delta = e.deltaY < 0 ? step : -step;
      const next = Math.max(
        0,
        Math.min(1, Number((this.volume + delta).toFixed(2)))
      );
      this.volume = next;
    },
    formatTrackTime(value) {
      return formatTrackTime(value);
    },
    hasList() {
      return hasListSource();
    },
    goToList() {
      goToListSource();
    },
    goToAlbum() {
      if (this.player.currentTrack.al.id === 0) return;
      this.$router.push({ path: '/album/' + this.player.currentTrack.al.id });
    },
    goToArtist(id) {
      this.$router.push({ path: '/artist/' + id });
    },
    moveToFMTrash() {
      this.player.moveToFMTrash();
    },
    switchRepeatMode() {
      this.player.switchRepeatMode();
    },
    switchShuffle() {
      this.player.switchShuffle();
    },
    switchReversed() {
      this.player.switchReversed();
    },
    mute() {
      this.player.mute();
    },
  },
};
</script>

<style lang="scss" scoped>
.player {
  position: fixed;
  bottom: 0;
  right: 0;
  left: 0;
  display: flex;
  flex-direction: column;
  justify-content: center;
  height: 56px;
  box-sizing: border-box;
  background-color: var(--color-navbar-bg);
  border-top: 1px solid rgba(128, 128, 128, 0.08);
  z-index: 100;
}

.progress-bar {
  position: absolute;
  top: -7px;
  left: 0;
  right: 0;
  margin: 0;
  width: 100%;
  z-index: 2;
  &.nyancat {
    top: -10px;
  }
}

.controls {
  display: grid;
  grid-template-columns: repeat(3, 1fr);
  align-items: center;
  height: 100%;
  padding: {
    right: 10vw;
    left: 10vw;
  }
}

@media (max-width: 1336px) {
  .controls {
    padding: 0 5vw;
  }
}

.blank {
  flex-grow: 1;
}

.playing {
  display: flex;
  min-width: 0;
  overflow: hidden;
}

.playing .container {
  display: flex;
  align-items: center;
  min-width: 0;
  max-width: 100%;
  .cover-wrap {
    position: relative;
    height: 40px;
    width: 40px;
    flex-shrink: 0;
    border-radius: 5px;
    overflow: hidden;
    cursor: pointer;
    box-shadow: 0 4px 8px -2px rgba(0, 0, 0, 0.16);

    img,
    .cover-fallback {
      height: 40px;
      width: 40px;
      object-fit: cover;
      user-select: none;
      display: block;
    }
    .cover-fallback {
      display: flex;
      align-items: center;
      justify-content: center;
      background: var(--color-secondary-bg);
      color: var(--color-text);
      opacity: 0.6;
      font-size: 18px;
    }
    .cover-loading-overlay {
      position: absolute;
      inset: 0;
      display: flex;
      align-items: center;
      justify-content: center;
      background: rgba(0, 0, 0, 0.48);
      backdrop-filter: blur(2px);
      z-index: 2;
    }
    .cover-spinner {
      width: 18px;
      height: 18px;
      border-radius: 50%;
      border: 2px solid rgba(255, 255, 255, 0.28);
      border-top-color: #fff;
      animation: player-cover-spin 0.72s linear infinite;
    }
    .cover-hover-hint {
      position: absolute;
      inset: 0;
      display: flex;
      align-items: center;
      justify-content: center;
      background: rgba(0, 0, 0, 0.42);
      color: #fff;
      opacity: 0;
      transition: opacity 0.18s ease;
      .svg-icon {
        width: 16px;
        height: 16px;
      }
    }
    &:hover .cover-hover-hint {
      opacity: 1;
    }
  }
  .track-info {
    height: 40px;
    margin-left: 12px;
    display: flex;
    flex-direction: column;
    justify-content: center;
    min-width: 0;

    .title-row {
      display: flex;
      align-items: center;
      gap: 6px;
      margin-bottom: 2px;
      min-width: 0;
    }
    .quality-pill {
      flex-shrink: 0;
      font-size: 10px;
      font-weight: 700;
      line-height: 1;
      padding: 3px 6px;
      border-radius: 5px;
      background: var(--color-secondary-bg-for-transparent);
      color: var(--color-text);
      opacity: 0.78;
      transition:
        opacity 0.15s ease,
        background-color 0.15s ease,
        color 0.15s ease;
      &:hover {
        opacity: 1;
        background: var(--color-primary-bg-for-transparent);
        color: var(--color-primary);
      }
      &.hires {
        background: rgba(217, 154, 38, 0.18);
        color: #d99a26;
      }
      &.lx {
        background: rgba(124, 58, 237, 0.16);
        color: #8b5cf6;
      }
      &.unm {
        background: rgba(16, 185, 129, 0.16);
        color: #10b981;
      }
      &.local {
        background: rgba(51, 94, 234, 0.16);
        color: var(--color-primary);
        cursor: default;
      }
    }
    .loading-pill {
      flex-shrink: 0;
      font-size: 10px;
      font-weight: 600;
      line-height: 1;
      padding: 3px 6px;
      border-radius: 5px;
      background: rgba(51, 94, 234, 0.16);
      color: var(--color-primary);
      animation: player-loading-pulse 1.2s ease-in-out infinite;
    }
    .sub-row {
      display: flex;
      align-items: center;
      gap: 6px;
      min-width: 0;
    }
    .time-display {
      flex-shrink: 0;
      font-size: 11px;
      opacity: 0.58;
      color: var(--color-text);
      font-variant-numeric: tabular-nums;
      &::before {
        content: '·';
        margin-right: 6px;
        opacity: 0.7;
      }
    }
    .name {
      min-width: 0;
      font-weight: 600;
      font-size: 15px;
      line-height: 1.25;
      opacity: 0.88;
      color: var(--color-text);
      white-space: nowrap;
      overflow: hidden;
      text-overflow: ellipsis;
      .sub-title {
        font-weight: 500;
        opacity: 0.64;
        margin-left: 4px;
      }
    }
    .has-list {
      cursor: pointer;
      &:hover {
        text-decoration: underline;
      }
    }
    .artist {
      min-width: 0;
      font-size: 12px;
      opacity: 0.58;
      color: var(--color-text);
      display: -webkit-box;
      -webkit-box-orient: vertical;
      -webkit-line-clamp: 1;
      overflow: hidden;
      word-break: break-all;
      span.ar {
        cursor: pointer;
        &:hover {
          text-decoration: underline;
        }
      }
    }
  }
}

.middle-control-buttons {
  display: flex;
}

.middle-control-buttons .container {
  flex: 1;
  display: flex;
  justify-content: center;
  align-items: center;
  padding: 0 8px;
  .button-icon {
    margin: 0 8px;
  }
  .play {
    height: 38px;
    width: 38px;
    .svg-icon {
      width: 22px;
      height: 22px;
    }
  }
}

.right-control-buttons {
  display: flex;
}

.right-control-buttons .container {
  display: flex;
  justify-content: flex-end;
  align-items: center;
  .expand {
    margin-left: 24px;
    .svg-icon {
      height: 24px;
      width: 24px;
    }
  }
  .active .svg-icon {
    color: var(--color-primary);
  }
  .sleep-pill {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 5px 7px;
    margin-right: 4px;
    border-radius: 8px;
    color: var(--color-text);
    opacity: 0.72;
    font-size: 12px;
    font-weight: 600;
    font-variant-numeric: tabular-nums;
    transition:
      opacity 0.15s ease,
      background-color 0.15s ease,
      color 0.15s ease;

    .sleep-icon {
      width: 16px;
      height: 16px;
    }
    &:hover {
      opacity: 1;
      background: var(--color-secondary-bg-for-transparent);
    }
    &.active {
      opacity: 1;
      color: var(--color-primary);
      background: var(--color-primary-bg-for-transparent);
    }
  }
  .volume-control {
    margin-left: 4px;
    display: flex;
    align-items: center;
    .volume-bar {
      width: 84px;
    }
  }
}

.like-button {
  flex-shrink: 0;
  margin-left: 12px;
  .is-liked :deep(.svg-icon) {
    animation: player-heart-pop 0.22s cubic-bezier(0.22, 1, 0.36, 1);
  }
}

@keyframes player-heart-pop {
  0% {
    transform: scale(0.85);
  }
  55% {
    transform: scale(1.24);
  }
  100% {
    transform: scale(1);
  }
}

.button-icon.disabled {
  cursor: default;
  opacity: 0.38;
  &:hover {
    background: none;
  }
  &:active {
    transform: unset;
  }
}
@keyframes player-cover-spin {
  to {
    transform: rotate(360deg);
  }
}

@keyframes player-loading-pulse {
  0%,
  100% {
    opacity: 0.62;
  }
  50% {
    opacity: 1;
  }
}
</style>
