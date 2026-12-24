# 桌面模板速查表

[制作与安装](THEME-INTERFACE.md) · [完整示例包](../examples/themes/Default.ypmplugin) · [校验规则](../contracts/plugins/interface.v3.json)

表内从左到右列出模板名、默认部件顺序、可绑定字段和可调用的局部动作。名称区分大小写。每个部件只能在自己的模板内使用一次。粗体部件禁止使用 `Omit`。横线表示未提供，数据仍受授权和当前界面状态限制。登录和设置页面只开放部件编排。

## 页面

| 模板 | 部件 | bind | action |
| --- | --- | --- | --- |
| `page.home` | editorial、playlists、forYou、artists、albums、charts | date、recommendations、greeting、active、showEditorial | — |
| `page.forYou` | daily、fm | — | — |
| `page.playlist` | hero、special、liked、toolbar、tracks | count、loaded、selecting、loading | toggleSelection、clearSearch |
| `page.playlistHero` | cover、info | — | — |
| `page.playlistInfo` | badge、title、creator、summary、description、actions | count | showDescription |
| `page.playlistActions` | play、save、select、more | selecting | toggleSelection |
| `page.specialPlaylist` | title、subtitle、actions | — | — |
| `page.specialPlaylistActions` | play、save、select、more | — | — |
| `page.playlistToolbar` | search、sort | sort、order、searching | clearSearch |
| `page.playlistSort` | status、select、options | — | — |
| `page.playlistTracks` | list、selection、loadMore | — | — |
| `page.album` | hero、tracks、selection、credits、related | count、selecting、discs | toggleSelection |
| `page.albumHero` | cover、info | — | — |
| `page.albumInfo` | badge、title、subtitle、artist、summary、description、actions | title、subtitle、count | showDescription |
| `page.albumActions` | play、save、select、more | selecting | toggleSelection |
| `page.albumCredits` | time、date、company | — | — |
| `page.search` | overview、tracks、videos、playlists、empty | hasResults、artistCount、albumCount、trackCount、videoCount、playlistCount | — |
| `page.searchOverview` | artists、albums | — | — |
| `page.searchArtists` | heading、results | — | — |
| `page.searchAlbums` | heading、results | — | — |
| `page.searchTracks` | heading、results | — | — |
| `page.searchVideos` | heading、results | — | — |
| `page.searchPlaylists` | heading、results | — | — |
| `page.settings` | **navigation**、**content** | — | — |
| `page.settingsNav` | **heading**、**tabs** | — | — |
| `page.settingsGeneral` | **heading**、**language**、**appearance**、**material**、**background**、**opacity**、**blur**、**font**、**tray**、**taskbar**、**time**、**startup**、**close**、**genre**、**notifications**、**libraryTab**、**libraryDefault**、**editorial**、**subtitle**、**reverse**、**extra** | — | — |
| `page.settingsPlayback` | **heading**、**quality**、**source**、**device**、**signal**、**gapless**、**crossfade**、**loudness**、**preload**、**equalizer**、**sleep** | — | — |
| `page.settingsLyrics` | **heading**、**translation**、**background**、**time**、**size**、**desktop** | — | — |
| `page.settingsOsd` | **heading**、**window**、**highlight**、**layout**、**translation**、**align**、**font**、**size**、**stroke**、**palette** | — | — |
| `page.settingsNetwork` | **sources**、**unblock**、**proxy**、**address** | — | — |
| `page.settingsIntegrations` | **shortcuts**、**heading**、**lastfm**、**discord** | — | — |
| `page.settingsStorage` | **cache**、**downloads**、**folders**、**about** | — | — |
| `page.settingsDownloads` | **heading**、**directory**、**quality**、**concurrency**、**organize**、**naming**、**metadata**、**lyrics**、**sidecar**、**translation** | — | — |
| `page.login` | **branding**、**choices** | — | — |
| `page.loginChoices` | **account**、**username** | — | — |
| `page.loginAccount` | **branding**、**title**、**credentials**、**methods**、**notice** | — | — |
| `page.loginUsername` | **title**、**search**、**results**、**confirm** | — | — |
| `page.explore` | heading、categories、filters、playlists、loadMore | category、expanded、loading、hasMore | toggleFilters |
| `page.exploreCategories` | links、more | — | — |
| `page.library` | profile、featured、collections | tab | showLiked |
| `page.libraryFeatured` | liked、songs | — | — |
| `page.libraryCollections` | toolbar、playlists、albums、artists、videos、cloud、history、local | tab | — |
| `page.libraryToolbar` | tabs、newPlaylist、upload、local | — | — |
| `page.libraryTabs` | playlists、albums、artists、videos、cloud、history、local | tab | — |
| `page.libraryHistory` | week、all、tracks | — | — |
| `page.artist` | hero、latest、popular、albums、videos、singles、related | name、songCount、albumCount、videoCount | showDescription |
| `page.artistHero` | portrait、info | — | — |
| `page.artistInfo` | name、category、statistics、description、actions | name | showDescription |
| `page.artistActions` | play、follow、more | — | — |
| `page.artistLatest` | album、video | — | — |
| `page.artistPopular` | heading、tracks、expand | expanded、count | toggleExpanded |
| `page.artistAlbums` | heading、albums | — | — |
| `page.artistVideos` | heading、videos | — | — |
| `page.artistSingles` | heading、albums | — | — |
| `page.artistRelated` | heading、artists | — | — |
| `page.artistMV` | header、videos、loadMore | artist、count、hasMore | — |
| `page.dailyTracks` | hero、tracks、selection | count、selecting | toggleSelection |
| `page.dailyTracksHero` | heading、description、controls | — | — |
| `page.mv` | **heading**、**statistics** | title、artist | — |
| `page.mvActions` | **like**、**more** | — | — |
| `page.mvRelated` | **heading**、**videos** | count | — |
| `page.newAlbum` | heading、albums | count | — |
| `page.searchType` | heading、results、loadMore | count、category、hasMore | — |
| `page.searchTypeResults` | artists、albums、tracks、videos、playlists | category | — |

## 导航、滚动与下载

| 模板 | 部件 | bind | action |
| --- | --- | --- | --- |
| `navigation.bar` | fullscreen、history、links、**tools** | hasDock、dockCollapsed、isFullscreen、showWin32Controls | settings、focusSearch |
| `navigation.history` | dock、back、forward | hasDock、dockCollapsed | back、forward |
| `navigation.links` | home、explore、library | route | home、explore、library |
| `navigation.tools` | search、downloads、preferences、**profile**、**windowControls** | isTauri、downloadActiveCount、showDownloadDrawer、showWin32Controls | focusSearch、settings |
| `navigation.search` | icon、input | inputFocus、suggestLoading | focusSearch、closeSuggestions |
| `navigation.suggestions` | searchAll、results、loading | suggestLoading | — |
| `window.controls` | **minimize**、**maximize**、**close** | isMaximized、isFullscreen | — |
| `navigation.profileMenu` | explore、library、**settings**、login、logout、divider、github | — | settings |
| `scrollbar.track` | rail、**thumb** | active、dragging、top、thumbHeight | pageUp、pageDown |
| `scrollbar.thumb` | **grip** | active、dragging、top、thumbHeight | — |
| `download.panel` | **header**、body | activeTab、total、active、completed、failed、speed | close |
| `download.header` | **title**、directory、toolbar | activeTab、active、speed | — |
| `download.title` | summary、**close** | total、active、speed | close |
| `download.directory` | mode、path、open | mode | — |
| `download.toolbar` | tabs、bulk | activeTab、hasPaused、hasRunningOrQueued | — |
| `download.filters` | active、completed、all | activeTab、active、completed、total | active、completed、all |
| `download.bulk` | pause、resume、retry、clear | hasRunningOrQueued、hasPaused、failed、completed | — |
| `download.empty` | icon、title、description | activeTab、title | — |
| `download.row` | cover、info、actions | title、artist、status、percent、quality | — |
| `download.metadata` | heading、artist、progress | title、artist、status、percent、quality | — |
| `download.actions` | pause、resume、retry、folder、remove | status | — |

## 播放器与歌词

| 模板 | 部件 | bind | action |
| --- | --- | --- | --- |
| `player.bar` | progress、controls | playing、loading、title | toggle、lyrics、queue |
| `player.controls` | track、transport、tools | playing、fm | — |
| `player.track` | cover、metadata、like | title、artist、liked | lyrics |
| `player.metadata` | heading、subtitle | title、subtitle、artist | — |
| `player.title` | name、quality、loading | title、subtitle、quality、loading | — |
| `player.subtitle` | artist、time | artist、elapsed、duration | — |
| `player.transport` | previous、dislike、toggle、next | playing、fm | previous、toggle、next |
| `player.tools` | sleep、queue、repeat、shuffle、reverse、volume、desktopLyrics、lyrics | queueOpen、repeat、shuffle、reversed、fm、volume | queue、lyrics、mute、repeat、shuffle |
| `player.volume` | mute、slider | volume | mute |
| `player.page` | background、gradient、nowPlaying、panel | playing、title、panel、hasLyrics | toggle、comments、close |
| `player.cover` | clock、cover、controls | title、loading | — |
| `player.details` | heading、progress、media | playing、title | toggle |
| `player.heading` | info、extras | title、artist、album | — |
| `player.info` | title、byline | title、artist、album | — |
| `player.byline` | artist、album | artist、album | — |
| `player.extras` | volume、library | liked、volume | mute |
| `player.library` | like、add | liked | — |
| `player.progress` | elapsed、slider、duration | elapsed、duration | — |
| `player.media` | repeat、transport、shuffle、quality、comments、translation、romanization | playing、shuffle、repeat、panel、quality、fm | comments、repeat、shuffle |
| `player.panel` | lyrics、resume、comments | panel、hasLyrics、scrolling | resume、comments |
| `lyrics.line` | original、break、translation | text、active、translation | — |
| `player.comments` | heading、list、composer | count、loading | — |
| `slider.rail` | **progress**、**thumb** | dragging、hovering | — |
| `slider.thumb` | **handle**、**tooltip** | dragging、hovering、tooltipVisible | — |
| `button.twoTone` | **icon**、**label** | iconOnly、hasIcon | — |

## 列表、队列与菜单

| 模板 | 部件 | bind | action |
| --- | --- | --- | --- |
| `track.row` | **selection**、cover、number、metadata、album、like、duration、count、**mobileMore** | kind、number、title、subtitle、artist、artists、album、duration、playing、loading、playable、liked、selecting、selected | play、openAlbum |
| `track.metadata` | title、artist | kind、number、title、subtitle、artist、artists、album、duration、playing、loading、playable、liked、selecting、selected | — |
| `track.menu` | summary、summaryDivider、play、enqueue、removeFromQueue、actionsDivider、like、removeFromPlaylist、addToPlaylist、copyLink、download、removeFromCloud | title、liked、kind | play、enqueue |
| `cover.art` | shade、image、shadow | focused、kind | play、open |
| `cover.card` | art、caption | title、kind、playCount | open |
| `cover.caption` | count、title、subtitle | title、kind、playCount | — |
| `cover.menu` | summary、summaryDivider、play、enqueue、details、actionsDivider、like、copyLink、deletePlaylist | title、kind、liked | play、enqueue、open |
| `queue.panel` | **header**、**body** | total、upNext、count、loading、hasMore | close、locate |
| `queue.header` | title、**actions** | total、upNext、count、loading、hasMore | close、locate |
| `queue.actions` | locate、clear、**close** | total、upNext、count、loading、hasMore | close、locate |
| `queue.sections` | upNext、**playlist** | total、upNext、count、loading、hasMore | locate |
| `queue.row` | grip、cover、metadata、duration、remove | number、title、artist、duration、playing、upNext | play |
| `queue.list` | heading、empty、**rows**、loadMore | total、upNext、count、loading、hasMore | locate |
| `queue.ghost` | grip、cover、metadata | title、artist | — |
| `menu.content` | **items** | — | close |

## 窗口布局

| 模板 | 部件 | bind | action |
| --- | --- | --- | --- |
| `shell.navigation` | **scrollbar**、**navbar**、**dock** | — | — |
| `shell.overlays` | **queue**、**download**、**batch**、**toast**、**addTrack**、**newPlaylist** | — | — |
