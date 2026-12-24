<template>
  <div
    class="lyrics-page desktop-sheet"
    :class="{
      'no-lyric': !lyricLoading && noLyric && rightPanel !== 'comments',
      'no-layout-transition': !layoutTransitionEnabled,
      'has-lyrics-bg': settings.lyricsBackground !== false,
      'is-closed': sheetState === 'closed',
      'is-standby': sheetState === 'standby',
      'is-opening': sheetState === 'opening',
      'is-open': sheetState === 'open',
      'is-closing': sheetState === 'closing',
    }"
    :data-theme="theme"
    @transitionend.self="onSheetTransitionEnd"
  >
    <InterfaceLayout
      name="player.page"
      :values="{
        playing: player.playing,
        title: currentTrack?.name,
        panel: rightPanel,
        hasLyrics: !noLyric,
      }"
      :actions="{
        toggle: playOrPause,
        comments: toggleComments,
        close: toggleLyrics,
      }"
    >
      <template #background>
        <div
          v-if="
            settings.lyricsBackground === 'blur' ||
            settings.lyricsBackground === 'dynamic'
          "
          class="lyrics-background-stack"
        >
          <div
            v-if="bgLayerA"
            class="lyrics-background"
            :class="{
              'is-preblurred': bgLayerAPreblurred,
              'dynamic-background': settings.lyricsBackground === 'dynamic',
              'is-paused':
                !player.playing || sheetState !== 'open' || sheetAnimating,
              'is-visible': activeBgLayer === 'a',
            }"
          >
            <template v-if="bgLayerAPreblurred">
              <img class="bg-base" :src="bgLayerA" alt="" decoding="async" />
              <template
                v-if="settings.lyricsBackground === 'dynamic' && bgOrbA"
              >
                <img
                  class="top-right bg-orb"
                  :src="bgOrbA"
                  alt=""
                  decoding="async"
                />
                <img
                  class="bottom-left bg-orb"
                  :src="bgOrbA"
                  alt=""
                  decoding="async"
                />
              </template>
            </template>
            <template v-else>
              <div
                class="top-right"
                :style="{
                  backgroundImage: bgLayerA ? `url(${bgLayerA})` : 'none',
                }"
              />
              <div
                class="bottom-left"
                :style="{
                  backgroundImage: bgLayerA ? `url(${bgLayerA})` : 'none',
                }"
              />
            </template>
          </div>
          <div
            v-if="bgLayerB"
            class="lyrics-background"
            :class="{
              'is-preblurred': bgLayerBPreblurred,
              'dynamic-background': settings.lyricsBackground === 'dynamic',
              'is-paused':
                !player.playing || sheetState !== 'open' || sheetAnimating,
              'is-visible': activeBgLayer === 'b',
            }"
          >
            <template v-if="bgLayerBPreblurred">
              <img class="bg-base" :src="bgLayerB" alt="" decoding="async" />
              <template
                v-if="settings.lyricsBackground === 'dynamic' && bgOrbB"
              >
                <img
                  class="top-right bg-orb"
                  :src="bgOrbB"
                  alt=""
                  decoding="async"
                />
                <img
                  class="bottom-left bg-orb"
                  :src="bgOrbB"
                  alt=""
                  decoding="async"
                />
              </template>
            </template>
            <template v-else>
              <div
                class="top-right"
                :style="{ backgroundImage: `url(${bgLayerB})` }"
              />
              <div
                class="bottom-left"
                :style="{ backgroundImage: `url(${bgLayerB})` }"
              />
            </template>
          </div>
        </div>
      </template>
      <template #gradient>
        <div
          v-if="settings.lyricsBackground === true"
          class="gradient-background"
          :style="{ background }"
        ></div>
      </template>
      <template #nowPlaying>
        <div class="left-side">
          <div>
            <InterfaceLayout
              name="player.cover"
              :values="{ title: currentTrack?.name, loading: player.loading }"
            >
              <template #clock>
                <div v-if="settings.showLyricsTime" class="date">
                  {{ date }}
                </div>
              </template>
              <template #cover>
                <div class="cover">
                  <PluginSlot
                    v-if="customCover"
                    name="player.cover"
                    platform="desktop"
                    :visible="showLyrics"
                  />
                  <div
                    v-else
                    class="cover-container"
                    :style="
                      thumbImageUrl
                        ? { backgroundImage: `url(${thumbImageUrl})` }
                        : {}
                    "
                  >
                    <img
                      v-if="imageUrl"
                      :src="imageUrl"
                      loading="eager"
                      decoding="async"
                    />
                    <div
                      v-if="player.loading"
                      class="lyrics-cover-loading"
                      :title="player.loadingStage || '正在加载音源…'"
                    >
                      <span class="lyrics-cover-spinner"></span>
                      <span class="lyrics-cover-loading-text">{{
                        player.loadingStage || '正在加载…'
                      }}</span>
                    </div>
                    <div
                      class="shadow"
                      :class="{ 'is-preblurred': Boolean(shadowBlurredUrl) }"
                      :style="{
                        backgroundImage: shadowBlurredUrl
                          ? `url(${shadowBlurredUrl})`
                          : thumbImageUrl
                            ? `url(${thumbImageUrl})`
                            : 'none',
                      }"
                    ></div>
                  </div>
                </div>
              </template>
              <template #controls>
                <div class="controls">
                  <InterfaceLayout
                    name="player.details"
                    :values="{
                      playing: player.playing,
                      title: currentTrack?.name,
                    }"
                    :actions="{ toggle: playOrPause }"
                  >
                    <template #heading>
                      <div class="top-part">
                        <InterfaceLayout
                          name="player.heading"
                          :values="{
                            title: currentTrack?.name,
                            artist: artist?.name,
                            album: album.name,
                          }"
                        >
                          <template #info>
                            <div class="track-info">
                              <InterfaceLayout
                                name="player.info"
                                :values="{
                                  title: currentTrack?.name,
                                  artist: artist?.name,
                                  album: album.name,
                                }"
                              >
                                <template #title>
                                  <div class="title" :title="currentTrack.name">
                                    <router-link
                                      v-if="hasList()"
                                      :to="`${getListPath()}`"
                                      @click="toggleLyrics"
                                      >{{ currentTrack.name }}
                                    </router-link>
                                    <span v-else>
                                      {{ currentTrack.name }}
                                    </span>
                                  </div>
                                </template>
                                <template #byline>
                                  <div class="subtitle">
                                    <InterfaceLayout
                                      name="player.byline"
                                      :values="{
                                        artist: artist?.name,
                                        album: album.name,
                                      }"
                                    >
                                      <template #artist>
                                        <router-link
                                          v-if="artist.id !== 0"
                                          :to="`/artist/${artist.id}`"
                                          @click="toggleLyrics"
                                          >{{ artist.name }}
                                        </router-link>
                                        <span v-else>
                                          {{ artist.name }}
                                        </span>
                                      </template>
                                      <template #album>
                                        <span v-if="album.id !== 0">
                                          -
                                          <router-link
                                            :to="`/album/${album.id}`"
                                            :title="album.name"
                                            @click="toggleLyrics"
                                            >{{ album.name }}
                                          </router-link>
                                        </span>
                                      </template>
                                    </InterfaceLayout>
                                  </div>
                                </template>
                              </InterfaceLayout>
                            </div>
                          </template>
                          <template #extras>
                            <div class="top-right">
                              <InterfaceLayout
                                name="player.extras"
                                :values="{
                                  liked: player.isCurrentTrackLiked,
                                  volume,
                                }"
                                :actions="{ mute }"
                              >
                                <template #volume>
                                  <div class="volume-control">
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
                                            v-show="
                                              volume <= 0.5 && volume !== 0
                                            "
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
                                <template #library>
                                  <div class="buttons">
                                    <InterfaceLayout
                                      name="player.library"
                                      :values="{
                                        liked: player.isCurrentTrackLiked,
                                      }"
                                    >
                                      <template #like>
                                        <button-icon
                                          class="lyrics-like-btn"
                                          :class="{
                                            'is-liked':
                                              player.isCurrentTrackLiked,
                                          }"
                                          :title="$t('player.like')"
                                          @click="
                                            likeATrack(player.currentTrack.id)
                                          "
                                        >
                                          <svg-icon
                                            :icon-class="
                                              player.isCurrentTrackLiked
                                                ? 'heart-solid'
                                                : 'heart'
                                            "
                                          />
                                        </button-icon>
                                      </template>
                                      <template #add>
                                        <button-icon
                                          :title="
                                            $t('contextMenu.addToPlaylist')
                                          "
                                          @click="addToPlaylist"
                                        >
                                          <svg-icon icon-class="plus" />
                                        </button-icon>
                                      </template>
                                    </InterfaceLayout>
                                  </div>
                                </template>
                              </InterfaceLayout>
                            </div>
                          </template>
                        </InterfaceLayout>
                      </div>
                    </template>
                    <template #progress>
                      <PluginSlot
                        v-if="customProgress"
                        name="player.progress"
                        platform="desktop"
                        :visible="showLyrics"
                      />
                      <div v-else class="progress-bar">
                        <InterfaceLayout
                          name="player.progress"
                          :values="{
                            elapsed: formatTrackTime(displayProgress) || '0:00',
                            duration: formatTrackTime(
                              player.currentTrackDuration
                            ),
                          }"
                        >
                          <template #elapsed>
                            <span>{{
                              formatTrackTime(displayProgress) || '0:00'
                            }}</span>
                          </template>
                          <template #slider>
                            <div class="slider">
                              <vue-slider
                                v-model="displayProgress"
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
                          <template #duration>
                            <span>{{
                              formatTrackTime(player.currentTrackDuration)
                            }}</span>
                          </template>
                        </InterfaceLayout>
                      </div>
                    </template>
                    <template #media>
                      <div class="media-controls">
                        <InterfaceLayout
                          name="player.media"
                          :values="{
                            playing: player.playing,
                            shuffle: player.shuffle,
                            repeat: player.repeatMode,
                            panel: rightPanel,
                            quality: qualityLabel,
                            fm: player.isPersonalFM,
                          }"
                          :actions="{
                            comments: toggleComments,
                            repeat: () =>
                              !player.isPersonalFM && switchRepeatMode(),
                            shuffle: () =>
                              !player.isPersonalFM && switchShuffle(),
                          }"
                        >
                          <template #repeat>
                            <button-icon
                              v-show="!player.isPersonalFM"
                              :title="
                                player.repeatMode === 'one'
                                  ? $t('player.repeatTrack')
                                  : $t('player.repeat')
                              "
                              :class="{ active: player.repeatMode !== 'off' }"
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
                          <template #transport>
                            <div class="middle">
                              <InterfaceLayout
                                name="player.transport"
                                :values="{
                                  playing: player.playing,
                                  fm: player.isPersonalFM,
                                }"
                                :actions="{
                                  previous: () =>
                                    !player.isPersonalFM && playPrevTrack(),
                                  toggle: playOrPause,
                                  next: playNextTrack,
                                }"
                              >
                                <template #previous>
                                  <button-icon
                                    v-show="!player.isPersonalFM"
                                    :title="$t('player.previous')"
                                    @click="playPrevTrack"
                                  >
                                    <svg-icon icon-class="previous" />
                                  </button-icon>
                                </template>
                                <template #dislike>
                                  <button-icon
                                    v-show="player.isPersonalFM"
                                    title="不喜欢"
                                    @click="moveToFMTrash"
                                  >
                                    <svg-icon icon-class="thumbs-down" />
                                  </button-icon>
                                </template>
                                <template #toggle>
                                  <button-icon
                                    id="play"
                                    :title="
                                      $t(
                                        player.playing
                                          ? 'player.pause'
                                          : 'player.play'
                                      )
                                    "
                                    @click="playOrPause"
                                  >
                                    <svg-icon
                                      :icon-class="
                                        player.playing ? 'pause' : 'play'
                                      "
                                    />
                                  </button-icon>
                                </template>
                                <template #next>
                                  <button-icon
                                    :title="$t('player.next')"
                                    @click="playNextTrack"
                                  >
                                    <svg-icon icon-class="next" />
                                  </button-icon>
                                </template>
                              </InterfaceLayout>
                            </div>
                          </template>
                          <template #shuffle>
                            <button-icon
                              v-show="!player.isPersonalFM"
                              :title="$t('player.shuffle')"
                              :class="{ active: player.shuffle }"
                              @click="switchShuffle"
                            >
                              <svg-icon icon-class="shuffle" />
                            </button-icon>
                          </template>
                          <template #quality>
                            <button-icon
                              :title="qualityTooltip"
                              @click="openQualityMenu"
                            >
                              <span class="lyric-switch-icon quality-badge">{{
                                qualityLabel
                              }}</span>
                            </button-icon>
                          </template>
                          <template #comments>
                            <button-icon
                              class="desktop-comment-btn"
                              :title="
                                rightPanel === 'comments'
                                  ? '切换到歌词'
                                  : '切换到评论'
                              "
                              :class="{ active: rightPanel === 'comments' }"
                              @click="toggleComments"
                            >
                              <span class="lyric-switch-icon">{{
                                rightPanel === 'comments' ? '词' : '评'
                              }}</span>
                            </button-icon>
                          </template>
                          <template #translation>
                            <button-icon
                              v-show="
                                isShowLyricTypeSwitch &&
                                $store.state.settings.showLyricsTranslation &&
                                lyricType === 'translation'
                              "
                              :title="$t('player.translationLyric')"
                              @click="switchLyricType"
                            >
                              <span class="lyric-switch-icon">译</span>
                            </button-icon>
                          </template>
                          <template #romanization>
                            <button-icon
                              v-show="
                                isShowLyricTypeSwitch &&
                                $store.state.settings.showLyricsTranslation &&
                                lyricType === 'romanization'
                              "
                              :title="$t('player.PronunciationLyric')"
                              @click="switchLyricType"
                            >
                              <span class="lyric-switch-icon">音</span>
                            </button-icon>
                          </template>
                        </InterfaceLayout>
                      </div>
                    </template>
                  </InterfaceLayout>
                  <ContextMenu ref="qualityMenu">
                    <div class="item" @click="setQuality('auto')">
                      最高音质优先（自动）
                      <span v-if="isAutoQualityActive" style="margin-left: auto"
                        >✓</span
                      >
                    </div>
                    <hr />
                    <div
                      v-for="q in qualityOptions"
                      :key="q.value"
                      class="item"
                      @click="setQuality(q.value)"
                    >
                      {{ q.label }}
                      <span
                        v-if="isQualityOptionActive(q)"
                        style="margin-left: auto"
                        >✓</span
                      >
                    </div>
                  </ContextMenu>
                </div>
              </template>
            </InterfaceLayout>
          </div>
        </div>
      </template>
      <template #panel>
        <div class="right-side">
          <InterfaceLayout
            name="player.panel"
            :values="{
              panel: rightPanel,
              hasLyrics: !noLyric,
              scrolling: isUserScrollingLyrics,
            }"
            :actions="{ resume: resumeAutoScroll, comments: toggleComments }"
          >
            <template #lyrics>
              <PluginSlot
                v-if="customLyrics"
                name="player.lyrics"
                platform="desktop"
                :visible="showLyrics && rightPanel === 'lyrics'"
              />
              <transition
                v-else
                :name="layoutTransitionEnabled ? 'slide-fade' : ''"
                @enter="onLyricsPanelEnter"
              >
                <div
                  v-show="rightPanel === 'lyrics' && (!noLyric || lyricLoading)"
                  ref="lyricsContainer"
                  class="lyrics-container"
                  :style="lyricFontSize"
                  @wheel.passive="onUserLyricScroll"
                  @touchmove.passive="onUserLyricScroll"
                >
                  <div id="line-1" class="line"></div>
                  <div
                    v-for="(line, index) in lyricToShow"
                    :id="`line${index}`"
                    :key="index"
                    v-memo="[
                      highlightLyricIndex === index,
                      settings.showLyricsTranslation,
                      lyricType,
                      line,
                    ]"
                    class="line"
                    :class="{
                      highlight: highlightLyricIndex === index,
                    }"
                    @click="clickLyricLine(line.time)"
                    @dblclick="clickLyricLine(line.time, true)"
                  >
                    <div class="content">
                      <InterfaceLayout
                        name="lyrics.line"
                        :values="{
                          text: line.content,
                          active: highlightLyricIndex === index,
                          translation: settings.showLyricsTranslation
                            ? line[lyricType]
                            : '',
                        }"
                      >
                        <template #original>
                          <span
                            v-if="
                              highlightLyricIndex === index &&
                              line.words &&
                              line.words.length
                            "
                            class="yrc-line"
                            @click.right="openLyricMenu($event, line, 0)"
                          >
                            <span
                              v-for="(w, wi) in line.words"
                              :key="wi"
                              class="yrc-word"
                              >{{ w.txt }}</span
                            >
                          </span>
                          <span
                            v-else-if="line.content"
                            @click.right="openLyricMenu($event, line, 0)"
                            >{{ line.content }}</span
                          >
                        </template>
                        <template #break>
                          <br />
                        </template>
                        <template #translation>
                          <span
                            v-if="
                              line[lyricType] &&
                              $store.state.settings.showLyricsTranslation
                            "
                            class="translation"
                            @click.right="openLyricMenu($event, line, 1)"
                            >{{ line[lyricType] }}</span
                          >
                        </template>
                      </InterfaceLayout>
                    </div>
                  </div>
                  <ContextMenu v-if="!noLyric" ref="lyricMenu">
                    <div class="item" @click="copyLyric(false)">{{
                      $t('contextMenu.copyLyric')
                    }}</div>
                    <div
                      v-if="
                        rightClickLyric &&
                        rightClickLyric.contents[1] &&
                        $store.state.settings.showLyricsTranslation
                      "
                      class="item"
                      @click="copyLyric(true)"
                      >{{ $t('contextMenu.copyLyricWithTranslation') }}</div
                    >
                  </ContextMenu>
                </div>
              </transition>
            </template>
            <template #resume>
              <transition name="back-pill-fade">
                <button
                  v-show="
                    isUserScrollingLyrics &&
                    !lyricLoading &&
                    !noLyric &&
                    rightPanel === 'lyrics'
                  "
                  class="back-to-current-btn"
                  aria-label="回到当前歌词"
                  title="回到当前歌词"
                  @click="resumeAutoScroll"
                >
                  <svg-icon icon-class="arrow-up" />
                </button>
              </transition>
            </template>
            <template #comments>
              <transition :name="layoutTransitionEnabled ? 'slide-fade' : ''">
                <div
                  v-show="rightPanel === 'comments'"
                  class="comments-container"
                >
                  <InterfaceLayout
                    name="player.comments"
                    :values="{ count: commentTotal, loading: commentsLoading }"
                  >
                    <template #heading>
                      <div class="comments-head">
                        评论<span v-if="commentTotal">
                          ({{ $filters.formatPlayCount(commentTotal) }})</span
                        >
                        <div class="sort-tabs">
                          <a
                            v-for="s in sortOptions"
                            :key="s.value"
                            class="sort-tab"
                            :class="{ active: commentSortType === s.value }"
                            @click="changeSort(s.value)"
                            >{{ s.label }}</a
                          >
                        </div>
                      </div>
                    </template>
                    <template #list>
                      <div class="comments-list">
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
                            >{{
                              floorOf(c).open
                                ? '收起回复'
                                : `共 ${c.replyCount} 条回复 >`
                            }}</div
                          >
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
                            <a
                              v-if="floorOf(c).hasMore && !floorOf(c).loading"
                              class="more-replies"
                              @click="loadFloor(c)"
                              >更多回复</a
                            >
                            <span v-if="floorOf(c).loading" class="more-replies"
                              >加载中...</span
                            >
                          </div>
                        </CommentItem>
                        <CommentPageEnd
                          v-if="
                            rightPanel === 'comments' &&
                            showLyrics &&
                            hasMoreComments &&
                            !commentsLoading &&
                            !commentLoadFailed
                          "
                          @load="loadComments"
                        />
                        <button
                          v-if="commentLoadFailed"
                          class="load-more"
                          @click="loadComments"
                          >重新加载评论</button
                        >
                        <div v-if="commentsLoading" class="list-hint"
                          >加载中...</div
                        >
                        <div
                          v-if="
                            !commentsLoading &&
                            !commentLoadFailed &&
                            !comments.length
                          "
                          class="list-hint"
                          >暂无评论</div
                        >
                      </div>
                    </template>
                    <template #composer>
                      <div class="comment-input-bar">
                        <div v-if="replyTo" class="replying-tip">
                          回复 @{{ replyTo.user.nickname }}
                          <a @click="cancelReply">取消</a>
                        </div>
                        <div class="row">
                          <input
                            v-model="commentInput"
                            type="text"
                            maxlength="140"
                            :placeholder="
                              replyTo
                                ? `回复 @${replyTo.user.nickname}：`
                                : '随乐而起，有感而发'
                            "
                            @keyup.enter="submitComment"
                            @keydown.stop
                          />
                          <button
                            :disabled="!commentInput.trim() || commentPosting"
                            @click="submitComment"
                            >发送</button
                          >
                        </div>
                      </div>
                    </template>
                  </InterfaceLayout>
                </div>
              </transition>
            </template>
          </InterfaceLayout>
        </div>
      </template>
    </InterfaceLayout>
    <div
      class="close-button"
      @mousedown.left.prevent.stop="onCloseBtnMouseDown"
      @click="onCloseBtnClick"
    >
      <button>
        <svg-icon icon-class="arrow-down" />
      </button>
    </div>
    <div
      class="close-button"
      style="left: 24px"
      @click.stop="fullscreen"
      @dblclick.stop.prevent
    >
      <button>
        <svg-icon
          :icon-class="isFullscreen ? 'fullscreen-exit' : 'fullscreen'"
        />
      </button>
    </div>
  </div>
</template>

<script>
import InterfaceLayout from '@/extensions/interface/InterfaceLayout.vue';
// The lyrics page of Apple Music is so gorgeous, so I copy the design.
// Some of the codes are from https://github.com/sl1673495/vue-netease-music

import { mapState, mapMutations, mapActions } from 'vuex';
import VueSlider from '@/components/VueSlider.vue';
import ContextMenu from '@/components/ContextMenu.vue';
import { formatTrackTime } from '@/utils/common';
import {
  getTrackAvailableQualities,
  isAutoQualitySetting,
} from '@/utils/audioFormat';
import { LyricsReader } from '@/playback/client/lyrics';
import {
  getMusicCommentsNew,
  getCommentFloor,
  likeComment,
  postComment,
} from '@/api/comment';
import {
  activeLyricIndex,
  createLyricProgress,
  copyLyric,
} from '@/utils/lyrics';
import {
  fullscreenState,
  initFullscreenSync,
  toggleFullscreen as toggleAppFullscreen,
} from '@/utils/fullscreen';
import ButtonIcon from '@/components/ButtonIcon.vue';
import PluginSlot from '@/extensions/PluginSlot.vue';
import { extensionManager } from '@/extensions/manager';
import CommentItem from '@/components/CommentItem.vue';
import CommentPageEnd from '@/components/CommentPageEnd.vue';
import { extractCoverGradient } from '@/utils/coverPalette';
import { isAccountLoggedIn } from '@/utils/auth';
import { hasListSource, getListSourcePath } from '@/utils/playList';
import { isLocalTrackId } from '@/playback/trackId';
import { getBlurredImage, peekBlurredImage } from '@/utils/blurImage';
import locale from '@/locale';

const USER_SCROLL_RESUME_MS = 4500;

function hasDesktopView(slot) {
  return extensionManager.resolveSlot('desktop', slot).mode === 'plugin';
}

export default {
  name: 'Lyrics',
  components: {
    InterfaceLayout,
    PluginSlot,
    VueSlider,
    ButtonIcon,
    ContextMenu,
    CommentItem,
    CommentPageEnd,
  },
  data() {
    return {
      lyricsReader: new LyricsReader(),
      layoutTransitionEnabled: false,
      layoutTransitionTimer: null,
      openWorkTimer: null,
      sheetState: 'closed',
      sheetAnimating: false,
      sheetTimer: null,
      standbyTimer: null,
      sheetRaf: 0,
      sheetRaf2: 0,
      frozenProgress: 0,
      lastScrolledLyricKey: '',
      suppressNextCloseClick: false,
      suppressCloseClickTimer: null,
      highlightLyricIndex: -1,
      isUserScrollingLyrics: false,
      userScrollTimer: null,
      minimize: true,
      background: '',
      bgLayerA: '',
      bgLayerB: '',
      bgOrbA: '',
      bgOrbB: '',
      bgLayerAPreblurred: false,
      bgLayerBPreblurred: false,
      shadowBlurredUrl: '',
      blurRequestSeq: 0,
      isDarkTheme: false,
      activeBgLayer: 'a',
      bgCleanupTimer: null,
      lastCoverColorUrl: '',
      date: this.formatTime(new Date()),
      rightClickLyric: null,
      // 右侧面板：歌词 / 评论
      rightPanel: 'lyrics',
      comments: [],
      commentTotal: 0,
      commentPageNo: 1,
      commentCursor: '',
      commentSortType: 2, // 1 推荐 / 2 热度 / 3 时间
      hasMoreComments: false,
      commentLoadFailed: false,
      commentRequest: null,
      commentRequestSeq: 0,
      floorState: {}, // commentId -> { open, list, hasMore, time, loading }
      replyTo: null,
      commentInput: '',
      commentPosting: false,
    };
  },
  computed: {
    ...mapState(['player', 'settings', 'showLyrics']),
    customCover() {
      return hasDesktopView('player.cover');
    },
    customProgress() {
      return hasDesktopView('player.progress');
    },
    customLyrics() {
      return hasDesktopView('player.lyrics');
    },
    shadowSource() {
      return this.customCover ? '' : this.bgImageUrl;
    },
    lyricProgressVisible() {
      return (
        !this.customLyrics &&
        this.showLyrics &&
        this.sheetState === 'open' &&
        !this.sheetAnimating &&
        this.rightPanel === 'lyrics'
      );
    },
    currentTrack() {
      return this.player.currentTrack;
    },
    commentsLoading() {
      return this.commentRequest !== null;
    },
    volume: {
      get() {
        return this.player.volume;
      },
      set(value) {
        this.player.volume = value;
      },
    },
    // 开合动画与后台待机期间保持冻结进度值，杜绝连续开关时进度条在 0 与当前秒之间反复重绘
    displayProgress: {
      get() {
        if (this.sheetState === 'open' && !this.sheetAnimating) {
          return this.player.progress;
        }
        return this.frozenProgress;
      },
      set(value) {
        this.player.progress = value;
      },
    },
    imageUrl() {
      const pic = this.player.currentTrack?.al?.picUrl || '';
      if (!pic) return '';
      if (pic.startsWith('/')) return pic;
      return `${pic.replace(/^http:/, 'https:')}?param=512y512`;
    },
    thumbImageUrl() {
      const pic = this.player.currentTrack?.al?.picUrl || '';
      if (!pic) return '';
      if (pic.startsWith('/')) return pic;
      return `${pic.replace(/^http:/, 'https:')}?param=224y224`;
    },
    bgImageUrl() {
      // 使用独立的 128x128 参数避免与 Player.vue 无 crossorigin 的 224x224 内存缓存冲突，且带宽减半
      const pic = this.player.currentTrack?.al?.picUrl || '';
      if (!pic) return '';
      if (pic.startsWith('/')) return pic;
      return `${pic.replace(/^http:/, 'https:')}?param=128y128`;
    },
    bgBlurFilter() {
      return this.isDarkTheme
        ? 'contrast(125%) brightness(50%)'
        : 'contrast(75%) brightness(150%)';
    },
    bgBlurKey() {
      return `${this.bgImageUrl}|${this.bgBlurFilter}`;
    },
    isShowLyricTypeSwitch() {
      return this.lyricsReader.switchable;
    },
    lyricToShow() {
      return this.lyricsReader.lines;
    },
    lyricLoading() {
      return this.lyricsReader.loading;
    },
    lyricType() {
      return this.lyricsReader.mode;
    },
    isFullscreen() {
      return fullscreenState.active;
    },
    lyricFontSize() {
      return {
        fontSize: `${this.$store.state.settings.lyricFontSize || 28}px`,
      };
    },
    noLyric() {
      return !this.customLyrics && this.lyricToShow.length === 0;
    },
    artist() {
      return this.currentTrack?.ar
        ? this.currentTrack.ar[0]
        : { id: 0, name: 'unknown' };
    },
    album() {
      return this.currentTrack?.al || { id: 0, name: 'unknown' };
    },
    theme() {
      return this.settings.lyricsBackground === true ? 'dark' : 'auto';
    },
    currentQuality() {
      return this.settings.musicQuality ?? 'auto';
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
        isAutoQualitySetting(this.currentQuality) &&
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
      return map[String(this.currentQuality)] ?? '自动';
    },
    qualityTooltip() {
      const detail = this.player.audioSourceBadge?.detail;
      if (detail) {
        return `${detail}（点击切换目标音质）`;
      }
      return '音质选择';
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
    customLyrics(active) {
      this.clearUserScrollPause();
      if (active) this.lyricsReader.dispose();
      else this.getLyric();
    },
    shadowSource: {
      immediate: true,
      async handler(url) {
        this.shadowBlurredUrl = '';
        if (!url) return;
        const options = { size: 128, blur: 8, mode: 'shadow' };
        const blurred =
          peekBlurredImage(url, options) ??
          (await getBlurredImage(url, options));
        if (url === this.shadowSource && blurred)
          this.shadowBlurredUrl = blurred;
      },
    },
    lyricProgressVisible(visible) {
      this.lyricProgress?.refresh(visible ? 'auto' : undefined, {
        forceScroll: visible,
      });
    },
    lyricToShow() {
      this.lastScrolledLyricKey = '';
      this.lyricProgress?.refresh('auto', { forceScroll: false });
    },
    'player.playing': 'refreshLyricProgress',
    'player.seekSeq'() {
      this.lyricProgress?.refresh('auto', { forceScroll: true });
    },
    bgBlurKey: {
      immediate: true,
      handler() {
        const newUrl = this.bgImageUrl;
        const extraFilter = this.bgBlurFilter;
        const reqSeq = ++this.blurRequestSeq;
        if (!newUrl) {
          clearTimeout(this.bgCleanupTimer);
          this.bgCleanupTimer = null;
          this.bgLayerA = '';
          this.bgLayerB = '';
          this.bgOrbA = '';
          this.bgOrbB = '';
          this.bgLayerAPreblurred = false;
          this.bgLayerBPreblurred = false;
          this.activeBgLayer = 'a';
          this.background = '';
          this.lastCoverColorUrl = '';
          return;
        }
        const cachedBase = peekBlurredImage(newUrl, {
          size: 128,
          blur: 18,
          extraFilter,
          mode: 'base',
        });
        const cachedOrb = peekBlurredImage(newUrl, {
          size: 128,
          blur: 14,
          extraFilter,
          mode: 'orb',
        });
        if (cachedBase !== undefined && cachedOrb !== undefined) {
          this.commitBgLayer(
            cachedBase || newUrl,
            cachedOrb || '',
            Boolean(cachedBase)
          );
          return;
        }
        Promise.all([
          getBlurredImage(newUrl, {
            size: 128,
            blur: 18,
            extraFilter,
            mode: 'base',
          }),
          getBlurredImage(newUrl, {
            size: 128,
            blur: 14,
            extraFilter,
            mode: 'orb',
          }),
        ]).then(([baseUrl, orbUrl]) => {
          if (reqSeq !== this.blurRequestSeq) return;
          this.commitBgLayer(baseUrl || newUrl, orbUrl || '', Boolean(baseUrl));
        });
      },
    },
    'settings.appearance'() {
      this.$nextTick(() => this.syncDarkTheme());
    },
    currentTrack(newVal, oldVal) {
      this.getLyric();
      if (this.showLyrics) {
        this.getCoverColor();
      }
      // 切歌时重置评论（乐观更新会让 currentTrack 对象替换两次，按 id 去重）
      if (newVal?.id !== oldVal?.id) {
        this.lastScrolledLyricKey = '';
        this.clearUserScrollPause();
        this.resetComments();
        if (this.showLyrics && this.rightPanel === 'comments') {
          this.loadComments();
        }
      }
    },
    showLyrics(show) {
      this.clearUserScrollPause();
      this.clearSheetTimers();
      this.clearStandbyTimer();
      if (show) {
        const curProgress = this.player.progress || 0;
        if (this.frozenProgress !== curProgress) {
          this.frozenProgress = curProgress;
        }
        this.$store.commit('setLyricsOverlayActive', true);
        this.sheetAnimating = true;
        if (this.sheetState === 'closed') {
          // 冷启动首次唤醒：先提交 1 帧 visibility: visible 位于底部 100%，下一帧纯 GPU 滑入
          this.sheetState = 'opening';
          this.sheetRaf = requestAnimationFrame(() => {
            this.sheetRaf = 0;
            if (!this.showLyrics) return;
            this.sheetState = 'open';
            this.scheduleOpenSettle();
          });
        } else {
          // 热保活（standby）或关闭中途折返（closing）：零延迟直接启动/无缝反转 GPU transform
          this.sheetState = 'open';
          this.scheduleOpenSettle();
        }
        if (isLocalTrackId(this.currentTrack?.id) && this.noLyric) {
          this.getLyric(true);
        }
        if (
          !this.layoutTransitionEnabled ||
          this.lyricLoading ||
          this.noLyric
        ) {
          this.lockLayoutTransitionDuringOpen();
        }
        if (this.settings.showLyricsTime) {
          this.initDate();
        }
        this.syncInitialLyricPosition();
        // 把 Vibrant 取色推迟到展开动画完成后启动，避免开歌词首帧主线程与 GPU 动画抢帧
        this.schedulePostOpenWork();
        if (
          this.rightPanel === 'comments' &&
          !this.comments.length &&
          !this.commentsLoading
        ) {
          this.loadComments();
        }
      } else {
        this.clearLayoutTransitionTimer();
        this.clearOpenWorkTimer();
        clearInterval(this.timer);
        this.timer = null;
        this.frozenProgress = this.player.progress || 0;
        if (this.sheetState === 'open') {
          // 直接触发纯 GPU transform 收起（无 prepare-close 离屏 FBO 与双 rAF 冻结，支持中途无缝折返）
          this.sheetAnimating = true;
          this.sheetState = 'closing';
          this.sheetTimer = setTimeout(() => {
            this.sheetTimer = null;
            this.finishSheetClose();
          }, 250);
        } else if (this.sheetState === 'opening') {
          this.finishSheetClose();
        } else {
          this.sheetAnimating = false;
          this.$store.commit('setLyricsOverlayActive', false);
        }
      }
    },
    'settings.showLyricsTime'(enabled) {
      if (enabled && this.showLyrics) {
        this.initDate();
      } else {
        clearInterval(this.timer);
        this.timer = null;
      }
    },
  },
  created() {
    this.syncDarkTheme();
    initFullscreenSync();
    // 优先同步读取内存缓存：在首帧渲染前确定有词/无词布局，杜绝首开时的左右横向跳动
    this.getLyric();
    if (this.showLyrics) {
      this.frozenProgress = this.player.progress || 0;
      this.sheetAnimating = true;
      this.sheetState = 'opening';
      this.sheetRaf = requestAnimationFrame(() => {
        this.sheetRaf = 0;
        if (!this.showLyrics) return;
        this.sheetState = 'open';
        this.scheduleOpenSettle();
      });
      this.lockLayoutTransitionDuringOpen();
      if (this.settings.showLyricsTime) {
        this.initDate();
      }
      this.schedulePostOpenWork();
    }
  },
  mounted() {
    this.syncDarkTheme();
    this._themeObserver =
      typeof MutationObserver !== 'undefined'
        ? new MutationObserver(() => this.syncDarkTheme())
        : null;
    if (this._themeObserver && document.body) {
      this._themeObserver.observe(document.body, {
        attributes: true,
        attributeFilter: ['data-theme'],
      });
    }
    this.lyricProgress = createLyricProgress(this, 'line');
    document.addEventListener('visibilitychange', this.refreshLyricProgress);
    this.refreshLyricProgress();
  },
  beforeUnmount() {
    this.lyricsReader.dispose();
    this._themeObserver?.disconnect?.();
    this._themeObserver = null;
    document.removeEventListener('visibilitychange', this.refreshLyricProgress);
    this.lyricProgress.dispose();
    clearTimeout(this.bgCleanupTimer);
    this.clearUserScrollPause();
    this.clearLayoutTransitionTimer();
    this.clearOpenWorkTimer();
    this.clearSheetTimers();
    this.clearStandbyTimer();
    if (this.suppressCloseClickTimer) {
      clearTimeout(this.suppressCloseClickTimer);
      this.suppressCloseClickTimer = null;
    }
    this.commentRequest = null;
    if (this.timer) {
      clearInterval(this.timer);
    }
    if (!this.showLyrics) {
      this.$store.commit('setLyricsOverlayActive', false);
    }
  },
  methods: {
    ...mapMutations(['toggleLyrics', 'updateModal']),
    ...mapActions(['likeATrack', 'showToast']),
    onCloseBtnMouseDown() {
      this.suppressNextCloseClick = true;
      if (this.suppressCloseClickTimer) {
        clearTimeout(this.suppressCloseClickTimer);
      }
      this.suppressCloseClickTimer = setTimeout(() => {
        this.suppressNextCloseClick = false;
        this.suppressCloseClickTimer = null;
      }, 400);
      this.toggleLyrics();
    },
    onCloseBtnClick() {
      if (this.suppressNextCloseClick) {
        this.suppressNextCloseClick = false;
        if (this.suppressCloseClickTimer) {
          clearTimeout(this.suppressCloseClickTimer);
          this.suppressCloseClickTimer = null;
        }
        return;
      }
      this.toggleLyrics();
    },
    syncDarkTheme() {
      if (typeof document === 'undefined') return;
      this.isDarkTheme = document.body?.getAttribute('data-theme') === 'dark';
    },
    clearSheetTimers() {
      if (this.sheetTimer) {
        clearTimeout(this.sheetTimer);
        this.sheetTimer = null;
      }
      if (this.sheetRaf) {
        cancelAnimationFrame(this.sheetRaf);
        this.sheetRaf = 0;
      }
      if (this.sheetRaf2) {
        cancelAnimationFrame(this.sheetRaf2);
        this.sheetRaf2 = 0;
      }
    },
    clearStandbyTimer() {
      if (this.standbyTimer) {
        clearTimeout(this.standbyTimer);
        this.standbyTimer = null;
      }
    },
    scheduleOpenSettle() {
      if (this.sheetTimer) clearTimeout(this.sheetTimer);
      this.sheetTimer = setTimeout(() => {
        this.sheetTimer = null;
        this.finishSheetOpen();
      }, 260);
    },
    finishSheetOpen() {
      if (!this.showLyrics || this.sheetState !== 'open') {
        return;
      }
      this.sheetAnimating = false;
    },
    syncInitialLyricPosition() {
      if (this.rightPanel !== 'lyrics') return;
      const lines = this.lyricToShow;
      if (!lines.length) return;
      const index = activeLyricIndex(lines, this.player.seek());
      const key = `${this.currentTrack?.id || ''}:${index}:${this.rightPanel}`;
      const needHighlight = index !== this.highlightLyricIndex;
      if (needHighlight) this.highlightLyricIndex = index;
      if (key === this.lastScrolledLyricKey && !needHighlight) return;
      this.$nextTick(() => {
        if (!this.showLyrics || this.rightPanel !== 'lyrics') return;
        this.scrollToCurrentLyric('auto');
      });
    },
    commitBgLayer(layerUrl, orbUrl, preblurred) {
      const curActive =
        this.activeBgLayer === 'a' ? this.bgLayerA : this.bgLayerB;
      if (curActive === layerUrl) return;
      clearTimeout(this.bgCleanupTimer);
      if (!curActive) {
        this.bgLayerA = layerUrl;
        this.bgOrbA = orbUrl;
        this.bgLayerAPreblurred = preblurred;
        this.activeBgLayer = 'a';
        return;
      }
      const toA = this.activeBgLayer === 'b';
      const incoming = toA ? 'bgLayerA' : 'bgLayerB';
      const incomingOrb = toA ? 'bgOrbA' : 'bgOrbB';
      const incomingFlag = toA ? 'bgLayerAPreblurred' : 'bgLayerBPreblurred';
      const outgoing = toA ? 'bgLayerB' : 'bgLayerA';
      const outgoingOrb = toA ? 'bgOrbB' : 'bgOrbA';
      const outgoingFlag = toA ? 'bgLayerBPreblurred' : 'bgLayerAPreblurred';
      this[incoming] = layerUrl;
      this[incomingOrb] = orbUrl;
      this[incomingFlag] = preblurred;
      this.$nextTick(() => {
        if (this[incoming] !== layerUrl) return;
        if (this.showLyrics) {
          this.$el.querySelector('.lyrics-background')?.getBoundingClientRect();
        }
        this.activeBgLayer = toA ? 'a' : 'b';
        this.bgCleanupTimer = setTimeout(() => {
          this[outgoing] = '';
          this[outgoingOrb] = '';
          this[outgoingFlag] = false;
          this.bgCleanupTimer = null;
        }, 850);
      });
    },
    onSheetTransitionEnd(e) {
      if (e?.propertyName !== 'transform') {
        return;
      }
      if (this.sheetState === 'closing') {
        this.clearSheetTimers();
        this.finishSheetClose();
      } else if (this.sheetState === 'open' && this.sheetAnimating) {
        this.clearSheetTimers();
        this.finishSheetOpen();
      }
    },
    finishSheetClose() {
      if (this.showLyrics) return;
      this.sheetAnimating = false;
      // 进入 15 秒热保活离屏态（维持 GPU 图层与瓦片缓存），连续开合零重光栅开销
      this.sheetState = 'standby';
      this.$store.commit('setLyricsOverlayActive', false);
      this.clearStandbyTimer();
      this.standbyTimer = setTimeout(() => {
        this.standbyTimer = null;
        if (this.showLyrics || this.sheetState !== 'standby') {
          return;
        }
        this.sheetState = 'closed';
        this.layoutTransitionEnabled = false;
        // 空闲落定后再释放大评论列表 DOM，连续开关期间零主线程抖动
        if (this.comments.length > 40) {
          this.resetComments();
        }
      }, 15000);
    },
    initDate() {
      this.date = this.formatTime(new Date());
      clearInterval(this.timer);
      this.timer = setInterval(() => {
        this.date = this.formatTime(new Date());
      }, 1000);
    },
    formatTime(value) {
      let hour = value.getHours().toString();
      let minute = value.getMinutes().toString();
      let second = value.getSeconds().toString();
      return (
        hour.padStart(2, '0') +
        ':' +
        minute.padStart(2, '0') +
        ':' +
        second.padStart(2, '0')
      );
    },
    fullscreen() {
      toggleAppFullscreen();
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
    playPrevTrack() {
      this.player.playPrevTrack();
    },
    playOrPause() {
      this.player.playOrPause();
    },
    playNextTrack() {
      this.player.playNextTrack();
    },
    openQualityMenu(e) {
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
      return String(this.currentQuality) === opt.value;
    },
    setQuality(value) {
      if (value === 'auto') {
        if (this.isAutoQualityActive) return;
        this.$store.commit('changeMusicQuality', 'auto');
        this.player.switchQuality(null);
        this.$store.dispatch('showToast', '已切换为最高音质优先（自动匹配）');
        return;
      }
      const opt = this.qualityOptions.find(q => q.value === value);
      if (isAutoQualitySetting(this.currentQuality)) {
        if (this.activeTrackOverrideLevel === opt?.level) return;
        this.player.switchQuality(value);
        this.$store.dispatch(
          'showToast',
          `当前歌曲已切换至 ${opt?.label ?? value}（全局保持最高音质优先）`
        );
        return;
      }
      if (
        String(this.currentQuality) === value &&
        !this.activeTrackOverrideLevel
      ) {
        return;
      }
      this.$store.commit('changeMusicQuality', value);
      this.player.switchQuality(null);
      this.$store.dispatch('showToast', `已切换至 ${opt?.label ?? value}`);
    },
    toggleComments() {
      this.rightPanel = this.rightPanel === 'comments' ? 'lyrics' : 'comments';
      if (this.rightPanel === 'comments') {
        this.clearUserScrollPause();
        if (!this.comments.length && !this.commentsLoading) {
          this.loadComments();
        }
      } else {
        // 从评论页切回歌词页时立刻对齐并滚动到当前高亮句，无需等待唱到下一句
        this.clearUserScrollPause();
        this.$nextTick(() => {
          requestAnimationFrame(() => {
            this.syncHighlightAndScroll('auto');
          });
        });
      }
    },
    clearUserScrollPause() {
      if (this.userScrollTimer) {
        clearTimeout(this.userScrollTimer);
        this.userScrollTimer = null;
      }
      this.isUserScrollingLyrics = false;
    },
    onUserLyricScroll() {
      if (this.noLyric || this.rightPanel !== 'lyrics') return;
      this.lastScrolledLyricKey = '';
      this.isUserScrollingLyrics = true;
      if (this.userScrollTimer) {
        clearTimeout(this.userScrollTimer);
      }
      this.userScrollTimer = setTimeout(() => {
        this.userScrollTimer = null;
        this.isUserScrollingLyrics = false;
        if (
          this.showLyrics &&
          this.rightPanel === 'lyrics' &&
          this.player.playing === true
        ) {
          this.scrollToCurrentLyric('smooth');
        }
      }, USER_SCROLL_RESUME_MS);
    },
    resumeAutoScroll() {
      this.clearUserScrollPause();
      this.syncHighlightAndScroll('smooth');
    },
    onLyricsPanelEnter() {
      requestAnimationFrame(() => {
        this.syncHighlightAndScroll('auto');
      });
    },
    scrollToCurrentLyric(behavior = 'auto') {
      const container = this.$refs.lyricsContainer;
      if (!container || !this.showLyrics || this.rightPanel !== 'lyrics')
        return;
      if (container.clientHeight <= 0) return;
      const el = document.getElementById(`line${this.highlightLyricIndex}`);
      if (!el) return;
      const key = `${this.currentTrack?.id || ''}:${this.highlightLyricIndex}:${this.rightPanel}`;
      if (behavior === 'auto' && this.lastScrolledLyricKey === key) {
        return;
      }
      const cRect = container.getBoundingClientRect();
      const eRect = el.getBoundingClientRect();
      const targetTop =
        container.scrollTop +
        (eRect.top - cRect.top) -
        container.clientHeight / 2 +
        eRect.height / 2;
      this.lastScrolledLyricKey = key;
      container.scrollTo({
        top: Math.max(0, targetTop),
        behavior,
      });
    },
    refreshLyricProgress() {
      this.lyricProgress?.refresh();
    },
    syncHighlightAndScroll(behavior = 'auto', options) {
      this.lyricProgress?.refresh(behavior, options);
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
      // sortType=3（时间排序）翻页需要 cursor
      if (params.sortType === 3 && pageNo > 1) {
        params.cursor = this.commentCursor;
      }
      // 使用原始递增序号令牌，避免 Vue 3 将对象包装成 Proxy 后 === 比较恒为 false
      const reqId = ++this.commentRequestSeq;
      this.commentRequest = reqId;
      this.commentLoadFailed = false;
      try {
        const res = await getMusicCommentsNew(params);
        const data = res?.data;
        // 切歌或切换排序后，只接受当前请求的结果。
        if (this.commentRequest !== reqId || this.currentTrack?.id !== id) {
          return;
        }
        if (!Array.isArray(data?.comments)) throw new Error('评论响应缺少列表');
        const page = data.comments;
        this.comments = pageNo === 1 ? page : this.comments.concat(page);
        this.commentTotal = data.totalCount ?? 0;
        this.hasMoreComments = Boolean(data.hasMore && page.length);
        this.commentPageNo = pageNo + 1;
        const last = this.comments[this.comments.length - 1];
        this.commentCursor = last?.time ?? '';
      } catch {
        if (this.commentRequest === reqId && this.currentTrack?.id === id) {
          this.commentLoadFailed = true;
          this.$store.dispatch('showToast', '加载评论失败');
        }
      } finally {
        if (this.commentRequest === reqId) {
          this.commentRequest = null;
        }
      }
    },
    likeAComment(comment) {
      if (!isAccountLoggedIn()) {
        this.$store.dispatch('showToast', locale.t('toast.needToLogin'));
        return;
      }
      const t = comment.liked ? 0 : 1;
      // 乐观更新，失败回滚
      comment.liked = !comment.liked;
      comment.likedCount = (comment.likedCount || 0) + (t === 1 ? 1 : -1);
      likeComment(this.currentTrack.id, comment.commentId, t)
        .then(res => {
          if (res?.code !== 200) throw new Error(res?.msg);
        })
        .catch(() => {
          comment.liked = !comment.liked;
          comment.likedCount = (comment.likedCount || 0) + (t === 1 ? -1 : 1);
          this.$store.dispatch('showToast', '操作失败');
        });
    },
    startReply(comment) {
      if (!isAccountLoggedIn()) {
        this.$store.dispatch('showToast', locale.t('toast.needToLogin'));
        return;
      }
      this.replyTo = comment;
    },
    cancelReply() {
      this.replyTo = null;
    },
    submitComment() {
      if (!isAccountLoggedIn()) {
        this.$store.dispatch('showToast', locale.t('toast.needToLogin'));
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
            this.$store.dispatch(
              'showToast',
              res?.msg ?? res?.message ?? '评论失败'
            );
            return;
          }
          this.$store.dispatch('showToast', replyTo ? '回复成功' : '评论成功');
          this.commentInput = '';
          this.replyTo = null;
          // 刷新列表（新评论可能有审核延迟，未必立即可见）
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
      const state = this.floorState[comment.commentId];
      if (!state) {
        this.floorState[comment.commentId] = {
          open: true,
          list: [],
          hasMore: false,
          time: undefined,
          loading: false,
        };
        this.loadFloor(comment);
      } else {
        state.open = !state.open;
      }
    },
    loadFloor(comment) {
      const state = this.floorState[comment.commentId];
      if (!state || state.loading) return;
      state.loading = true;
      getCommentFloor({
        parentCommentId: comment.commentId,
        id: this.currentTrack.id,
        limit: 20,
        time: state.time,
      })
        .then(res => {
          const data = res?.data;
          if (!data) return;
          state.list = state.list.concat(data.comments ?? []);
          state.hasMore = data.hasMore ?? false;
          state.time = data.time ?? state.time;
        })
        .finally(() => {
          state.loading = false;
        });
    },
    clearOpenWorkTimer() {
      if (this.openWorkTimer) {
        clearTimeout(this.openWorkTimer);
        this.openWorkTimer = null;
      }
    },
    schedulePostOpenWork() {
      this.clearOpenWorkTimer();
      this.openWorkTimer = setTimeout(() => {
        this.openWorkTimer = null;
        if (!this.showLyrics) return;
        this.getCoverColor();
      }, 280);
    },
    clearLayoutTransitionTimer() {
      if (this.layoutTransitionTimer) {
        clearTimeout(this.layoutTransitionTimer);
        this.layoutTransitionTimer = null;
      }
    },
    lockLayoutTransitionDuringOpen() {
      this.clearLayoutTransitionTimer();
      this.layoutTransitionEnabled = false;
      // 等 280ms slide-up 展开动画完全结束且首次歌词状态稳定后，再允许歌词/评论切换的横向过渡
      this.layoutTransitionTimer = setTimeout(() => {
        this.layoutTransitionTimer = null;
        if (this.showLyrics && !this.lyricLoading) {
          this.layoutTransitionEnabled = true;
        }
      }, 360);
    },
    async getLyric(reloadLocal = false) {
      if (this.customLyrics) return;
      const applied = await this.lyricsReader.load(
        this.currentTrack,
        reloadLocal
      );
      if (!applied || !this.showLyrics) return;
      if (!this.layoutTransitionTimer) {
        requestAnimationFrame(() => {
          if (this.showLyrics && !this.layoutTransitionTimer) {
            this.layoutTransitionEnabled = true;
          }
        });
      }
      if (!this.noLyric && this.rightPanel === 'lyrics') {
        this.$nextTick(() => {
          requestAnimationFrame(() => this.syncHighlightAndScroll('auto'));
        });
      }
    },
    switchLyricType() {
      this.lyricsReader.toggle();
      this.$nextTick(() => {
        this.scrollToCurrentLyric('auto');
      });
    },
    formatTrackTime(value) {
      return formatTrackTime(value);
    },
    clickLyricLine(value, startPlay = false) {
      if (
        !window.getSelection().toString() &&
        !this.lyricToShow.some(line => line.content === '纯音乐，请欣赏')
      ) {
        this.clearUserScrollPause();
        this.player.seek(value);
        this.$nextTick(() => {
          this.syncHighlightAndScroll('smooth', { forceScroll: true });
        });
      }
      if (startPlay === true) {
        this.player.play();
      }
    },
    openLyricMenu(e, lyric, idx) {
      this.rightClickLyric = {
        contents: [lyric.content, lyric[this.lyricType]],
        idx,
      };
      this.$refs.lyricMenu.openMenu(e);
      e.preventDefault();
    },
    copyLyric(withTranslation) {
      if (this.rightClickLyric) {
        const idx = this.rightClickLyric.idx;
        if (!withTranslation) {
          copyLyric(this.rightClickLyric.contents[idx]);
        } else {
          copyLyric(this.rightClickLyric.contents.join(' '));
        }
      }
    },
    seekFromComment(seconds) {
      const dur = this.player.currentTrackDuration || 0;
      if (typeof seconds !== 'number' || seconds < 0) return;
      if (dur > 0 && seconds >= dur) {
        this.$store.dispatch('showToast', '该时间戳超出当前歌曲时长');
        return;
      }
      this.player.seek(seconds);
      if (!this.player.playing) this.player.play();
      this.$store.dispatch(
        'showToast',
        `已跳转至 ${formatTrackTime(seconds) || '0:00'}`
      );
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
    getCoverColor() {
      if (this.settings.lyricsBackground !== true) return;
      const picUrl = this.currentTrack?.al?.picUrl;
      if (!picUrl || picUrl === this.lastCoverColorUrl) return;
      const cover = picUrl.startsWith('/')
        ? picUrl
        : picUrl.replace(/^http:/, 'https:') + '?param=224y224';
      extractCoverGradient(cover, { darkMuted: true })
        .then(gradient => {
          // 切歌乐观更新可能触发两次取色，丢弃已过期封面的结果
          if (!gradient || this.currentTrack?.al?.picUrl !== picUrl) return;
          this.lastCoverColorUrl = picUrl;
          this.background = gradient;
        })
        .catch(() => {});
    },
    hasList() {
      return hasListSource();
    },
    getListPath() {
      return getListSourcePath();
    },
    mute() {
      this.player.mute();
    },
  },
};
</script>

<style lang="scss" scoped>
.lyrics-page {
  position: fixed;
  inset: 0;
  z-index: 200;
  background: var(--color-solid-bg, var(--color-body-bg));
  display: flex;
  overflow: hidden;
  overscroll-behavior: contain;
  contain: layout style paint;
  backface-visibility: hidden;
  -webkit-app-region: no-drag;

  &.has-lyrics-bg {
    background: #14161a;
  }

  &.desktop-sheet {
    transform: translate3d(0, 100%, 0);
    will-change: transform;
    transition: transform 0.22s cubic-bezier(0.22, 1, 0.36, 1);

    &.is-closed {
      transform: translate3d(0, 100%, 0);
      visibility: hidden;
      pointer-events: none;
      will-change: auto;
      transition: none;
      contain: strict;
    }

    &.is-standby {
      transform: translate3d(0, 100%, 0);
      visibility: visible;
      pointer-events: none;
      transition: none;
    }

    &.is-opening {
      transform: translate3d(0, 100%, 0);
      visibility: visible;
      pointer-events: none;
      transition: none;
    }

    &.is-open {
      transform: translate3d(0, 0, 0);
      visibility: visible;
      pointer-events: auto;
      transition: transform 0.22s cubic-bezier(0.22, 1, 0.36, 1);
    }

    &.is-closing {
      transform: translate3d(0, 100%, 0);
      visibility: visible;
      pointer-events: none;
      transition: transform 0.2s cubic-bezier(0.22, 1, 0.36, 1);
    }
  }
}

.lyrics-background {
  --contrast-lyrics-background: 75%;
  --brightness-lyrics-background: 150%;
}

[data-theme='dark'] .lyrics-background {
  --contrast-lyrics-background: 125%;
  --brightness-lyrics-background: 50%;
}

.lyrics-background-stack {
  position: absolute;
  inset: 0;
  overflow: hidden;
  pointer-events: none;
  contain: strict;
}

/* 1/4 尺寸裁切离屏模糊 + 4x GPU 放大：overflow: hidden 严格锁死高斯模糊输入纹理尺寸，
   避免 38vmax 旋转子层溢出放大模糊画布导致展开/收起掉帧 */
.lyrics-background {
  filter: blur(14px) contrast(var(--contrast-lyrics-background))
    brightness(var(--brightness-lyrics-background));
  position: absolute;
  top: -12px;
  left: -12px;
  height: calc(25% + 24px);
  width: calc(25% + 24px);
  overflow: hidden;
  contain: strict;
  transform: scale(4) translateZ(0);
  transform-origin: 0 0;
  opacity: 0;
  transition: opacity 0.8s ease;
  &.is-visible {
    opacity: 1;
  }
  &:not(.is-visible) > .top-right,
  &:not(.is-visible) > .bottom-left {
    animation-play-state: paused;
  }
  .top-right,
  .bottom-left {
    z-index: 0;
    width: 24vmax;
    height: 24vmax;
    opacity: 0.56;
    position: absolute;
    background-size: cover;
  }

  .top-right {
    right: 0;
    top: 0;
    opacity: 0.46;
  }

  .bottom-left {
    left: 0;
    bottom: 0;
    animation-direction: reverse;
    animation-delay: 10s;
  }

  /* 离屏 128x128 预模糊 + 明暗烘焙纹理路径：全出血纯不透明底图 + 轻量径向光斑，降低 GPU 填充率 4 倍 */
  &.is-preblurred {
    filter: none;
    inset: 0;
    width: 100%;
    height: 100%;
    transform: none;
    .bg-base {
      position: absolute;
      inset: 0;
      width: 100%;
      height: 100%;
      object-fit: cover;
      display: block;
      opacity: 1;
      pointer-events: none;
      user-select: none;
    }
    .bg-orb {
      display: block;
      object-fit: cover;
      pointer-events: none;
      user-select: none;
      width: 14vmax;
      height: 14vmax;
      opacity: 0.56;
      transform-origin: center center;
      transform: scale(4.2);
    }
    .top-right.bg-orb {
      right: 12vmax;
      top: 8vmax;
      opacity: 0.48;
    }
    .bottom-left.bg-orb {
      left: 12vmax;
      bottom: 8vmax;
    }
    &.dynamic-background > .bg-orb {
      animation: rotate-orb 150s linear infinite;
    }
    &.dynamic-background.is-paused > .bg-orb,
    &:not(.is-visible) > .bg-orb {
      animation-play-state: paused;
    }
  }
}

.dynamic-background > div {
  animation: rotate 150s linear infinite;
}

.dynamic-background.is-paused > div {
  animation-play-state: paused;
}

@keyframes rotate {
  0% {
    transform: rotate(0deg);
  }
  100% {
    transform: rotate(360deg);
  }
}

@keyframes rotate-orb {
  0% {
    transform: scale(4.2) rotate(0deg);
  }
  100% {
    transform: scale(4.2) rotate(360deg);
  }
}

.gradient-background {
  position: absolute;
  inset: -2px;
  transition: background 0.8s ease;
}

.left-side {
  flex: 1;
  display: flex;
  justify-content: flex-end;
  margin-right: 32px;
  margin-top: 24px;
  align-items: center;
  transition:
    transform 0.42s cubic-bezier(0.22, 1, 0.36, 1),
    margin-right 0.42s cubic-bezier(0.22, 1, 0.36, 1);

  z-index: 1;

  .date {
    max-width: 54vh;
    margin: 24px 0;
    color: var(--color-text);
    text-align: center;
    font-size: 4rem;
    font-weight: 600;
    opacity: 0.88;
    display: -webkit-box;
    -webkit-box-orient: vertical;
    -webkit-line-clamp: 1;
    overflow: hidden;
  }

  .controls {
    max-width: 54vh;
    margin-top: 24px;
    color: var(--color-text);

    .title {
      margin-top: 8px;
      font-size: 1.4rem;
      font-weight: 600;
      opacity: 0.88;
      display: -webkit-box;
      -webkit-box-orient: vertical;
      -webkit-line-clamp: 1;
      overflow: hidden;
    }

    .subtitle {
      margin-top: 4px;
      font-size: 1rem;
      opacity: 0.58;
      display: -webkit-box;
      -webkit-box-orient: vertical;
      -webkit-line-clamp: 1;
      overflow: hidden;
    }

    .top-part {
      display: flex;
      justify-content: space-between;

      .top-right {
        display: flex;
        justify-content: space-between;

        .volume-control {
          margin: 0 10px;
          display: flex;
          align-items: center;
          .volume-bar {
            width: 84px;
          }
        }

        .buttons {
          display: flex;
          align-items: center;

          button {
            margin: 0 0 0 4px;
          }

          .svg-icon {
            height: 18px;
            width: 18px;
          }

          .lyrics-like-btn.is-liked .svg-icon {
            animation: lyrics-heart-pop 0.22s cubic-bezier(0.22, 1, 0.36, 1);
          }
        }
      }
    }

    .progress-bar {
      margin-top: 22px;
      display: flex;
      align-items: center;
      justify-content: space-between;

      .slider {
        width: 100%;
        flex-grow: grow;
        padding: 0 10px;
      }

      span {
        font-size: 15px;
        opacity: 0.58;
        min-width: 28px;
      }
    }

    .media-controls {
      display: flex;
      justify-content: center;
      margin-top: 18px;
      align-items: center;

      button {
        margin: 0;
      }

      .svg-icon {
        opacity: 0.38;
        height: 14px;
        width: 14px;
      }

      .active .svg-icon {
        opacity: 0.88;
      }

      .middle {
        padding: 0 16px;
        display: flex;
        align-items: center;

        button {
          margin: 0 8px;
        }

        button#play .svg-icon {
          height: 28px;
          width: 28px;
          padding: 2px;
        }

        .svg-icon {
          opacity: 0.88;
          height: 22px;
          width: 22px;
        }
      }
      .lyric-switch-icon {
        color: var(--color-text);
        font-size: 14px;
        line-height: 14px;
        opacity: 0.88;
      }
      .quality-badge {
        font-size: 11px;
        line-height: 12px;
        font-weight: 700;
        border: 1.5px solid var(--color-text);
        border-radius: 4px;
        padding: 1px 4px;
        white-space: nowrap;
      }
    }
  }
}

.cover {
  position: relative;

  .cover-container {
    position: relative;
    width: 54vh;
    height: 54vh;
    border-radius: 0.75em;
    background-size: cover;
    background-position: center;
    background-color: var(--color-secondary-bg-for-transparent);
  }

  img {
    border-radius: 0.75em;
    width: 54vh;
    height: 54vh;
    user-select: none;
    object-fit: cover;
    display: block;
  }

  .lyrics-cover-loading {
    position: absolute;
    inset: 0;
    border-radius: 0.75em;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 10px;
    background: rgba(0, 0, 0, 0.44);
    backdrop-filter: blur(4px);
    color: #fff;
    z-index: 2;
    pointer-events: none;
  }

  .lyrics-cover-spinner {
    width: 32px;
    height: 32px;
    border-radius: 50%;
    border: 3px solid rgba(255, 255, 255, 0.28);
    border-top-color: #fff;
    animation: lyrics-cover-spin 0.75s linear infinite;
  }

  .lyrics-cover-loading-text {
    font-size: 13px;
    font-weight: 600;
    opacity: 0.92;
    letter-spacing: 0.2px;
  }

  .shadow {
    position: absolute;
    top: calc(13.5vh + 12px);
    left: 13.5vh;
    height: 27vh;
    width: 27vh;
    filter: blur(7px) opacity(0.55);
    transform: scale(1.84, 1.92) translateZ(0);
    z-index: -1;
    background-size: cover;
    border-radius: 0.375em;
    pointer-events: none;

    &.is-preblurred {
      top: calc(-18% + 12px);
      left: -18%;
      height: 136%;
      width: 136%;
      filter: none;
      opacity: 0.58;
      transform: scale(0.94, 0.96);
      border-radius: 0;
    }
  }
}

.right-side {
  position: relative;
  flex: 1;
  font-weight: 600;
  color: var(--color-text);
  margin-right: 24px;
  z-index: 0;

  .back-to-current-btn {
    position: absolute;
    right: 0;
    bottom: 24px;
    z-index: 10;
    width: 44px;
    height: 44px;
    display: flex;
    align-items: center;
    justify-content: center;
    border: none;
    border-radius: 0.75rem;
    background: var(--color-secondary-bg-for-transparent);
    color: var(--color-text);
    cursor: pointer;
    opacity: 0.45;
    -webkit-app-region: no-drag;
    transition:
      opacity 0.2s,
      transform 0.2s,
      background-color 0.2s;

    .svg-icon {
      color: var(--color-text);
      height: 20px;
      width: 20px;
    }

    &:hover {
      opacity: 0.88;
      background: var(--color-secondary-bg-for-transparent);
    }

    &:active {
      transform: scale(0.94);
    }
  }

  .lyrics-container {
    height: 100%;
    display: flex;
    flex-direction: column;
    padding-left: 78px;
    max-width: 460px;
    overflow-y: auto;
    scrollbar-width: none; // firefox

    .line {
      margin: 2px 0;
      padding: 12px 18px;
      transition: background-color 0.2s ease;
      border-radius: 12px;

      &:hover {
        background: var(--color-secondary-bg-for-transparent);
      }

      .content {
        transform-origin: center left;
        font-size: 0.95em;
        transition: transform 0.28s cubic-bezier(0.25, 0.46, 0.45, 0.94);
        user-select: none;

        span {
          opacity: 0.28;
          cursor: default;
          font-size: 1em;
          transition: opacity 0.3s ease;
        }

        span.translation {
          opacity: 0.2;
          font-size: 0.925em;
        }

        .yrc-line {
          opacity: 1 !important;
          display: inline;

          .yrc-word {
            display: inline;
            opacity: 1 !important;
            transition: none;
            color: transparent;
            background-image: linear-gradient(
              90deg,
              var(--color-text) 0%,
              var(--color-text) var(--wp, 0%),
              rgba(128, 128, 128, 0.36) var(--wp, 0%),
              rgba(128, 128, 128, 0.36) 100%
            );
            -webkit-background-clip: text;
            background-clip: text;
            -webkit-text-fill-color: transparent;
          }
        }
      }
    }

    .line#line-1:hover {
      background: unset;
    }

    .translation {
      margin-top: 0.1em;
    }

    .highlight div.content {
      transform: scale(1.0526);
      span {
        opacity: 0.98;
        display: inline-block;
      }

      span.translation {
        opacity: 0.65;
      }
    }
  }

  ::-webkit-scrollbar {
    display: none;
  }

  .lyrics-container .line:first-child {
    margin-top: 50vh;
  }

  .lyrics-container .line:last-child {
    margin-bottom: calc(50vh - 128px);
  }

  .comments-container {
    height: 100vh;
    display: flex;
    flex-direction: column;
    padding-left: 78px;
    max-width: 460px;

    .comments-head {
      font-size: 28px;
      font-weight: 700;
      padding: 6vh 18px 8px 18px;

      span {
        font-size: 16px;
        opacity: 0.58;
      }

      .sort-tabs {
        margin-top: 10px;
        display: flex;
        font-size: 14px;

        .sort-tab {
          margin-right: 16px;
          opacity: 0.58;
          cursor: pointer;

          &:hover {
            opacity: 0.88;
          }

          &.active {
            opacity: 1;
            color: var(--color-primary);
          }
        }
      }
    }

    .comments-list {
      flex: 1;
      overflow-y: auto;
      padding-bottom: 16px;

      .expand-replies {
        font-size: 13px;
        font-weight: 600;
        color: var(--color-primary);
        margin-top: 6px;
        cursor: pointer;
        width: fit-content;
      }

      .replies {
        margin-top: 4px;
        padding-left: 12px;
        border-left: 2px solid var(--color-secondary-bg-for-transparent);
      }

      .more-replies {
        display: inline-block;
        font-size: 13px;
        font-weight: 600;
        opacity: 0.58;
        margin: 8px 0 4px 0;
        cursor: pointer;

        &:hover {
          opacity: 0.88;
        }
      }

      .load-more {
        margin: 16px 18px 0 18px;
        background: var(--color-secondary-bg-for-transparent);
        color: var(--color-text);
        border: none;
        border-radius: 8px;
        padding: 8px 16px;
        font-size: 14px;
        font-weight: 600;
        cursor: pointer;

        &:hover {
          opacity: 0.88;
        }
      }

      .list-hint {
        margin: 16px 18px 0 18px;
        font-size: 14px;
        opacity: 0.48;
      }
    }

    .comment-input-bar {
      padding: 12px 18px 4vh 18px;

      .replying-tip {
        font-size: 13px;
        opacity: 0.68;
        margin-bottom: 6px;

        a {
          color: var(--color-primary);
          cursor: pointer;
          margin-left: 8px;
        }
      }

      .row {
        display: flex;

        input {
          flex: 1;
          border: none;
          background: var(--color-secondary-bg-for-transparent);
          border-radius: 8px;
          padding: 9px 12px;
          color: var(--color-text);
          font-size: 14px;
          font-weight: 500;
          outline: none;

          &::placeholder {
            color: var(--color-text);
            opacity: 0.38;
          }
        }

        button {
          margin-left: 8px;
          border: none;
          border-radius: 8px;
          padding: 0 16px;
          background: var(--color-primary-bg-for-transparent);
          color: var(--color-primary);
          font-size: 14px;
          font-weight: 600;
          cursor: pointer;

          &:disabled {
            opacity: 0.38;
            cursor: default;
          }
        }
      }
    }
  }
}

.close-button {
  position: absolute;
  top: 24px;
  right: 24px;
  z-index: 300;
  border-radius: 0.75rem;
  height: 44px;
  width: 44px;
  display: flex;
  justify-content: center;
  align-items: center;
  cursor: pointer;
  opacity: 0.28;
  transition:
    opacity 0.2s,
    background-color 0.2s,
    transform 0.12s ease;
  -webkit-app-region: no-drag;

  .svg-icon {
    color: var(--color-text);
    padding-top: 5px;
    height: 22px;
    width: 22px;
    pointer-events: none;
  }

  &:hover {
    background: var(--color-secondary-bg-for-transparent);
    opacity: 0.88;
  }

  &:active {
    transform: scale(0.9);
    opacity: 1;
  }
}

.lyrics-page.no-lyric {
  .left-side {
    transition:
      transform 0.42s cubic-bezier(0.22, 1, 0.36, 1),
      margin-right 0.42s cubic-bezier(0.22, 1, 0.36, 1);
    transform: translateX(27vh);
    margin-right: 0;
  }
}

.lyrics-page.no-layout-transition {
  .left-side,
  .right-side .lyrics-container,
  .right-side .comments-container {
    transition: none !important;
  }
}

@media (max-aspect-ratio: 10/9) {
  .left-side {
    display: none;
  }
  .right-side .lyrics-container {
    max-width: 100%;
  }
}

@media screen and (min-width: 1200px) {
  .right-side .lyrics-container {
    max-width: 600px;
  }
}

.slide-up-enter-active,
.slide-up-leave-active {
  transition: transform 0.26s cubic-bezier(0.22, 1, 0.36, 1);
  will-change: transform;
}

.slide-up-enter-from,
.slide-up-leave-to {
  transform: translate3d(0, 100%, 0);
}

.slide-fade-enter-active {
  transition:
    transform 0.32s cubic-bezier(0.22, 1, 0.36, 1),
    opacity 0.28s ease;
}

.slide-fade-leave-active {
  transition:
    transform 0.28s cubic-bezier(0.2, 0.2, 0, 1),
    opacity 0.24s ease;
}

.slide-fade-enter-from,
.slide-fade-leave-to {
  transform: translateX(27vh);
  opacity: 0;
}

.back-pill-fade-enter-active,
.back-pill-fade-leave-active {
  transition:
    opacity 0.2s ease,
    transform 0.2s ease;
}

.back-pill-fade-enter-from,
.back-pill-fade-leave-to {
  opacity: 0;
  transform: translateY(8px);
}
@keyframes lyrics-cover-spin {
  to {
    transform: rotate(360deg);
  }
}

@keyframes lyrics-heart-pop {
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
</style>
