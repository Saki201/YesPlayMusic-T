# YesPlayMusic-T 系统架构与开发规范

**开发规范 1.0 · 2026-12-15**　适用于 Windows x64 / ARM64、Android ARM64、HTML 兼容播放与第三方插件。供功能开发、插件开发、代码评审和发布验证使用。

| 基线 | 版本与范围 |
| --- | --- |
| 当前工程 | YesPlayMusic-T 1.4.7，`master@c4984fe`。文中的“现状”以这个提交为准 |
| 参考工程 | [MoeKoeMusic 1.7.3](https://github.com/MoeKoeMusic/MoeKoeMusic/blob/30f9fd5620046208032d8cd14107b40990b830f5/package.json)，对照源码链接固定到 `30f9fd5` |
| 设计状态 | 第 3 节起描述目标架构。“必须”指拟采用的约束，“建议”允许按评审结果调整，“待验证”需要原型或实机证据。已落地范围和实测边界见第 10.3 节 |
| 项目规则 | 构建、预览、跨端隔离与原创性遵循 [AGENTS.md](../AGENTS.md) |


## 阅读导航

| 开发任务 | 设计依据 | 检查与交付 |
| --- | --- | --- |
| 规划功能 | [1. 当前系统](#baseline) · [2. MoeKoeMusic 借鉴](#benchmark) | [10. 迁移路线](#roadmap) |
| 播放与系统控制 | [3. 模块边界](#architecture) · [4. 协议与状态机](#protocol) | [11. 测试矩阵](#verification) |
| 音频及后台 | [5. 数据与音源](#data) · [6. 原生音频迁移](#audio) | [12. 故障与恢复](#operations) |
| 插件开发 | [7. 插件平台](#plugins) · [8. 练习模式实例](#example) | [9. 工程规范](#engineering) |
| 架构评审 | [13. 决策与维护](#decisions) | [参考资料](#references) |

<a id="baseline"></a>

## 1. 迁移起点和动机

界面以 Vue 3、Vuex 和 Vite 组织，Tauri 2 承载应用，Rust 提供平台集成、本地服务、下载和曲库。下表记录重构前的职责分布。当前播放入口和资源生命周期见 [Phase 2 实施记录](#phase-2-facade)。

| 现状与源码入口 | 当前耦合或可复用能力 | 首次变更边界 |
| --- | --- | --- |
| [Player.js](../src/utils/Player.js) | 播放、队列、私人 FM、来源回退、预加载、睡眠和上报集中在同一个类。`_getNextTrack` 与 `_getUpcomingTrackID` 分别参与切歌和预加载 | 先提取只读状态和命令入口，按领域逐次移交职责 |
| [htmlAudioSlot.js](../src/utils/htmlAudioSlot.js) 与 [audioEngine.js](../src/utils/audioEngine.js) | 实际使用 `new Audio()`，保留 `_howler` 历史名称。已有增益、十段 EQ、响度处理和限幅 | 将元素、音效图、历史字段和事件差异封装在兼容适配器内 |
| [Player.vue](../src/components/Player.vue)、[移动歌词](../src/components/mobile/MobileLyrics.vue)、[桌面歌词页](../src/views/lyrics.vue) | 媒体控制注册散布在播放器和组件，移动返回手势依附页面，部分视图读取播放器私有字段 | 常驻外壳持有媒体键、返回栈和焦点，视图只依赖公开状态 |
| [App.vue](../src/App.vue)、[桌面外壳](../src/shells/desktopShell.js)、[移动外壳](../src/shells/mobileShell.js) | 已具备双端挂载入口 | 在既有入口注册默认组件与扩展点，保留平台隔离 |
| [歌词工具](../src/utils/lyrics.js)、[桌面浮窗](../osd-lyrics.html) | 两套解析路径容易在时间标签、翻译及偏移上产生差异 | 共用歌词文档和时钟，分别渲染 |
| [IPC](../src-tauri/src/ipc.rs)、[应用入口](../src-tauri/src/lib.rs)、[SMTC](../src-tauri/src/smtc.rs) | `update_player_state` 合并前端状态并分发至系统。播放繁忙时 WebView 挂起受限 | 区分兼容状态接收与原生快照发布，系统控制统一进入协调器 |
| [MediaPlaybackService.kt](../src-tauri/android-src/MediaPlaybackService.kt)、[MainActivity.kt](../src-tauri/android-src/MainActivity.kt) | 实际播放在 WebView，媒体服务经页面控制播放器 | 原生模式把播放列表、时钟、焦点和播放器生命周期交给服务 |
| [下载](../src-tauri/src/download.rs)、[本地库](../src-tauri/src/local_music.rs)、[LX 音源](../src-tauri/src/lx_source.rs) | 已有下载恢复、增量扫描、封面与歌词读取、QuickJS 限制及任务取消 | 复用领域服务和资源管理经验，通用插件单独授权 |
| [设置页](../src/views/settings.vue)、[配置同步](../src/store/plugins/sendSettings.js)、[原生设置](../src-tauri/src/settings.rs) | 长页面承担多类配置。前端防抖同步，Rust 有原子落盘与便携版目录逻辑 | 以配置描述表管理类型、默认值、作用域与迁移，按修订号同步 |

### 1.1 HTML 播放的实际边界

HTML 路径可继续支撑常规播放、歌词、队列、基础音效和完整的自定义界面。引入原生后端的主要收益在输出控制、连续 PCM 调度、信号链诊断及脱离 WebView 的后台运行。更换后端对音质的影响要用相同输入、音量和设备验证。

- **曲间衔接**。`_checkGapless` 用 JS 定时器提前约 45 ms 调度，旧实例延后约 120 ms 清理。事件循环、解码和设备缓冲各有时钟，采样级连续性需要测量实际输出帧。
- **输出设备**。现有 `setSinkId` 作用于媒体元素。开启 Web Audio 后路径经过 `AudioContext.destination`，两条路径都要独立验证实际设备。
- **输出规格**。音源码率和音质档位说明输入，系统混音格式与硬件状态还需要各自的证据。见 [audioFormat.js](../src/utils/audioFormat.js)。
- **后台独立性**。下一首可能依赖网页 Cookie、临时地址、IndexedDB 和页面回调。服务必须在 Activity 销毁后自行解析并播放未缓存的下一首，才算完成后台迁移。

<a id="benchmark"></a>

## 2. MoeKoeMusic 借鉴清单

MoeKoeMusic 采用 Electron 桌面外壳，播放控制器同样创建 HTML 音频元素并按需接入 Web Audio。可借鉴其功能组织、体验细节和失败反馈。本项目复用 Tauri、Rust 下载与本地索引、多音源、虚拟列表、EQ 和系统集成，界面及交互独立设计。[对照播放控制器](https://github.com/MoeKoeMusic/MoeKoeMusic/blob/30f9fd5620046208032d8cd14107b40990b830f5/src/components/player/AudioController.js#L4)

P0 优先保证已有功能完整性和扩展基础，P1 可独立迭代，P2 先验证数据源、隔离能力或维护成本。每项对应[验收用例](#verification)。

| 优先级 | 对照源码 | 本项目采用方式 | 完成判据 |
| --- | --- | --- | --- |
| P0 | [歌单详情](https://github.com/MoeKoeMusic/MoeKoeMusic/blob/30f9fd5620046208032d8cd14107b40990b830f5/src/views/PlaylistDetail.vue#L667) | [桌面](../src/views/playlist.vue) `filteredTracks` 和 [移动](../src/views/mobile/MobilePlaylist.vue) `displayedTracks` 只筛已加载记录。曲库查询服务补全搜索范围，保留分页渲染 | UX-01，跨页命中，切换歌单可取消，播放顺序与所选范围一致 |
| P0 | [云盘列表](https://github.com/MoeKoeMusic/MoeKoeMusic/blob/30f9fd5620046208032d8cd14107b40990b830f5/src/views/CloudDrive.vue#L266) | [actions.js](../src/store/actions.js) 单次请求 1000 条，改为分页获取，显示已覆盖范围、总量和失败重试 | UX-01，1001 条以上可检索，末页不重不漏 |
| P0 | [歌词处理](https://github.com/MoeKoeMusic/MoeKoeMusic/blob/30f9fd5620046208032d8cd14107b40990b830f5/src/components/player/LyricsHandler.js#L228) | 下载保留语言通道，统一增强型 LRC 与合并双语读回，保留 YRC、罗马音和声部 | UX-02，桌面、移动和浮窗得到相同活动行 |
| P0 | [扩展管理](https://github.com/MoeKoeMusic/MoeKoeMusic/blob/30f9fd5620046208032d8cd14107b40990b830f5/electron/extensions/extensionManager.js) 与 [清单说明](https://github.com/MoeKoeMusic/MoeKoeMusic/blob/30f9fd5620046208032d8cd14107b40990b830f5/plugins/extensions/README.md) | 采用清单、启停、版本管理和可发现的扩展入口。权限按 Tauri 宿主边界设计 | PL-01 至 PL-04，能在宿主内停用和恢复 |
| P1 | [音量映射](https://github.com/MoeKoeMusic/MoeKoeMusic/blob/30f9fd5620046208032d8cd14107b40990b830f5/src/components/player/AudioController.js#L13) 与 [播放控制](https://github.com/MoeKoeMusic/MoeKoeMusic/blob/30f9fd5620046208032d8cd14107b40990b830f5/src/components/PlayerControl.vue) | 低音量细调、倍速、设备断开暂停和地址过期刷新。音量曲线仅换算一次，有效期以来源响应为准 | AU-01、PB-07、WIN-01，升级无音量突变，倍速时歌词同步 |
| P1 | [云盘交互](https://github.com/MoeKoeMusic/MoeKoeMusic/blob/30f9fd5620046208032d8cd14107b40990b830f5/src/views/CloudDrive.vue) 与 [本地音乐](https://github.com/MoeKoeMusic/MoeKoeMusic/blob/30f9fd5620046208032d8cd14107b40990b830f5/src/views/LocalMusic.vue) | [library.vue](../src/views/library.vue) 当前只上传 `files[0]`。引入逐项任务、容量与进度。复用增量索引提供目录、格式和歌词筛选 | UX-03，单项可重试，重扫保持选中项 |
| P1 | [迷你窗口](https://github.com/MoeKoeMusic/MoeKoeMusic/blob/30f9fd5620046208032d8cd14107b40990b830f5/electron/miniPlayer.js) | 复用窗口服务和快照，记忆显示器与位置，支持贴边及越界恢复 | WIN-02，拔掉副屏可找回窗口，关闭窗口播放连续 |
| P1 | [设置描述](https://github.com/MoeKoeMusic/MoeKoeMusic/blob/30f9fd5620046208032d8cd14107b40990b830f5/src/config/settings.js)、[引导](https://github.com/MoeKoeMusic/MoeKoeMusic/blob/30f9fd5620046208032d8cd14107b40990b830f5/src/config/onboardingGuide.js)、[更新提示](https://github.com/MoeKoeMusic/MoeKoeMusic/blob/30f9fd5620046208032d8cd14107b40990b830f5/src/components/AppUpdateDialog.vue) | 配置驱动搜索、布局和启动页，引导按功能版本记录，更新中心复用 [update.rs](../src-tauri/src/update.rs) | UX-04，引导可跳过，更新失败可重试 |
| P1 | [歌词交互与格式](https://github.com/MoeKoeMusic/MoeKoeMusic/blob/30f9fd5620046208032d8cd14107b40990b830f5/src/components/player/LyricsHandler.js) | 拖动时用局部时间预览，释放后一次定位。KRC 以可用来源和格式样本为前提 | UX-02、PB-03，取消拖动时回到实际位置 |
| P2 | [片段标记](https://github.com/MoeKoeMusic/MoeKoeMusic/blob/30f9fd5620046208032d8cd14107b40990b830f5/src/components/player/ClimaxPoints.js) 与 [听歌识曲](https://github.com/MoeKoeMusic/MoeKoeMusic/blob/30f9fd5620046208032d8cd14107b40990b830f5/src/views/Recognize.vue) | 先验证来源接口、授权与可用性，再接入可选提供者 | UX-05，缺数据可降级，切歌丢弃旧结果 |
| P2 | [状态与控制服务](https://github.com/MoeKoeMusic/MoeKoeMusic/blob/30f9fd5620046208032d8cd14107b40990b830f5/electron/services/apiService.js) | 如需外部控制，独立配对、分开授权读取和控制，支持撤销、限流，复用播放协议 | SEC-01，未配对和已撤销客户端均无法控制 |

<a id="architecture"></a>

## 3. 目标结构和依赖规则

### 3.1 一个会话只有一个状态写入者

图中箭头表示调用方向。会话路由选中一个协调器，协调器持有队列、播放意图、计时器和当前状态。媒体键、托盘和通知栏可以在原生进程内调用同一命令入口。订阅者接收只读快照。插件管理、安全模式与后端选择由宿主持有，生命周期长于播放页。

```mermaid
flowchart TB
  UI[桌面与移动界面 / 迷你窗 / OSD] --> API[播放命令和只读快照]
  OS[媒体键 / 托盘 / SMTC / 通知栏] --> API
  EXT[第三方插件] --> HOST[插件宿主与权限校验]
  HOST --> API
  API --> ROUTE{当前会话与输出所有权}
  ROUTE --> H[HTML 协调器]
  ROUTE --> W[Windows Rust 协调器]
  ROUTE --> A[Android 服务协调器]
  H --> HA[HTML Audio / Web Audio]
  W --> WA[解码 / DSP / WASAPI]
  A --> AA[Media3 / ExoPlayer]
  H --> R[音源与缓存接口]
  W --> R
  A --> R
  R --> DATA[账号 / 本地库 / 缓存 / 在线提供者]
  ROUTE --> STATE[会话恢复点和交接记录]
```

| 模式 | 唯一状态写入者 | 平台控制与投影 |
| --- | --- | --- |
| HTML 兼容 | PlayerRuntime 执行播放操作，PlaybackCoordinator 发布会话快照 | Vuex 保存展示投影，Rust 只接收当前兼容会话的状态，现有 Android 服务转发控制 |
| Windows 原生 | Rust 播放服务 | Vuex、SMTC、任务栏、托盘、浮窗和插件共用修订号。拒绝旧 `update_player_state` 反向覆盖 |
| Android 原生 | `MediaSessionService` 内的协调器 | Kotlin 维护唯一播放列表，MediaController 与通知栏发送命令，Rust 提供解析和存储。关闭前端和 Rust 的第二条自动推进路径 |

### 3.2 目标模块与目录

下表按逻辑归属规划。迁移到相应职责时再建目录，保留已有调用方的适配层。跨域从公开入口导入，业务层依赖接口，进程入口负责装配具体实现。

| 路径或模块 | 负责 | 依赖边界 |
| --- | --- | --- |
| `contracts/playback/`、`contracts/plugins/` | 版本化数据模式、能力表、错误码、示例及契约用例 | 纯数据。类型和校验器从同一模式生成或通过一致性测试 |
| `src/playback/client/` | 协商、命令、快照缓存、重连和时钟插值 | 只依赖协议与传输接口。Vuex 单向订阅，页面草稿留在组件 |
| `src/playback/html/` | 封装 `Player.js`、音频元素、Web Audio 和历史命名 | 仅兼容层访问 `_howler`、`_lastExplicitSeekGrace` 等内部状态 |
| `src/features/{library,lyrics,settings}/` | 查询、展示模型、歌词和配置描述 | 通过仓储和播放客户端访问领域能力 |
| `src/shells/`、`src/views/`、`src/components/` | 双端布局、输入、返回栈、默认扩展点 | 平台外壳常驻，页面按需挂载。全局媒体事件只有一个注册者 |
| `src/extensions/` | 声明式视图渲染、槽位选择、授权界面和默认恢复 | 只渲染已验证的数据和操作标识，最终权限检查在可信宿主 |
| `src-tauri/src/playback/` | 会话路由、Windows 状态机、队列策略、交接与上报 | 依赖音源、引擎、时钟和存储接口。在 Android 原生模式只提供桥接和共享服务 |
| `src-tauri/src/audio/` | 解码、缓冲、DSP、设备与诊断 | 接收媒体句柄与渲染参数，报告事实。选曲、业务统计由协调器负责 |
| `src-tauri/src/media/` | 授权、解析、缓存、歌词标准化与恢复存储 | 复用已有 API、本地库和音源模块。下载与播放共享解析规则，分别管理任务 |
| `src-tauri/src/extensions/` | 包管理、授权、脚本运行时、资源追踪和安全模式 | 经公开服务接口访问能力。音源脚本、通用插件、音频模块隔离授权 |
| `src-tauri/android-src/` | 服务、控制器、焦点、通知、原生依赖初始化 | Kotlin 与 Rust 的桥接必须能独立于 Activity 启动。新增文件接入 [注入脚本](../scripts/patch-android-project.mjs) |
| `src-tauri/src/{ipc,server,lib}.rs` | 参数校验、传输适配、依赖装配、生命周期 | 业务判断留在领域服务。现有 `/player`、`/local/*` 和 `/audio-proxy` 纳入兼容清单 |

**依赖检查**　视图 → 公开客户端 → 协议，适配器 → 领域接口。领域逻辑可注入模拟时钟、解析器、引擎、存储和上报服务独立运行。共享纯计算只保留一份实现，必须跨语言实现的行为共用测试样本。每个监听器、定时器、临时文件、缓冲和授权均有归属与可重复调用的释放入口。

<a id="protocol"></a>

## 4. 播放协议与状态机

### 4.1 身份、版本和单位

连接时交换 `protocolVersion` 支持范围、当前会话与能力集合，选择最高共同主版本。无交集时返回 `INCOMPATIBLE_VERSION` 并保留宿主恢复入口。同一主版本只追加可选字段，未知命令、必需能力和权限默认拒绝。宿主应用、插件 SDK、清单、播放协议和存储模式分别版本化。

| 标识 | 生命周期与比较规则 |
| --- | --- |
| `trackKey` | 来源命名空间、稳定媒体 ID 及必要的账号范围。用于识别曲目和元数据 |
| `entryId` | 每次入队生成。重排、交接和恢复时保留。同曲可有多个条目，删除和移动按条目标识执行 |
| `sessionId` | 协调器创建、后端接管或崩溃重建时更新。客户端通过可信握手接受新会话，丢弃旧消息 |
| `playId` | 一次实际收听。换设备、重试和后端交接沿用。自然循环重新起播或播放新条目时更新 |
| `revision` / `queueRevision` | 当前会话内单调递增。前者覆盖可靠状态提交，后者覆盖队列结构、顺序、游标和插队列表的变化。准备候选 `pendingEntryId` 只更新 `revision`。成功切换时原子提交游标、插队消费与相关版本 |
| `loadGeneration` / `seekSeq` | 每次替换加载任务或定位请求递增。只接受匹配会话、条目、实例槽位、世代和最新序号的结果 |
| `clientId` / `commandId` | 宿主绑定逻辑客户端，命令 ID 标识一次逻辑请求。重试沿用相同 ID 和负载。窗口内可信重连恢复原 `clientId`，身份恢复失败时仅查询获准的原结果或核对快照，禁止以新身份重放未知结果的命令 |

跨语言传输字段用 `lowerCamelCase`，ID 用字符串，计数器限跨语言安全整数。媒体时间为整数毫秒，采样率为 Hz，PCM 长度为帧，增益标明 dB 或线性值。未知时长及不可核实规格用 `null`。浮点输入必须有限，定位校验可用区间。

### 4.2 命令、结果和快照

以下两段分别是 v1 定位请求和执行成功后的快照。定位、区间循环等绑定本轮播放的操作同时校验 `expectedEntryId` 和 `expectedPlayId`，避免单曲循环沿用条目后误收上一轮指令。暂停、停止和静音作用于当前会话。队列写入必须带 `expectedQueueRevision`，对特定项的修改另带目标 `entryId`。快照只保留游标和版本，大队列单独分页读取。

```json
{
  "protocolVersion": 1,
  "sessionId": "s-42",
  "clientId": "desktop-main",
  "commandId": "cmd-103",
  "type": "seekTo",
  "expectedEntryId": "e-9",
  "expectedPlayId": "play-7",
  "payload": { "positionMs": 20000 }
}
```

```json
{
  "protocolVersion": 1,
  "sessionId": "s-42",
  "revision": 18,
  "queueRevision": 6,
  "currentEntryId": "e-9",
  "pendingEntryId": null,
  "playId": "play-7",
  "status": "playing",
  "playWhenReady": true,
  "positionMs": 20000,
  "durationMs": 214000,
  "playbackRate": 1,
  "volume": 0.64,
  "muted": false,
  "repeatMode": "off",
  "shuffle": false,
  "reversed": false,
  "output": { "backend": "html", "mode": "system", "sampleRateHz": null, "verified": false },
  "lastError": null
}
```

| 接口组 | 目标接口 | 语义 |
| --- | --- | --- |
| 连接与查询 | `connect`、`getSnapshot`、`getQueuePage`、`getCapabilities`、`subscribe`、`getCommandResult` | 先订阅并暂存事件，再按快照版本衔接。队列分页绑定版本，变化时重新取页 |
| 播放 | `setPlaying`、`playEntry`、`next`、`previous`、`seekTo`、`stop` | 播放和暂停传目标布尔值。系统切换键由协调器按当前意图串行转换。停止取消待起播任务 |
| 队列 | `replaceQueue`、`enqueue`、`playNext`、`moveEntry`、`removeEntry`、`setQueueMode` | 批量操作一次提交，校验条目与版本。冲突返回当前版本，重读后按用户意图处理 |
| 音频 | `setVolume`、`setMuted`、`setRate`、`setQuality`、`selectOutput`、`setEffects` | 校验能力、范围、互斥条件，返回实际生效值与降级原因。输出设备及引擎选择由宿主管理 |
| 策略 | `setSleepTimer`、`setRangeLoop`、`clearRangeLoop`、`proposeNext` | 绑定条目、所有者和有效期。授权代理限制插件可用子集，协调器可撤销并说明原因 |

### 4.3 串行提交、重试与进度

1. 验证来源、协议、会话及权限。按 `(sessionId, clientId, commandId)` 查在途与已完成记录，再检查新请求的前置版本。相同负载的重试复用结果，同 ID 异负载返回 `COMMAND_CONFLICT`。
2. 每个会话串行提交状态。网络、解码准备和持久化由工作任务执行，结果携带世代返回。队列编辑形成可恢复提交后再确认。慢 I/O 期间仍能处理暂停和停止。
3. 返回 `accepted`、`completed` 或 `failed`，附命令 ID、会话、修订号及可选错误。`accepted` 代表已接收。引擎确认启动后才能公布 `playing`。被后续命令取代的请求以 `SUPERSEDED` 结束。
4. 去重记录有容量和保留期限，向调用方公布重试窗口，在途请求保留至终态。超时先查命令结果或快照。跨崩溃与窗口外结果未知时，核对恢复记录后再决定操作，禁止盲目重发 `next`、`enqueue`。内存去重的保证范围限于当前会话和保留窗口。
5. 可靠事件带 `sessionId`、`revision`、`type`、`payload` 和可选 `commandId`。旧事件丢弃，缺号、重连、恢复前台时重拉快照。插件只订阅部分事件时由宿主另分配连续订阅序号。
6. 进度与频谱使用允许丢帧的独立采样流，绑定条目、播放世代和基准修订。用单调时钟测量往返时间并校准时钟域，或按接收侧时间近似。仅 `playing` 时按速率在本地插值，暂停、缓冲、跳转、变速或恢复时重置。逐帧渲染留在本地，避免每帧 IPC。

### 4.4 状态转换

`status` 记录引擎事实，`playWhenReady` 记录用户意图，`pendingEntryId` 表示正在准备的候选。旧曲仍播放时保留其状态。后端交接使用独立的会话阶段 `active / switching / recovering`。

| 触发 | 下一状态 | 同步处理 |
| --- | --- | --- |
| 空闲、结束或错误后选曲 | `resolving → preparing` | 新建加载世代，取消过期任务，查询音源和能力 |
| 准备完成 | `playing` 或 `paused` | 读取最新意图，确认后提交当前项，清空候选并发布快照 |
| 播放中数据不足及恢复 | `buffering → playing / paused` | 冻结进度，剔除等待时长，恢复前复查暂停意图 |
| 加载时暂停或停止 | 暂停可继续静默准备，停止进入 `idle` | 立即清除待起播意图。停止使世代、待命实例和超时任务失效 |
| 可定位时 `seekTo` | `seeking → playing / paused` | 只确认最后有效序号与实际位置，暂停中定位保留暂停 |
| 自然结束 | `resolving / preparing / playing / ended` | 只消费一次有效切歌计划。已衔接后丢弃旧实例结束回调 |
| 候选加载失败 | 保留仍可播放的旧项，或进入 `error` | 分类回退、保存恢复点，候选曲目不得提前显示为正在播放 |
| 设备断连、焦点丢失 | `paused` 或受控降音 | 区分临时中断和用户暂停，恢复前确认设备、意图和会话 |

### 4.5 队列、预加载与统计

**切歌与预加载共用一份计划。** 协调器以当前项、队列版本、模式、触发原因、策略修订和音质偏好形成 `TransitionPlan`，包含 `planId`、目标 `entryId`、切换原因、衔接方式和失效条件。预加载只准备资源。成功切换才消费计划、提交游标和结算统计。队列、账号、音质、插件授权和策略变化时作废旧计划，核对缓存后方可复用。

| 优先顺序 | 规则 |
| --- | --- |
| 1 | 停止、设备安全、明确暂停和到期睡眠优先。选择播完本首时禁止自动衔接，暂停会无限延长当前项的循环，保留原列表偏好 |
| 2 | 接受手动选曲或上/下一首时立即作废旧自动计划，解除区间循环。若 A 结束时手选 C 仍在准备，只结算 A 并等待 C，禁止再自动选 B。C 失败时按旧曲是否仍可播放恢复或报错。单曲循环只约束自然结束，上一首按有效历史返回 |
| 3 | 有效区间到 B 时回到 A。自然结束先处理单曲循环。私人 FM 按专用候选和反馈推进，按能力限制插队及普通排序 |
| 4 | 普通队列优先取“下一首播放”队首，成功提交才消费。多个插队项维持用户明确的顺序 |
| 5 | 用户所选策略在合法候选集内建议下一项。超时、失效或候选不可用时回到内置排序。随机保存排列与游标，倒序按约定方向遍历 |
| 6 | 列表循环按方向回绕。无下一首进入 `ended`。删除当前项按删除前的有效后继继续，清空则停止。改变旧交互的规则在迁移前单列评审 |

上报由协调器创建逻辑事件，平台服务执行发送。用 `playId + 事件类型 + 接收方` 去重，周期事件另带序号。按实际播放区间计时，去除等待、暂停和跳过的时间。交叉淡化以交接点划分收听归属。重试、换后端和页面重挂沿用 `playId`。接收方缺少幂等能力时记录未知结果，遵循各服务的重试语义。

<a id="data"></a>

## 5. 音源、曲库、歌词与数据迁移

### 5.1 音源解析与缓存

以 `Player.js` 的 `_resolveTrackSource`、`_onlineSourceOrder`、`_resolveOnlineSource`、`_resolvePreloadAudioSource` 及回退分支建立行为样本。覆盖本地优先、试听识别、音质选择、单曲覆盖、网易云、云盘和已有可用来源。迁移期间只启用一条实际解析路径，另一条可用相同离线响应比对决策。

| 模型 | 信息 | 边界 |
| --- | --- | --- |
| `TrackRef` | `trackKey`、来源、稳定 ID、账号范围、媒体种类 | 可持久化。插件只拿到授权的公开元数据和不透明引用 |
| `ResolveRequest` | 曲目、用途、音质约束、解码能力、网络策略、账号世代、截止时间、取消令牌 | 播放、预加载与下载分别确定优先级和授权要求 |
| `ResolvedSource` | 只读媒体句柄、实际来源、格式、质量、有效期、可定位性、缓存状态、来源版本 | 可信适配器按需解析为临时地址、请求头或文件。持久队列只保存稳定引用 |
| `SourceFailure` | 阶段、错误码、重试资格、可用回退、脱敏追踪 ID | 前端展示原因及可执行操作，插件只获得允许的字段 |

1. 按用户选择查询文件、已授权缓存及在线来源。提供者声明能力、身份、截止时间和取消点。区分来源临时故障、授权失败与格式不支持，尊重用户指定来源和最低音质。
2. 预加载提升时复核账号、来源、质量、有效期和 `planId`。明确过期时重新解析一次，未知有效期在实际失效后处理。记录已尝试的来源与音质组合，限制总耗时与次数。
3. 缓存键覆盖账号范围、来源、稳定媒体 ID、实际音质、编码和内容版本。临时写入后核对长度、格式及可用校验值，再提交索引。续传先校验资源版本与响应区间。使用中的对象持有租约，清理跳过活跃对象和用户下载。
4. 同键读取可共享任务，最后一个消费者退出才取消底层读取。播放优先于预加载和批处理。下载沿用原有日志、并发和断点恢复，切歌只取消播放侧任务。磁盘写满时优先维持可用的只读或流式播放。
5. [auth.js](../src/utils/auth.js) 当前读取浏览器登录信息并同步下载凭据。目标由原生授权服务通过平台保护存储管理必要会话，支持刷新、失效和撤销。退出或换号递增账号世代，取消旧请求，隔离私有缓存、上报与恢复队列。授权失效返回 `AUTH_REQUIRED`。
6. 后台优先使用进程内服务接口。若过渡期依赖 [本地 HTTP 服务](../src-tauri/src/server.rs)，由服务启动层负责就绪、端口冲突和关闭。`127.0.0.1:27232` 是当前地址，插件调用必须通过授权代理。外部控制需独立认证。

### 5.2 歌单、云盘与曲库

- 查询标识覆盖集合、账号世代、过滤条件、排序和请求世代。响应含 `items`、`nextCursor`、`total`、`complete` 和 `error`。分页重叠按稳定条目标识去重，保留歌曲的有意重复和出现顺序。
- 有全部 ID 时分批补详情，服务端支持完整搜索时优先使用。未覆盖全部记录时显示进度或“仅已加载范围”，失败可续查。完成后才显示全量无结果。切换歌单、关键词或账号后丢弃旧响应。
- 从搜索结果起播时明确使用结果集或整张歌单。保存范围、排序、游标和分页进度。追加绑定队列实例及来源版本，手动重排、替换或清空后复查。后台无法补页的来源应先备好全部稳定 ID，或说明当前可播放范围。
- 云盘上传逐文件建任务，记录上传 ID、状态、进度、失败原因与重试资格。结果未知时查远端去重，成功后刷新容量及变更页。目录索引沿用增量扫描和按需封面加载，路径失效时支持重新授权。

### 5.3 统一歌词文档

`merge_lrc_with_translation` 将译文合入原文，`local_lyric_handler` 把读取结果放进 `lrc`，`tlyric` 为空。旧文件中相同时间戳也可能代表合唱。新下载保留结构化通道或带版本的配套元数据，同时支持兼容 LRC 导出。读回校验媒体关联和文件版本，优先保留用户编辑过的文本。[下载写入](../src-tauri/src/download.rs) · [本地读回](../src-tauri/src/server.rs)

| 层 | 规则 |
| --- | --- |
| 输入 | 支持现有 LRC、YRC、独立译文、罗马音、内嵌与同名歌词，增加增强型 LRC。KRC 作为可选解析器，保留原始文本与格式并限制解析规模 |
| 标准化 | `LyricsDocument` 含 `trackKey`、来源版本、`offsetMs`、行数组。每行有 `lineId`、起止毫秒、原文、可选字词时间、译文、罗马音、声部和匹配置信度，允许同时多行 |
| 合并 | 优先显式通道，再按时间和邻近行匹配。歧义行保持可见，允许手动纠正。已识别的增强时间标签移入时间字段 |
| 投影 | 桌面、移动、桌面悬浮歌词和插件共用文档与播放时钟。正偏移表示歌词延后，以 `positionMs - offsetMs` 查询。拖动仅更新局部预览，释放后一次定位 |
| 后台 | 原生服务向浮窗提供文档或活动行，浮窗可独立重连。先复用现有解析器与样本，按后台需要移植，收敛重复解析路径 |

### 5.4 旧数据、转换与回退

| 数据基线 | 目标所有者和转换规则 |
| --- | --- |
| `localStorage.player`、`playerCurrentTrackTime` | 会话仓储白名单读取。`_list` 按出现次序分配 `entryId`，`_current` 与当前曲目交叉核对。保留 `_playNextList`、随机排列与游标、倒序、来源和 FM。旧秒数转整数毫秒并限制范围 |
| `_repeatMode`、`_volume`、静音前音量 | `off / on / one` 映射到 `off / all / one`。核对原实际线性增益并独立保存静音，滑块曲线改变时用反函数还原位置 |
| `settings`、`data`、`appVersion` 与 [旧升级逻辑](../src/utils/updateApp.js) | 播放偏好归配置服务，界面偏好归外壳。字段记录作用域、版本与修订号。[本地持久化](../src/store/plugins/localStorage.js) 与 300 ms 防抖同步改为单向投影，拒绝旧修订覆盖 |
| [Dexie](../src/utils/db.js) `yesplaymusic` v4 | `trackSources` 校验内容、账号后按需导入，过渡期可只读回退。`trackDetail`、`lyric`、`album` 渐进迁移或重建。临时 URL 和 Blob 引用不作为可恢复音源 |
| 原生配置、下载日志、目录索引、用户文件 | 复用既有安装版和便携版目录解析。按档案与账号隔离，便携版换机器后重新确认设备和无法解密的授权 |
| 插件配置、版本、权限、槽位 | 各自命名空间与 `schemaVersion`。授权绑定发布者、插件、范围和用户档案。回滚包时保留撤销记录 |

**迁移事务**

1. 以旧数据只读备份和迁移清单开始，记录源版本、摘要、目标版本与步骤。保留旧读取器，已验证步骤可跳过。历史对象只复制允许字段。
2. 独立暂存区转换。重复歌曲按出现次数重建随机排列，临时插队项与主列表游标分别恢复。损坏 JSON、索引越界、缺失来源记录到字段级，保留可验证部分并默认暂停。
3. 校验数量、ID 唯一性、游标、账号范围、音量和时长。冻结旧写入并同步最后增量，再原子切换活动版本指针。浏览器和原生存储之间用迁移日志与检查点协调，故障重启从最后完成步骤继续。
4. 队列变化、暂停、切歌、正常退出时保存恢复点，进度低频合并写入。包含队列、当前项、模式、位置、播放意图、`playId` 和上报游标。服务重建分配新 `sessionId`，尊重暂停与过期睡眠意图。
5. 同版本回切 HTML 读取最新统一恢复点。降级旧应用先将可表示字段导出到兼容副本并验证，额外字段保留在新版数据区。转换失败可回到迁移前备份并标明缺失时段。验证窗口和清理决策完成前保留旧档。

<a id="audio"></a>

## 6. HTML 到原生音频

### 6.1 后端契约和选型

客户端使用播放协议，协调器通过内部 `AudioBackend` 调度一次媒体加载。接口覆盖 `capabilities`、`prepare`、`start`、`pause`、`seek`、`setGain`、`configure`、`readClock` 和 `dispose`。引擎报告 `prepared`、`started`、`buffering`、`positionDiscontinuity`、`ended`、`deviceLost`、`failed` 等事实。回调绑定会话、世代和槽位，销毁可重复执行。

| 选项 | 角色和落地顺序 | 开放前证据 |
| --- | --- | --- |
| HTML Audio + Web Audio | 现有默认路径与长期兼容基线，先包装命令、事件、时钟和输出诊断 | 旧行为回归、媒体键去重、直出及开 EQ 时路由实测、回切可恢复 |
| Windows Rust + WASAPI 共享 | 首个 Windows 原生候选。先打通本地文件与已知 PCM，再覆盖流式、缓存、多源及音效 | x64 和 ARM64 启动、定位、设备切换、睡眠恢复、混音格式与资源消耗 |
| Windows WASAPI 独占 | 高级可选输出。按设备枚举与实际打开结果协商格式 | 设备忙时共享回退或安全暂停，格式切换、设备释放和逐帧验证 |
| Android Media3 + ExoPlayer | 服务负责实际播放，优先验证冷启动、未缓存下一首与通知控制 | Activity 销毁、服务重建、锁屏、授权刷新、断网恢复和耳机切换真机记录 |
| 解码器与 DSP | Windows 原型对比 Symphonia、FFmpeg 路径及必要的平台解码。具体库和链接形式待选型 | 共用格式样本，记录播放成功率、定位误差、头尾裁剪、包体、CPU、许可及维护成本 |

`getCapabilities` 返回支持状态、参数范围、原因和当前有效配置。分别探测定位、变速与保调、无缝、交叉淡化、EQ、响度、频谱、设备选择、独占、后台续播与区间循环。设备、后端或省电路径改变后重新发布。缺少能力返回 `UNSUPPORTED` 并给出可选降级。原有基础能力缺失时继续使用通过验收的默认路径。

### 6.2 Windows 渲染和实时边界

```text
媒体句柄 → 有界读取与解复用 → 解码 → 头尾裁剪 → 每轨增益与必要的速率转换
         → 活动 / 待命帧缓冲 → 衔接或混合 → EQ / 已核准 DSP → 主增益及限幅
         → 输出格式转换 → 有界环形缓冲 → 设备回调
```

- **线程**。控制线程串行处理状态变更。I/O 与解码任务使用有界队列、背压和取消令牌。设备回调只取已准备的帧并更新无锁计数，避免阻塞锁、动态分配、文件、网络、JS、IPC、同步日志和等待插件。
- **缓冲**。按设备周期与实测抖动设水位。欠载补静音并计数，持续欠载转入缓冲，补足后读取最新意图。定位刷新旧帧、滤波器残留及时间基准。以输出时钟驱动歌词，补偿可测的缓冲与处理延迟。
- **无缝衔接**。按有效帧数扣除编码器延迟和尾部填充，待命解码器在帧边界接续。采样率或声道变化时预先选择统一转换或重开设备。缺裁剪元数据时只声明近似衔接。
- **交叉淡化**。同一后端的混音总线可同时接收两路输入，输出所有者始终只有一个。按帧调度，处理短曲、定位及取消。区间循环、播完本首、严格直通和数据未就绪时按策略降级。一个边界只采用一种衔接方式，提交一次切歌。
- **音量和音效**。协议 `volume` 为 0 到 1 的线性幅度。可选平方滑块以归一化位置计算 `gain = slider²`，反向取平方根。ReplayGain 按曲目或专辑应用一次，预留峰值余量。十段 EQ、变速、限幅与音频扩展报告实际顺序、延迟和旁路状态。静音独立保存。
- **严格原样输出**。要求支持的源与设备格式、单位增益、1 倍速和完整通道映射，旁路重采样、EQ、响度、混音、淡化、限幅和修改 PCM 的插件。条件失效时撤销验证标记并提示切换模式或暂停。保留紧急静音，禁止因开启该模式自动拉高用户音量。

| 信号链位置 | 记录值 | 证据来源 |
| --- | --- | --- |
| 输入 | 容器、编码、码率、请求和实际档位 | 区分来源声明与文件头检测 |
| 解码 | 采样率、有效位深或样本类型、声道、裁剪帧 | 解码器实际报告 |
| 处理 | 混音格式、重采样、变速、增益、DSP 和延迟 | 当前启用的处理图 |
| 输出 | 请求与实际设备、共享或独占、协商格式、欠载 | 驱动或系统查询，未知返回 `null` |
| 验证 | 测量方法、测量点、输入、时间及适用范围 | 原样输出声明限逐样本验证覆盖的链路。无法观测的 DAC 内部状态标为未知 |

### 6.3 Android 媒体服务

1. 优先在同一应用进程中使用独立于 Activity 的 `MediaSessionService`，服务创建播放器和媒体会话，界面通过控制器连接。服务销毁时释放播放器、会话、焦点、网络及任务。分别处理划走任务、系统回收、用户停止和主动恢复。
2. 服务在无 Activity 时初始化配置目录、Rust 桥、授权、缓存与曲库访问。验证原生库可加载和初始化可取消。保存稳定媒体标识及可恢复 URI 权限，重启复查，失效时提供重新授权。依赖 Tauri 页面初始化的服务先抽出独立入口。
3. 协调器持有队列和计划。若采用 Media3 自动衔接，只向播放器暴露已批准的后继，以实际媒体转换事件消费计划。系统控制、通知栏和应用按钮遵循同一命令规则，防止自动推进后再次执行 `next`。
4. HTML 模式沿用 WebView 焦点，原生模式只由服务内单一路径管理焦点和断连暂停。同一时刻仅有一套有效会话和通知。临时中断结束后核实播放意图，永久失焦、耳机拔出或蓝牙断连先暂停。
5. 服务重建从恢复点读取元数据、队列和位置，等待有效恢复意图。按目标系统版本验证媒体前台服务声明、权限、通知及系统恢复。后台无 WebView 时，原生失败保留恢复点并发布可恢复错误，等服务恢复或用户返回后再决定回切。
6. 同步维护 [Android 注入脚本](../scripts/patch-android-project.mjs) 中的文件、依赖和清单合并规则，重复执行无重复项。生成工程只作为产物。APK 通过 [Android 工作流](../.github/workflows/android-build.yml) 构建，仪器测试接入云端验证。

### 6.4 后端交接和回滚

宿主串行执行交接，以独占令牌确定输出权。候选仅可在无输出状态探测能力、准备媒体和静默定位。若准备就会占设备或申请焦点，推迟至旧后端确认释放。丢失令牌的旧回调无权打开设备。

```mermaid
sequenceDiagram
  participant U as 界面或设置
  participant R as 会话路由
  participant O as 旧后端
  participant N as 候选后端
  U->>R: 请求切换
  R->>O: 冻结常规写入并保存恢复点
  R->>N: 验证能力和媒体，禁止输出
  alt 准备失败
    R->>N: 取消并释放
    R->>O: 解冻原会话
    R-->>U: 返回失败原因和当前快照
  else 准备成功
    R->>O: 暂停，确认最终位置并释放设备和焦点
    O-->>R: 确认释放
    R->>N: 授予输出权，定位，应用最新意图
    alt 接管成功
      N-->>R: 确认实际状态
      R->>R: 提交新会话和恢复点
      R-->>U: 发布新快照和能力
    else 接管失败
      R->>N: 撤销输出权并确认释放
      R->>O: 由恢复点重建或安全暂停
      R-->>U: 发布恢复结果
    end
  end
```

- 冻结期队列修改返回 `SWITCH_IN_PROGRESS`。暂停、停止、静音、授权撤销及设备断连立即写入交接记录并作用于当前输出者。停止取消接管。旧后端释放超时且无法确认静默时禁止启动新输出。
- 交接保留队列版本、当前项、位置、倍速、增益、静音、音效、设备偏好、最新意图、有效规则和上报游标。目标无法定位时保留原路径，除非用户明确接受从头播放。重新绑定规则前核对授权、条目和能力。
- 持久化记录准备、释放、接管和已提交阶段。中断重启使旧令牌失效，读取最后完整提交，按交接日志恢复最近可信进度并安全暂停。释放后重建须使用新会话 ID。自动回切最多一次，失败保留队列和诊断入口。

<a id="plugins"></a>

## 7. 通用插件平台

### 7.1 开放范围

前端从颜色、布局到整张播放页都可以替换。播放层按权限开放命令、选曲和规则。接触原始 PCM、解码器或设备的扩展走独立的受信模块通道。宿主始终保有输出权、账号、授权弹窗、故障恢复和系统控制。任何一类插件都可单独停用。

| 类型 | 可实现的功能 | 运行边界和阶段 |
| --- | --- | --- |
| 主题 | 浅深色、字号、圆角、间距、材质、动效偏好 | 首版采用受校验的设计变量，作用域限定在选定外壳或组件 |
| 组件 | 底栏、封面、进度、歌词、队列、迷你窗和菜单 | 首版采用宿主组件描述树及操作绑定。用户选择替换项或组合顺序 |
| 页面 | 完整播放页、歌词页、设置子页、独立工具页 | 声明式页面优先。任意前端框架的独立页面需通过隔离原型后另行开放 |
| 视觉 | 背景、频谱、进度片段、封面和歌词动效 | 只读降采样数据，受帧率、纹理、内存和可见性限制 |
| 功能 | 歌词工具、批量任务、快捷动作、标记或统计 | 受控脚本运行时，调用已授权服务，任务可取消、可追踪 |
| 播放策略 | 区间循环、下一项建议、排序、过滤和条件暂停 | 协调器验证规则或建议，保留内置回退。后台只执行已核准且可撤销的规则 |
| 音频扩展 | 混音、DSP、解码、输出后端 | 独立版本、发布信任、平台许可和实时预算。先内置注册，后评估可安装模块 |

### 7.2 界面扩展点及冲突

内置组件首先使用相同的槽位接口注册。每个槽位声明稳定 ID、数据模型版本、平台、模式、默认实现、允许动作和资源上限。一个插件可提供多个槽位，用户可按桌面和移动分别选择。

| 槽位 ID | 模式 | 宿主保证 |
| --- | --- | --- |
| `player.page`、`player.bar`、`player.mini` | 每端每槽单选 | 内置默认页与退出入口常驻。迷你窗只对支持的平台开放 |
| `player.cover`、`player.lyrics`、`player.progress`、`player.queue` | 每个容器单选 | 传入版本化数据和受控动作。全页插件可以嵌入当前默认子槽，禁止递归嵌套 |
| `player.background`、`player.spectrum` | 每层单选 | 控制尺寸和层级，隐藏或后台降频，允许用户关闭动效 |
| `player.progress.markers`、`player.actions`、`menu.track` | 多项组合 | 按用户顺序、声明顺序及插件 ID 稳定排序，同一实例注册 ID 唯一 |
| `settings.section`、`navigation.page` | 多项追加 | 路由带插件命名空间，宿主管理返回、焦点和权限提示 |
| `theme.tokens` | 按作用域覆盖 | 默认值 → 用户选择的主题 → 页面局部变量 → 用户显式覆盖。卸载时重算生效值 |

替换冲突由用户显式选定，安装新包不会抢占已有选择。失效时即时恢复内置实现，保留用户偏好以便修复后重新选择。组合项失败只移除该项。布局描述只允许白名单组件、有限深度、可验证属性、资源 ID 和命名动作。宿主校验可访问名称、键盘焦点、对比度、减少动效选项、安全区和移动返回行为。

### 7.3 包格式、安装与恢复

建议 `.ypmplugin` 使用 ZIP 容器，根目录为 `manifest.json`，可选 `views/`、`themes/`、`scripts/`、`assets/` 与配置模式。包内文件只读，用户数据保存在独立目录。清单示例见[第 8 节](#example)。

| 字段 | 规则 |
| --- | --- |
| `manifestVersion`、`id`、`name`、`version`、`sdk` | 清单独立版本，反向域名标识，包版本采用 SemVer，SDK 声明支持的主版本范围。一个 ID 只有一个活动版本 |
| `targets`、`contributes`、`entry` | 平台、槽位、资源和脚本入口必须显式声明。未知必需能力、入口缺失或不兼容时拒绝启用并展示原因 |
| `permissions`、`optionalPermissions` | 必需与可选权限分开。新增或扩大授权重新确认，拒绝可选权限时降级对应功能 |
| `config`、`resources` | 配置标明 `schemaVersion` 和默认值。资源申请受宿主硬上限约束，包无法自行提高额度 |
| 发布信息 | 记录发布者、来源、摘要、许可、签名与兼容版本。摘要用于完整性，可信身份需另验签名或通过明确的本地导入流程建立 |

1. **发现与校验**。本地选包或受信渠道下载后进入暂存区。限制包大小、条目数、解压总量和路径范围。拒绝越界、链接、大小写冲突及重复目标。核对内容摘要、来源、SDK、资源和配置后再申请授权。
2. **授权与启用**。展示能力、数据范围、后台持续时间及来源。先安装为禁用状态，启用时生成实例 ID 与世代，按清单创建受限 SDK。登记订阅、样式、任务、计时器、窗口、缓存租约和规则。默认禁止跨插件私有依赖。
3. **暂停与停用**。页面隐藏时暂停渲染，可恢复时重新同步快照。停用先阻断新调用、撤销运行令牌和规则，再取消任务、释放槽位并清理资源。退出超时强制终止运行时。重复停用产生相同结果。
4. **更新**。验证候选包，在配置副本上按版本迁移，预检期间禁止注册和输出。停用旧实例，再原子切换包及配置指针，执行启动健康检查。持久化事务阶段，异常恢复上一可用包和配置，并按最新授权重新检查。更新失败可继续使用旧版。
5. **卸载与安全模式**。先停用再移除包，用户可选择保留或清理其配置。宿主在插件加载前提供安全模式及恢复默认界面入口。上次启动未完成时优先隔离疑似故障插件，仍能进入设置查看版本、日志、禁用或卸载。

### 7.4 SDK 和权限边界

插件只访问版本化 SDK。代理从实例绑定身份，校验生命周期、授权范围、会话、参数、配额和前置版本。执行或提交异步结果前复查令牌。每个订阅返回释放函数，所有长任务可取消。逆向通知不透传宿主异常栈、原始 URL、凭据或绝对路径。

| 权限 | 提供的 SDK 能力 | 限制 |
| --- | --- | --- |
| `playback.read` | `playback.getSnapshot`、`playback.subscribe`、`playback.getCapabilities` | 仅当前条目公开元数据、只读状态和允许的能力。身份与媒体地址留在宿主 |
| `queue.read`、`lyrics.read` | `queue.getPage`、`lyrics.getDocument` | 各自授权，分页和文档绑定版本。只提供获准展示的数据 |
| `playback.control` | `playback.setPlaying`、`next`、`previous`、`setVolume` | 宿主限制频率与参数，用户停止优先，设备和后端设置由宿主管理 |
| `playback.seek`、`playback.rangeLoop` | `seekTo`、`setRangeLoop`、`clearRangeLoop` | 绑定当前项和实例。用户可结束循环，切歌与停用使旧规则失效 |
| `queue.write`、`policy.next` | 队列编辑、`proposeNext` | 写入要匹配队列版本。策略只可从宿主候选集选择，不能借此编辑队列 |
| `ui.player.replace`、`ui.contribute` | 前者替换播放槽，后者追加组合项或提供 `theme.tokens` 局部变量 | 只在清单声明且用户选中的范围生效。安全提示与恢复入口始终由宿主绘制 |
| `storage.own` | `storage.get`、`storage.set`、`storage.remove` | 仅本插件的版本化命名空间，写入限额，账号数据隔离 |
| `visualization.read` | 宿主降采样后的频谱或包络 | 限频、可丢帧，隐藏时停止，普通插件不接触原始 PCM |
| `network.fetch`、`files.selected` | 受控请求、用户明确选取的资源句柄 | 分开授权，限定域名、重定向、大小、超时及用途。拒绝直连宿主回环服务和任意文件路径 |

**运行环境**

- **声明式视图**由宿主组件渲染，主题只接受类型化变量和本包资源。禁止把未受信 HTML、脚本、全局 CSS 或组件源码直接挂入主页面。插件通过操作 ID 与脚本通信，宿主保留焦点、键盘、返回和控制面板。
- **脚本**借鉴 `lx_source.rs` 的 QuickJS 资源限制和世代取消，单独建立插件运行时与权限代理。每实例限制堆、调用时间、并发、事件频率、存储、网络和渲染资源。超时取消当前任务，持续违规或无法中断时停用隔离。配额由原型压力测试确定。
- **独立前端**待验证。当前 [Tauri 配置](../src-tauri/tauri.conf.json) 开启 `withGlobalTauri`，应用命令在 [lib.rs](../src-tauri/src/lib.rs) 注册。先收缩 [构建清单](../src-tauri/build.rs) 与窗口权限。任意 HTML/JS 前端须使用可验证隔离的独立环境，只有受控消息桥可用。Android/Linux 上嵌入 iframe 与宿主来源难以区分，单用 iframe 无法达标。缺少隔离的平台只开放已验证的声明式能力。[Tauri 权限说明](https://v2.tauri.app/security/capabilities/)
- **受信音频扩展**独立于普通插件包。DSP 接口声明样本格式、通道、块长、延迟、状态重置及旁路方法。处理在有界工作队列完成，超时或故障时切换对齐后的干声。后端模块必须实现第 6 节契约，走同一输出权交接。原生模块需单独评审发布信任、ABI、崩溃隔离和平台分发限制。首期使用随宿主发布的注册表。

### 7.5 播放策略、后台和冲突

同一会话最多启用一个自动选曲策略。协调器发出含 `planId`、`queueRevision`、候选条目、原因和截止时间的请求，插件返回候选 ID 与可选说明。超过截止时间、世代过期、候选已移除或授权撤销时立即采用内置规则。预加载复用最终计划。策略回调内禁止递归提交 `next`。

页面关闭只释放视图资源。普通脚本随宿主暂停，后台行为限于经授权并登记在协调器的声明式规则。每条规则绑定所有者、条目、有效期和清理条件。后端交接时复核能力，缺失则清除并通知。插件停用、账号切换、失去授权或重启后默认清除临时规则。宿主媒体键、睡眠、托盘和通知栏始终能中止播放。

<a id="example"></a>

## 8. 插件开发实例 · 练习模式

用一个单独安装的插件验证页面、样式、歌词和播放规则能否组合。下列清单适用于声明式视图和受控脚本均已开放的阶段，具体 API 属设计样例。

```json
{
  "manifestVersion": 1,
  "id": "org.example.practice-mode",
  "name": "练习模式",
  "version": "0.1.0",
  "sdk": { "min": 1, "max": 1 },
  "targets": ["windows", "android"],
  "entry": { "worker": "scripts/practice.js" },
  "contributes": [
    { "slot": "player.page", "view": "views/player.json" },
    { "slot": "theme.tokens", "tokens": "themes/practice.json", "scope": "player.page" },
    { "slot": "player.progress.markers", "view": "views/markers.json" }
  ],
  "permissions": [
    "ui.player.replace", "ui.contribute", "playback.read", "lyrics.read",
    "playback.control", "playback.seek", "playback.rangeLoop"
  ],
  "optionalPermissions": ["storage.own"],
  "config": { "schemaVersion": 1, "defaults": { "showTranslation": true } }
}
```

| 开发步骤 | 插件行为 | 宿主约束 |
| --- | --- | --- |
| 激活 | 订阅快照，获取当前能力和歌词。声明式布局组合封面、同步歌词、进度、A/B 标记和控制按钮 | 内置外壳负责返回、缩放和恢复入口。拒绝存储权限时使用内存默认值 |
| 设置区间 | 插件记录两个时间点，调用 `playback.setRangeLoop({expectedEntryId, expectedPlayId, startMs, endMs})` | 校验可定位、时长已知、`0 ≤ A < B ≤ durationMs` 和最小区间。绑定当前实例和本轮播放，返回实际区间与精度 |
| 执行 | 页面订阅进度并绘制标记。宿主按播放时钟循环，插件无需每帧发送定位 | HTML 按实测提供近似区间，原生按能力报告精度。缺少能力时保留基础播放并禁用相应动作 |
| 取消 | 用户清除区间，或切歌后插件丢弃本地标记 | 宿主主动解除旧条目规则，处理迟到事件。用户停止、到期睡眠优先 |
| 停用 | 插件释放订阅、视图及局部样式 | 宿主兜底清理，恢复原页面，保留当前条目、位置、音量、队列和系统控制 |

**通过条件**　同一插件包按能力适配三种后端，宿主无需识别插件 ID 或增加练习模式专用分支。连续启停 50 轮后资源计数回到基线。关闭页面、切歌、撤权、插件崩溃与升级失败分别覆盖 [PL-01 至 PL-04](#verification)。

<a id="engineering"></a>

## 9. 工程开发与代码评审

### 9.1 从需求到实现

1. 描述用户入口、可观察结果、平台、旧行为及失败恢复，关联第 11 节用例。确定功能属于视图、领域规则、引擎、平台适配还是插件。新状态要指定唯一写入者、持久化范围和销毁时机。
2. 先查现有公开入口。跨平台行为变更先更新协议样本、能力字典和失败语义，再修改各实现。已有调用方通过窄适配器迁移，每次只切换一个职责的写入权。
3. 一次变更围绕一个可独立验收的用户场景。重命名、格式化和依赖升级与业务迁移分开评审。大文件按调用点逐步移出职责，保留旧行为的回归证据。
4. 记录验证设备、配置、结果、已知缺口和回退方式。涉及状态归属、协议破坏性变更、插件信任边界或存储格式时同步更新[决策记录](#decisions)。

### 9.2 实现约束

| 范围 | 要求 | 评审检查 |
| --- | --- | --- |
| 文件和命名 | 沿用仓库格式，UTF-8、简体中文注释、pnpm 管理前端依赖。Vue 组件用 PascalCase，JS/Kotlin 字段用 lowerCamelCase，Rust 内部遵循其命名惯例 | 传输层统一字段名和单位，注释解释边界及兼容原因 |
| Vue 和 Vuex | 页面负责展示和用户意图。公共功能显式接收依赖，避免导入模块时注册监听或发起请求。高频进度在本地按需计算 | 新视图无播放器私有字段、直接设备访问、重复注册或绕过客户端的播放 IPC |
| Rust 和 Kotlin | 领域错误映射为稳定错误码，平台适配器保留脱敏原因。释放幂等，避免跨异步等待持有共享锁，后台任务可取消 | 任一失败点均可释放句柄、停止回调并恢复下次调用 |
| 跨进程 | 消息校验来源、版本、大小、类型和空值，队列与大文档分批传输，封面及媒体以句柄传递 | 命令可追踪，状态可重连，音频帧远离常规 IPC |
| 设置 | 每项声明键、类型、默认值、校验、作用域、平台、搜索名称、版本和生效点 | 区分请求值与生效值，应用失败可撤销，旧配置可读，插件命名空间独立 |
| 并发和资源 | 请求有截止时间、世代和取消逻辑。网络与解码任务有界。每个监听器、计时器、运行时、临时文件和音频实例有唯一拥有者 | 连续开关页面、切歌、切账号和禁用插件后资源计数可核对 |
| 依赖和演进 | 优先复用已有模块。新增运行时依赖说明作用、支持架构、体积、许可和维护影响 | 逐步接入跨域私有导入、循环依赖、协议漂移及公开 API 兼容检查 |

### 9.3 跨端与交付规则

- 移动端样式严格限定在 `html[data-mobile='true']`，移动行为受 `mobileState.isMobile` 控制，覆盖插件默认槽位与主题。桌面和移动按外壳加载各自资源，桌面零回归。视觉方案独立设计。
- 涉及布局、主题、图标、组件外观或可见结构变化时，正式编译、推送或触发云端构建前，先展示受影响页面的真实视口预览画廊。手机 `390×844@2x`，桌面使用实际窗口尺寸。主题变化覆盖浅色、深色、抽屉、弹窗等关键状态。展示后立即暂停，等待用户明确确认。修改后重新预览确认。
- 纯性能、动画调度、帧率、后端、Rust、IPC 以及无可见变化的重构按仓库规则免视觉预览。Android 本机不安装 SDK / NDK，APK 仅用已有 GitHub Actions 工作流。CI 触发与构建均遵循当次授权。[仓库规范](../AGENTS.md) · [Windows 构建](../.github/workflows/build.yaml) · [Android 构建](../.github/workflows/android-build.yml)

### 9.4 变更评审清单

- [ ] 明确唯一写入者、依赖方向、旧调用方迁移和新资源释放路径。
- [ ] 覆盖取消、重复请求、乱序完成、旧会话、重启恢复和能力缺失。
- [ ] 同曲重复、预加载、FM、睡眠与上报行为有对应验收记录。
- [ ] 界面可整页卸载，媒体键、返回栈、默认页及安全模式仍可用。
- [ ] 历史数据、便携版、账号隔离与降级路径通过相应验证。
- [ ] 变更涉及的平台、可见状态、性能和回退方式均已记录。无关项标明原因。

<a id="roadmap"></a>

## 10. 分阶段迁移与回滚

### 10.1 首批可独立评审的变更

| 顺序 | 具体工作与入口 | 完成标志 |
| --- | --- | --- |
| 1 | 在 `contracts/playback/` 定义快照、`setPlaying`、错误和最小事件样本。给原 `Player.js` 的播放、暂停、快速切歌和进度保存补行为测试 | 有可重放的旧行为证据，标明预期保留与拟修复的差异 |
| 2 | 为现有播放器增加只读快照适配，先消费一份状态投影。确认状态变化来源、时钟和卸载清理 | 新旧读取结果可比对，播放器和上报实例仍各一份 |
| 3 | 桌面和移动底栏、媒体控制接入同一 `setPlaying` 路径。移出绑定在播放页上的全局监听 | 卸载页面后媒体键仍有效，重复事件不会重复切换，PB-01 与 PB-05 通过 |
| 4 | 引入 `entryId`、队列修订和 `TransitionPlan`，让预加载、自动及手动切换消费同一规则 | PB-02 至 PB-04、PB-08 通过，旧读写点有可核查的迁移清单 |
| 5 | 将默认播放页和底栏注册到可替换槽位，先用内置测试布局验证卸载、返回和恢复 | 同一会话可热换布局，播放进度、队列和媒体键连续，满足第三方开发前提 |

### 10.2 里程碑及前置依赖

| 阶段 | 前置 | 交付与退出条件 | 回退方式 |
| --- | --- | --- | --- |
| M0 现状基线 | 当前提交 | 现有功能、平台能力、性能与数据样本，建立可重放契约测试，登记已知缺陷 | 保留原播放入口 |
| M1 协议接管 | M0 | 完成首批 1 至 4。HTML 通过统一命令、快照和队列规则驱动，旧入口只作转接 | 按职责回切旧适配器，保持单一写入者 |
| U1 体验修复 | M0，可与 M1 并行 | 歌单全量检索、云盘分页、双语读回及统一歌词样本通过 UX-01、UX-02。P1 功能独立排期 | 分项关闭新查询或解析路径，保留原始文件 |
| D1 原生数据服务 | M1 | 解析、授权、缓存、队列恢复能独立启动，旧数据转换与故障重启通过 DATA-01、DATA-02、PB-07 | 读取最近有效版本，按迁移日志恢复 |
| E1 声明式界面 | M1 | 完成首批 5，提供本地导入、主题、组件、整页替换、禁用与安全模式，覆盖 PL-01、PL-02 | 关闭外部扩展点，恢复内置界面 |
| W1 Windows 原型 | D1 | 共享输出、流式定位、EQ、媒体键与托盘。通过 PB-06、WIN-01 和适用的音频用例后允许手动选择 | 通过第 6.4 节交接回 HTML |
| A1 Android 原型 | D1 | 服务独立启动、锁屏切歌、媒体控制、焦点与进程恢复。通过 PB-06、AND-01、AND-02 后允许手动选择 | 后台保留恢复点，前台可切回 HTML |
| E2 脚本和策略 | E1 | 权限代理、资源配额、策略时限和练习模式。先在 HTML 验证 PL-03、PL-04，再按可用平台逐个认证 | 关闭脚本与策略，保留已验证的声明式能力 |
| R1 逐平台默认切换 | 对应 W1 或 A1、D1 | 旧功能对照、长期播放、设备真机、历史数据、回退演练全部达标。已发布插件在对应后端完成回归 | 独立恢复该平台默认值，保留最新恢复点和手动入口 |
| R2 高级能力 | 对应原型及专项评审 | 独占、严格原样输出、独立前端、受信 DSP、外部控制与市场各自立项，独立验收 | 单项撤回，保留成熟路径 |

M1 完成后，界面插件可先在 HTML 落地。D1 完成后，Windows 和 Android 可独立验证。原生默认切换逐平台推进，先内部可选，再用户主动启用，最后调整默认值。每项开关要记录默认值、适用平台、依赖、负责人、回退动作和删除条件。旧接口仅在全部调用点完成迁移、历史数据与回滚窗口通过验证后移除。

### 10.3 M0 与 M1 实施记录

截至 2026-12-15，首批前四项已接入 HTML 播放入口。当前仍由 WebView 的 HTMLAudioElement 解码输出。Windows 设备适配、Android Media3 与第三方插件的发布条件按各自里程碑执行。

| 职责 | 当前唯一写入入口 | 核对方式 |
| --- | --- | --- |
| 播放意图与快照 | [会话](../src/playback/client/session.js) 处理命令去重、版本、订阅及结果，底栏和 [媒体控制](../src/playback/client/media.js) 使用同一入口 | [协议样本](../contracts/playback/v1.json) 和 [播放用例](../src/__tests__/player.test.ts) |
| 切歌和恢复 | [协调器](../src/utils/Player.js) 持有加载任务与音频槽位，[队列](../src/playback/html/queue.js) 维护条目身份，[音源](../src/playback/html/sources.js) 负责选源 | 快速切歌、暂停中定位、预加载接管、重复 ID、插播、失败跳过、FM、睡眠与淡化 |
| 保存与平台 | [存档](../src/playback/html/storage.js) 分开保存进度与队列，[平台投影](../src/playback/client/platform.js) 发送增量状态，[原生端](../src-tauri/src/ipc.rs) 统一更新系统控制 | [存档](../src/__tests__/storage.test.ts)、[媒体控制](../src/__tests__/media.test.ts)、[平台](../src/__tests__/platform.test.ts) 与 Rust 测试 |
| 本地曲库 | [Rust 曲库](../src-tauri/src/local_music.rs) 共用扫描、持久化及下载入库索引。冷启动和队列窗口按 ID 请求，每批至多 100 项 | 无宿主恢复存档，有宿主时由索引确认曲目。目录不匹配、文件删除、空库及重复条目均有用例 |

本章检查时，前端 48 项、Rust 60 项通过，1 项原有联网测试忽略。网页、桌面和 Android 前端分别构建。Edge 以合成 15 秒 WAV 和本地 HTTP 206 响应回放，连续定位后停在 2.5 秒，切到第二首、自然进入重复的第三项，在 4 秒处刷新并保持暂停。桌面入口以模拟宿主复测，恢复和下一首仅请求对应的两个 ID。

尚待验证的项目包括 Windows 实际媒体键和设备、Android 真机、长时间播放、进程间重连与故障恢复、原始版本和新版本的同设备性能基线。所有性能预算以第 11 节的实测方法判定。

### 10.4 U1 实施记录

截至 2026-12-15，UX-01 和 UX-02 已完成自动化与浏览器场景验证。第 2 节的 P1 体验项单独排期。

- [集合查询](../src/collections/tracks.js) 按歌单原始位置补齐详情，每次最多查 100 个缺失 ID。重复歌曲共享详情，起播位置按条目区分。默认播放使用完整原序，筛选或排序后按当前结果起播。连续检索逐页更新游标，按已展示数量成倍发布结果，结束、失败或暂停时发布余下数据。
- [云盘](../src/components/CloudLibrary.vue) 每页请求 200 条，以原始行数推进游标，按歌曲 ID 去重。切换标签后丢弃迟到响应，重试从失败页继续。缺少可推进的分页边界且服务端持续返回重复记录时，停止自动请求并提供重试。
- [歌词解析](../src/utils/lyrics.js) 与 [主窗投影](../src/playback/client/lyrics.js) 统一逐词时间、语言通道、声部和活动行。浮窗重建时按当前歌曲重新请求投影。[本地读写](../src-tauri/src/lyrics.rs) 在可读 LRC 正文后按需保存 `[ypm:v1:正文摘要:压缩通道]`，兼容 CRLF 和 LF。用户修改正文后按新文本读取，独立译文和罗马音文件可覆盖相应通道。附注受 2 MiB 大小限制。

| 场景 | 观测结果 |
| --- | --- |
| 歌单检索 | 桌面和移动端从首屏 100 首补查一批，命中第 180 首，筛选队列仅含该曲。桌面另测 10000 首，首批外发出 99 次详情请求。改词命中末首和再次排序均未增加请求，起播时另查 1 首，队列含 100 个匹配项 |
| 云盘中断与切换 | 1001 条样本在偏移 400 处中断，保留 2 个匹配项。重试后在末页切走，返回时只补末页。两端偏移依次为 `0, 200, 400, 400, 600, 800, 1000, 1000`，结果 6 首，播放末首，旧页未混入 |
| 歌词与浮窗 | 桌面、移动和浮窗在 4.8 秒显示相同双语行。浮窗重建后在 6.25 秒定位到下一行，忽略旧曲投影，同一主窗共请求 1 次歌词 |

前端与 Rust 各 62 项通过，1 项原有联网用例忽略。网页、桌面和 Android 前端分别构建。浏览器验证使用 Edge、模拟宿主、离线接口样本和静音 WAV。真实服务、Windows 原生窗口挂起恢复、Android 真机及同设备性能基线仍待验证。

### 10.5 D1 实施记录

截至 2026-12-15，D1 原生数据服务已完成开发与自动化验证，覆盖 `DATA-01`、`DATA-02` 与 `PB-07` 的协议与仓储路径。音频解码与输出仍由 HTML 兼容层承担。

- [原生存档仓储](../src-tauri/src/playback/checkpoint.rs) 与 [会话服务](../src-tauri/src/playback/mod.rs) 按账号档案分目录保存恢复点。队列结构与小型状态文件分槽原子落盘，队列未变时仅写状态文件，启动跳过半写世代并拒绝覆盖更高版本格式；重置仅清理自有档案文件，保留同目录用户文件。
- [流式音频缓存](../src-tauri/src/playback/cache.rs) 复用官方音源解析与本地 `/audio-proxy`，与播放共用一次上游请求，按账号、来源、曲目、音质、编码和摘要生成键。试听曲目不入库；仅长度、容器和 MD5 均通过的完整文件原子提交，打开句柄独立于 LRU 清理，解码异常时触发全文件 MD5 校验并隔离坏块。
- [Windows 授权持久化](../src-tauri/src/playback/profile.rs) 使用当前用户 DPAPI 保护活动档案（`active.dpapi`），在 WebView 就绪前恢复授权与最近队列；换号、退出或重置立即撤销旧令牌、暂停下载并清理授权。
- [前端宿主桥](../src/playback/client/host.js) 与 [播放存储](../src/playback/html/storage.js) 接管账号世代、旧档单向迁移日志（`pending` → `committed`）、写盘中断补记、切号前冲刷旧写入、过期音源播放前刷新，以及供降级使用的兼容副本导出（`exportPlaybackBackup`，写盘失败回滚原键值）。

| 验证项 | 结果 |
| --- | --- |
| 前端回归（`pnpm test`） | ✅ 7 个测试集、96 项全部通过（覆盖万首队列增量落盘、切号防串写、迁移中断补记、降级副本往返、跨账号缓存与过期刷新） |
| Rust 单元测试（`cargo test --locked --lib`） | ✅ 70 项通过，1 项原有联网用例忽略（覆盖 DPAPI 保护/损坏/撤销、半写世代恢复、高版本保护、流式缓存校验与淘汰） |
| 静态检查与差异卫生（`pnpm lint`、`git diff --check`） | ✅ 均通过 |
| 三端前端构建（Web、Windows 桌面、Android） | ✅ 均通过 |

尚待后续阶段实机验证的项目包括：便携版跨机器 DPAPI 解密失败后的交互重登、Android 无 Activity 独立冷启动（随 A1 落地）以及真机多小时长稳资源基线。

### 10.6 E1 实施记录

截至 2026-12-15，E1 声明式界面插件平台已完成首轮实施与自动化、实景浏览器验证，覆盖第 10.1 节第 5 项、`PL-01` 与 `PL-02`（视觉预览等待用户确认）。

- [跨端插件契约](../contracts/plugins/v1.json) 统一清单 v1、SDK v1、槽位目录、白名单声明式节点（17 种受控原语，最大深度 8、节点上限 96）、命名操作、权限集合与主题 CSS 变量白名单，前后端测试共用同一份合法/非法样例集。
- [Rust 安全解包器](../src-tauri/src/extensions/archive.rs)、[清单校验器](../src-tauri/src/extensions/manifest.rs) 与 [插件仓储](../src-tauri/src/extensions/mod.rs) 在零新增 Cargo 依赖前提下实现 `.ypmplugin` ZIP 解包（限制 4 MiB 包体/128 条目/12 MiB 解压、拒绝路径穿越/符号链接/大小写冲突/CRC 损坏与恶意 CSS 注入）、首装默认禁用不抢占槽位、配置副本按 `schemaVersion` 迁移、更新事务日志中断回滚、按 `(pluginId, publisher, profile)` 绑定的授权与撤销记录，以及启动健康检查未完成自动进入安全模式并隔离可疑插件。
- [前端插件核心](../src/extensions/manager.js)、[内置验证预设](../src/extensions/builtins.js)、[声明式视图渲染器](../src/extensions/DeclarativeView.vue)、[统一槽位](../src/extensions/PluginSlot.vue) 与 [插件管理面板](../src/extensions/ExtensionManagerPanel.vue) 接入 `App.vue` 的双端 `player.page` / `player.bar` 槽位与设置页「插件与外观」标签；仅消费公开播放会话快照、歌词读取器与命名动作，通过 Vue `errorCaptured` 实现崩溃即时回退内置默认，全屏播放页常驻宿主退出与恢复入口，桌面/移动端主题变量按 `html[data-mobile]` 严格隔离并穿透深色模式。

| 验证项 | 结果 |
| --- | --- |
| 前端回归（`pnpm test`） | ✅ 8 个测试集、102 项通过（覆盖契约一致性、`PL-01` 50 轮热切换资源计数归零、崩溃回退、`PL-02` 迁移失败保留旧版、新增权限重确认、撤权持久与冷启动安全模式隔离） |
| Rust 单元测试（`cargo test --locked --lib`） | ✅ 72 项通过、0 告警，1 项原有联网用例忽略（覆盖 ZIP 攻击样本、契约非法清单、事务回滚、配置迁移、权限撤销与冷启动安全模式） |
| 真实 Edge 联调（桌面 `1440×840` + 移动 `390×844@2x`） | ✅ 真实 `.ypmplugin` 文件导入弹窗、50 轮 DOM 热切换后 `styleTags/domStyleTags/slotMounts/subscriptions/timers` 全部归零、播放会话与条目连续、Escape 与 Android 物理返回正常关闭、双端零污染 |
| 静态检查、差异卫生与三端构建 | ✅ `pnpm lint`、`git diff --check` 及 Web / Windows 桌面 / Android 构建全部通过 |

尚待后续阶段验证的项目包括：真实 Tauri 原生文件选择框跨磁盘导入、Android 真机安全区与系统手势联调，以及 E2 阶段受控脚本运行时与「练习模式」A-B 循环插件。

### 10.7 W1 实施记录

截至 2026-12-15，W1 Windows Rust 原生音频后端原型已完成核心引擎、共享 WASAPI 输出与 `PB-06` 后端交接事务落地；默认播放引擎保持 `html`（待 R1 实机与长稳验证后再决定默认切换），桌面端设置「播放与音效」已提供手动切换与实时音频信号链诊断。

- **新增桌面端依赖记录（第 9.2 / 13.2 节）**：`symphonia 0.5`（MPL-2.0，纯 Rust 零 C 工具链依赖，仅在 `cfg(not(any(target_os = "android", target_os = "ios")))` 编译，原生覆盖 Windows x64 / ARM64，启用 `mp3/flac/aac/isomp4/wav/pcm/ogg/vorbis/alac/opt-simd`）；WASAPI 共享输出与设备状态监测直接复用现有 `windows 0.58`（仅增开 `Win32_Media_Audio` / `Win32_Media_Multimedia` / `Win32_Devices_FunctionDiscovery` / `Win32_System_Com_StructuredStorage` / `Win32_UI_Shell_PropertiesSystem`）。
- [无锁环缓](../src-tauri/src/audio/ring.rs)、[原生 DSP](../src-tauri/src/audio/dsp.rs)、[媒体流输入](../src-tauri/src/audio/source.rs)、[Symphonia 解码器](../src-tauri/src/audio/decoder.rs)、[WASAPI 共享输出](../src-tauri/src/audio/wasapi.rs) 与 [原生音频引擎](../src-tauri/src/audio/engine.rs) 组成独立解码与渲染管线：支持本地文件/D1 原生缓存零网络直读与 256 KiB 有界 HTTP Range 流式定位，实现与 `audioEngine.js` 对齐的 10 段双二阶 EQ、ReplayGain、平滑主增益限幅与三次 Hermite 重采样（同采样率零拷贝直通）；渲染线程预分配帧缓冲且无锁/零分配/零 I/O，独立非实时线程监测设备拔出或默认输出切走并即时触发 `DEVICE_LOST` 自动暂停；`AudioDecoder::seek_ms` 精确裁剪 `required_ts - actual_ts` 首包帧偏移。
- [原生槽位适配器](../src/playback/native/nativeAudioSlot.js)、[PB-06 后端交接协调器](../src/playback/client/handoff.js) 与 [信号链诊断面板](../src/playback/native/AudioSignalPanel.vue) 接入 [Player.js](../src/utils/Player.js)、[session.js](../src/playback/client/session.js) 与桌面设置页：严格维持单输出权、交接期冻结队列写入（`SWITCH_IN_PROGRESS`）、实时吸收暂停/静音/停止意图、旧后端未确认静默严禁双出声、失败自动回滚上限 1 次，以及中断重启安全暂停恢复。

| 验证项 | 结果 |
| --- | --- |
| Rust 编译与单元/声学测试（`cargo check --locked` / `cargo test --locked --lib`） | ✅ 二进制与库目标均 0 告警编译通过；78 项单测通过、1 项原有联网用例忽略（覆盖无锁环缓、单位增益直通、1 kHz +6 dB EQ 频响、44.1→48 kHz 重采样、采样级精准 Seek、静默预备、设备断连自动暂停与 9,600/9,600 零欠载精确帧渲染） |
| 前端回归（`pnpm test`） | ✅ 9 个测试集、106 项通过（新增 `PB-06` 静默预备/并发控制意图/拒双出声/回滚上限/中断重启恢复与 `WIN-01` 原生槽位设备断连） |
| 桌面端真实联调与视觉质检（Edge `1440×840`） | ✅ 真实本地音频载入后下拉热切换触发完整 `PB-06` 活动曲目交接（HTML → WASAPI Shared）、5 行实时音频信号链自动订阅刷新、0 控制台错误；浅色/深色共 3 张桌面设置预览图全部通过视觉 QA |
| 静态检查、差异卫生与三端构建 | ✅ `pnpm lint`、`git diff --check` 及 Web / Windows 桌面 / Android 构建全部通过 |

尚待后续实机验证的项目包括：Windows x64 与 ARM64 实机多声卡/蓝牙耳机物理热拔插、系统休眠唤醒、主 WebView 挂起期间独立连续切歌以及长稳资源对比基线（归入 R1 放行条件）。

### 10.8 A1 实施记录

截至 2026-12-15，A1 Android Media3 + ExoPlayer 独立后台播放服务原型已完成无头 Rust 内核、固定包名 JNI 桥接、Android Keystore 档案保险箱、独立 `MediaSessionService` 协调器、幂等工程注入脚本与前端 `PB-06` 单会话热交接落地；默认播放引擎仍保持 `html`（待云端 APK 与真机验证达标后再由 R1 决定默认切换），Android 端设置「播放与音效」已提供手动切换与实时信号链诊断。

- **新增 Android 端依赖记录（第 9.2 / 13.2 节）**：Rust 侧在 `cfg(target_os = "android")` 下直接依赖锁文件既有 `jni 0.21`（零新增传递依赖）；Android Gradle 侧通过 [注入脚本](../scripts/patch-android-project.mjs) 幂等注入 `androidx.media3:media3-{exoplayer,session,common,datasource}:1.5.1` 及纯 JVM 单测依赖 `junit:4.13.2` / `org.json:20240303`，保留 `androidx.media:media:1.7.0` 支撑默认 HTML 兼容模式。
- [Rust 无头播放内核](../src-tauri/src/playback/headless.rs) 与 [Android 固定包名 JNI 桥接](../src-tauri/src/android_bridge.rs) 脱离 `MainActivity` 与 Tauri `AppHandle` 独立运行：支持可取消初始化（`INIT_CANCELLED`）、复用 D1 播放存档仓库与 `local-music-index.json` / `AudioCache` 直读，并在锁屏或 Activity 销毁后独立刷新未缓存曲目的官方流地址；换号或登出立即废止在途解析令牌。
- [Android Keystore 保险箱](../src-tauri/android-src/AndroidProfileVault.kt)、[固定包名 JNI 门面](../src-tauri/android-src/NativeRustBridge.kt)、[单一权威协调器](../src-tauri/android-src/AndroidPlaybackCoordinator.kt)、[Media3 独立媒体服务](../src-tauri/android-src/NativePlaybackService.kt) 与 [JVM 协调器单测](../src-tauri/android-src/AndroidCoordinatorTest.kt) 实现 `AND-01` / `AND-02` 核心路径：硬件 Keystore AES-256-GCM 保护账号 Cookie（零明文落盘）、本地 URI 权限重启复查（`PERMISSION_REVOKED`）、只向 ExoPlayer 暴露唯一已批准后继并由 `onMediaItemTransition` 消费计划、通知栏/蓝牙经 `ForwardingPlayer` 汇聚单一命令规则、临时失焦尊重并发用户暂停、拔耳机/永久失焦立即暂停防外放，以及后台解析失败保留恢复点。
- [Android 原生槽位适配器](../src/playback/native/androidAudioSlot.js) 接入 [host.js](../src/playback/client/host.js)、[platform.js](../src/playback/client/platform.js)、[Player.js](../src/utils/Player.js) 与 [AudioSignalPanel.vue](../src/playback/native/AudioSignalPanel.vue)：原生模式下自动停用旧 `MediaPlaybackService` 保活通知与前端第二条预加载/无缝自动推进路径，`PB-06` 双向交接严格保证单会话与单焦点；[Android 构建工作流](../.github/workflows/android-build.yml) 已接入双轮幂等注入复检与 `./gradlew testDebugUnitTest`。

| 验证项 | 结果 |
| --- | --- |
| Rust 编译与单元/无头测试（`cargo check --locked` / `cargo test --locked --lib`） | ✅ 二进制与库目标均 0 告警编译通过；80 项单测通过、1 项原有联网用例忽略（新增无头初始化取消、D1 恢复点读写、本地冷索引与音频缓存直出、登出即拒 `AUTH_REQUIRED`） |
| 前端与注入脚本回归（`pnpm test`） | ✅ 10 个测试集、109 项通过（新增 `patch-android-project.mjs` 两次运行字节级幂等校验、`AND-01` / `AND-02` 槽位与 `PB-06` 单会话释放顺序校验） |
| 移动端真实联调与桌面零回归（Edge `390×844@2x` + `1440×840`） | ✅ Android 生产包真实载入音频并热切至 Media3（严格执行 `nativePrepare → stopLegacyService → nativeSyncQueue`）、5 行信号链渲染、0 控制台错误；浅色/深色 3 张移动端截图全部通过视觉 QA，桌面端 W1 回归 0 异常 |
| 静态检查、差异卫生与三端构建 | ✅ `pnpm lint`、`git diff --check` 及 Web / Windows 桌面 / Android 构建全部通过 |

尚待后续云端与真机验证的项目包括：GitHub Actions 云端 `aarch64-linux-android` Rust JNI 交叉编译、`./gradlew testDebugUnitTest`、ARM64 Release APK 打包，以及真机锁屏销毁 Activity 跨曲续播、系统媒体恢复（`onPlaybackResumption`）、物理耳机/蓝牙热拔插与低电量长稳记录（本机不安装 Android SDK/NDK，需按规范通过云端工作流与真机验收）。

#### A1 当前实施补充（2026-12-16）

- 账号换号与撤权前，Android 将档案变更标记同步写入私有 SharedPreferences。[MainActivity](../src-tauri/android-src/MainActivity.kt) 与 MediaSessionService 启动时都读取该标记，后台恢复与播放准备在标记未清除时保持关闭。标记无法写入时，服务先停播并关闭当前 Rust 档案会话，再尝试通过撤权标记、Keystore 密钥失效或密文删除清除旧授权。
- 只有档案更新及 Rust session 更新均成功后才清除变更标记。若 SharedPreferences、撤权标记、Keystore 密钥失效和密文删除同时失败，Android 无法提供跨进程持久撤权保证，需将该状态视为未完成并保持当前进程关闭。
- Rust 解析器支持 metadata-only 查询。Android 本地 URI 可只读取曲目元数据，避免重复解析音源。前端提供了音源 URL 但标题缺失时，当前准备路径优先保证立即起播，仍可能保留占位标题；补充元数据的异步事件与会话世代隔离尚未实现。
- A1 阶段自动化快照为前端 16 个测试文件、172 项通过，pnpm lint 通过。Rust 122 项通过、1 项联网测试忽略。撤权锁的 Kotlin JVM 回归仍待 Gradle 执行。后续全量结果见第 10.9 节。
- 本地没有生成的 src-tauri/gen/android/gradlew，本轮未执行 Android Gradle/JVM、云端 APK 或真机验收。云端构建、锁屏与无 Activity 恢复、撤权重启验证仍属 A1 放行条件。

### 10.9 E2 实施记录

**当前状态与契约口径（2026-12-17）**　E2 的功能清单和 v1 插件清单保留为目标契约。前端与 Rust 共用 [host-capabilities.v1.json](../contracts/plugins/host-capabilities.v1.json)，按目标平台、布局、入口和运行时可用性判定贡献与权限。

| 类别 | 当前实现状态 | 运行范围 |
| --- | --- | --- |
| 播放界面槽位 | 支持独立替换 `player.page`、`player.bar` 和配置 `theme.tokens`。原生 `policy.next` 需要可用的隔离脚本运行时 | Windows 使用桌面布局，Android 使用移动布局，Web 支持两种布局。每项贡献必须与清单目标平台相交 |
| 组件替换与嵌入 | 桌面播放页支持独立替换 `player.cover`、`player.lyrics` 和 `player.progress`，队列抽屉支持 `player.queue`。各槽位单独选择、授权和回退 | `SlotEmbed` 直接复用内置叶节点，避免递归。移动端保留原有嵌入方式。`player.background`、`player.actions`、`player.progress.markers` 待实现 |
| 播放状态、控制、seek、区间循环与插件私有存储 | 已实现声明式视图或脚本 SDK 中的相应调用，具体表面见能力注册表 | policy.next 还要求平台具备可用的隔离脚本运行时 |
| `queue.read` 与 `lyrics.read` | 支持声明式视图和 QuickJS 脚本独立授权，按需分页读取队列与当前歌词 | 脚本要求启用原生运行时，接口及限制见下表 |
| queue.write、visualization.read、network.fetch、files.selected | 尚未实现。保留在 v1 目标清单用于兼容性与规划，不呈现为可用 API | 不可授权 |
| 兼容旧安装记录 | 可读取旧清单以便诊断、卸载和更新。若旧清单要求当前不支持的必需权限或贡献槽，状态标为不可运行，阻止启用、视图贡献和脚本派发。可选的不支持权限保留清单信息但从有效授权集合中过滤 | 按当前宿主能力重新判定 |

新增安装对必需的不支持能力返回 UNSUPPORTED_CAPABILITY。安装预览会说明受阻的权限或槽位，并禁用无法完成的确认操作；不支持的可选权限会标记为降级且不能授予。桌面和移动端的原生构建、Android Gradle/JVM 与真机验证、UI 预览审查以及第 11.2 节长稳性能验收仍按其各自门禁记录，不从本节的单元测试状态推定完成。

#### Windows 后台策略与插件联调（2026-12-17）

| QuickJS 请求 | 回调与约束 |
| --- | --- |
| `sdk.queue.getPage({queueRevision, offset, limit, upNext})` | `onQueuePage(page, sdk)` 收到版本、偏移、总数和条目 ID、曲目 ID。默认取主队列前 100 项，单次最多 500 项。`upNext: true` 读取插播队列。省略版本时绑定本次读取开始的版本，改变后返回 `QUEUE_CONFLICT` |
| `sdk.lyrics.getDocument({documentRevision, offset, limit})` | `onLyricsDocument(doc, sdk)` 收到当前歌词文档分页、语言标志和毫秒时间。默认 50 行，上限 100 行。每种文本最多 512 个 UTF-16 码元，每行最多 64 个逐字片段，每段最多 64 个码元。版本过期返回 `LYRICS_CONFLICT` |

同次动作或快照对每类数据各请求一次，合并为一个 `data` 回包。回调只能更新插件状态与获准的私有存储，禁止重复读取和播放控制。选曲期间禁止发起数据读取。宿主在返回前复核实例、账号、播放 ID 和授权，Rust 按字段复核权限。参考[脚本代理](../src/extensions/runtimeProxy.js)与[联调样例](../scripts/pc-audio-policy.mjs)。

- **后台所有权**　前端只批准一个后继或一个区间，队列游标仍由播放会话提交。策略候选最多 64 个，时限 120 ms。插件建议项加载失败后从原游标的内置后继继续。关闭预载、单曲循环或缺少可执行规则时保留前端调度。
- **挂起与恢复**　托盘隐藏 20 秒后，Rust 在申请和完成挂起时分别核对已确认的活动槽、输出线程实际接收的预约或区间规则。睡眠定时、交接、加载、桌面歌词和下载期间保留播放所需的调度。槽位许可只随状态变化发送，内部 ID 从公开的 `/player` 投影移除。原生输出线程执行衔接或循环。边界事件、设备丢失及解码错误由监测线程唤醒主窗，恢复后按原生时钟对账，再批准下一项。
- **生命周期与资源**　原生变更在停止实例至注册表提交期间阻断旧分发，迟到隔离结果复核运行时世代和包版本。前端在禁用或撤权时立即停用，旧快照和写入失败均保持限制。脚本文件只在创建实例时读取，存储写入复用本次快照。预备槽停止固定时钟轮询，最后一个槽释放时移除事件监听。
- **实机记录**　Windows x64、WebView2 160.0.4443.21、真实 Tauri IPC 和 WASAPI 共享输出。练习包设置 38–1579 ms 的循环，约两秒后原生读数为 512 ms。撤权后脚本实例归零。另一插件从本地 LRC 读取首行并在 A、B、A 中选中第三项。托盘隐藏 28.998 秒后收到恢复事件，队列从 `e-1` 切换至 `e-3`，版本从 2 增至 3，原生报告衔接完成、欠载为零。禁用后四个组件与策略均恢复内置实现。该联调验证槽位注册和选择，视觉验收单独进行。[原始会话记录](pc-audio-session-windows.json)
- **自动化**　16 个前端测试文件共 217 项通过，Rust 132 项通过、1 项联网测试忽略，包含真实 QuickJS、解码器和虚拟混音输出的逐样本回归。设备记录使用静音 WAV，声学回录另行验收。实机记录后补充的事件线程启动失败回收和等待歌词期间队列版本冲突处理由本地构建与自动化回归覆盖。

#### E2 历史实现与验证（2026-12-16）

- 宿主按 Rust 返回的扁平 `HydratedPackage` 解析插件，安装预览、授权调整与实际运行共用能力注册表。局部主题按布局解析。撤销歌词权限立即清空文档并使在途请求失效，页面隐藏时停止进度定时器。
- 脚本订阅使用播放会话的 `sessionId` 和 `revision` 去重。同曲暂停、音量、播放模式、后端及区间变化均可触发快照。一个插件最多保留一个在途快照和一个最新待发快照。连续进度由视图本地读取。旧回执不得覆盖已提交的新视图状态。
- `onSnapshot` 用于同步展示状态。宿主和 QuickJS 拒绝从该回调提交播放命令，返回 `SNAPSHOT_REENTRANT`。需要改变播放的插件应使用授权动作或选曲策略。关闭播放页可保留后台区间规则，替换最后一个活动脚本槽后清除规则并等待原生实例释放。
- [练习脚本](../src/extensions/practiceWorker.js) 由 ZIP 生成器和 Rust QuickJS 回归共用。A 点草稿在同次播放暂停后保留，B 点和运行状态跟随宿主确认的区间，外部清除、切歌或播放实例变化时同步重置。
- [区间控制器](../src/playback/client/rangeLoop.js) 统一校验当前播放实例、槽位实际时长和最短 1000 ms 区间。会话通过 `connect().capabilities.rangeLoop` 返回可用性、精度或拒绝原因。具备 `playback.read` 与 `playback.rangeLoop` 的脚本通过快照的 `rangeLoopCapability` 获取同一状态。HTML 使用 `approx-html`，Windows 原生槽使用 `native-clock`。音源时长未知时禁用设置，交接后区间超出新音源时长时解除区间并继续播放。
- Windows 使用 `audio_set_range_loop` 提交或清除规则。[解码线程](../src-tauri/src/audio/engine.rs) 按输出帧拼接 `[A, B)`，与播放时钟共用[时间轴](../src-tauri/src/audio/timeline.rs)。每轮回跳在原生端执行，前端无需轮询 B 点。定位和规则更新按提交顺序执行，连续拖动合并尚未发出的定位。规则更新期间和生效期间拒绝自动衔接预约。
- 原生规则命令先返回 `accepted`，确认后才能发布生效状态。禁用、撤权、隔离和升级先使旧实例失效，等待规则清理后再提交原生变更。交接中的候选槽也接收撤权。清除或替换失败时释放旧槽，已经开始的手动选曲继续执行。
- 外观初始化和系统配色监听由应用入口负责，卸载时解除监听。槽位显隐保留过渡动画，切换插件时立即移除旧节点，避免首次加载内置移动播放页时旧界面重叠。

| 本轮检查 | 实测结果与边界 |
| --- | --- |
| 前端与 Rust | `pnpm test` 16 个测试文件、193 项通过。Rust 全量 126 项通过、1 项联网用例忽略。`pnpm lint` 与 `git diff --check` 通过 |
| PL-01 声明式视图 | Edge 桌面 1440×840、移动仿真 390×844@2x，分别使用本地插件包和静音 WAV。各完成 50 轮歌词授权与撤销、50 轮挂载与资源回收、100 轮切换检查。会话、条目与播放实例保持连续，回到内置页后资源计数归零，刷新可恢复选择 |
| PL-03 / PL-04 脚本 | 前端模拟原生 RPC 验证快照合并、迟到回执与最后一个槽位释放。Rust 实际运行练习脚本验证 A–B 区间状态。原生客户端端到端联调仍待执行 |
| PB-06 / PB-08 / PL-04 区间循环 | 前端覆盖 HTML 与 Windows 双向交接、确认期间撤权、连续定位、手选新曲、停止和清除失败。Rust 解码测试 WAV，经虚拟输出逐样本比对 48 kHz 跨包循环、44.1 → 48 kHz 重采样且 B 点位于文件尾的重复周期，并验证清空缓冲期间阻止迟到预约。真实 WASAPI 回录与 WebView 挂起联调待执行 |
| W1 与媒体流 | Rust 用例覆盖 WASAPI 紧凑 PCM24 和单声道转换、Range 起点与响应长度、缓存命中时的条件请求和会话失效后停止转发。硬件回录、流量和内存实测待执行 |

以下表格保留历史阶段数据。第 11.2 节连续切歌与长稳播放独立计量。

历史阶段记录（2026-12-15）　当时 E2 自动化覆盖范围包括 QuickJS 资源与超时限制、权限代理和策略重入、插件私有存储、rangeLoop 生命周期以及练习模式 A–B 循环状态。该记录描述当时的自动化实现范围，不代表通用插件契约全部落地，也不代表桌面、Android 与 Web 平台验收完成。

- **契约与清单扩展**：[v1.json](../contracts/plugins/v1.json)、[manifest.rs](../src-tauri/src/extensions/manifest.rs) 与 [contract.js](../src/extensions/contract.js) 新增 `entry.worker`（限定 `scripts/*.js` 且体积 `<= 256 KiB`）、`policy.next` 策略槽位与 `plugin.<cmd>` 声明式动作格式白名单。
- **Rust QuickJS 独立沙箱**：[runtime.rs](../src-tauri/src/extensions/runtime.rs) 与 [extensions/mod.rs](../src-tauri/src/extensions/mod.rs) 采用懒启动单线程 Actor 承载每插件独立 QuickJS 实例（16 MiB 堆上限、512 KiB 栈上限、常规 250ms / 策略 120ms 原子中断超时、40 次/秒滑动限频、64 KiB 按 `(profile, pluginId)` 隔离私有存储、3 次连续故障自动隔离）；策略回调内硬阻断 `playback.next`/`previous` 递归提交。
- **宿主通用规则与前端权限代理**：[Player.js](../src/utils/Player.js) 与 [session.js](../src/playback/client/session.js) 提供通用的 `rangeLoop`（校验条目/播放 ID 与最小 1 秒区间、主机时钟循环、自动在切歌/停止/换号/撤权时清除、后端交接复核精度与能力）与 120ms 限时 `policy.next` 策略钩子；[runtimeProxy.js](../src/extensions/runtimeProxy.js)、[manager.js](../src/extensions/manager.js)、[DeclarativeView.vue](../src/extensions/DeclarativeView.vue)、[DeclarativeNode.vue](../src/extensions/DeclarativeNode.vue) 与 [ExtensionManagerPanel.vue](../src/extensions/ExtensionManagerPanel.vue) 在调用前与异步提交前双次校验实例世代与授权集合，并将宿主通用区间高亮绘制到 `ProgressBar`。
- **独立验证插件**：[practicePlugin.js](../src/extensions/practicePlugin.js) 按第 8 节清单构造真实外部 `.ypmplugin` 包（`org.example.practice-mode`），组合双端声明式布局、局部青绿主题、同步双语歌词与 `scripts/practice.js` A–B 循环脚本。

| 验证项 | 结果 |
| --- | --- |
| Rust 编译与 QuickJS 沙箱单测（`cargo check --locked` / `cargo test --locked --lib`） | ✅ 二进制与库目标均 0 告警编译通过；83 项单测通过、1 项原有联网用例忽略（新增无限循环中断与 3 次故障自动隔离、16 MiB 堆上限、权限代理/策略递归阻断与 QuickJS 实跑「练习模式」A–B 循环与私有存储隔离） |
| 前端回归（`pnpm test`） | ✅ 11 个测试集、112 项通过（覆盖 `PL-03` 越权/3 次抛错隔离/禁用后迟到回调零副作用/策略递归与撤权回退/脚本总开关，以及 `PL-04` 独立「练习模式」设区间/后端交接/切歌清除/撤权清除/50 轮热切 `runtimes` 等全部资源归零） |
| 双端真实 `.ypmplugin` 导入联调与视觉质检（Edge 桌面 `1440×840` + 移动 `390×844@2x`） | ✅ 真实文件导入弹窗授权、按钮实点设 A/B 点、`rangeLoop` 关闭播放页后台保持、6 行/3 行双语歌词与端点高亮渲染；5 张浅色/深色截图全部通过独立视觉 QA 复核 |
| 静态检查、差异卫生与三端构建 | ✅ `pnpm lint`、`git diff --check` 及 Web / Windows 桌面 / Android 构建全部通过 |

M0 / M1 / U1 / D1 / E1 / W1 / A1 / E2 已进入各自的本地实现或自动化覆盖阶段。A1 的 Android Kotlin JVM、云端 APK、真机媒体会话和撤权恢复仍待验证；W1 的 Windows 实际设备、长稳播放及性能数据也未完成。因此这些里程碑不能统一视为已满足发布验收。下一阶段的 R1 仍需逐平台完成默认切换准备与实机/云端长稳放行，R2（独占/原样输出、DSP 插件与插件市场等进阶能力）维持独立立项。

### 10.10 当前总进度看板

**估算快照（2026-12-17）**　七章暂按等权计算，本地架构实现与自动化覆盖估算约 71%。R1 放行单独依据平台、设备和性能验收记录判定。

| 核心章节 | 权重 | 本地实现与自动化估算 | 对总进度贡献 | 已有证据 | 主要未完成项 |
| --- | ---: | ---: | ---: | --- | --- |
| 1. 播放契约与数据所有权 | 14.3% | 80% | 11.4% | 共享队列契约、Rust/前端契约回归、紧凑 Android 队列 | Android JVM 契约测试与真实跨模块验收 |
| 2. 播放会话与后端交接 | 14.3% | 75% | 10.7% | 播放代际、可取消准备、写入权租约及交接回归 | Windows/Android 实际设备交接和故障恢复 |
| 3. Windows 原生音频架构 | 14.3% | 75% | 10.7% | WASAPI 实机衔接、WebView2 挂起与恢复、解码和混音自动化 | 多设备切换、休眠、无缝与淡化声学验证 |
| 4. Android 原生后台闭环 | 14.3% | 60% | 8.6% | Media3 服务、Rust JNI、档案门控、元数据解析实现及 Rust/JS 回归 | Kotlin JVM/Gradle、云端 APK、真机锁屏/撤权/进程恢复 |
| 5. 网络、缓存与内存优化 | 14.3% | 80% | 11.4% | 有界缓存写入、流式与 Range 回归、缓存授权竞态测试 | 请求/流量/命中率/峰值内存实测 |
| 6. 插件架构收敛 | 14.3% | 85% | 12.1% | 四个独立桌面组件、分页数据接口、真实 QuickJS 到 WASAPI、撤权与后台选曲联调 | 更多后台场景、组件视觉验收、Android 运行时验证 |
| 7. 性能验收与代码清理 | 14.3% | 40% | 5.7% | PC 同机静音 WAV 对照、设备重开与重播分测、每次操作 CPU 时间、100 次切歌 | 多格式、回录、解码和缓冲峰值、网络素材 |
| **本地实现与自动化合计** | **100%** |  | **约 71%** |  |  |

发布验收口径会将未完成的平台测试、真实音频验证和性能基线作为阻塞项；这些项目完成前，不调整 Android 或 Windows 的默认后端。

### 10.11 Phase 0 / Phase 1 实施记录（2026-12-18）

本轮将前端播放命令与状态发布集中到 `PlaybackCoordinator`。`Player.js` 负责执行队列和槽位操作，Windows 音频引擎提供槽位时钟，Android Media3 服务负责原生队列推进。平台投影只订阅状态，Rust 在更新系统控件前检查主窗口、档案令牌、会话代次、消息序号和播放修订。

| 范围 | 入口 | 验证内容 |
| --- | --- | --- |
| 构建与桌面歌词 | [根入口](../osd-lyrics.html)、[Vite](../vite.config.mjs)、[产物检查](../scripts/verify-osd-build.mjs) | 桌面入口同源，缺失时返回 404，Android 剔除歌词窗口和专属资源 |
| 平台与生命周期 | [应用入口](../src/main.js)、[平台适配器](../src/utils/platformAdapter.js)、[兼容桥](../src/utils/tauriBridge.js) | 重复挂载、卸载后迟到回调、监听回收与旧频道兼容 |
| 命令与重连 | [共享契约](../contracts/playback/command.v1.json)、[协调器](../src/playback/client/session.js)、[结果存储](../src-tauri/src/playback/command.rs) | 同一命令重复投递、负载冲突、写盘和清理失败重试、换号隔离 |
| 状态同步 | [前端投影](../src/playback/client/platform.js)、[Rust 接收端](../src-tauri/src/playback/projection.rs)、[Android 协调器](../src-tauri/android-src/AndroidPlaybackCoordinator.kt) | 旧回执、暂停时交接、原生时钟并发读取和同曲循环快照先到 |

**命令恢复边界**　按 `(sessionId, clientId, commandId)` 查询。后端接管时轮换会话身份，保留原命令身份和递增的本地命令序号。两参数兼容查询最多回看最近四次交接。显式查询严格匹配三元组。每个档案在 Rust 内存中最多保留 128 条在途记录，终态最多 128 条、60 秒，落盘上限 128 KiB。写入失败后前端最多补写两次。重启后只能查回已成功保存且仍在窗口内的终态，未知结果通过快照核对，禁止自动重放旧会话命令。

**资产清单**

| 类别 | 路径及处理方式 |
| --- | --- |
| 产品源码 | `osd-lyrics.html`、`src/{playback,collections,extensions}/`、`src/utils/platformAdapter.js`、`src/components/CloudLibrary.vue`、`src-tauri/src/{audio,playback,extensions}/`、`src-tauri/src/{android_bridge,lyrics}.rs`、`src-tauri/android-src/`。其中测试与实验文件按下列规则处理 |
| 共享契约与构建 | `contracts/{playback,plugins}/*.json`、`scripts/verify-osd-build.mjs`、`scripts/patch-android-project.mjs` |
| 回归样本 | `src/__tests__/`、`src-tauri/src/audio/engine/tests/`、`src-tauri/android-src/AndroidCoordinatorTest.kt`，由对应测试入口加载 |
| 实验和审计 | `scripts/pc-audio-*`、`docs/pc-audio-*.json`、`docs/WINDOWS-PROTOTYPE-1.4.7.md`。`src-tauri/src/audio/benchmark.rs` 由桌面 `audio-benchmark` 特性启用 |
| 构建生成物 | `dist/` 供 Rust 嵌入，`src-tauri/target/` 为编译输出，`src-tauri/gen/schemas/` 由 Tauri 生成 |

**本地验证**　前端 24 个测试文件共 342 项通过，Rust 171 项通过，按标记跳过两项手动性能测试和一项联网测试。`pnpm lint`、`git diff --check`、Rust Release 和 `audio-benchmark` 编译检查均通过。独立目录构建 Web、桌面、Android 前端并校验入口，Web 和桌面各生成一个歌词窗口入口及一个专属脚本，Android 二者均为零。全仓 `cargo fmt --check` 仍有格式差异，命令存储、投影和播放模块入口的定向检查通过。

**交付边界**　当前工作区已删除 `public/osd-lyrics.html`，根目录入口和新增源码仍待纳入版本控制。Windows 多设备和 WebView2 挂起恢复、Android Gradle/JVM、云端 APK、真机 Activity 重建与锁屏续播按 A1/W1/R1 的发布条件验收。

<a id="phase-2-facade"></a>

### 10.12 Phase 2 播放门面与生命周期（2026-12-18）

[Player](../src/utils/Player.js) 保留命令入口、快照和曲目标识旧导出，与 [PlayerRuntime](../src/playback/client/playerRuntime.js) 共用 Vuex 包装的实例。属性赋值、播放回调与 [会话协调器](../src/playback/client/session.js) 使用同一响应式对象。首次操作为音量赋值时，暂停淡出结束仍会触发视图和会话快照更新。

| 操作 | 负责模块 | 状态边界 |
| --- | --- | --- |
| 选曲和预加载 | [队列](../src/playback/client/queueController.js)、[衔接](../src/playback/client/transitionController.js) | 按队列修订和条目身份接管可用预载，候选起播确认后提交游标 |
| 获取音源与缓冲 | [音源](../src/playback/client/sourcePipeline.js)、[槽位](../src/playback/client/slotManager.js) | 每个任务共享解析总时限，旧槽回调不得取消新槽的缓冲超时 |
| 交接与恢复 | [后端交接](../src/playback/client/handoffController.js)、[存档](../src/playback/client/persistenceController.js) | 保持单输出权，由档案宿主绑定写入令牌和进度保存钩子 |
| 播放器释放和重启 | [应用入口](../src/main.js)、[播放器实例](../src/store/index.js) | 释放槽位、定时器和会话监听。重启时创建新实例并同步全局入口，旧会话拒绝新命令 |

[Windows 会话联调](benchmarks/phase-2-5-session-final.json) 使用 Vuex、QuickJS 与原生 IPC。插件撤权后活跃实例归零，托盘挂起约 28.93 秒后恢复，条目从 e-1 进入 e-3，队列修订从 2 变为 3。

<a id="verification"></a>

## 11. 测试矩阵与发布条件

### 11.1 测试分层

契约样本用语言无关的数据表示初始快照、能力、队列、命令序列、模拟时钟、故障注入、预期事件和最终状态。HTML、Rust、Kotlin 分别执行相同用例，保留失败时的事件顺序。纯函数测试覆盖规则和转换，集成测试覆盖 IPC、缓存、媒体会话和生命周期，真机与回录验证输出及功耗。以下为拟议验收标准，执行时记录通过、失败、未测或有依据的不适用。

| 编号 | 测试场景 | 通过条件 |
| --- | --- | --- |
| PB-01 | 连续播放两次、暂停两次，重复投递相同 `next` 或 `enqueue` | 意图正确，逻辑命令各执行一次，只产生一份上报 |
| PB-02 | 快速 A→B→C，逆序返回解析和结束事件。另测手选 C 准备期间 A 自然结束 | 只允许 C 成为目标，A 只结算一次，旧结果无法覆盖歌词、封面或触发另一次推进 |
| PB-03 | 依次定位 10、60、20 秒，逆序返回结果。暂停中定位，单曲重播后注入上轮定位 | 最终 20 秒，无回弹和意外起播，旧 `playId` 操作被拒绝 |
| PB-04 | 同曲重复、插队、重排、倒序、随机和 FM，预加载期间修改队列 | 按 `entryId` 操作。准备候选不改变队列修订，失效实例释放，切歌和计划一致 |
| PB-05 | 状态事件丢失、重复、乱序。命令已执行但确认丢失后重连 | 重拉快照后队列与位置一致。可信重连复用原身份，身份恢复失败时不重复发起未知操作 |
| PB-06 | 在后端准备、释放、打开、定位和提交各阶段失败或中断，同时注入暂停、静音、停止 | 任一时刻只有一个后端拥有输出权。恢复原会话或安全暂停，最新意图、队列、进度和上报游标可恢复 |
| PB-07 | 断网、链接过期、缓存损坏、来源超时、取消及不支持格式 | 分类报错，重试有界，用户停止后无迟到起播，不重复尝试失效来源组合 |
| PB-08 | 组合播完本首、区间循环、淡化、无缝、倍速和单曲循环 | 只选择一种边界处理。睡眠结束不误播下一首，按有效收听时段结算 |
| DATA-01 | 旧档重复曲目、插队、缺失字段、损坏 JSON、随机游标、迁移中断与重复运行 | 旧档可读，恢复点可用，进度单位正确，重复执行不增加条目，可降级恢复 |
| DATA-02 | 换号、退出、授权到期、便携版换机器、URI 权限撤销、缓存写满 | 旧任务失效，无跨账号读取。可重新授权，无用户文件损失，下载任务可续传 |
| AU-01 | 音量曲线升级、静音恢复、切换 EQ、响度与变速，拖动歌词 | 生效音量与旧值连续，无重复增益，播放时钟、进度和歌词使用同一时间基准 |
| AU-02 | 已知帧数的静音、脉冲和边界样本，覆盖同格式与异采样率切换 | 声明采样级无缝的同格式路径无丢帧、重帧或额外静音。异格式与淡化行为符合已公布能力 |
| AU-03 | 独占设备忙、格式不支持、原样输出时请求 DSP、处理器超时 | 回退或暂停符合设置，验证状态及时更新，故障模块旁路，音频回调不等待脚本 |
| WIN-01 | Windows x64 / ARM64，直出和 EQ 路由、拔设备、休眠、托盘、主 WebView 挂起 | 路由可核验，断连先暂停。原生模式能独立切歌，SMTC、任务栏和浮窗同步，媒体键一次生效 |
| WIN-02 | 迷你窗多显示器、缩放变化、拔掉副屏、关闭和重开 | 窗口位置可见，关闭不停止播放，监听数量稳定 |
| AND-01 | 锁屏并销毁 Activity，让当前曲结束，下一首未缓存且需刷新 URL | 媒体服务独立完成解析、续播和通知更新。重建界面快照一致，只有一套焦点与会话 |
| AND-02 | 耳机断开、焦点中断、用户暂停、系统回收与明确请求恢复 | 不误外放，恢复尊重最终意图，后台原生失败保留恢复点，不依赖网页自启 |
| PL-01 | 完整播放页与主题启停、热切换 50 轮，桌面媒体键与移动返回 | 播放连续，默认界面可恢复，样式、订阅、计时器、任务和运行时数量回到基线 |
| PL-02 | 包损坏、SDK 不兼容、更新中断、配置迁移失败、授权范围改变 | 首装失败保留内置实现，更新失败恢复可用包和配置，新增权限重新确认，已撤销权限保持失效 |
| PL-03 | 越权、超时、脚本抛错、禁用后回调、策略迟到和槽位冲突 | 违规操作拒绝，策略回退，旧实例无副作用，主界面与安全模式可用 |
| PL-04 | 独立练习模式设置 A–B，关闭播放页、切歌、切后端、手动停止和撤权 | 受控后台规则符合授权，旧循环及时清除，默认控制可夺回，宿主无需插件专用逻辑 |
| UX-01 | 200 首歌单首批 100 首，检索第 180 首。云盘 1001 首以上，搜到末页时切换集合 | 两端全量完成前不误报空结果，命中正确，旧页无串入，结果队列顺序正确 |
| UX-02 | 双语合并文件、独立译文、增强 LRC、YRC、偏移、同时间和声和缺失翻译 | 三端活动行一致，声部保留，增强标签不残留，明确译文可独立显示 |
| UX-03 | 多文件上传中部分失败、取消后重试、目录增量重扫 | 成功项无重复，失败可追踪，容量和筛选更新，选中项按稳定标识恢复 |
| UX-04 | 设置检索、启动页、跳过引导和更新失败 | 搜索定位准确，偏好恢复，同版引导不重复，失败可重试 |
| UX-05 | 片段或识别来源缺失、拒绝授权、切歌后旧请求完成 | 能力正确降级，主播放连续，旧结果无法覆盖当前曲目 |
| SEC-01 | 未配对或已撤销的控制端、未授权插件、权限撤回后的在途请求 | 读写范围按授权执行，旧回调无法提交，凭据与真实媒体地址不出现在插件或日志中 |

### 11.2 性能基线与结果记录

- **实验条件**。先测 HTML，记录提交、构建模式、设备、系统、WebView 版本、输出设备、素材、采样率、音效、缓存命中和网络。相同条件比较候选，冷启动和热启动分开。覆盖实际支持的 MP3、AAC、FLAC、WAV 等样本，至少包含不同采样率、短曲、长曲和损坏输入。
- **统计口径**。建议每场景预热 3 次、正式至少 30 次，报告中位数、P95、失败数和原始样本。启动延迟分别报告命令到首帧交付、外部回录到可听输出。另测定位误差、切歌间隙、歌词漂移、欠载及恢复时间。
- **稳定性**。执行 100 次切歌，记录进程树 CPU、内存、活跃解码实例、缓冲峰值与插件订阅计数。Android 增加锁屏耗电，Windows 增加托盘挂起与恢复。2026-12-17 按用户要求，本轮 Windows 验收跳过前台和后台各 30 分钟连续播放，保留可选长稳脚本。
- **声学验证**。使用已知 PCM 帧和可重复边界信号。输入输出同采样率、关闭处理、单位增益且路径支持时再比较逐样本一致性。记录回录位置，数字链路测量与硬件实际输出分别存证。
- **复测线**。建议以同场景 P95 或稳态资源消耗恶化 10% 作为复测触发线，排除环境因素后再决定是否放行。上述次数和阈值为初始方案，待 M0 实测定稿。

#### Windows 实测记录

2026-12-17 至 18 日的各轮对照、复测、原始样本和实验取舍已归入[历史实测](history/windows-audio.md)。后续复测保留构建、脚本与素材摘要，分开记录独立进程首报、设备重开和持续播放，按相同测试条件比较。

**Phase 2–5 重构前基线**　从本轮改动前的工作区副本构建独立 Release 客户端，使用 WebView2 160.0.4443.21、Realtek 耳机共享输出和 48 kHz 双声道静音 WAV。每次独立启动使用新的便携目录。首报从创建进程前计到素材扫描完成后的首次阶段报告，播放槽创建在计时结束后进行。冷启动 30 次，设备重开 30 次，连续切歌 100 次，稳态采样 30 秒。[原始样本](benchmarks/phase-2-5-before.json)

独立测试会话运行 QuickJS 练习插件和后继选择策略。撤权后活跃实例归零，进入托盘后 28.996 秒收到恢复事件，队列修订从 2 推进至 3，音频欠载为零。[会话记录](benchmarks/phase-2-5-session-before.json)

#### Phase 3–5 同机复测（2026-12-18）

两轮顺序对照分别从同一工作区的改动前副本和候选源码构建。两者的 Git HEAD 相同，复查时使用原始记录的 `exeSha256` 和 `scriptSha256` 区分构建与脚本。报告中的“样本充足”只标记采样量。相对基线恶化达到 10% 的耗时和资源指标标记“需复测”。

| 组别 | 独立进程首报 P95（ms） | WASAPI 重开 P95（ms） | 切歌 start P95（ms） | 原生主进程 / 进程树 CPU（单核 %） | 欠载 |
| --- | ---: | ---: | ---: | ---: | ---: |
| [首轮基线](benchmarks/phase-2-5-before.json) | 1118.713 | 172.989 | 1.7 | 0.514 / 1.389 | 0 |
| [首轮候选](benchmarks/phase-2-5-after.report.md) | 1717.015 | 155.898 | 3.0 | 0.411 / 0.720 | 0 |
| [复测基线](benchmarks/phase-2-5-repeat-before.json) | 1061.893 | 165.530 | 4.3 | 0.566 / 1.234 | 0 |
| [复测候选](benchmarks/phase-2-5-repeat-after.report.md) | 1323.911 | 166.606 | 2.7 | 0.771 / 1.748 | 0 |

两轮首报 P95 分别增加 53.48% 和 24.67%。进程到文档请求阶段的 P95 分别增加 594 ms 和 314 ms，素材扫描 P95 均下降。两轮切歌和稳态 CPU 的变化方向相反。首报计时终点早于播放槽创建，外部回录和多小时长稳数据仍待采集。

下载和曲库修复后重新编译候选程序（摘要前缀 0fa501513c）。第三轮只测原生后端，每组各启动两个独立进程，奇数组先启动候选，偶数组先启动基线，共 30 组。另按候选、基线顺序各测 45 秒稳态和 100 次切歌。[配对基线](benchmarks/phase-2-5-paired-before.json) · [配对候选](benchmarks/phase-2-5-paired-after.json) · [分段报告](benchmarks/phase-2-5-paired-after.report.md)

| 配对复测项目 | 改动前 | 候选 |
| --- | ---: | ---: |
| 启动到首报中位数 / P95（ms） | 816.827 / 1060.860 | 827.285 / 972.486 |
| WASAPI 冷初始化 / 重开 P95（ms） | 136.278 / 140.538 | 135.863 / 141.592 |
| 切歌 start 中位数 / P95（ms） | 1.2 / 1.4 | 1.2 / 1.8 |
| 稳态主进程 / 进程树 CPU（单核 %） | 0.378 / 0.515 | 0.378 / 0.549 |
| 欠载次数 | 0 | 0 |

配对组首报 P95 降低 8.3%，中位数增加 1.3%。设备重开和进程树 CPU 分别增加 0.75% 和 6.6%，在复测线内。切歌 P95 增加 0.4 ms（28.6%），仍超复测线。托盘会话在 28.938 秒恢复，条目从 e-1 推进至 e-3，队列修订从 2 变为 3，撤权后活跃实例归零，欠载为零。[会话记录](benchmarks/phase-2-5-session-after.json)

标准 IPC 通道各测 100 次切歌。prepare 和 start 的 WebView2 fetch P95 在首轮由 1.4 / 1.3 ms 增至 2.7 / 2.7 ms，复测由 3.1 / 3.8 ms 降至 1.2 / 1.3 ms。回调 P95 分别从 0.6 / 0.6 ms 变为 0.9 / 0.9 ms、从 1.1 / 1.0 ms 变为 0.6 / 0.6 ms。[首轮报告](benchmarks/phase-2-5-standard-after.report.md) · [复测报告](benchmarks/phase-2-5-standard-repeat-after.report.md)

#### 资源与恢复验证

- 事件通道就绪且 30 秒内没有新事件时，Windows 读钟次数从 20 次降至 3 次，Android 快照读取从 15 次降至 3 次。数据来自假时钟测试，按读取调用计数。完整事件直接校时，缺字段或通道不可用时保留补读。[Windows 测试](../src/__tests__/nativeAudioSlot.test.ts) · [Android 测试](../src/__tests__/androidMedia3.test.ts)
- 20,000 首曲目的快照约 6.98 MB。新增一首追加约 638 B，修改一首追加 405 B，重复更新写入 0 B。测试同时逐字节校验底层快照。超过 128 条增量或 256 KiB 日志预算会合并快照。[曲库测试](../src-tauri/src/local_music.rs)
- 下载队列按修订号合并写入。控制命令先发布快照、释放事务锁，再等待对应修订落盘。50 ms 合并窗口内进程被强杀时，尚未确认的命令可能丢失。发布前日志和完成状态独立强制写入。关闭时同步刷新，损坏队列读取失败时保留断点文件。[持久化实现](../src-tauri/src/download/persistence.rs) · [恢复测试](../src-tauri/src/download/tests.rs)
- 下载微基准用四个线程暂停 80 项任务中的 60 项，比较逐次写入和同一窗口合并，逐字节核对最终队列。三轮累计事务锁等待中位数为 1143.679 ms 和 1.431 ms。全量持久化序列化与磁盘写入均从 60 次减至 1 次，80 个任务视图的 JSON 从 53,540 B 减至 21,768 B。该测试测量任务状态变更、锁竞争和落盘，真实网络传输、事件封装及 IPC 往返需单独计量。[压力测试](../src-tauri/src/download/tests.rs)
- 歌曲详情和歌词的请求总量、去重、内存和持久化命中、实际网络请求、接口切换与数据回退可通过 getTrackCacheMetrics() 查看。固定歌词用例中 5 次调用命中 1 次内存缓存，发生 2 次接口切换、6 次实际请求和 1 次空值回退。[请求测试](../src/__tests__/requestCache.test.ts)

#### Windows 收尾复测（2026-12-18）

两轮都使用摘要前缀 0fa501513c 的原生基准程序、48 kHz 静音 WAV 和 WebView2 消息通道。每轮采集 30 个独立进程、100 次切歌和 45 秒稳态。复核轮包含原生事件订阅失败时的回退修复。两轮均对照先前保存的配对基线，时间相隔且脚本摘要不同。切歌微基准直接调用原生槽位，完整 Player 路径另见 [会话联调](benchmarks/phase-2-5-session-final.json)。

| 指标 | [配对基线](benchmarks/phase-2-5-paired-before.json) | [收尾轮](benchmarks/phase-2-5-final.report.md) | [复核轮](benchmarks/phase-2-5-confirm.report.md) |
| --- | ---: | ---: | ---: |
| 启动到首报 P95（ms） | 1060.860 | 1094.041 | 2138.673 |
| WASAPI 冷初始化 / 重开 P95（ms） | 136.278 / 140.538 | 135.968 / 178.558 | 94.470 / 118.335 |
| 切歌 start 中位数 / P95（ms） | 1.2 / 1.4 | 1.4 / 3.4 | 3.3 / 6.2 |
| 主进程 / 进程树单核 CPU（%） | 0.378 / 0.515 | 0.206 / 0.825 | 0.962 / 2.336 |
| 欠载次数 | 0 | 0 | 0 |

切歌和进程树 CPU 两轮均超过 10% 复测线。复核轮进程到文档请求 P95 为 1983.732 ms，较基线增加 987.160 ms。切歌时 prepare 和 start 的桥接 P95 分别为 2.642 和 2.633 ms，原生工作耗时 P95 为 0.749 和 0.796 ms。各段分位数对应的样本可能不同。放行前仍需同时间窗交替运行基线与候选，复核 WebView2 调度和进程树开销。[收尾原始数据](benchmarks/phase-2-5-final.json) · [复核原始数据](benchmarks/phase-2-5-confirm.json)

#### 体积快照

前端统计 src 下排除测试目录的 JS、TS、MJS、Vue 文件，Rust 统计 src-tauri/src 下全部 RS 文件（含内嵌测试）。构建产物统计 JS 总字节及各文件分别 gzip 后的合计。前端源码中的 window.require 引用从 18 处降至 0 处。桌面和 Web 的最大 JS 块超过 Vite 的 500 kB 提示线。

| 范围 | 改动前（B） | 门面收尾后（B） |
| --- | ---: | ---: |
| 前端源码 | 1,823,296 | 1,869,995 |
| Rust 源码 | 1,260,479 | 1,404,826 |
| 桌面 JS / gzip | 1,417,658 / 473,708 | 1,441,247 / 480,663 |
| Android JS / gzip | 1,394,589 / 465,844 | 1,418,232 / 473,042 |
| Web JS / gzip | 1,397,080 / 466,554 | 1,425,216 / 475,392 |

本轮前端 26 个文件共 362 项通过，Rust 库测试 190 项通过、3 项忽略，性能报告测试 6 项通过。纯 JVM 验证从当前源码提取与 Android 框架无关的 15 项测试，全部通过。另两项档案读写测试依赖 Android Context，待云端 Gradle 验证。

### 11.3 放行条件

[package.json](../package.json) 提供 `pnpm lint` 和 `pnpm test`。Vitest 执行前端协议及行为回归。Rust 沿用工作流的 `cargo test --locked --manifest-path src-tauri/Cargo.toml`，按目标架构分别验证。Windows 覆盖 x64、ARM64 的安装包和便携版，Android ARM64 走云端构建并附真机记录。模拟测试、编译成功和设备验证分别记录。

串歌、双重出声、重复上报、意外外放、队列损坏、跨账号读取、插件越权或回滚失败阻止对应变更放行。默认后端切换前检查该平台基础功能、已开放的可选能力、历史数据与回退演练。每个未测项注明影响和适用阶段，禁止把未测能力标为已支持。

<a id="operations"></a>

## 12. 故障、诊断与恢复

统一错误结构为 `code`、`stage`、`retryable`、`messageKey`、`traceId`、`availableActions` 和可选的脱敏上下文。底层保留技术原因，界面按可执行动作显示本地化反馈。取消和已被替代的任务按正常控制流结束。

| 错误 | 自动处理 | 用户和运维入口 |
| --- | --- | --- |
| `STALE_SESSION`、`STALE_SNAPSHOT`、`QUEUE_CONFLICT` | 丢弃过期写入，重连或拉取当前版本 | 展示最新状态，必要时重新确认编辑 |
| `COMMAND_CONFLICT`、`INCOMPATIBLE_VERSION` | 拒绝执行并保留现有会话 | 查看版本、禁用不兼容扩展或恢复默认入口 |
| `SUPERSEDED`、`CANCELLED`、`SWITCH_IN_PROGRESS` | 取消旧任务并释放资源，交接期间拒绝常规写入 | 保留当前状态，交接结束后重新读取 |
| `SOURCE_EXPIRED`、`NETWORK_TIMEOUT`、`CACHE_CORRUPT` | 一次刷新、受限退避或隔离损坏缓存，按允许的来源继续 | 重试或选择来源，保留可恢复位置 |
| `AUTH_REQUIRED`、`MEDIA_ACCESS_LOST` | 停止旧授权的访问，阻止后台重复请求 | 重新登录或重新授权文件 |
| `UNSUPPORTED`、`DECODE_FAILED` | 根据能力与用户策略切换可用媒体或适配器 | 显示缺失能力和实际降级原因 |
| `DEVICE_LOST`、`DEVICE_BUSY`、`HANDOFF_FAILED` | 断连先暂停，独占失败按偏好处理，交接失败走第 6.4 节 | 选择设备、共享输出或恢复上一个后端 |
| `PLUGIN_DENIED`、`PLUGIN_TIMEOUT`、`PLUGIN_CRASH` | 拒绝、取消或隔离实例，撤销规则并恢复默认界面 | 打开插件管理、安全模式或回滚版本 |
| `MIGRATION_FAILED`、`STORAGE_FULL` | 停止提交，保留有效检查点和用户文件 | 展示失败步骤、释放空间、恢复备份或重试 |

**诊断记录**　使用本地有界轮转日志。记录版本、平台、后端、状态转换、匿名会话与命令关联、阶段耗时、重试次数、缓冲水位、欠载、路由和插件资源计数。实时线程只写计数，异步汇总。默认排除登录凭据、完整 URL、绝对路径、私有歌词和原始音频。诊断导出由用户主动发起，先脱敏并提供预览。

**恢复顺序**　先阻止故障源继续输出或写入，保存可用快照和诊断摘要。优先旁路单个插件或处理器，其次按故障类型恢复音源或设备，必要时执行受控后端交接。若启动持续失败，使用宿主安全模式加载最后可用配置，暂停播放，保留队列和恢复入口。修复后用对应故障样本重放并核对数据、统计和资源计数。

<a id="decisions"></a>

## 13. 架构决策与长期维护

### 13.1 决策索引

| 决策 | 推荐方案与代价 | 复查依据 |
| --- | --- | --- |
| ADR-01 会话所有权 | 每会话一个协调器，UI 和系统只提交意图。代价是需要快照重连与事件排序 | PB-01 至 PB-06，出现新的状态写入者时复查 |
| ADR-02 后端演进 | 先统一 HTML，再按平台引入原生引擎。代价是维护多种适配器和一致性测试 | 基础能力、实机性能、依赖体积与支持成本 |
| ADR-03 队列一致性 | 稳定条目 ID 和单次提交计划。代价是迁移旧游标及处理候选失效 | 重复入队、手选与自动结束竞争、FM、预加载和策略冲突 |
| ADR-04 后台服务 | Android 媒体服务独立负责播放，Rust 提供共享数据能力。代价是跨语言契约与冷启动初始化 | 活动销毁、系统重建、未缓存曲目和账号失效 |
| ADR-05 插件信任 | 声明式 UI、受控脚本和受信音频模块分层开放。代价是早期视图只能使用宿主提供的组件 | 插件通用性、权限隔离、崩溃恢复、资源上限与分发许可 |
| ADR-06 数据与降级 | 版本化恢复点、单向迁移和兼容副本。代价是过渡期额外存储和旧读取器 | DATA-01、DATA-02、回滚演练和数据保留期限 |

上述决策状态为提议。首次批准时记录日期、负责人、上下文、考虑过的方案、最终理由、代价、用例和撤销条件。替代决策保留原编号并链接新编号，便于追溯旧数据和旧插件的兼容原因。

### 13.2 待验证事项与决策出口

| 待验证事项 | 需要取得的证据 | 证据不足时的选择 |
| --- | --- | --- |
| Windows 解码器及输出库 | 两架构格式样本、流式定位、裁剪、包体、许可和维护记录 | 维持 HTML 默认，只开放验证过的原生格式 |
| Android 无 Activity 启动 | Rust 桥初始化记录、账号恢复、未缓存续播和进程重建真机结果 | 原生后端保留试验状态，继续解决初始化依赖 |
| 原样输出与设备切换 | 逐样本对照、驱动协商记录、拔出和独占失败结果 | 展示实际可核实规格，未知项明确标记 |
| 任意前端框架与插件生态 | 主页面权限隔离、资源限额、包签名、升级回滚及平台分发可行性 | 先提供声明式主题、组件与完整页面、受控 SDK |
| 实时扩展与外部控制 | DSP 故障旁路、时延、跨版本接口、授权撤销与配对测试 | 使用内置受信模块，外部控制按能力关闭 |
| 曲库增强与识别 | 数据来源稳定性、授权、格式样本及失败反馈 | 隐藏不可用能力，保留常规检索和播放 |

### 13.3 维护责任

每次修改公开契约，同步更新字段定义、有效示例、版本范围、消费者清单和回归样本。旧字段先标注弃用、替代方式和最早移除条件，调用方与历史数据完成迁移后再移除。插件 SDK 要提供能力探测、兼容版本表和升级说明。

每个里程碑结束时，负责模块的开发者更新现状、未完成项与实测证据。评审者核实依赖方向、能力声明、旧路径的使用者和回退记录。技术债条目至少包含现象、影响范围、临时兼容点、负责模块、清理条件和复查阶段。后续迭代引用决策编号和验收编号，避免同一规则在多份文档中独立演进。

<a id="references"></a>

## 参考资料

- 本地基线与交付入口见 [项目说明](../README.md)、[Tauri 说明](../README-TAURI.md)、[项目规范](../AGENTS.md) 和 [Rust 依赖](../src-tauri/Cargo.toml)。
- 对照工程按提交固定，逐项来源见[第 2 节](#benchmark)。[MoeKoeMusic 1.7.3 源码树](https://github.com/MoeKoeMusic/MoeKoeMusic/tree/30f9fd5620046208032d8cd14107b40990b830f5)
- 媒体服务生命周期、控制器与播放恢复以 Android 官方文档为准。[Media3 后台播放](https://developer.android.com/media/media3/session/background-playback)
- 应用命令、窗口权限和嵌入页面的限制见 [Tauri 2 Capabilities](https://v2.tauri.app/security/capabilities/)。
- Windows 音频客户端、设备初始化与共享或独占模式参考 [Microsoft WASAPI](https://learn.microsoft.com/en-us/windows/win32/coreaudio/wasapi) 和 [独占模式流](https://learn.microsoft.com/en-us/windows/win32/coreaudio/exclusive-mode-streams)。
