<template>
  <PageLayout
    v-slot="{ regions }"
    class="settings-page"
    name="client.settings"
    @click="clickOutside"
  >
    <InterfaceLayout name="page.settings" :values="{ section: activeSection }">
      <template #navigation>
        <aside v-bind="regions.navigation" class="settings-sidebar">
          <InterfaceLayout
            name="page.settingsNav"
            :values="{ section: activeSection }"
          >
            <template #heading>
              <h2 class="sidebar-title">设置</h2>
            </template>
            <template #tabs>
              <nav ref="sidebarNav" class="sidebar-nav">
                <button
                  v-for="tab in navTabs"
                  :key="tab.id"
                  class="nav-item"
                  :class="{ active: activeSection === tab.id }"
                  @click="selectSection(tab.id)"
                >
                  <span class="nav-label">{{ tab.label }}</span>
                </button>
              </nav>
            </template>
          </InterfaceLayout>
        </aside>
      </template>
      <template #content>
        <div v-bind="regions.content" class="container">
          <!-- 用户信息卡片 -->
          <div v-if="showUserInfo && activeSection === 'general'" class="user">
            <div class="left">
              <img
                class="avatar"
                :src="$filters.resizeImage(data.user.avatarUrl, 128)"
                loading="lazy"
              />
              <div class="info">
                <div class="nickname">{{ data.user.nickname }}</div>
                <div class="extra-info">
                  <span v-if="data.user.vipType !== 0" class="vip">
                    <span class="vip-badge">黑胶VIP</span>
                  </span>
                  <span v-else class="text">{{ data.user.signature }}</span>
                </div>
              </div>
            </div>
            <div class="right">
              <button @click="logout">
                <svg-icon icon-class="logout" />
                {{ $t('settings.logout') }}
              </button>
            </div>
          </div>

          <!-- 1. 常规与外观 -->
          <section v-if="activeSection === 'general'" class="settings-section">
            <InterfaceLayout name="page.settingsGeneral">
              <template #heading>
                <h3>常规与外观</h3>
              </template>
              <template #language>
                <div class="item">
                  <div class="left">
                    <div class="title">{{ $t('settings.language') }}</div>
                  </div>
                  <div class="right">
                    <select v-model="lang">
                      <option value="en">🇬🇧 English</option>
                      <option value="tr">🇹🇷 Türkçe</option>
                      <option value="zh-CN">🇨🇳 简体中文</option>
                      <option value="zh-TW">繁體中文</option>
                    </select>
                  </div>
                </div>
              </template>
              <template #appearance>
                <div class="item">
                  <div class="left">
                    <div class="title">{{
                      $t('settings.appearance.text')
                    }}</div>
                  </div>
                  <div class="right">
                    <select v-model="appearance">
                      <option value="auto">{{
                        $t('settings.appearance.auto')
                      }}</option>
                      <option value="light"
                        >🌞 {{ $t('settings.appearance.light') }}</option
                      >
                      <option value="dark"
                        >🌚 {{ $t('settings.appearance.dark') }}</option
                      >
                    </select>
                  </div>
                </div>
              </template>
              <template #material>
                <div v-if="isDesktopTauri" class="item">
                  <div class="left">
                    <div class="title">窗口背景材质（Windows 11）</div>
                    <div class="description">
                      启用系统级云母（Mica）或亚克力（Acrylic）半透明背景，Win10
                      上自动回退纯色；顶栏、内容区与底栏统一透出材质
                    </div>
                  </div>
                  <div class="right">
                    <select v-model="windowBackdrop">
                      <option value="none">关闭（标准纯色）</option>
                      <option value="mica">Mica（云母）</option>
                      <option value="tabbed">Mica Alt（深层云母）</option>
                      <option value="acrylic">Acrylic（亚克力毛玻璃）</option>
                    </select>
                  </div>
                </div>
              </template>
              <template #background>
                <div class="item">
                  <div class="left">
                    <div class="title">自定义背景图片</div>
                    <div class="description">
                      {{
                        customBackgroundName
                          ? `当前图片：${customBackgroundName}（已保存至本地配置目录）`
                          : '支持 PNG / JPG / WebP / BMP / GIF，选择后自动铺满顶栏、主页与底栏'
                      }}
                    </div>
                  </div>
                  <div class="right bg-picker-row">
                    <img
                      v-if="customBackgroundUrl"
                      :src="customBackgroundUrl"
                      class="bg-thumb"
                      alt="背景预览"
                    />
                    <input
                      ref="bgFileInput"
                      type="file"
                      accept="image/*"
                      style="display: none"
                      @change="onWebBgFileChange"
                    />
                    <button @click="pickCustomBackground">选择图片</button>
                    <button
                      v-if="customBackgroundUrl"
                      @click="clearCustomBackground"
                    >
                      清除
                    </button>
                  </div>
                </div>
              </template>
              <template #opacity>
                <div class="item">
                  <div class="left">
                    <div class="title"
                      >背景透明度（{{ backgroundOpacity }}%）</div
                    >
                    <div class="description">
                      {{
                        isAndroid
                          ? '数值越高，自定义背景图片在页面中的透出越明显'
                          : '数值越高，自定义背景图片或 Windows 11 云母/亚克力材质透出越明显'
                      }}
                    </div>
                  </div>
                  <div class="right slider-inline">
                    <input
                      v-model.number="backgroundOpacity"
                      type="range"
                      min="0"
                      max="85"
                      step="1"
                    />
                  </div>
                </div>
              </template>
              <template #blur>
                <div class="item">
                  <div class="left">
                    <div class="title"
                      >背景模糊度（{{ backgroundBlur }}px）</div
                    >
                    <div class="description">
                      {{
                        isAndroid
                          ? '调节自定义背景图片的毛玻璃模糊强度（0px 为原图清晰）'
                          : '调节自定义背景图片的毛玻璃模糊强度（0px 为原图清晰；系统材质模糊度由 Windows DWM 控制）'
                      }}
                    </div>
                  </div>
                  <div class="right slider-inline">
                    <input
                      v-model.number="backgroundBlur"
                      type="range"
                      min="0"
                      max="40"
                      step="1"
                    />
                  </div>
                </div>
              </template>
              <template #font>
                <div class="item">
                  <div class="left">
                    <div class="title">客户端字体</div>
                    <div class="description">
                      自定义整个客户端的界面字体，可选择常用预设或手动输入本机已安装字体名称
                    </div>
                  </div>
                  <div class="right font-setting-col">
                    <select
                      :value="appFontSelectValue"
                      @change="onAppFontPresetChange"
                    >
                      <option
                        v-for="opt in appFontPresets"
                        :key="opt.value"
                        :value="opt.value"
                      >
                        {{ opt.label }}
                      </option>
                      <option value="__custom__">自定义字体名称…</option>
                    </select>
                    <input
                      v-if="showCustomFontInput"
                      v-model="customFontInput"
                      type="text"
                      class="text-input font-custom-input"
                      placeholder="输入字体名，如 OPPOSans"
                      @input="onCustomFontInput"
                    />
                  </div>
                </div>
              </template>
              <template #tray>
                <div v-if="isDesktopElectron" class="item">
                  <div class="left">
                    <div class="title">{{ $t('settings.trayIcon.text') }}</div>
                  </div>
                  <div class="right">
                    <select v-model="trayIconTheme">
                      <option value="auto">{{
                        $t('settings.trayIcon.auto')
                      }}</option>
                      <option value="light">{{
                        $t('settings.trayIcon.light')
                      }}</option>
                      <option value="dark">{{
                        $t('settings.trayIcon.dark')
                      }}</option>
                    </select>
                  </div>
                </div>
              </template>
              <template #taskbar>
                <div v-if="isDesktopTauri" class="item">
                  <div class="left">
                    <div class="title">任务栏图标显示播放进度条</div>
                    <div class="description">
                      播放时绿色进度、暂停时黄色进度，实时同步到 Windows
                      任务栏图标
                    </div>
                  </div>
                  <div class="right">
                    <div class="toggle">
                      <input
                        id="enable-taskbar-progress"
                        v-model="enableTaskbarProgress"
                        type="checkbox"
                      />
                      <label for="enable-taskbar-progress"></label>
                    </div>
                  </div>
                </div>
              </template>
              <template #time>
                <div class="item">
                  <div class="left">
                    <div class="title">底栏常显当前播放时长</div>
                  </div>
                  <div class="right">
                    <div class="toggle">
                      <input
                        id="show-player-time"
                        v-model="showPlayerTime"
                        type="checkbox"
                      />
                      <label for="show-player-time"></label>
                    </div>
                  </div>
                </div>
              </template>
              <template #startup>
                <div v-if="isDesktopTauri" class="item">
                  <div class="left">
                    <div class="title">开机自启动</div>
                    <div class="description"
                      >Windows 登录时自动启动 YesPlayMusic-T</div
                    >
                  </div>
                  <div class="right">
                    <div class="toggle">
                      <input
                        id="enable-autostart"
                        :checked="autostartEnabled"
                        type="checkbox"
                        @change="toggleAutostart($event.target.checked)"
                      />
                      <label for="enable-autostart"></label>
                    </div>
                  </div>
                </div>
              </template>
              <template #close>
                <div v-if="isDesktopElectron" class="item">
                  <div class="left">
                    <div class="title">{{
                      $t('settings.closeAppOption.text')
                    }}</div>
                  </div>
                  <div class="right">
                    <select v-model="closeAppOption">
                      <option value="ask">
                        {{ $t('settings.closeAppOption.ask') }}
                      </option>
                      <option value="exit">
                        {{ $t('settings.closeAppOption.exit') }}
                      </option>
                      <option value="minimizeToTray">
                        {{ $t('settings.closeAppOption.minimizeToTray') }}
                      </option>
                    </select>
                  </div>
                </div>
              </template>
              <template #genre>
                <div class="item">
                  <div class="left">
                    <div class="title">
                      {{ $t('settings.MusicGenrePreference.text') }}
                    </div>
                  </div>
                  <div class="right">
                    <select v-model="musicLanguage">
                      <option value="all">{{
                        $t('settings.MusicGenrePreference.none')
                      }}</option>
                      <option value="zh">{{
                        $t('settings.MusicGenrePreference.mandarin')
                      }}</option>
                      <option value="ea">{{
                        $t('settings.MusicGenrePreference.western')
                      }}</option>
                      <option value="jp">{{
                        $t('settings.MusicGenrePreference.japanese')
                      }}</option>
                      <option value="kr">{{
                        $t('settings.MusicGenrePreference.korean')
                      }}</option>
                    </select>
                  </div>
                </div>
              </template>
              <template #notifications>
                <div class="item">
                  <div class="left">
                    <div class="title">切歌系统通知</div>
                    <div class="description">
                      切换歌曲时弹出带封面、歌名与歌手的系统通知（点击通知可回到窗口）
                    </div>
                  </div>
                  <div class="right">
                    <select v-model="trackChangeNotify">
                      <option value="off">关闭</option>
                      <option value="background">仅后台或窗口失焦时</option>
                      <option value="always">每次切歌都通知</option>
                    </select>
                  </div>
                </div>
              </template>
              <template #libraryTab>
                <div class="item">
                  <div class="left">
                    <div class="title">音乐库默认标签页</div>
                    <div class="description">
                      进入音乐库时默认展示的分类，或自动记住上次离开时的页面
                    </div>
                  </div>
                  <div class="right">
                    <select v-model="libraryDefaultTab">
                      <option value="playlists">全部歌单</option>
                      <option value="albums">专辑</option>
                      <option value="artists">艺人</option>
                      <option value="mvs">MV</option>
                      <option value="cloudDisk">云盘</option>
                      <option value="playHistory">听歌排行</option>
                      <option v-if="isTauri" value="localMusic"
                        >本地音乐</option
                      >
                      <option value="last">记住上次访问</option>
                    </select>
                  </div>
                </div>
              </template>
              <template #libraryDefault>
                <div v-if="isElectron" class="item">
                  <div class="left">
                    <div class="title">{{
                      $t('settings.showLibraryDefault')
                    }}</div>
                  </div>
                  <div class="right">
                    <div class="toggle">
                      <input
                        id="show-library-default"
                        v-model="showLibraryDefault"
                        type="checkbox"
                      />
                      <label for="show-library-default"></label>
                    </div>
                  </div>
                </div>
              </template>
              <template #editorial>
                <div class="item">
                  <div class="left">
                    <div class="title">
                      {{ $t('settings.showPlaylistsByAppleMusic') }}
                    </div>
                  </div>
                  <div class="right">
                    <div class="toggle">
                      <input
                        id="show-playlists-by-apple-music"
                        v-model="showPlaylistsByAppleMusic"
                        type="checkbox"
                      />
                      <label for="show-playlists-by-apple-music"></label>
                    </div>
                  </div>
                </div>
              </template>
              <template #subtitle>
                <div class="item">
                  <div class="left">
                    <div class="title">{{
                      $t('settings.subTitleDefault')
                    }}</div>
                  </div>
                  <div class="right">
                    <div class="toggle">
                      <input
                        id="sub-title-default"
                        v-model="subTitleDefault"
                        type="checkbox"
                      />
                      <label for="sub-title-default"></label>
                    </div>
                  </div>
                </div>
              </template>
              <template #reverse>
                <div class="item">
                  <div class="left">
                    <div class="title">{{
                      $t('settings.enableReversedMode')
                    }}</div>
                  </div>
                  <div class="right">
                    <div class="toggle">
                      <input
                        id="enable-reversed-mode"
                        v-model="enableReversedMode"
                        type="checkbox"
                      />
                      <label for="enable-reversed-mode"></label>
                    </div>
                  </div>
                </div>
              </template>
              <template #extra>
                <div class="item">
                  <div class="left">
                    <div class="title" style="transform: scaleX(-1)">🐈️ 🏳️‍🌈</div>
                  </div>
                  <div class="right">
                    <div class="toggle">
                      <input
                        id="nyancat-style"
                        v-model="nyancatStyle"
                        type="checkbox"
                      />
                      <label for="nyancat-style"></label>
                    </div>
                  </div>
                </div>
              </template>
            </InterfaceLayout>
          </section>

          <!-- 2. 播放与音效 -->
          <section v-if="activeSection === 'playback'" class="settings-section">
            <InterfaceLayout name="page.settingsPlayback">
              <template #heading>
                <h3>播放与音质</h3>
              </template>
              <template #quality>
                <div class="item">
                  <div class="left">
                    <div class="title">{{
                      $t('settings.musicQuality.text')
                    }}</div>
                    <div class="description">
                      默认自动按每首歌实际可用的最高音质播放（Hi-Res → FLAC →
                      320K → 192K → 128K）；播放栏可按每首歌可用档位单独切换
                    </div>
                  </div>
                  <div class="right">
                    <select v-model="musicQuality">
                      <option value="auto">
                        {{ $t('settings.musicQuality.auto') }}
                      </option>
                      <option value="999000">Hi-Res 优先</option>
                      <option value="flac">
                        {{ $t('settings.musicQuality.lossless') }}优先 - FLAC
                      </option>
                      <option value="320000">
                        {{ $t('settings.musicQuality.high') }}优先 - 320Kbps
                      </option>
                      <option value="192000">
                        {{ $t('settings.musicQuality.medium') }}优先 - 192Kbps
                      </option>
                      <option value="128000">
                        {{ $t('settings.musicQuality.low') }} - 128Kbps
                      </option>
                    </select>
                  </div>
                </div>
              </template>
              <template #source>
                <div v-if="isElectron || isTauri" class="item">
                  <div class="left">
                    <label class="title" for="preferred-audio-source"
                      >优先播放音源</label
                    >
                    <div class="description">
                      在线播放时先尝试所选音源，不可用时自动切换。已有缓存优先使用，更改从下次加载歌曲时生效。
                    </div>
                  </div>
                  <div class="right">
                    <select
                      id="preferred-audio-source"
                      v-model="preferredAudioSource"
                    >
                      <option value="netease">网易云音乐（默认）</option>
                      <option v-if="isTauri" value="lx">
                        LX 自定义音源{{
                          !lxConfig.enabled || !lxConfig.activeScriptId
                            ? '（未就绪）'
                            : ''
                        }}
                      </option>
                      <option value="unm">
                        UNM 解灰音源{{
                          enableUnblockNeteaseMusic ? '' : '（未启用）'
                        }}
                      </option>
                    </select>
                  </div>
                </div>
              </template>
              <template #device>
                <div v-if="isDesktopElectron" class="item">
                  <div class="left">
                    <div class="title">{{ $t('settings.deviceSelector') }}</div>
                  </div>
                  <div class="right">
                    <select v-model="outputDevice">
                      <option
                        v-for="device in allOutputDevices"
                        :key="device.deviceId"
                        :value="device.deviceId"
                        :selected="device.deviceId == outputDevice"
                      >
                        {{ $t(device.label) }}
                      </option>
                    </select>
                  </div>
                </div>
              </template>
              <template #signal>
                <AudioSignalPanel v-if="isDesktopTauri || isAndroid" />
              </template>
              <template #gapless>
                <div class="item">
                  <div class="left">
                    <div class="title">无缝播放（Gapless）</div>
                    <div class="description">
                      本地与已缓存曲目在曲末零间隙平滑接续下一首（适合 Live
                      与概念专辑；与交叉淡入淡出互斥）
                    </div>
                  </div>
                  <div class="right">
                    <div class="toggle">
                      <input
                        id="enable-gapless-playback"
                        v-model="enableGaplessPlayback"
                        type="checkbox"
                      />
                      <label for="enable-gapless-playback"></label>
                    </div>
                  </div>
                </div>
              </template>
              <template #crossfade>
                <div class="item">
                  <div class="left">
                    <div class="title">切歌交叉淡入淡出（Crossfade）</div>
                    <div class="description">
                      曲末自动淡出并提前淡入下一首（开启时自动关闭无缝播放）
                    </div>
                  </div>
                  <div class="right">
                    <select v-model.number="crossfadeSeconds">
                      <option :value="0">关闭</option>
                      <option :value="2">2 秒</option>
                      <option :value="4">4 秒</option>
                      <option :value="6">6 秒</option>
                      <option :value="8">8 秒</option>
                      <option :value="10">10 秒</option>
                    </select>
                  </div>
                </div>
              </template>
              <template #loudness>
                <div class="item">
                  <div class="left">
                    <div class="title">音量均衡（响度归一化）</div>
                    <div class="description">
                      自动读取网易云曲目响度参数（vd）与本地 ReplayGain
                      标签统一响度，内置防削波保护；关闭时保持直通零开销
                    </div>
                  </div>
                  <div class="right">
                    <select v-model="loudnessNormalization">
                      <option value="off">关闭</option>
                      <option value="track">按单曲均衡</option>
                      <option value="album">按专辑均衡</option>
                      <option value="smart"
                        >智能模式（专辑顺序播放保留动态）</option
                      >
                    </select>
                  </div>
                </div>
              </template>
              <template #preload>
                <div class="item">
                  <div class="left">
                    <div class="title">预加载下一首与后续词图</div>
                    <div class="description">
                      当前歌曲播放稳定后预热下一首音源以及后续 4
                      首的详情、封面与歌词，连续切歌更流畅
                    </div>
                  </div>
                  <div class="right">
                    <div class="toggle">
                      <input
                        id="preload-next-track"
                        v-model="preloadNextTrack"
                        type="checkbox"
                      />
                      <label for="preload-next-track"></label>
                    </div>
                  </div>
                </div>
              </template>
              <template #equalizer>
                <h3>10 段音频均衡器（EQ）</h3>
                <div class="item">
                  <div class="left">
                    <div class="title">启用 Web Audio 10 段均衡器</div>
                    <div class="description">
                      实时调节 31Hz ~ 16kHz
                      十个频段增益，关闭时保持音频直通零开销
                    </div>
                  </div>
                  <div class="right">
                    <div class="toggle">
                      <input
                        id="eq-enabled"
                        v-model="eqEnabled"
                        type="checkbox"
                      />
                      <label for="eq-enabled"></label>
                    </div>
                  </div>
                </div>

                <div class="eq-panel" :class="{ disabled: !eqEnabled }">
                  <div class="eq-presets">
                    <button
                      v-for="(preset, key) in eqPresets"
                      :key="key"
                      class="preset-btn"
                      :class="{ active: eqPreset === key }"
                      :disabled="!eqEnabled"
                      @click="applyEqPreset(key)"
                    >
                      {{ preset.name }}
                    </button>
                  </div>
                  <div class="eq-sliders">
                    <div
                      v-for="(freq, idx) in eqBands"
                      :key="freq"
                      class="eq-band"
                    >
                      <span class="eq-val">{{ formatEqDb(eqGains[idx]) }}</span>
                      <input
                        type="range"
                        min="-12"
                        max="12"
                        step="1"
                        :value="eqGains[idx]"
                        :disabled="!eqEnabled"
                        class="eq-range"
                        @input="onEqBandChange(idx, $event.target.value)"
                      />
                      <span class="eq-freq">{{ formatFreq(freq) }}</span>
                    </div>
                  </div>
                </div>
              </template>
              <template #sleep>
                <h3>睡眠定时器</h3>
                <div class="item">
                  <div class="left">
                    <div class="title">
                      当前状态：{{ sleepTimerStatusText }}
                    </div>
                    <div class="description">
                      结束前 20
                      秒音量平滑渐弱淡出，到期自动暂停或退出应用，也可在底栏时钟图标随时调整
                    </div>
                  </div>
                  <div class="right">
                    <select v-model="sleepTimerAction">
                      <option value="pause">到期暂停播放</option>
                      <option value="exit">到期退出应用</option>
                    </select>
                  </div>
                </div>
                <div class="sleep-actions">
                  <button @click="setSleep(15)">15 分钟</button>
                  <button @click="setSleep(30)">30 分钟</button>
                  <button @click="setSleep(45)">45 分钟</button>
                  <button @click="setSleep(60)">60 分钟</button>
                  <button @click="setSleepAfterTrack">播完当前歌曲</button>
                  <input
                    v-model.number="customSleepMinutes"
                    type="number"
                    min="1"
                    max="360"
                    class="text-input sleep-custom-input"
                    placeholder="自定义分钟"
                  />
                  <button @click="setSleep(customSleepMinutes)">设定</button>
                  <button
                    v-if="sleepTimer.mode !== 'off'"
                    class="danger-btn"
                    @click="clearSleep"
                  >
                    取消定时
                  </button>
                </div>
              </template>
            </InterfaceLayout>
          </section>

          <!-- 3. 歌词与桌面歌词 -->
          <section v-if="activeSection === 'lyrics'" class="settings-section">
            <InterfaceLayout name="page.settingsLyrics">
              <template #heading>
                <h3>主歌词页</h3>
              </template>
              <template #translation>
                <div class="item">
                  <div class="left">
                    <div class="title">{{
                      $t('settings.showLyricsTranslation')
                    }}</div>
                  </div>
                  <div class="right">
                    <div class="toggle">
                      <input
                        id="show-lyrics-translation"
                        v-model="showLyricsTranslation"
                        type="checkbox"
                      />
                      <label for="show-lyrics-translation"></label>
                    </div>
                  </div>
                </div>
              </template>
              <template #background>
                <div class="item">
                  <div class="left">
                    <div class="title">{{
                      $t('settings.lyricsBackground.text')
                    }}</div>
                  </div>
                  <div class="right">
                    <select v-model="lyricsBackground">
                      <option :value="false">
                        {{ $t('settings.lyricsBackground.off') }}
                      </option>
                      <option :value="true">
                        {{ $t('settings.lyricsBackground.on') }}
                      </option>
                      <option value="blur">模糊封面</option>
                      <option value="dynamic">
                        {{ $t('settings.lyricsBackground.dynamic') }}
                      </option>
                    </select>
                  </div>
                </div>
              </template>
              <template #time>
                <div class="item">
                  <div class="left">
                    <div class="title">{{ $t('settings.showLyricsTime') }}</div>
                  </div>
                  <div class="right">
                    <div class="toggle">
                      <input
                        id="show-lyrics-time"
                        v-model="showLyricsTime"
                        type="checkbox"
                      />
                      <label for="show-lyrics-time"></label>
                    </div>
                  </div>
                </div>
              </template>
              <template #size>
                <div class="item">
                  <div class="left">
                    <div class="title">{{
                      $t('settings.lyricFontSize.text')
                    }}</div>
                  </div>
                  <div class="right">
                    <select v-model="lyricFontSize">
                      <option value="16">
                        {{ $t('settings.lyricFontSize.small') }} - 16px
                      </option>
                      <option value="22">
                        {{ $t('settings.lyricFontSize.medium') }} - 22px
                      </option>
                      <option value="28">
                        {{ $t('settings.lyricFontSize.large') }} - 28px
                      </option>
                      <option value="36">
                        {{ $t('settings.lyricFontSize.xlarge') }} - 36px
                      </option>
                    </select>
                  </div>
                </div>
              </template>
              <template #desktop>
                <div v-if="isDesktopTauri">
                  <InterfaceLayout name="page.settingsOsd">
                    <template #heading>
                      <h3>桌面歌词（Windows 悬浮窗）</h3>
                    </template>
                    <template #window>
                      <div class="item">
                        <div class="left">
                          <div class="title">桌面歌词窗口</div>
                          <div class="description">
                            默认全局热键：Alt+Ctrl+D 开关，Alt+Ctrl+K
                            锁定/解锁点击穿透
                          </div>
                        </div>
                        <div class="right osd-btn-group">
                          <button @click="toggleOsdWindow">
                            {{ osdOpen ? '关闭桌面歌词' : '开启桌面歌词' }}
                          </button>
                          <button v-if="osdOpen" @click="toggleOsdLock">
                            {{ osdConfig.locked ? '解锁穿透' : '锁定穿透' }}
                          </button>
                        </div>
                      </div>
                    </template>
                    <template #highlight>
                      <div class="item">
                        <div class="left">
                          <div class="title">逐字扫光高亮（YRC）</div>
                        </div>
                        <div class="right">
                          <div class="toggle">
                            <input
                              id="osd-word-progress"
                              :checked="osdConfig.showWordProgress"
                              type="checkbox"
                              @change="
                                updateOsdField(
                                  'showWordProgress',
                                  $event.target.checked
                                )
                              "
                            />
                            <label for="osd-word-progress"></label>
                          </div>
                        </div>
                      </div>
                    </template>
                    <template #layout>
                      <div class="item">
                        <div class="left">
                          <div class="title">布局模式</div>
                          <div class="description">
                            双行模式优先显示翻译，无翻译时自动预览下一句歌词
                          </div>
                        </div>
                        <div class="right">
                          <select
                            :value="osdConfig.layout"
                            @change="
                              updateOsdField('layout', $event.target.value)
                            "
                          >
                            <option value="double"
                              >双行（含翻译 / 下句预览）</option
                            >
                            <option value="single">单行极简</option>
                          </select>
                        </div>
                      </div>
                    </template>
                    <template #translation>
                      <div class="item">
                        <div class="left">
                          <div class="title">显示翻译行</div>
                        </div>
                        <div class="right">
                          <div class="toggle">
                            <input
                              id="osd-show-translation"
                              :checked="osdConfig.showTranslation"
                              type="checkbox"
                              @change="
                                updateOsdField(
                                  'showTranslation',
                                  $event.target.checked
                                )
                              "
                            />
                            <label for="osd-show-translation"></label>
                          </div>
                        </div>
                      </div>
                    </template>
                    <template #align>
                      <div class="item">
                        <div class="left">
                          <div class="title">文字对齐方式</div>
                        </div>
                        <div class="right">
                          <select
                            :value="osdConfig.align"
                            @change="
                              updateOsdField('align', $event.target.value)
                            "
                          >
                            <option value="left">左对齐</option>
                            <option value="center">居中</option>
                            <option value="right">右对齐</option>
                          </select>
                        </div>
                      </div>
                    </template>
                    <template #font>
                      <div class="item">
                        <div class="left">
                          <div class="title">字体</div>
                        </div>
                        <div class="right">
                          <select
                            :value="osdConfig.fontFamily"
                            @change="
                              updateOsdField('fontFamily', $event.target.value)
                            "
                          >
                            <option value="">系统默认（微软雅黑）</option>
                            <option value="'Microsoft YaHei UI'"
                              >微软雅黑 UI</option
                            >
                            <option value="'HarmonyOS Sans SC'"
                              >HarmonyOS Sans</option
                            >
                            <option value="'Noto Sans SC'">思源黑体</option>
                            <option value="'DengXian'">等线</option>
                            <option value="'KaiTi'">楷体</option>
                            <option value="'SimSun'">宋体</option>
                          </select>
                        </div>
                      </div>
                    </template>
                    <template #size>
                      <div class="item">
                        <div class="left">
                          <div class="title"
                            >字号（{{ osdConfig.fontSize }}px）</div
                          >
                        </div>
                        <div class="right slider-inline">
                          <input
                            type="range"
                            min="18"
                            max="54"
                            step="2"
                            :value="osdConfig.fontSize"
                            @input="
                              updateOsdField(
                                'fontSize',
                                Number($event.target.value)
                              )
                            "
                          />
                        </div>
                      </div>
                    </template>
                    <template #stroke>
                      <div class="item">
                        <div class="left">
                          <div class="title">
                            描边粗细（{{
                              Number(osdConfig.strokeWidth).toFixed(1)
                            }}px）
                          </div>
                        </div>
                        <div class="right slider-inline">
                          <input
                            type="range"
                            min="0"
                            max="2"
                            step="0.2"
                            :value="osdConfig.strokeWidth"
                            @input="
                              updateOsdField(
                                'strokeWidth',
                                Number($event.target.value)
                              )
                            "
                          />
                        </div>
                      </div>
                    </template>
                    <template #palette>
                      <div class="item">
                        <div class="left">
                          <div class="title">配色模式</div>
                        </div>
                        <div class="right color-row">
                          <select
                            :value="osdConfig.colorMode"
                            @change="
                              updateOsdField('colorMode', $event.target.value)
                            "
                          >
                            <option value="cover">封面智能渐变取色</option>
                            <option value="custom">自定义双色渐变</option>
                          </select>
                          <input
                            v-if="osdConfig.colorMode === 'custom'"
                            type="color"
                            :value="osdConfig.fontColor"
                            title="主颜色"
                            class="color-picker"
                            @input="
                              updateOsdField('fontColor', $event.target.value)
                            "
                          />
                          <input
                            v-if="osdConfig.colorMode === 'custom'"
                            type="color"
                            :value="osdConfig.fontColor2"
                            title="副颜色"
                            class="color-picker"
                            @input="
                              updateOsdField('fontColor2', $event.target.value)
                            "
                          />
                        </div>
                      </div>
                    </template>
                  </InterfaceLayout>
                </div>
              </template>
            </InterfaceLayout>
          </section>

          <!-- 4. 解灰与网络 -->
          <section v-if="activeSection === 'network'" class="settings-section">
            <InterfaceLayout name="page.settingsNetwork">
              <template #sources>
                <div v-if="isTauri" class="lx-source-section">
                  <div class="section-title-row">
                    <h3>LX 自定义音源</h3>
                    <span class="lx-status-pill" :class="lxStatusClass">
                      {{ lxStatusText }}
                    </span>
                  </div>

                  <div class="item">
                    <div class="left">
                      <div class="title">启用 LX 自定义音源</div>
                      <div class="description">
                        兼容 LX Music User API
                        v2.0.0（<code>globalThis.lx</code>），在 Rust 侧独立
                        QuickJS 沙箱中隔离运行（64MB 堆上限 + 4s 死循环中断 +
                        SSRF
                        逐跳拦截）。启用并激活脚本后，可在「播放与音效」中设为优先音源。
                      </div>
                    </div>
                    <div class="right">
                      <div class="toggle">
                        <input
                          id="lx-source-enabled"
                          :checked="lxConfig.enabled"
                          type="checkbox"
                          @change="onToggleLxEnabled($event.target.checked)"
                        />
                        <label for="lx-source-enabled"></label>
                      </div>
                    </div>
                  </div>

                  <div class="item">
                    <div class="left">
                      <div class="title">导入与管理音源脚本</div>
                      <div class="description">
                        支持本地
                        <code>.js</code>
                        文件、在线链接或粘贴源码导入；脚本存于本地配置目录，兼容绿色便携版与
                        Android
                      </div>
                    </div>
                    <div class="right osd-btn-group">
                      <button @click="importLxFromFile">导入本地 .js</button>
                      <button @click="showLxUrlBar = !showLxUrlBar"
                        >在线 URL 导入</button
                      >
                      <button @click="showLxLogsModal = !showLxLogsModal">
                        运行日志 ({{ lxLogs.length }})
                      </button>
                      <button
                        v-if="lxConfig.activeScriptId"
                        :disabled="lxBusy"
                        @click="reloadLxScript"
                      >
                        重载
                      </button>
                    </div>
                  </div>

                  <div v-if="showLxUrlBar" class="lx-inline-bar">
                    <input
                      v-model.trim="lxUrlInput"
                      class="text-input lx-url-input"
                      placeholder="输入 LX 自定义音源 .js 完整链接（https://...）"
                      @keydown.enter="importLxFromUrl"
                    />
                    <button
                      :disabled="lxBusy || !lxUrlInput"
                      @click="importLxFromUrl"
                    >
                      {{ lxBusy ? '拉取中…' : '下载并启用' }}
                    </button>
                  </div>

                  <div
                    v-if="lxRuntime.updateAlert && lxRuntime.updateAlert.log"
                    class="lx-alert-banner"
                  >
                    <div class="alert-body">
                      <strong>音源脚本更新提示：</strong>
                      <span>{{ lxRuntime.updateAlert.log }}</span>
                    </div>
                    <button
                      v-if="lxRuntime.updateAlert.updateUrl"
                      @click="openLxUpdateUrl"
                    >
                      打开更新页
                    </button>
                  </div>

                  <div v-if="lxRuntime.error" class="lx-error-banner">
                    <strong>初始化 / 运行异常：</strong>{{ lxRuntime.error }}
                  </div>

                  <div v-if="lxScripts.length" class="lx-script-list">
                    <div
                      v-for="s in lxScripts"
                      :key="s.id"
                      class="lx-script-card"
                      :class="{ active: s.id === lxConfig.activeScriptId }"
                      @click="selectLxScript(s.id)"
                    >
                      <div class="script-radio">
                        <span class="radio-dot"></span>
                      </div>
                      <div class="script-main">
                        <div class="script-head">
                          <span class="script-name">{{ s.name }}</span>
                          <span class="script-ver">{{
                            formatLxVersion(s.version)
                          }}</span>
                          <span v-if="s.author" class="script-author"
                            >by {{ s.author }}</span
                          >
                        </div>
                        <div v-if="s.description" class="script-desc">
                          {{ s.description }}
                        </div>
                        <div
                          v-if="
                            s.id === lxConfig.activeScriptId &&
                            lxCapabilityChips.length
                          "
                          class="script-caps"
                        >
                          <span
                            v-for="chip in lxCapabilityChips"
                            :key="chip.key"
                            class="cap-chip"
                            :class="{ wy: chip.key === 'wy' }"
                          >
                            {{ chip.label }}
                          </span>
                        </div>
                      </div>
                      <button
                        class="danger-btn"
                        title="删除该脚本"
                        @click.stop="deleteLxScript(s.id)"
                      >
                        删除
                      </button>
                    </div>
                  </div>
                  <div v-else class="lx-empty-box">
                    尚未导入任何 LX 自定义音源脚本。点击上方「导入本地
                    .js」或「在线 URL 导入」即可快速接入。
                  </div>

                  <div v-if="lxRuntime.status === 'ready'" class="lx-test-bar">
                    <span class="test-label">单曲解析测试</span>
                    <input
                      v-model.trim="lxTestSongId"
                      class="text-input lx-test-id"
                      placeholder="网易云歌曲 ID（例 1901371647）"
                    />
                    <select v-model="lxTestQuality" class="lx-test-select">
                      <option value="hires">Hi-Res</option>
                      <option value="lossless">FLAC</option>
                      <option value="exhigh">320K</option>
                      <option value="standard">128K</option>
                    </select>
                    <button :disabled="lxTesting" @click="runLxTest">
                      {{ lxTesting ? '解析中…' : '测试解析' }}
                    </button>
                  </div>
                  <div v-if="lxTestResult" class="lx-test-output">
                    {{ lxTestResult }}
                  </div>

                  <div v-if="showLxLogsModal" class="lx-logs-panel">
                    <div class="logs-head">
                      <span
                        >QuickJS 沙箱控制台日志（最新优先 · 共
                        {{ lxLogs.length }} 条）</span
                      >
                      <div class="logs-actions">
                        <button @click="clearLxLogs">清空</button>
                        <button @click="showLxLogsModal = false">收起</button>
                      </div>
                    </div>
                    <div v-if="!lxLogs.length" class="logs-empty"
                      >暂无脚本输出日志</div
                    >
                    <div v-else class="logs-scroll">
                      <div
                        v-for="(entry, i) in reversedLxLogs"
                        :key="`${entry.ts}-${i}`"
                        class="log-line"
                        :class="`lv-${entry.level}`"
                      >
                        <span v-if="entry.ts" class="log-ts">{{
                          formatLogTime(entry.ts)
                        }}</span>
                        <span class="log-lv">[{{ entry.level }}]</span>
                        <span class="log-msg">{{ entry.message }}</span>
                      </div>
                    </div>
                  </div>
                </div>
              </template>
              <template #unblock>
                <div v-if="isElectron" class="unm-configuration">
                  <h3>UnblockNeteaseMusic 解灰</h3>
                  <div class="item">
                    <div class="left">
                      <div class="title">
                        {{ $t('settings.unm.enable') }}
                        <a
                          href="https://github.com/UnblockNeteaseMusic/server"
                          target="blank"
                          >UnblockNeteaseMusic</a
                        >
                      </div>
                    </div>
                    <div class="right">
                      <div class="toggle">
                        <input
                          id="enable-unblock-netease-music"
                          v-model="enableUnblockNeteaseMusic"
                          type="checkbox"
                        />
                        <label for="enable-unblock-netease-music"></label>
                      </div>
                    </div>
                  </div>

                  <div class="item">
                    <div class="left">
                      <div class="title">{{
                        $t('settings.unm.audioSource.title')
                      }}</div>
                      <div class="description">
                        当前内置音源：<code>{{
                          isAndroid
                            ? 'bilibili, kugou'
                            : 'ytdl, bilibili, pyncm, kugou'
                        }}</code
                        >，留空使用默认顺序。
                      </div>
                    </div>
                    <div class="right">
                      <input
                        v-model="unmSource"
                        class="text-input margin-right-0"
                        placeholder="例 ytdl, bilibili, pyncm, kugou"
                      />
                    </div>
                  </div>

                  <div class="item">
                    <div class="left">
                      <div class="title">{{
                        $t('settings.unm.enableFlac.title')
                      }}</div>
                      <div class="description">
                        {{ $t('settings.unm.enableFlac.desc') }}
                      </div>
                    </div>
                    <div class="right">
                      <div class="toggle">
                        <input
                          id="unm-enable-flac"
                          v-model="unmEnableFlac"
                          type="checkbox"
                        />
                        <label for="unm-enable-flac" />
                      </div>
                    </div>
                  </div>

                  <div class="item">
                    <div class="left">
                      <div class="title">{{
                        $t('settings.unm.searchMode.title')
                      }}</div>
                    </div>
                    <div class="right">
                      <select v-model="unmSearchMode">
                        <option value="fast-first">
                          {{ $t('settings.unm.searchMode.fast') }}
                        </option>
                        <option value="order-first">
                          {{ $t('settings.unm.searchMode.order') }}
                        </option>
                      </select>
                    </div>
                  </div>

                  <div class="item">
                    <div class="left">
                      <div class="title">{{
                        $t('settings.unm.cookie.joox')
                      }}</div>
                    </div>
                    <div class="right">
                      <input
                        v-model="unmJooxCookie"
                        class="text-input margin-right-0"
                        placeholder="wmid=..; session_key=.."
                      />
                    </div>
                  </div>

                  <div class="item">
                    <div class="left">
                      <div class="title">{{
                        $t('settings.unm.cookie.qq')
                      }}</div>
                    </div>
                    <div class="right">
                      <input
                        v-model="unmQQCookie"
                        class="text-input margin-right-0"
                        placeholder="uin=..; qm_keyst=..;"
                      />
                    </div>
                  </div>

                  <div v-if="!isAndroid" class="item">
                    <div class="left">
                      <div class="title">{{ $t('settings.unm.ytdl') }}</div>
                    </div>
                    <div class="right">
                      <input
                        v-model="unmYtDlExe"
                        class="text-input margin-right-0"
                        placeholder="ex. yt-dlp"
                      />
                    </div>
                  </div>

                  <div class="item">
                    <div class="left">
                      <div class="title">{{
                        $t('settings.unm.proxy.title')
                      }}</div>
                      <div class="description">
                        {{ $t('settings.unm.proxy.desc1') }}
                      </div>
                    </div>
                    <div class="right">
                      <input
                        v-model="unmProxyUri"
                        class="text-input margin-right-0"
                        placeholder="ex. http://127.0.0.1:7890"
                      />
                    </div>
                  </div>
                </div>
              </template>
              <template #proxy>
                <div v-if="isElectron">
                  <h3>代理</h3>
                  <div class="item">
                    <div class="left">
                      <div class="title">代理协议</div>
                      <div class="description">
                        API 请求代理即时生效；WebView2 媒体流量代理重启后生效
                      </div>
                    </div>
                    <div class="right">
                      <select v-model="proxyProtocol">
                        <option value="noProxy">关闭代理</option>
                        <option value="HTTP">HTTP 代理</option>
                        <option value="HTTPS">HTTPS 代理</option>
                      </select>
                    </div>
                  </div>
                  <div
                    id="proxy-form"
                    :class="{ disabled: proxyProtocol === 'noProxy' }"
                  >
                    <input
                      v-model="proxyServer"
                      class="text-input"
                      placeholder="服务器地址"
                      :disabled="proxyProtocol === 'noProxy'"
                    /><input
                      v-model="proxyPort"
                      class="text-input"
                      placeholder="端口"
                      type="number"
                      min="1"
                      max="65535"
                      :disabled="proxyProtocol === 'noProxy'"
                    />
                    <button @click="sendProxyConfig">更新代理</button>
                  </div>
                </div>
              </template>
              <template #address>
                <div v-if="isElectron">
                  <h3>Real IP</h3>
                  <div class="item">
                    <div class="left">
                      <div class="title">Real IP</div>
                    </div>
                    <div class="right">
                      <div class="toggle">
                        <input
                          id="enable-real-ip"
                          v-model="enableRealIP"
                          type="checkbox"
                        />
                        <label for="enable-real-ip"></label>
                      </div>
                    </div>
                  </div>
                  <div id="real-ip" :class="{ disabled: !enableRealIP }">
                    <input
                      v-model="realIP"
                      class="text-input"
                      placeholder="IP地址"
                      :disabled="!enableRealIP"
                    />
                  </div>
                </div>
              </template>
            </InterfaceLayout>
          </section>

          <!-- 5. 快捷键与第三方集成 -->
          <section
            v-if="activeSection === 'integrations'"
            class="settings-section"
          >
            <InterfaceLayout name="page.settingsIntegrations">
              <template #shortcuts>
                <div v-if="isDesktopElectron">
                  <h3>快捷键</h3>
                  <div class="item">
                    <div class="left">
                      <div class="title">{{
                        $t('settings.enableGlobalShortcut')
                      }}</div>
                    </div>
                    <div class="right">
                      <div class="toggle">
                        <input
                          id="enable-enable-global-shortcut"
                          v-model="enableGlobalShortcut"
                          type="checkbox"
                        />
                        <label for="enable-enable-global-shortcut"></label>
                      </div>
                    </div>
                  </div>
                  <div
                    id="shortcut-table"
                    :class="{ 'global-disabled': !enableGlobalShortcut }"
                    tabindex="0"
                    @keydown="handleShortcutKeydown"
                  >
                    <div class="row row-head">
                      <div class="col">功能</div>
                      <div class="col">快捷键</div>
                      <div class="col">全局快捷键</div>
                    </div>
                    <div
                      v-for="shortcut in settings.shortcuts"
                      :key="shortcut.id"
                      class="row"
                    >
                      <div class="col">{{ shortcut.name }}</div>
                      <div class="col">
                        <div
                          class="keyboard-input"
                          :class="{
                            active:
                              shortcutInput.id === shortcut.id &&
                              shortcutInput.type === 'shortcut',
                          }"
                          @click.stop="
                            readyToRecordShortcut(shortcut.id, 'shortcut')
                          "
                        >
                          {{
                            shortcutInput.id === shortcut.id &&
                            shortcutInput.type === 'shortcut' &&
                            recordedShortcutComputed !== ''
                              ? formatShortcut(recordedShortcutComputed)
                              : formatShortcut(shortcut.shortcut)
                          }}
                        </div>
                      </div>
                      <div class="col">
                        <div
                          class="keyboard-input"
                          :class="{
                            active:
                              shortcutInput.id === shortcut.id &&
                              shortcutInput.type === 'globalShortcut' &&
                              enableGlobalShortcut,
                          }"
                          @click.stop="
                            readyToRecordShortcut(shortcut.id, 'globalShortcut')
                          "
                          >{{
                            shortcutInput.id === shortcut.id &&
                            shortcutInput.type === 'globalShortcut' &&
                            recordedShortcutComputed !== ''
                              ? formatShortcut(recordedShortcutComputed)
                              : formatShortcut(shortcut.globalShortcut)
                          }}</div
                        >
                      </div>
                    </div>
                    <button
                      class="restore-default-shortcut"
                      @click="restoreDefaultShortcuts"
                      >恢复默认快捷键</button
                    >
                  </div>
                </div>
              </template>
              <template #heading>
                <h3>第三方集成</h3>
              </template>
              <template #lastfm>
                <div class="item">
                  <div class="left">
                    <div class="title">
                      {{
                        isLastfmConnected
                          ? `已连接到 Last.fm (${lastfm.name})`
                          : '连接 Last.fm'
                      }}
                    </div>
                    <div class="description">
                      授权页将在系统浏览器打开，完成后通过本地 127.0.0.1:27232
                      自动回调登录
                    </div>
                  </div>
                  <div class="right">
                    <button
                      v-if="isLastfmConnected"
                      @click="lastfmDisconnect()"
                    >
                      断开连接
                    </button>
                    <button v-else @click="lastfmConnect()">授权连接</button>
                  </div>
                </div>
              </template>
              <template #discord>
                <div v-if="isDesktopElectron" class="item">
                  <div class="left">
                    <div class="title">
                      {{ $t('settings.enableDiscordRichPresence') }}
                    </div>
                  </div>
                  <div class="right">
                    <div class="toggle">
                      <input
                        id="enable-discord-rich-presence"
                        v-model="enableDiscordRichPresence"
                        type="checkbox"
                      />
                      <label for="enable-discord-rich-presence"></label>
                    </div>
                  </div>
                </div>
              </template>
            </InterfaceLayout>
          </section>

          <!-- 5.5 插件与外观（按需异步加载） -->
          <ExtensionManagerPanel v-if="activeSection === 'extensions'" />

          <!-- 6. 缓存、本地音乐与关于 -->
          <section v-if="activeSection === 'storage'" class="settings-section">
            <InterfaceLayout name="page.settingsStorage">
              <template #cache>
                <div v-if="isElectron">
                  <h3>音源缓存</h3>
                  <div class="item">
                    <div class="left">
                      <div class="title">
                        {{ $t('settings.automaticallyCacheSongs') }}
                      </div>
                    </div>
                    <div class="right">
                      <div class="toggle">
                        <input
                          id="automatically-cache-songs"
                          v-model="automaticallyCacheSongs"
                          type="checkbox"
                        />
                        <label for="automatically-cache-songs"></label>
                      </div>
                    </div>
                  </div>
                  <div class="item">
                    <div class="left">
                      <div class="title">{{
                        $t('settings.cacheLimit.text')
                      }}</div>
                    </div>
                    <div class="right">
                      <select v-model="cacheLimit">
                        <option :value="false">
                          {{ $t('settings.cacheLimit.none') }}
                        </option>
                        <option :value="512">500MB</option>
                        <option :value="1024">1GB</option>
                        <option :value="2048">2GB</option>
                        <option :value="4096">4GB</option>
                        <option :value="8192">8GB</option>
                      </select>
                    </div>
                  </div>
                  <div class="item">
                    <div class="left">
                      <div class="title">
                        {{
                          $t('settings.cacheCount', {
                            song: tracksCache.length,
                            size: tracksCache.size,
                          })
                        }}
                      </div>
                    </div>
                    <div class="right">
                      <button @click="clearCache()">
                        {{ $t('settings.clearSongsCache') }}
                      </button>
                    </div>
                  </div>
                </div>
              </template>
              <template #downloads>
                <div v-if="isTauri" class="download-config-section">
                  <InterfaceLayout name="page.settingsDownloads">
                    <template #heading>
                      <div class="section-title-row">
                        <h3>多线程批量下载管理</h3>
                        <button
                          class="open-queue-btn"
                          @click="openDownloadDrawer"
                        >
                          打开下载队列<template
                            v-if="downloadSummary.active > 0"
                          >
                            （{{ downloadSummary.active }} 进行中）</template
                          >
                        </button>
                      </div>
                    </template>
                    <template #directory>
                      <div class="item">
                        <div class="left">
                          <div class="title">下载根目录</div>
                          <div class="description mono-path">
                            {{ downloadState.effectiveDir || '默认音乐目录' }}
                          </div>
                        </div>
                        <div class="right osd-btn-group">
                          <button v-if="!isAndroid" @click="chooseDownloadDir"
                            >选择目录</button
                          >
                          <button v-if="!isAndroid" @click="openDownloadRoot"
                            >打开目录</button
                          >
                        </div>
                      </div>
                    </template>
                    <template #quality>
                      <div class="item">
                        <div class="left">
                          <div class="title">默认下载音质</div>
                          <div class="description">
                            优先按目标音质拉取网易云官方源，无版权或试听自动降级并走
                            LX 自定义源与 UNM 兜底
                          </div>
                        </div>
                        <div class="right">
                          <select
                            :value="dlConfig.quality"
                            @change="
                              patchDownloadConfig({
                                quality: $event.target.value,
                              })
                            "
                          >
                            <option value="auto">最高可用（自动降级）</option>
                            <option value="hires">Hi-Res 超清无损</option>
                            <option value="lossless">无损 FLAC</option>
                            <option value="exhigh">极高 320K</option>
                            <option value="higher">较高 192K</option>
                            <option value="standard">标准 128K</option>
                          </select>
                        </div>
                      </div>
                    </template>
                    <template #concurrency>
                      <div class="item">
                        <div class="left">
                          <div class="title"
                            >并发下载线程数（{{
                              dlConfig.concurrency
                            }}
                            线程）</div
                          >
                          <div class="description">
                            多线程并发下载队列上限（1 ~
                            8），修改后即时对排队中任务生效
                          </div>
                        </div>
                        <div class="right">
                          <select
                            :value="dlConfig.concurrency"
                            @change="
                              patchDownloadConfig({
                                concurrency: Number($event.target.value),
                              })
                            "
                          >
                            <option
                              v-for="n in [1, 2, 3, 4, 5, 6, 8]"
                              :key="n"
                              :value="n"
                            >
                              {{ n }} 线程并发
                            </option>
                          </select>
                        </div>
                      </div>
                    </template>
                    <template #organize>
                      <div class="item">
                        <div class="left">
                          <div class="title">目录组织方式</div>
                          <div class="description">
                            按歌单 / 专辑 /
                            每日推荐等来源列表自动分文件夹存放，避免歌曲混堆
                          </div>
                        </div>
                        <div class="right">
                          <select
                            :value="dlConfig.folderMode"
                            @change="
                              patchDownloadConfig({
                                folderMode: $event.target.value,
                              })
                            "
                          >
                            <option value="list">按列表分目录（推荐）</option>
                            <option value="artist_album"
                              >按歌手 / 专辑分目录</option
                            >
                            <option value="flat">全部平铺在根目录</option>
                          </select>
                        </div>
                      </div>
                    </template>
                    <template #naming>
                      <div class="item">
                        <div class="left">
                          <div class="title">文件命名格式</div>
                        </div>
                        <div class="right">
                          <select
                            :value="dlConfig.fileNameFormat"
                            @change="
                              patchDownloadConfig({
                                fileNameFormat: $event.target.value,
                              })
                            "
                          >
                            <option value="artist-title">歌手 - 歌名</option>
                            <option value="title-artist">歌名 - 歌手</option>
                            <option value="index-artist-title"
                              >序号 - 歌手 - 歌名</option
                            >
                          </select>
                        </div>
                      </div>
                    </template>
                    <template #metadata>
                      <div class="item">
                        <div class="left">
                          <div class="title"
                            >自动写入 ID3 / FLAC 标签并内嵌封面</div
                          >
                          <div class="description">
                            自动写入歌名、歌手、专辑、曲目号与年份，并内嵌标准化高清封面图（兼容
                            MP3 / FLAC / M4A / OGG）
                          </div>
                        </div>
                        <div class="right">
                          <div class="toggle">
                            <input
                              id="dl-embed-cover"
                              :checked="dlConfig.embedCover"
                              type="checkbox"
                              @change="
                                patchDownloadConfig({
                                  embedCover: $event.target.checked,
                                })
                              "
                            />
                            <label for="dl-embed-cover"></label>
                          </div>
                        </div>
                      </div>
                    </template>
                    <template #lyrics>
                      <div class="item">
                        <div class="left">
                          <div class="title">自动内嵌歌词（USLT / LYRICS）</div>
                          <div class="description">
                            将标准时间轴歌词写入音频文件内部标签，本地音乐库与常见播放器可直接识别
                          </div>
                        </div>
                        <div class="right">
                          <div class="toggle">
                            <input
                              id="dl-embed-lyric"
                              :checked="dlConfig.embedLyric"
                              type="checkbox"
                              @change="
                                patchDownloadConfig({
                                  embedLyric: $event.target.checked,
                                })
                              "
                            />
                            <label for="dl-embed-lyric"></label>
                          </div>
                        </div>
                      </div>
                    </template>
                    <template #sidecar>
                      <div class="item">
                        <div class="left">
                          <div class="title">同时保存同名 .lrc 外挂歌词</div>
                        </div>
                        <div class="right">
                          <div class="toggle">
                            <input
                              id="dl-save-lrc"
                              :checked="dlConfig.saveLrcFile"
                              type="checkbox"
                              @change="
                                patchDownloadConfig({
                                  saveLrcFile: $event.target.checked,
                                })
                              "
                            />
                            <label for="dl-save-lrc"></label>
                          </div>
                        </div>
                      </div>
                    </template>
                    <template #translation>
                      <div class="item">
                        <div class="left">
                          <div class="title">歌词自动合并中文翻译</div>
                        </div>
                        <div class="right">
                          <div class="toggle">
                            <input
                              id="dl-merge-trans"
                              :checked="dlConfig.mergeTransLyric"
                              type="checkbox"
                              @change="
                                patchDownloadConfig({
                                  mergeTransLyric: $event.target.checked,
                                })
                              "
                            />
                            <label for="dl-merge-trans"></label>
                          </div>
                        </div>
                      </div>
                    </template>
                  </InterfaceLayout>
                </div>
              </template>
              <template #folders>
                <div v-if="isTauri">
                  <h3>本地音乐文件夹</h3>
                  <div class="item">
                    <div class="left">
                      <div class="title">
                        已扫描 {{ localMusic.tracks.length }} 首本地音频
                      </div>
                      <div class="description">
                        支持 MP3 / FLAC / WAV / M4A / AAC / OGG /
                        OPUS，自动读取标签与内嵌封面，可在「音乐库 →
                        本地音乐」播放
                      </div>
                    </div>
                    <div class="right osd-btn-group">
                      <button v-if="isAndroid" @click="requestAudioPermission">
                        授权音频权限
                      </button>
                      <button @click="addLocalMusicDir">
                        {{ isAndroid ? '添加手机音乐目录' : '添加文件夹' }}
                      </button>
                      <button
                        v-if="localMusic.dirs.length"
                        :disabled="localMusic.loading"
                        @click="rescanLocalMusic"
                      >
                        {{ localMusic.loading ? '扫描中...' : '重新扫描' }}
                      </button>
                    </div>
                  </div>
                  <div v-if="localMusic.dirs.length" class="local-dirs-list">
                    <div
                      v-for="dir in localMusic.dirs"
                      :key="dir"
                      class="dir-row"
                    >
                      <span class="dir-path">{{ dir }}</span>
                      <button
                        class="danger-btn"
                        @click="removeLocalMusicDir(dir)"
                      >
                        移除
                      </button>
                    </div>
                  </div>
                </div>
              </template>
              <template #about>
                <div class="footer">
                  <p class="author">
                    MADE BY
                    <a href="http://github.com/qier222" target="_blank"
                      >QIER222</a
                    >
                    &amp;
                    <a href="https://github.com/Saki201" target="_blank"
                      >Saki201</a
                    >
                  </p>
                  <p class="version">YesPlayMusic-T v{{ version }}</p>
                </div>
              </template>
            </InterfaceLayout>
          </section>
        </div>
      </template>
    </InterfaceLayout>
  </PageLayout>
</template>

<script>
import InterfaceLayout from '@/extensions/interface/InterfaceLayout.vue';
import PageLayout from '@/extensions/PageLayout.vue';
import { mapState, mapActions } from 'vuex';
import { isLooseLoggedIn, doLogout } from '@/utils/auth';
import { auth as lastfmAuth } from '@/api/lastfm';
import {
  changeAppearance,
  applyWindowBackdrop,
  applyBackgroundAppearance,
  applyAppFontFamily,
  bytesToSize,
} from '@/utils/common';
import { countDBSize, clearDB } from '@/utils/db';
import { EQ_BANDS, EQ_PRESETS } from '@/utils/audioEngine';
import { isAndroidEnv, requestAndroidAudioPermission } from '@/utils/mobile';
import {
  refreshLxState,
  lxImportFile,
  lxImportUrl,
  lxSelectScript,
  lxSetEnabled,
  lxReloadActive,
  lxDeleteScript,
  lxClearLogs,
  lxTestResolve,
  refreshDownloadState,
  updateDownloadConfig,
  pickDownloadDir,
  downloadOpenFolder,
} from '@/utils/downloadClient';
import {
  loadLocalMusicState,
  pickLocalMusicDir,
  scanLocalMusicDirs,
} from '@/utils/localMusicClient';
import { defineAsyncComponent } from 'vue';
import pkg from '../../package.json';

const ExtensionManagerPanel = defineAsyncComponent(
  () => import('@/extensions/ExtensionManagerPanel.vue')
);
import { getPlatformAdapter } from '@/utils/platformAdapter';

const AudioSignalPanel = defineAsyncComponent(
  () => import('@/playback/native/AudioSignalPanel.vue')
);

const platformAdapter = getPlatformAdapter();
const getIpc = () =>
  platformAdapter.capabilities.hasIpc ? platformAdapter.ipc : null;

const validShortcutCodes = ['=', '-', '~', '[', ']', ';', "'", ',', '.', '/'];

const APP_FONT_PRESETS = [
  { value: '', label: '默认（Barlow + 系统字体）' },
  { value: "'Microsoft YaHei UI'", label: '微软雅黑 UI' },
  { value: "'HarmonyOS Sans SC'", label: 'HarmonyOS Sans SC' },
  { value: "'MiSans'", label: 'MiSans' },
  { value: "'Noto Sans SC'", label: '思源黑体 (Noto Sans SC)' },
  { value: "'LXGW WenKai Screen'", label: '霞鹜文楷 (LXGW WenKai)' },
  { value: "'PingFang SC'", label: '苹方 (PingFang SC)' },
  { value: "'DengXian'", label: '等线' },
  { value: "'KaiTi'", label: '楷体' },
  { value: "'SimSun'", label: '宋体' },
];

export default {
  name: 'Settings',
  components: {
    InterfaceLayout,
    PageLayout,
    ExtensionManagerPanel,
    AudioSignalPanel,
  },
  data() {
    return {
      activeSection: 'general',
      tracksCache: {
        size: '0KB',
        length: 0,
      },
      allOutputDevices: [
        {
          deviceId: 'default',
          label: 'settings.permissionRequired',
        },
      ],
      shortcutInput: {
        id: '',
        type: '',
        recording: false,
      },
      recordedShortcut: [],
      autostartEnabled: false,
      osdOpen: false,
      osdConfig: {
        fontSize: 30,
        fontFamily: '',
        align: 'center',
        layout: 'double',
        strokeWidth: 0.6,
        showTranslation: true,
        colorMode: 'custom',
        fontColor: '#2e66f0',
        fontColor2: '#7aa2ff',
        showWordProgress: true,
        locked: false,
      },
      sleepTimerAction: 'pause',
      customSleepMinutes: 25,
      eqBands: EQ_BANDS,
      eqPresets: EQ_PRESETS,
      appFontPresets: APP_FONT_PRESETS,
      customFontMode: false,
      customFontInput: '',
      showLxUrlBar: false,
      lxUrlInput: '',
      showLxLogsModal: false,
      lxBusy: false,
      lxTestSongId: '1901371647',
      lxTestQuality: 'lossless',
      lxTesting: false,
      lxTestResult: '',
    };
  },
  computed: {
    ...mapState([
      'player',
      'settings',
      'data',
      'lastfm',
      'sleepTimer',
      'localMusic',
      'lxSourceState',
      'downloadState',
    ]),
    lxConfig() {
      return (
        this.lxSourceState?.config || {
          enabled: true,
          activeScriptId: '',
          scripts: [],
        }
      );
    },
    lxRuntime() {
      return this.lxSourceState?.runtime || { status: 'idle', sources: {} };
    },
    lxScripts() {
      return this.lxConfig.scripts || [];
    },
    lxLogs() {
      return this.lxSourceState?.logs || [];
    },
    reversedLxLogs() {
      return this.lxLogs.slice().reverse();
    },
    lxStatusClass() {
      const st = this.lxRuntime.status;
      if (!this.lxConfig.enabled) return 'idle';
      if (st === 'ready') return 'ready';
      if (st === 'loading') return 'loading';
      if (st === 'error') return 'error';
      return 'idle';
    },
    lxStatusText() {
      if (!this.lxConfig.enabled) return '已停用';
      const st = this.lxRuntime.status;
      if (st === 'ready') {
        const wy = this.lxRuntime.sources?.wy;
        if (wy) {
          return `运行中 · wy(${(wy.qualitys || []).join('/') || 'ok'})`;
        }
        return '已加载（无 wy 源）';
      }
      if (st === 'loading') return '初始化中…';
      if (st === 'error') return '加载失败';
      return '未加载脚本';
    },
    lxCapabilityChips() {
      const sources = this.lxRuntime?.sources || {};
      return Object.entries(sources).map(([key, cap]) => ({
        key,
        label: `${key.toUpperCase()} · ${(cap?.qualitys || []).join('/') || 'musicUrl'}`,
      }));
    },
    dlConfig() {
      return (
        this.downloadState?.config || {
          dir: '',
          quality: 'lossless',
          concurrency: 3,
          folderMode: 'list',
          fileNameFormat: 'artist-title',
          embedCover: true,
          embedLyric: true,
          saveLrcFile: false,
          mergeTransLyric: true,
          autoScanLocal: false,
        }
      );
    },
    downloadSummary() {
      return (
        this.downloadState?.summary || {
          active: 0,
          completed: 0,
          failed: 0,
          total: 0,
        }
      );
    },
    navTabs() {
      return [
        { id: 'general', label: '常规与外观' },
        { id: 'playback', label: '播放与音效' },
        { id: 'lyrics', label: this.isAndroid ? '歌词' : '歌词与桌面歌词' },
        { id: 'network', label: '解灰与网络' },
        {
          id: 'integrations',
          label: this.isAndroid ? '第三方集成' : '快捷键与集成',
        },
        { id: 'extensions', label: '插件与外观' },
        { id: 'storage', label: '下载、缓存与本地' },
      ];
    },
    isAndroid() {
      return isAndroidEnv();
    },
    isElectron() {
      return process.env.IS_ELECTRON;
    },
    isDesktopElectron() {
      return Boolean(this.isElectron) && !this.isAndroid;
    },
    isTauri() {
      return process.env.IS_TAURI === true;
    },
    isDesktopTauri() {
      return this.isTauri && !this.isAndroid;
    },
    version() {
      return pkg.version;
    },
    showUserInfo() {
      return isLooseLoggedIn() && this.data.user.nickname;
    },
    sleepTimerStatusText() {
      if (this.sleepTimer.mode === 'off') return '未开启';
      const act = this.sleepTimer.action === 'exit' ? '退出应用' : '暂停播放';
      if (this.sleepTimer.mode === 'afterTrack') {
        return `播完当前歌曲后${act}`;
      }
      const s = this.sleepTimer.remainingSec || 0;
      const m = Math.floor(s / 60);
      const r = String(s % 60).padStart(2, '0');
      return `剩余 ${m}:${r} 后${act}`;
    },
    recordedShortcutComputed() {
      let shortcut = [];
      this.recordedShortcut.map(e => {
        if (e.keyCode >= 65 && e.keyCode <= 90) {
          shortcut.push(e.code.replace('Key', ''));
        } else if (e.key === 'Meta') {
          shortcut.push('Command');
        } else if (['Alt', 'Control', 'Shift'].includes(e.key)) {
          shortcut.push(e.key);
        } else if (e.keyCode >= 48 && e.keyCode <= 57) {
          shortcut.push(e.code.replace('Digit', ''));
        } else if (e.keyCode >= 112 && e.keyCode <= 123) {
          shortcut.push(e.code);
        } else if (
          ['ArrowRight', 'ArrowLeft', 'ArrowUp', 'ArrowDown'].includes(e.key)
        ) {
          shortcut.push(e.code.replace('Arrow', ''));
        } else if (validShortcutCodes.includes(e.key)) {
          shortcut.push(e.key);
        }
      });
      const sortTable = { Control: 1, Shift: 2, Alt: 3, Command: 4 };
      shortcut = shortcut.sort((a, b) => {
        if (!sortTable[a] || !sortTable[b]) return 0;
        return sortTable[a] - sortTable[b];
      });
      return shortcut.join('+');
    },
    lang: {
      get() {
        return this.settings.lang;
      },
      set(lang) {
        this.$i18n.locale = lang;
        this.$store.commit('changeLang', lang);
      },
    },
    musicLanguage: {
      get() {
        return this.settings.musicLanguage ?? 'all';
      },
      set(value) {
        this.$store.commit('updateSettings', {
          key: 'musicLanguage',
          value,
        });
      },
    },
    appearance: {
      get() {
        return this.settings.appearance ?? 'auto';
      },
      set(value) {
        this.$store.commit('updateSettings', { key: 'appearance', value });
        changeAppearance(value);
      },
    },
    windowBackdrop: {
      get() {
        return this.settings.windowBackdrop || 'none';
      },
      set(value) {
        this.$store.commit('updateSettings', { key: 'windowBackdrop', value });
        applyWindowBackdrop(value, this.appearance);
      },
    },
    customBackgroundUrl() {
      return this.settings.customBackgroundUrl || '';
    },
    customBackgroundName() {
      return this.settings.customBackgroundName || '';
    },
    backgroundOpacity: {
      get() {
        const v = this.settings.backgroundOpacity;
        return Number.isFinite(Number(v)) ? Number(v) : 45;
      },
      set(value) {
        const clamped = Math.max(0, Math.min(85, Number(value) || 0));
        this.$store.commit('updateSettings', {
          key: 'backgroundOpacity',
          value: clamped,
        });
        applyBackgroundAppearance({ backgroundOpacity: clamped });
      },
    },
    backgroundBlur: {
      get() {
        const v = this.settings.backgroundBlur;
        return Number.isFinite(Number(v)) ? Number(v) : 8;
      },
      set(value) {
        const clamped = Math.max(0, Math.min(40, Number(value) || 0));
        this.$store.commit('updateSettings', {
          key: 'backgroundBlur',
          value: clamped,
        });
        applyBackgroundAppearance({ backgroundBlur: clamped });
      },
    },
    appFontSelectValue() {
      if (this.customFontMode) return '__custom__';
      const cur = String(this.settings.appFontFamily || '').trim();
      const matched = this.appFontPresets.some(p => p.value === cur);
      return matched ? cur : '__custom__';
    },
    showCustomFontInput() {
      return this.appFontSelectValue === '__custom__';
    },
    enableTaskbarProgress: {
      get() {
        return this.settings.enableTaskbarProgress !== false;
      },
      set(value) {
        this.$store.commit('updateSettings', {
          key: 'enableTaskbarProgress',
          value,
        });
        getIpc()?.send('setTaskbarProgressEnabled', value);
      },
    },
    showPlayerTime: {
      get() {
        return this.settings.showPlayerTime !== false;
      },
      set(value) {
        this.$store.commit('updateSettings', { key: 'showPlayerTime', value });
      },
    },
    trackChangeNotify: {
      get() {
        return this.settings.trackChangeNotify || 'off';
      },
      set(value) {
        this.$store.commit('updateSettings', {
          key: 'trackChangeNotify',
          value,
        });
        if (
          value !== 'off' &&
          typeof Notification !== 'undefined' &&
          Notification.permission === 'default'
        ) {
          Notification.requestPermission().catch(() => {});
        }
      },
    },
    libraryDefaultTab: {
      get() {
        return this.settings.libraryDefaultTab || 'playlists';
      },
      set(value) {
        this.$store.commit('updateSettings', {
          key: 'libraryDefaultTab',
          value,
        });
      },
    },
    enableGaplessPlayback: {
      get() {
        return this.settings.enableGaplessPlayback === true;
      },
      set(value) {
        const enabled = Boolean(value);
        this.$store.commit('updateSettings', {
          key: 'enableGaplessPlayback',
          value: enabled,
        });
        if (enabled && (Number(this.settings.crossfadeSeconds) || 0) > 0) {
          this.$store.commit('updateSettings', {
            key: 'crossfadeSeconds',
            value: 0,
          });
        }
        if (enabled && this.settings.preloadNextTrack === false) {
          this.$store.commit('updateSettings', {
            key: 'preloadNextTrack',
            value: true,
          });
        }
      },
    },
    crossfadeSeconds: {
      get() {
        return Number(this.settings.crossfadeSeconds) || 0;
      },
      set(value) {
        const sec = Number(value) || 0;
        this.$store.commit('updateSettings', {
          key: 'crossfadeSeconds',
          value: sec,
        });
        if (sec > 0 && this.settings.enableGaplessPlayback) {
          this.$store.commit('updateSettings', {
            key: 'enableGaplessPlayback',
            value: false,
          });
        }
      },
    },
    loudnessNormalization: {
      get() {
        return this.settings.loudnessNormalization || 'off';
      },
      set(value) {
        this.$store.commit('updateSettings', {
          key: 'loudnessNormalization',
          value,
        });
        this.player.updateLoudnessNormalization(value);
      },
    },
    preloadNextTrack: {
      get() {
        return this.settings.preloadNextTrack !== false;
      },
      set(value) {
        this.$store.commit('updateSettings', {
          key: 'preloadNextTrack',
          value: Boolean(value),
        });
        if (!value) this.player.clearPreloadedTrack();
      },
    },
    eqEnabled: {
      get() {
        return this.settings.eqEnabled === true;
      },
      set(value) {
        this.$store.commit('updateSettings', { key: 'eqEnabled', value });
        this.player.updateEqualizer(value, this.eqGains);
      },
    },
    eqPreset: {
      get() {
        return this.settings.eqPreset || 'flat';
      },
      set(value) {
        this.$store.commit('updateSettings', { key: 'eqPreset', value });
      },
    },
    eqGains() {
      const g = this.settings.eqGains;
      return Array.isArray(g) && g.length === 10
        ? g
        : [0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    },
    trayIconTheme: {
      get() {
        return this.settings.trayIconTheme ?? 'auto';
      },
      set(value) {
        this.$store.commit('updateSettings', { key: 'trayIconTheme', value });
        if (this.isElectron) getIpc()?.send('updateTrayIcon', value);
      },
    },
    preferredAudioSource: {
      get() {
        return this.settings.preferredAudioSource || 'netease';
      },
      set(value) {
        this.$store.commit('updateSettings', {
          key: 'preferredAudioSource',
          value,
        });
        this.player.clearPreloadedTrack();
      },
    },
    musicQuality: {
      get() {
        return String(this.settings.musicQuality ?? 'auto');
      },
      set(value) {
        if (String(value) === String(this.settings.musicQuality)) return;
        this.$store.commit('changeMusicQuality', value);
        this.player.clearPreloadedTrack();
        if (this.player.currentTrack?.id) {
          this.player.switchQuality(null);
        }
      },
    },
    lyricFontSize: {
      get() {
        return this.settings.lyricFontSize ?? 28;
      },
      set(value) {
        this.$store.commit('changeLyricFontSize', value);
      },
    },
    outputDevice: {
      get() {
        const isValidDevice = this.allOutputDevices.find(
          device => device.deviceId === this.settings.outputDevice
        );
        if (!this.settings.outputDevice || !isValidDevice) return 'default';
        return this.settings.outputDevice;
      },
      set(deviceId) {
        if (deviceId === this.settings.outputDevice || deviceId === undefined)
          return;
        this.$store.commit('changeOutputDevice', deviceId);
        this.player.setOutputDevice();
      },
    },
    enableUnblockNeteaseMusic: {
      get() {
        return this.settings.enableUnblockNeteaseMusic !== false;
      },
      set(value) {
        this.$store.commit('updateSettings', {
          key: 'enableUnblockNeteaseMusic',
          value,
        });
      },
    },
    showPlaylistsByAppleMusic: {
      get() {
        return this.settings.showPlaylistsByAppleMusic !== false;
      },
      set(value) {
        this.$store.commit('updateSettings', {
          key: 'showPlaylistsByAppleMusic',
          value,
        });
      },
    },
    nyancatStyle: {
      get() {
        return this.settings.nyancatStyle || false;
      },
      set(value) {
        this.$store.commit('updateSettings', { key: 'nyancatStyle', value });
      },
    },
    automaticallyCacheSongs: {
      get() {
        return this.settings.automaticallyCacheSongs || false;
      },
      set(value) {
        this.$store.commit('updateSettings', {
          key: 'automaticallyCacheSongs',
          value,
        });
      },
    },
    showLyricsTranslation: {
      get() {
        return this.settings.showLyricsTranslation;
      },
      set(value) {
        this.$store.commit('updateSettings', {
          key: 'showLyricsTranslation',
          value,
        });
      },
    },
    lyricsBackground: {
      get() {
        return this.settings.lyricsBackground || false;
      },
      set(value) {
        this.$store.commit('updateSettings', {
          key: 'lyricsBackground',
          value,
        });
      },
    },
    showLyricsTime: {
      get() {
        return this.settings.showLyricsTime;
      },
      set(value) {
        this.$store.commit('updateSettings', { key: 'showLyricsTime', value });
      },
    },
    closeAppOption: {
      get() {
        return this.settings.closeAppOption;
      },
      set(value) {
        this.$store.commit('updateSettings', { key: 'closeAppOption', value });
      },
    },
    enableDiscordRichPresence: {
      get() {
        return this.settings.enableDiscordRichPresence;
      },
      set(value) {
        this.$store.commit('updateSettings', {
          key: 'enableDiscordRichPresence',
          value,
        });
      },
    },
    subTitleDefault: {
      get() {
        return this.settings.subTitleDefault;
      },
      set(value) {
        this.$store.commit('updateSettings', { key: 'subTitleDefault', value });
      },
    },
    enableReversedMode: {
      get() {
        return this.settings.enableReversedMode || false;
      },
      set(value) {
        this.$store.commit('updateSettings', {
          key: 'enableReversedMode',
          value,
        });
        if (value === false) this.$store.state.player.reversed = false;
      },
    },
    enableGlobalShortcut: {
      get() {
        return this.settings.enableGlobalShortcut;
      },
      set(value) {
        this.$store.commit('updateSettings', {
          key: 'enableGlobalShortcut',
          value,
        });
      },
    },
    showLibraryDefault: {
      get() {
        return this.settings.showLibraryDefault || false;
      },
      set(value) {
        this.$store.commit('updateSettings', {
          key: 'showLibraryDefault',
          value,
        });
      },
    },
    cacheLimit: {
      get() {
        return this.settings.cacheLimit || false;
      },
      set(value) {
        this.$store.commit('updateSettings', { key: 'cacheLimit', value });
      },
    },
    proxyProtocol: {
      get() {
        return this.settings.proxyConfig?.protocol || 'noProxy';
      },
      set(value) {
        let config = this.settings.proxyConfig || {};
        config.protocol = value;
        if (value === 'noProxy') {
          getIpc()?.send('removeProxy');
          this.showToast('已关闭代理');
        }
        this.$store.commit('updateSettings', {
          key: 'proxyConfig',
          value: config,
        });
      },
    },
    proxyServer: {
      get() {
        return this.settings.proxyConfig?.server || '';
      },
      set(value) {
        let config = this.settings.proxyConfig || {};
        config.server = value;
        this.$store.commit('updateSettings', {
          key: 'proxyConfig',
          value: config,
        });
      },
    },
    proxyPort: {
      get() {
        return this.settings.proxyConfig?.port || '';
      },
      set(value) {
        let config = this.settings.proxyConfig || {};
        config.port = value;
        this.$store.commit('updateSettings', {
          key: 'proxyConfig',
          value: config,
        });
      },
    },
    enableRealIP: {
      get() {
        return this.settings.enableRealIP || false;
      },
      set(value) {
        this.$store.commit('updateSettings', { key: 'enableRealIP', value });
      },
    },
    realIP: {
      get() {
        return this.settings.realIP || '';
      },
      set(value) {
        this.$store.commit('updateSettings', { key: 'realIP', value });
      },
    },
    unmSource: {
      get() {
        return this.settings.unmSource || '';
      },
      set(value) {
        this.$store.commit('updateSettings', {
          key: 'unmSource',
          value: value ? String(value) : '',
        });
      },
    },
    unmSearchMode: {
      get() {
        return this.settings.unmSearchMode || 'fast-first';
      },
      set(value) {
        this.$store.commit('updateSettings', { key: 'unmSearchMode', value });
      },
    },
    unmEnableFlac: {
      get() {
        return this.settings.unmEnableFlac || false;
      },
      set(value) {
        this.$store.commit('updateSettings', {
          key: 'unmEnableFlac',
          value: value || false,
        });
      },
    },
    unmProxyUri: {
      get() {
        return this.settings.unmProxyUri || '';
      },
      set(value) {
        this.$store.commit('updateSettings', {
          key: 'unmProxyUri',
          value: value ? String(value) : '',
        });
      },
    },
    unmJooxCookie: {
      get() {
        return this.settings.unmJooxCookie || '';
      },
      set(value) {
        this.$store.commit('updateSettings', {
          key: 'unmJooxCookie',
          value: value ? String(value) : '',
        });
      },
    },
    unmQQCookie: {
      get() {
        return this.settings.unmQQCookie || '';
      },
      set(value) {
        this.$store.commit('updateSettings', {
          key: 'unmQQCookie',
          value: value ? String(value) : '',
        });
      },
    },
    unmYtDlExe: {
      get() {
        return this.settings.unmYtDlExe || '';
      },
      set(value) {
        this.$store.commit('updateSettings', {
          key: 'unmYtDlExe',
          value: value ? String(value) : '',
        });
      },
    },
    isLastfmConnected() {
      return this.lastfm.key !== undefined;
    },
  },
  watch: {
    'lastfm.key'(key) {
      if (key) this.stopLastfmSync();
    },
  },
  created() {
    this.initSettingsView();
  },
  beforeUnmount() {
    this.stopLastfmSync();
  },
  methods: {
    ...mapActions(['showToast']),
    initSettingsView() {
      const savedFont = String(this.settings.appFontFamily || '').trim();
      const isPreset = this.appFontPresets.some(p => p.value === savedFont);
      this.customFontMode = Boolean(savedFont && !isPreset);
      this.customFontInput = savedFont.replace(/^['"]|['"]$/g, '');
      this.countDBSize();
      if (this.isDesktopElectron) this.getAllOutputDevices();
      if (this.isTauri) {
        if (!this.isAndroid) {
          this.loadAutostart();
          this.loadOsdState();
        }
        this.loadLocalMusicInfo();
        refreshLxState().catch(() => {});
        refreshDownloadState().catch(() => {});
      }
    },
    async onToggleLxEnabled(enabled) {
      try {
        await lxSetEnabled(enabled);
        this.showToast(
          enabled ? '已启用 LX 自定义音源' : '已停用 LX 自定义音源'
        );
      } catch (err) {
        this.showToast(`切换失败：${err}`);
      }
    },
    async importLxFromFile() {
      this.lxBusy = true;
      try {
        const res = await lxImportFile();
        if (!res) return;
        if (res.error) {
          this.showToast(`脚本已导入但初始化失败：${res.error}`);
        } else {
          this.showToast(`已导入并启用：${res.imported?.name || 'LX 音源'}`);
        }
      } catch (err) {
        this.showToast(`导入失败：${err}`);
      } finally {
        this.lxBusy = false;
      }
    },
    async importLxFromUrl() {
      if (!this.lxUrlInput) return;
      this.lxBusy = true;
      try {
        const res = await lxImportUrl(this.lxUrlInput);
        if (res?.error) {
          this.showToast(`脚本已下载但初始化失败：${res.error}`);
        } else {
          this.lxUrlInput = '';
          this.showLxUrlBar = false;
          this.showToast(`已导入并启用：${res?.imported?.name || 'LX 音源'}`);
        }
      } catch (err) {
        this.showToast(`在线导入失败：${err}`);
      } finally {
        this.lxBusy = false;
      }
    },
    async selectLxScript(id) {
      if (id === this.lxConfig.activeScriptId) return;
      this.lxBusy = true;
      try {
        await lxSelectScript(id);
        this.showToast('已切换激活的 LX 自定义音源');
      } catch (err) {
        this.showToast(`切换脚本失败：${err}`);
      } finally {
        this.lxBusy = false;
      }
    },
    async reloadLxScript() {
      this.lxBusy = true;
      try {
        await lxReloadActive();
        this.showToast('已重载 LX 自定义音源沙箱');
      } catch (err) {
        this.showToast(`重载失败：${err}`);
      } finally {
        this.lxBusy = false;
      }
    },
    async deleteLxScript(id) {
      try {
        await lxDeleteScript(id);
        this.showToast('已删除自定义音源脚本');
      } catch (err) {
        this.showToast(`删除失败：${err}`);
      }
    },
    async clearLxLogs() {
      await lxClearLogs().catch(() => {});
    },
    openLxUpdateUrl() {
      const url = this.lxRuntime?.updateAlert?.updateUrl;
      if (url) window.open(url);
    },
    async runLxTest() {
      if (!this.lxTestSongId) return;
      this.lxTesting = true;
      this.lxTestResult = '';
      try {
        const res = await lxTestResolve(this.lxTestSongId, this.lxTestQuality);
        if (res?.url) {
          this.lxTestResult = `✓ 解析成功 [${res.quality} / ${(res.ext || '').toUpperCase()}] ${res.url}`;
        } else {
          this.lxTestResult = '未返回可用播放链接';
        }
      } catch (err) {
        this.lxTestResult = `✕ 解析失败：${err}`;
      } finally {
        this.lxTesting = false;
      }
    },
    openDownloadDrawer() {
      this.$store.commit('setShowDownloadDrawer', true);
    },
    async patchDownloadConfig(patch) {
      const next = { ...this.dlConfig, ...patch };
      try {
        await updateDownloadConfig(next);
      } catch (err) {
        this.showToast(`保存下载设置失败：${err}`);
      }
    },
    async chooseDownloadDir() {
      try {
        const picked = await pickDownloadDir();
        if (picked) {
          await this.patchDownloadConfig({ dir: picked });
          this.showToast(`下载目录已设为 ${picked}`);
        }
      } catch (err) {
        this.showToast(`选择目录失败：${err}`);
      }
    },
    openDownloadRoot() {
      downloadOpenFolder(null).catch(err => {
        this.showToast(String(err));
      });
    },
    requestAudioPermission() {
      requestAndroidAudioPermission();
      this.showToast('已发起 Android 音频权限申请');
    },
    loadAutostart() {
      getIpc()
        ?.invoke('getAutostart')
        .then(on => {
          this.autostartEnabled = on === true;
        })
        .catch(() => {});
    },
    toggleAutostart(enable) {
      getIpc()
        ?.invoke('setAutostart', enable)
        .then(res => {
          this.autostartEnabled = res === true;
          this.showToast(enable ? '已开启开机自启动' : '已关闭开机自启动');
        })
        .catch(err => {
          this.showToast(`自启动设置失败：${err}`);
          this.loadAutostart();
        });
    },
    loadOsdState() {
      getIpc()
        ?.invoke('osdIsOpen')
        .then(on => {
          this.osdOpen = on === true;
        })
        .catch(() => {});
      getIpc()
        ?.invoke('osdGetConfig')
        .then(cfg => {
          if (cfg && typeof cfg === 'object') {
            this.osdConfig = { ...this.osdConfig, ...cfg };
          }
        })
        .catch(() => {});
    },
    toggleOsdWindow() {
      getIpc()?.send('osdToggle');
      this.osdOpen = !this.osdOpen;
      setTimeout(() => this.loadOsdState(), 300);
    },
    toggleOsdLock() {
      const next = !this.osdConfig.locked;
      this.osdConfig.locked = next;
      getIpc()?.send('osdLock', next);
    },
    updateOsdField(key, value) {
      this.osdConfig[key] = value;
      getIpc()?.send('osdUpdateConfig', { [key]: value });
    },
    formatFreq(f) {
      return f >= 1000 ? `${f / 1000}k` : `${f}`;
    },
    formatEqDb(v) {
      const n = Number(v) || 0;
      return n > 0 ? `+${n}` : `${n}`;
    },
    formatLxVersion(ver) {
      const cleaned = String(ver || '1.0.0')
        .trim()
        .replace(/^[vV]+/, '');
      return `v${cleaned || '1.0.0'}`;
    },
    formatLogTime(ts) {
      const n = Number(ts);
      if (!Number.isFinite(n) || n <= 0) return '';
      const d = new Date(n < 1e12 ? n * 1000 : n);
      const hh = String(d.getHours()).padStart(2, '0');
      const mm = String(d.getMinutes()).padStart(2, '0');
      const ss = String(d.getSeconds()).padStart(2, '0');
      return `${hh}:${mm}:${ss}`;
    },
    applyEqPreset(key) {
      const preset = EQ_PRESETS[key];
      if (!preset) return;
      const gains = preset.gains.slice();
      this.$store.commit('updateSettings', { key: 'eqPreset', value: key });
      this.$store.commit('updateSettings', { key: 'eqGains', value: gains });
      this.player.updateEqualizer(this.eqEnabled, gains);
    },
    onEqBandChange(idx, val) {
      const gains = this.eqGains.slice();
      gains[idx] = Number(val) || 0;
      this.$store.commit('updateSettings', {
        key: 'eqPreset',
        value: 'custom',
      });
      this.$store.commit('updateSettings', { key: 'eqGains', value: gains });
      this.player.updateEqualizer(this.eqEnabled, gains);
    },
    setSleep(minutes) {
      const mins = Math.max(1, Number(minutes) || 15);
      this.player.setSleepTimer(mins, this.sleepTimerAction);
      this.showToast(
        `已设睡眠定时：${mins} 分钟后${
          this.sleepTimerAction === 'exit' ? '退出应用' : '暂停播放'
        }`
      );
    },
    setSleepAfterTrack() {
      this.player.setSleepTimerAfterTrack(this.sleepTimerAction);
      this.showToast('已设睡眠定时：播完当前歌曲');
    },
    clearSleep() {
      this.player.clearSleepTimer();
      this.showToast('已取消睡眠定时');
    },
    async loadLocalMusicInfo() {
      await loadLocalMusicState(this.$store);
    },
    async addLocalMusicDir() {
      const dir = await pickLocalMusicDir();
      if (!dir) return;
      const dirs = Array.from(new Set([...(this.localMusic.dirs || []), dir]));
      await this.scanLocalDirs(dirs);
    },
    async removeLocalMusicDir(dir) {
      const dirs = (this.localMusic.dirs || []).filter(d => d !== dir);
      await this.scanLocalDirs(dirs);
    },
    async rescanLocalMusic() {
      await this.scanLocalDirs(this.localMusic.dirs || []);
    },
    async scanLocalDirs(dirs) {
      try {
        const res = await scanLocalMusicDirs(this.$store, dirs);
        if (res) {
          this.showToast(`扫描完成，共 ${res.tracks.length} 首本地曲目`);
        }
      } catch (e) {
        this.showToast(`扫描失败：${e}`);
      }
    },
    getAllOutputDevices() {
      navigator.mediaDevices.enumerateDevices().then(devices => {
        this.allOutputDevices = devices.filter(
          device => device.kind == 'audiooutput'
        );
        if (!(
          this.allOutputDevices.length > 0 &&
          this.allOutputDevices[0].label !== ''
        )) {
          this.allOutputDevices = [
            { deviceId: 'default', label: 'settings.permissionRequired' },
          ];
        }
      });
    },
    logout() {
      doLogout();
      this.$router.push({ name: 'home' });
    },
    countDBSize() {
      countDBSize().then(data => {
        if (data === undefined) {
          this.tracksCache = { size: '0KB', length: 0 };
          return;
        }
        this.tracksCache.size = bytesToSize(data.bytes);
        this.tracksCache.length = data.length;
      });
    },
    clearCache() {
      clearDB().then(() => {
        this.countDBSize();
      });
    },
    syncLastfmFromStorage(e) {
      if (e?.type === 'storage' && e.key !== null && e.key !== 'lastfm') {
        return;
      }
      try {
        const raw = localStorage.getItem('lastfm');
        if (!raw) return;
        const parsed = JSON.parse(raw);
        if (parsed?.key) {
          this.$store.commit('updateLastfm', parsed);
          this.stopLastfmSync();
        }
      } catch {
        /* ignore */
      }
    },
    stopLastfmSync() {
      if (!this._lastfmListening) return;
      this._lastfmListening = false;
      window.removeEventListener('storage', this.syncLastfmFromStorage);
      window.removeEventListener('focus', this.syncLastfmFromStorage);
    },
    lastfmConnect() {
      this.stopLastfmSync();
      lastfmAuth();
      this._lastfmListening = true;
      window.addEventListener('storage', this.syncLastfmFromStorage);
      window.addEventListener('focus', this.syncLastfmFromStorage);
    },
    lastfmDisconnect() {
      this.stopLastfmSync();
      localStorage.removeItem('lastfm');
      this.$store.commit('updateLastfm', {});
    },
    sendProxyConfig() {
      if (this.proxyProtocol === 'noProxy') return;
      const config = this.settings.proxyConfig;
      if (
        config.server === '' ||
        !config.port ||
        config.protocol === 'noProxy'
      ) {
        getIpc()?.send('removeProxy');
      } else {
        getIpc()?.send('setProxy', config);
      }
      this.showToast('已更新代理设置');
    },
    selectSection(id) {
      this.activeSection = id;
      this.$nextTick(() => {
        const nav = this.$refs.sidebarNav;
        const activeEl = nav?.querySelector?.('.nav-item.active');
        activeEl?.scrollIntoView?.({
          inline: 'center',
          block: 'nearest',
          behavior: 'smooth',
        });
      });
    },
    clickOutside() {
      this.exitRecordShortcut();
    },
    formatShortcut(shortcut) {
      if (!shortcut) return '';
      shortcut = shortcut
        .replaceAll('+', ' + ')
        .replace('Up', '↑')
        .replace('Down', '↓')
        .replace('Right', '→')
        .replace('Left', '←');
      if (this.settings.lang === 'zh-CN') {
        shortcut = shortcut.replace('Space', '空格');
      } else if (this.settings.lang === 'zh-TW') {
        shortcut = shortcut.replace('Space', '空白鍵');
      }
      if (process.platform === 'darwin') {
        return shortcut
          .replace('CommandOrControl', '⌘')
          .replace('Command', '⌘')
          .replace('Alt', '⌥')
          .replace('Control', '⌃')
          .replace('Shift', '⇧');
      }
      return shortcut.replace('CommandOrControl', 'Ctrl');
    },
    readyToRecordShortcut(id, type) {
      if (type === 'globalShortcut' && this.enableGlobalShortcut === false) {
        return;
      }
      this.shortcutInput = { id, type, recording: true };
      this.recordedShortcut = [];
      getIpc()?.send('switchGlobalShortcutStatusTemporary', 'disable');
    },
    handleShortcutKeydown(e) {
      if (this.shortcutInput.recording === false) return;
      e.preventDefault();
      if (this.recordedShortcut.find(s => s.keyCode === e.keyCode)) return;
      this.recordedShortcut.push(e);
      if (
        (e.keyCode >= 65 && e.keyCode <= 90) ||
        (e.keyCode >= 48 && e.keyCode <= 57) ||
        (e.keyCode >= 112 && e.keyCode <= 123) ||
        ['ArrowRight', 'ArrowLeft', 'ArrowUp', 'ArrowDown'].includes(e.key) ||
        validShortcutCodes.includes(e.key)
      ) {
        this.saveShortcut();
      }
    },
    saveShortcut() {
      const { id, type } = this.shortcutInput;
      const payload = { id, type, shortcut: this.recordedShortcutComputed };
      this.$store.commit('updateShortcut', payload);
      getIpc()?.send('updateShortcut', payload);
      this.showToast('快捷键已保存');
      this.recordedShortcut = [];
    },
    exitRecordShortcut() {
      if (this.shortcutInput.recording === false) return;
      this.shortcutInput = { id: '', type: '', recording: false };
      this.recordedShortcut = [];
      getIpc()?.send('switchGlobalShortcutStatusTemporary', 'enable');
    },
    restoreDefaultShortcuts() {
      this.$store.commit('restoreDefaultShortcuts');
      getIpc()?.send('restoreDefaultShortcuts');
    },
    async pickCustomBackground() {
      if (process.env.IS_TAURI && window.__TAURI__?.core?.invoke) {
        try {
          const res = await window.__TAURI__.core.invoke(
            'pick_custom_background'
          );
          if (!res || !res.url) return;
          this.$store.commit('updateSettings', {
            key: 'customBackgroundUrl',
            value: res.url,
          });
          this.$store.commit('updateSettings', {
            key: 'customBackgroundName',
            value: res.name || '自定义图片',
          });
          applyBackgroundAppearance({ customBackgroundUrl: res.url });
          this.showToast('背景图片已应用');
        } catch (err) {
          this.showToast(
            typeof err === 'string' ? err : err?.message || '设置背景图片失败'
          );
        }
        return;
      }
      this.$refs.bgFileInput?.click();
    },
    onWebBgFileChange(e) {
      const file = e.target?.files?.[0];
      if (!file) return;
      if (file.size > 2 * 1024 * 1024) {
        this.showToast(
          'Web 模式下背景图片不能超过 2MB（避免超出本地存储配额）'
        );
        return;
      }
      const reader = new FileReader();
      reader.onload = () => {
        const dataUrl = String(reader.result || '');
        if (!dataUrl) return;
        this.$store.commit('updateSettings', {
          key: 'customBackgroundUrl',
          value: dataUrl,
        });
        this.$store.commit('updateSettings', {
          key: 'customBackgroundName',
          value: file.name || '自定义图片',
        });
        applyBackgroundAppearance({ customBackgroundUrl: dataUrl });
        this.showToast('背景图片已应用');
      };
      reader.readAsDataURL(file);
      e.target.value = '';
    },
    async clearCustomBackground() {
      if (process.env.IS_TAURI && window.__TAURI__?.core?.invoke) {
        await window.__TAURI__.core
          .invoke('clear_custom_background')
          .catch(() => {});
      }
      this.$store.commit('updateSettings', {
        key: 'customBackgroundUrl',
        value: '',
      });
      this.$store.commit('updateSettings', {
        key: 'customBackgroundName',
        value: '',
      });
      applyBackgroundAppearance({ customBackgroundUrl: '' });
      this.showToast('已清除自定义背景图片');
    },
    onAppFontPresetChange(e) {
      const val = e.target.value;
      if (val === '__custom__') {
        this.customFontMode = true;
        this.customFontInput = String(
          this.settings.appFontFamily || ''
        ).replace(/^['"]|['"]$/g, '');
        return;
      }
      this.customFontMode = false;
      this.$store.commit('updateSettings', {
        key: 'appFontFamily',
        value: val,
      });
      applyAppFontFamily(val);
    },
    onCustomFontInput() {
      const raw = String(this.customFontInput || '').trim();
      this.$store.commit('updateSettings', {
        key: 'appFontFamily',
        value: raw,
      });
      applyAppFontFamily(raw);
    },
  },
};
</script>

<style lang="scss" scoped>
.settings-page {
  display: flex;
  justify-content: center;
  align-items: flex-start;
  gap: 36px;
  margin-top: 24px;
}

.settings-sidebar {
  position: sticky;
  top: 24px;
  width: 196px;
  flex-shrink: 0;

  .sidebar-title {
    margin: 0 0 16px 12px;
    font-size: 28px;
    font-weight: 700;
    color: var(--color-text);
  }

  .sidebar-nav {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .nav-item {
    width: 100%;
    text-align: left;
    padding: 10px 14px;
    border-radius: 10px;
    font-size: 15px;
    font-weight: 600;
    color: var(--color-text);
    background: transparent;
    opacity: 0.72;
    transition: 0.16s;

    &:hover {
      opacity: 1;
      transform: none;
      background: var(--color-secondary-bg-for-transparent);
    }
    &.active {
      opacity: 1;
      color: var(--color-primary);
      background: var(--color-primary-bg-for-transparent);
    }
  }
}

.container {
  flex: 1;
  max-width: 740px;
  min-width: 0;
}

.settings-section {
  h3:first-of-type {
    margin-top: 8px;
  }
}

h3 {
  margin-top: 40px;
  padding-bottom: 10px;
  font-size: 22px;
  color: var(--color-text);
  border-bottom: 1px solid rgba(128, 128, 128, 0.18);
}

.user {
  display: flex;
  align-items: center;
  justify-content: space-between;
  background: var(--color-secondary-bg);
  color: var(--color-text);
  padding: 16px 20px;
  border-radius: 16px;
  margin-bottom: 28px;

  img.avatar {
    border-radius: 50%;
    height: 58px;
    width: 58px;
  }
  .vip-badge {
    display: inline-block;
    padding: 2px 8px;
    border-radius: 6px;
    font-size: 12px;
    font-weight: 700;
    background: rgba(217, 154, 38, 0.2);
    color: #d99a26;
  }
  .left {
    display: flex;
    align-items: center;
    .info {
      margin-left: 18px;
    }
    .nickname {
      font-size: 20px;
      font-weight: 600;
      margin-bottom: 4px;
    }
    .extra-info {
      font-size: 13px;
      .text {
        opacity: 0.68;
      }
    }
  }
  .right {
    .svg-icon {
      height: 18px;
      width: 18px;
      margin-right: 4px;
    }
    button {
      display: flex;
      align-items: center;
      font-size: 15px;
      font-weight: 600;
      border-radius: 10px;
      padding: 8px 12px;
      opacity: 0.76;
      &:hover {
        opacity: 1;
        background: #eaeffd;
        color: #335eea;
      }
    }
  }
}

.item {
  margin: 20px 0;
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
  color: var(--color-text);

  .title {
    font-size: 15px;
    font-weight: 500;
    opacity: 0.85;
  }
  .description {
    font-size: 13px;
    margin-top: 4px;
    opacity: 0.62;
    line-height: 1.45;
  }
}

.osd-btn-group {
  display: flex;
  gap: 8px;
}

.slider-inline input[type='range'] {
  width: 180px;
  accent-color: var(--color-primary);
}

.bg-picker-row {
  display: flex;
  align-items: center;
  gap: 8px;

  .bg-thumb {
    width: 44px;
    height: 30px;
    object-fit: cover;
    border-radius: 6px;
    border: 1px solid rgba(128, 128, 128, 0.25);
  }
}

.font-setting-col {
  display: flex;
  flex-direction: column;
  align-items: flex-end;
  gap: 8px;

  .font-custom-input {
    width: 210px;
    padding: 6px 10px;
    border-radius: 8px;
    font-size: 13px;
  }
}

.color-row {
  display: flex;
  align-items: center;
  gap: 8px;

  .color-picker {
    width: 36px;
    height: 36px;
    border: none;
    border-radius: 8px;
    background: transparent;
    cursor: pointer;
    padding: 0;
  }
}

.eq-panel {
  background: var(--color-secondary-bg);
  border-radius: 14px;
  padding: 16px;
  margin-bottom: 12px;
  transition: opacity 0.2s;

  &.disabled {
    opacity: 0.45;
  }

  .eq-presets {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-bottom: 16px;

    .preset-btn {
      font-size: 13px;
      padding: 6px 12px;
      border-radius: 8px;
      background: var(--color-secondary-bg-for-transparent);
      &:hover {
        transform: none;
      }
      &.active {
        background: var(--color-primary);
        color: #fff;
      }
    }
  }

  .eq-sliders {
    display: grid;
    grid-template-columns: repeat(10, 1fr);
    gap: 6px;
    align-items: center;
  }

  .eq-band {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 6px;
    color: var(--color-text);

    .eq-val {
      font-size: 11px;
      font-weight: 600;
      opacity: 0.72;
      font-variant-numeric: tabular-nums;
    }
    .eq-range {
      writing-mode: bt-lr;
      -webkit-appearance: slider-vertical;
      width: 24px;
      height: 108px;
      accent-color: var(--color-primary);
    }
    .eq-freq {
      font-size: 11px;
      opacity: 0.6;
    }
  }
}

.sleep-actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;

  .sleep-custom-input {
    width: 112px;
    margin-right: 0;
    font-size: 14px;
    padding: 7px 10px;
  }
}

.danger-btn {
  color: #e05260 !important;
  background: rgba(224, 82, 96, 0.14) !important;
}

.local-dirs-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin-top: 8px;

  .dir-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    padding: 10px 14px;
    border-radius: 10px;
    background: var(--color-secondary-bg);
    color: var(--color-text);

    .dir-path {
      font-size: 13px;
      word-break: break-all;
      opacity: 0.85;
    }
  }
}

select {
  min-width: 192px;
  max-width: 400px;
  font-weight: 600;
  border: none;
  padding: 8px 12px;
  border-radius: 8px;
  color: var(--color-text);
  background: var(--color-secondary-bg);
  appearance: none;
  &:focus {
    outline: none;
    color: var(--color-primary);
    background: var(--color-primary-bg);
  }
}

button {
  color: var(--color-text);
  background: var(--color-secondary-bg);
  padding: 8px 12px;
  font-weight: 600;
  border-radius: 8px;
  transition: 0.18s;
  &:hover {
    transform: scale(1.03);
  }
  &:active {
    transform: scale(0.96);
  }
}

input.text-input.margin-right-0 {
  margin-right: 0;
}
input.text-input {
  background: var(--color-secondary-bg);
  border: none;
  margin-right: 16px;
  padding: 8px 12px;
  border-radius: 8px;
  color: var(--color-text);
  font-weight: 600;
  font-size: 15px;
}

#proxy-form,
#real-ip {
  display: flex;
  align-items: center;
}
#proxy-form.disabled,
#real-ip.disabled {
  opacity: 0.47;
}

#shortcut-table {
  font-size: 14px;
  user-select: none;
  color: var(--color-text);
  .row {
    display: flex;
  }
  .row.row-head {
    opacity: 0.58;
    font-size: 13px;
    font-weight: 500;
  }
  .col {
    min-width: 185px;
    padding: 8px;
    display: flex;
    align-items: center;
    &:first-of-type {
      padding-left: 0;
      min-width: 150px;
    }
  }
  .keyboard-input {
    font-weight: 600;
    background-color: var(--color-secondary-bg);
    padding: 8px 12px;
    border-radius: 0.5rem;
    min-width: 150px;
    min-height: 34px;
    box-sizing: border-box;
    &.active {
      color: var(--color-primary);
      background-color: var(--color-primary-bg);
    }
  }
  .restore-default-shortcut {
    margin-top: 12px;
  }
  &.global-disabled {
    .row .col:last-child {
      opacity: 0.48;
    }
    .row.row-head .col:last-child {
      opacity: 1;
    }
  }
  &:focus {
    outline: none;
  }
}

.section-title-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  margin-bottom: 4px;
  h3 {
    margin-bottom: 0;
  }
}

.lx-source-section {
  color: var(--color-text);
  .osd-btn-group {
    flex-wrap: wrap;
    justify-content: flex-end;
    button {
      white-space: nowrap;
      flex-shrink: 0;
    }
  }
}

.lx-status-pill {
  font-size: 11px;
  font-weight: 700;
  padding: 4px 10px;
  border-radius: 999px;
  background: var(--color-secondary-bg);
  color: var(--color-text);
  opacity: 0.78;
  &.ready {
    opacity: 1;
    background: rgba(16, 185, 129, 0.16);
    color: #10b981;
  }
  &.loading {
    opacity: 1;
    background: rgba(51, 94, 234, 0.16);
    color: var(--color-primary);
  }
  &.error {
    opacity: 1;
    background: rgba(239, 68, 68, 0.16);
    color: #ef4444;
  }
}

.lx-inline-bar {
  display: flex;
  gap: 10px;
  margin: 8px 0 14px;
  .lx-url-input {
    flex: 1;
    min-width: 0;
    margin-right: 0;
  }
}

.lx-alert-banner {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 10px 14px;
  border-radius: 10px;
  background: rgba(51, 94, 234, 0.12);
  color: var(--color-text);
  font-size: 12px;
  margin-bottom: 12px;
}

.lx-error-banner {
  padding: 10px 14px;
  border-radius: 10px;
  background: rgba(239, 68, 68, 0.12);
  color: #ef4444;
  font-size: 12px;
  margin-bottom: 12px;
  word-break: break-word;
}

.lx-script-list {
  display: flex;
  flex-direction: column;
  gap: 8px;
  margin: 10px 0 14px;
}

.lx-script-card {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 12px 14px;
  border-radius: 12px;
  background: var(--color-secondary-bg);
  color: var(--color-text);
  border: 1.5px solid transparent;
  cursor: pointer;
  transition:
    border-color 0.16s,
    background 0.16s;
  .script-radio {
    flex-shrink: 0;
    .radio-dot {
      display: flex;
      align-items: center;
      justify-content: center;
      width: 18px;
      height: 18px;
      border-radius: 50%;
      border: 2px solid rgba(128, 128, 128, 0.45);
      &::after {
        content: '';
        width: 8px;
        height: 8px;
        border-radius: 50%;
        background: var(--color-primary);
        opacity: 0;
        transform: scale(0.4);
        transition: 0.15s;
      }
    }
  }
  &.active {
    border-color: var(--color-primary);
    background: var(--color-primary-bg-for-transparent);
    .script-radio .radio-dot {
      border-color: var(--color-primary);
      &::after {
        opacity: 1;
        transform: scale(1);
      }
    }
  }
  .script-main {
    flex: 1;
    min-width: 0;
  }
  .script-head {
    display: flex;
    align-items: center;
    gap: 8px;
    flex-wrap: wrap;
    .script-name {
      font-size: 14px;
      font-weight: 700;
      color: var(--color-text);
    }
    .script-ver {
      font-size: 11px;
      font-weight: 600;
      padding: 1px 6px;
      border-radius: 5px;
      background: var(--color-body-bg);
      color: var(--color-text);
      opacity: 0.85;
    }
    .script-author {
      font-size: 12px;
      color: var(--color-text);
      opacity: 0.65;
    }
  }
  .script-desc {
    margin-top: 3px;
    font-size: 12px;
    color: var(--color-text);
    opacity: 0.72;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .script-caps {
    margin-top: 7px;
    display: flex;
    gap: 6px;
    flex-wrap: wrap;
    .cap-chip {
      font-size: 10px;
      font-weight: 700;
      padding: 2px 7px;
      border-radius: 5px;
      background: var(--color-body-bg);
      color: var(--color-text);
      opacity: 0.85;
      &.wy {
        opacity: 1;
        background: rgba(139, 92, 246, 0.2);
        color: #a78bfa;
      }
    }
  }
}

.lx-empty-box {
  padding: 14px 16px;
  border-radius: 10px;
  background: var(--color-secondary-bg);
  color: var(--color-text);
  font-size: 12px;
  opacity: 0.72;
  margin-bottom: 14px;
}

.lx-test-bar {
  display: flex;
  align-items: center;
  gap: 8px;
  flex-wrap: wrap;
  margin: 8px 0 10px;
  color: var(--color-text);
  .test-label {
    font-size: 12px;
    font-weight: 700;
    color: var(--color-text);
    opacity: 0.82;
  }
  .lx-test-id {
    width: 170px;
    margin-right: 0;
  }
  .lx-test-select {
    min-width: 100px;
  }
}

.lx-test-output {
  font-family: Consolas, monospace;
  font-size: 11px;
  padding: 8px 12px;
  border-radius: 8px;
  background: var(--color-secondary-bg);
  color: var(--color-text);
  word-break: break-all;
  margin-bottom: 14px;
}

.lx-logs-panel {
  border-radius: 11px;
  background: var(--color-secondary-bg);
  color: var(--color-text);
  padding: 10px 12px;
  margin-bottom: 18px;
  .logs-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    font-size: 12px;
    font-weight: 700;
    margin-bottom: 8px;
    .logs-actions {
      display: flex;
      gap: 6px;
    }
  }
  .logs-empty {
    font-size: 12px;
    opacity: 0.6;
    padding: 8px 0;
  }
  .logs-scroll {
    max-height: 180px;
    overflow-y: auto;
    font-family: Consolas, monospace;
    font-size: 11px;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .log-line {
    display: flex;
    gap: 6px;
    word-break: break-word;
    &.lv-error {
      color: #ef4444;
    }
    &.lv-warn {
      color: #f59e0b;
    }
    .log-ts {
      flex-shrink: 0;
      opacity: 0.5;
      font-variant-numeric: tabular-nums;
    }
    .log-lv {
      flex-shrink: 0;
      font-weight: 700;
    }
  }
}

.open-queue-btn {
  font-size: 12px;
  font-weight: 700;
  padding: 6px 12px;
  border-radius: 8px;
  background: rgba(51, 94, 234, 0.14);
  color: var(--color-primary);
  white-space: nowrap;
}

.mono-path {
  font-family: Consolas, monospace;
  font-size: 12px;
  word-break: break-all;
}

.footer {
  text-align: center;
  margin-top: 4rem;
  color: var(--color-text);
  font-weight: 600;
  .author {
    font-size: 0.9rem;
  }
  .version {
    font-size: 0.88rem;
    opacity: 0.58;
    margin-top: -10px;
  }
}

.toggle {
  margin: auto;
}
.toggle input {
  opacity: 0;
  position: absolute;
}
.toggle input + label {
  position: relative;
  display: inline-block;
  user-select: none;
  transition: 0.3s ease;
  height: 30px;
  width: 50px;
  background: var(--color-secondary-bg);
  border-radius: 8px;
}
.toggle input + label:before {
  content: '';
  position: absolute;
  display: block;
  transition: 0.2s cubic-bezier(0.24, 0, 0.5, 1);
  height: 30px;
  width: 50px;
  top: 0;
  left: 0;
  border-radius: 8px;
}
.toggle input + label:after {
  content: '';
  position: absolute;
  display: block;
  box-shadow: 0 2px 6px rgba(0, 0, 0, 0.14);
  transition: 0.3s cubic-bezier(0.54, 1.6, 0.5, 1);
  background: #fff;
  height: 18px;
  width: 18px;
  top: 6px;
  left: 6px;
  border-radius: 6px;
}
.toggle input:checked + label:before {
  background: var(--color-primary);
}
.toggle input:checked + label:after {
  left: 26px;
}

@media (max-width: 960px) {
  .settings-page {
    flex-direction: column;
    gap: 16px;
  }
  .settings-sidebar {
    position: static;
    width: 100%;
    .sidebar-nav {
      flex-direction: row;
      flex-wrap: wrap;
    }
    .nav-item {
      width: auto;
    }
  }
}
</style>
