# YesPlayMusic-T 主题接口参考

v2.0.1 的[桌面界面模板](THEME-INTERFACE.md) 提供[默认主题包](../examples/themes/Default.ypmplugin)和[全部部件与动作](THEME-TEMPLATES.md)。

[主题引擎 3.0](THEME-V3.md) 支持独立的桌面导航、队列样式和主题配色包。

> 本页记录 v1 协议。[主题引擎 2.0](THEME-V2.md) 兼容本页写法，并为 v2 清单增加材质、布局、动效和可选音频可视化。下文的保留权限与节点限制适用于 v1。

本页以 **v2.0.0** 的 v1 清单与 SDK 为例，v2.0.1 继续兼容。主题通过 ZIP 中的 JSON 声明外观和布局，宿主负责控件、数据、路由与操作。初次制作请从[制作教程](THEME-GUIDE.md)开始，完整项目可解压[示例包](../examples/themes/README.md)查看。

[清单](#清单) · [页面布局](#页面布局) · [全局样式](#全局样式) · [播放视图](#播放视图) · [动作与权限](#动作与权限) · [资源](#资源) · [动效](#动效) · [校验与回退](#校验与回退)

## 清单

根目录的 `manifest.json` 描述包身份、兼容版本、目标平台和贡献项。以下清单引用两份文件，配套内容见[全局样式](#全局样式)和[页面布局](#页面布局)。

```json
{
  "manifestVersion": 1,
  "sdk": { "min": 1, "max": 1 },
  "id": "org.example.harbor",
  "name": "港湾",
  "version": "1.0.0",
  "targets": ["windows", "web"],
  "permissions": ["ui.contribute", "ui.layout.replace"],
  "contributes": [
    { "slot": "theme.tokens", "scope": "global", "tokens": "theme.json" },
    { "slot": "client.settings", "platform": "desktop", "view": "settings.json" }
  ]
}
```

| 字段 | 类型与规则 |
| --- | --- |
| `manifestVersion`、`sdk` | 前者为整数 1，后者的正整数闭区间 `min…max` 必须包含宿主 SDK 1 |
| `id` | 3–80 个字符，点分 2–6 段。每段以小写英文字母开头，后续允许小写字母、数字和短横线，末尾禁止短横线。`builtin.` 前缀保留给宿主。同一 ID 按更新处理 |
| `name`、`version` | 非空名称，原生端最多 80 个 UTF-8 字节。版本使用 SemVer，如 `1.2.0`，独立于客户端版本 |
| `publisher`、`description` | 可选字符串。更换发布者会影响原授权，升级时应重新核对 |
| `targets` | 非空数组。`windows` 对应 `desktop`，`android` 对应 `mobile`，`web` 可使用两者。浏览器调试需要 `web` |
| `permissions`、`optionalPermissions` | 必需与可选权限字符串数组。槽位要求的权限必须放在 `permissions`。用户可拒绝可选项 |
| `contributes` | 非空对象数组。每项包含 `slot`，可用 `platform` 指定 `desktop` 或 `mobile`。每项至少要与一个目标平台匹配 |
| `assets` | 可选资源清单，要求本包包含全局主题。见[资源](#资源) |

### 槽位与生效顺序

| `slot` | 内容字段 | 必需权限 | 可用界面 |
| --- | --- | --- | --- |
| `theme.tokens` | `tokens` 文件路径，`scope` 默认 `global` | `ui.contribute` | 桌面、移动 |
| 下表的七个 `client.*` | `view` 页面布局文件路径 | `ui.layout.replace` | 桌面 |
| `player.page`、`player.bar` | `view` 播放页、播放栏 | `ui.player.replace` | 桌面、移动 |
| `player.cover`、`player.lyrics`、`player.progress`、`player.queue` | `view` 封面、歌词、进度、队列子视图 | `ui.player.replace` | 桌面宿主子槽 |

1. 「安装并应用」需要匹配当前平台的全局 `theme.tokens` 贡献。整套切换会启用该包，重新选择本平台的 `client.*` 和 `player.*`，缺少的视图回到内置布局。选曲策略和另一平台独立。
2. 单个视图先取本平台明确匹配的第一项，再取省略 `platform` 的第一项。全局样式按清单顺序合并匹配的文件，同名键以后者为准，深色模式再叠加 `dark.` 键。
3. 播放视图可用 `theme.tokens` 的 `scope` 指定上表任一已支持的 `player.*` 视图。局部变量取自该视图所属包，按清单顺序叠加，仅接受基础变量。用户显式覆盖最后生效。
4. 纯布局包也可启用后逐槽选择。选用完整播放视图时，用其 JSON 决定内部组件。`SlotEmbed` 引用内置节点。

## 页面布局

`settings.json` 示例将导航放在右侧，内容和导航按 4∶1 分配宽度。

```json
{
  "type": "Row",
  "gap": 24,
  "children": [
    { "type": "Region", "name": "content", "weight": 4 },
    { "type": "Region", "name": "navigation", "weight": 1 }
  ]
}
```

| 页面 | 区域 `Region.name` | 规则 |
| --- | --- | --- |
| `client.navigation` | `home`、`explore`、`library`、`daily`、`liked`、`playlists`、`settings`、`albums` | 必须含 `home`、`explore`、`library`、`settings`。歌单最多 60 个 |
| `client.home` | `greeting`、`featured`、`daily`、`fm`、`playlists`、`albums`、`artists`、`charts`、`editorial` | 按声明展示，有数据时渲染内容 |
| `client.playlist` | `hero`、`toolbar`、`tracks` | 歌单简介、工具栏、歌曲列表 |
| `client.album` | `hero`、`tracks`、`credits`、`related` | 专辑简介、曲目、发行信息、相关专辑 |
| `client.search` | `artists`、`albums`、`tracks`、`videos`、`playlists` | 跳过空结果。分类详情只保留当前分类 |
| `client.library` | `profile`、`liked`、`songs`、`tabs`、`collections` | 个人信息、喜欢卡片、曲目、分类栏、分类内容 |
| `client.settings` | `navigation`、`content` | 设置导航和当前面板 |

- `Row`、`Column`、`Card` 使用非空 `children` 数组。`Region` 是叶子，每页同名区域只能出现一次。页面树拒绝 `action`。每棵树最多 8 层、96 个节点，根节点算第 1 层。
- 布局字段均用整数。`gap` 取 0–80，`padding` 和 `radius` 取 0–48，单位为像素。`weight` 取 1–12，设置行内权重。`tone` 可选 `accent` 或 `muted`。
- 后五页省略的可用区域按表中顺序追加。桌面宽度小于 1050 px 时，这五页按声明顺序纵排，自定义侧栏回到顶栏。首页和导航分别遵循自身区域规则。
- 导航根节点支持 `edge: "right"`、`search: "dock"`、`backdrop: "cover"`。封面背景需要 `playback.read`。首页问候、精选与内容架可用 `title`，最多 80 字符。五种内容架支持 `offset`（从 0 开始）、`limit`（正整数）、`columns`（2–8，默认 5）和 `display: "strip"`（横排翻页）。

## 全局样式

`theme.json` 为扁平对象，所有值均为字符串。一个文件及合并后的全局主题各限 512 个键。以 `dark.` 开头的键只在深色模式覆盖同名基础键。

```json
{
  "--color-primary": "#155f72",
  "--color-body-bg": "#f6f9fa",
  "dark.--color-primary": "#89dcf2",
  "dark.--color-body-bg": "#10202b",
  "card.radius": "14px",
  "heading.weight": "700",
  "template.cover": "overlay",
  "motion.page": "rise"
}
```

### 基础变量

| 类型 | 可用键 |
| --- | --- |
| 主题和底色 | `--color-primary`、`--color-primary-bg`、`--color-primary-bg-for-transparent`、`--color-body-bg`、`--color-solid-bg`、`--color-secondary-bg`、`--color-secondary-bg-for-transparent` |
| 文字和面板 | `--color-text`、`--color-secondary`、`--color-navbar-bg`、`--color-drawer-bg`、`--color-popup-bg`、`--color-popup-border`、`--color-popup-highlight` |
| 歌曲状态 | `--color-track-playing-bg`、`--color-track-playing-hover-bg`、`--color-track-playing-border`、`--color-track-playing-highlight`、`--color-track-hover-bg` |
| 播放视图配色 | `--ypm-plugin-bg`、`--ypm-plugin-surface`、`--ypm-plugin-surface-alt`、`--ypm-plugin-border`、`--ypm-plugin-accent`、`--ypm-plugin-accent-soft`、`--ypm-plugin-text`、`--ypm-plugin-muted` |
| 长度 | `--ypm-plugin-radius`、`--ypm-plugin-cover-radius`、`--ypm-plugin-blur`、`--ypm-plugin-gap`、`--ypm-plugin-lyric-size` |
| 数值 | `--ypm-plugin-font-scale`、`--ypm-plugin-surface-opacity` |

颜色支持 3、4、6、8 位十六进制及数字形式的 `rgb()`、`rgba()`、`hsl()`、`hsla()`，最长 64 字符。长度用 `"0"` 或 0–200 之间的数字加 `px`、`em`、`rem`、`%`。数值类型限 0–3，透明度建议用 0–1。移动端会把主色、背景、文字和边框等公共颜色映射到移动组件。

### 区域样式与组件模板

全局键使用 `区域.属性`。区域名区分大小写。

| 分组 | 区域名 |
| --- | --- |
| 导航与页面 | `canvas`、`navigation`、`navItem`、`navActive`、`searchBox`、`home`、`explore`、`library`、`search`、`playlist`、`album`、`artist`、`settings` |
| 内容与交互 | `hero`、`heading`、`card`、`cover`、`toolbar`、`button`、`track`、`playing`、`sidebar`、`panel`、`drawer`、`menu`、`dialog`、`toast`、`icon` |
| 播放 | `player`、`playerBar`、`lyrics`、`queue` |

`background`、`tint`（渐变叠色）、`color`、`outline` 接受颜色。`radius` 接受 `"0"` 或 0–48px。`shadow` 可选 `none / soft / high / block`。`font` 可选 `system / serif / sans / mono / rounded`。`weight` 支持 `400` 到 `900` 的整百值。`tracking` 支持 `tight / normal / wide`。

| 布局键 | 可选值及顺序对应的效果 |
| --- | --- |
| `layout.navigation`、`layout.content` | `top / rail` 顶栏或侧栏，`wide / inset` 宽版或内收 |
| `layout.hero`、`layout.settings` | `leading / trailing` 封面在前或在后，`left / right` 设置栏靠左或靠右 |
| `layout.cards`、`layout.tabs` | `grid / list` 网格或图文列表，移动端 `floating / full` 悬浮或通栏 |
| `layout.motion` | `lift / still`。显式配置 `motion.hover` 时优先采用新设置 |
| `template.track` | `actions-first / cover-end / split` 操作前置、封面后置、歌名与艺人分栏。行高由虚拟列表管理 |
| `template.cover` | `caption-top / overlay / side` 标题在上、叠加字幕、左图右文。艺人头像保留圆形 |
| `template.button` | `icon-end / stacked / leading` 图标后置、上下排列、左对齐。用于图文按钮 |
| `template.progress` | `times-below / times-above / times-end` 将时间放在下方、上方或末端。用于非紧凑的声明式进度条 |
| `template.dialog` | `close-start / actions-top / side` 关闭键前置、操作区上移或侧置。后两项用于带操作区的普通弹窗 |

五种 `template.*` 键仅作用于桌面控件。Windows 独立桌面歌词可设置 `osd.start`、`osd.end`（`#RRGGBB`）和 `osd.font`（字体枚举），移除主题后恢复用户偏好。

## 播放视图

每个 `view` 文件包含一个节点对象，限制为 8 层、96 节点。播放视图的长度字段使用带单位的字符串，例如 `"12px"` 或 `"50%"`，零可写 `"0"`。页面树中的 `gap: 12` 在这里应写作 `"gap": "12px"`。

| 节点 `type` | 字段与用途 |
| --- | --- |
| `Row`、`Column`、`Stack` | `children` 子节点。首种横排，其余纵排。`gap`、`width`、`padding` 为长度，`grow: true` 占用剩余空间。`align` 可选 `start / center / end`，`justify` 可选 `between / center / end` |
| `Card`、`Divider`、`Spacer` | 卡片接受 `children`、`width`、`padding`。后两种分别是分隔线和弹性留白 |
| `Text`、`Badge` | `text` 支持下方占位符。`Text` 可用 `role: "eyebrow"` 显示小标题 |
| `Cover` | `size` 接受长度、`adaptive` 或 `focus`，`radius` 为长度。`clickable: true` 默认打开播放页，也可配合 `action: "ui.toggleFocus"` |
| `TrackInfo` | 歌名、歌手、专辑。`compact: true` 精简，`align: "center"` 居中 |
| `PlaybackControls` | 基本控制按钮。`compact` 缩小，`mini` 隐藏上一首，`showExtras` 增加随机、循环与喜欢 |
| `ProgressBar`、`VolumeControl` | 进度条和音量条，`compact` 适用于播放栏。进度条在区间循环时标记范围 |
| `LyricsView` | `follow: true` 跟随当前句，`maxLines` 为 3–24 的整数，默认 12。`compact` 紧凑显示 |
| `QueuePreview` | 显示队列总数和当前序号 |
| `Visualizer` | `variant` 取 `bars / wave / ring`。柱条和波形的 `count` 为 8–64 的整数，默认 32 |
| `ActionButton` | `label`、`icon`、`action`。操作标识见下表 |
| `SlotEmbed` | `slot` 取 `player.cover / player.lyrics / player.progress / player.queue`，依次展开成内置封面、歌词、进度、队列摘要。禁止携带 `children` |

`Text` 和 `Badge` 可插入 `{{track.name}}`、`{{track.artist}}`、`{{track.album}}`、`{{rangeLoop.label}}`。带脚本的插件还可使用 `{{state.key}}` 和 `fallback` 字符串。宿主按文本渲染。

播放页根节点可设 `"variant": "stage"`、`"focusMode": true`、`"backdrop": "cover"`。子节点写 `"when": "lyrics"` 或 `"when": "focus"` 切换显示，省略则两种状态共用。`Row` 的 `duet` 适合封面与歌词并排，`Column` 的 `focus` 适合居中封面。桌面播放栏可用 `capsule`，移动栏可参考松墨的 `mobile-floating-bar`。

## 动作与权限

| 权限 | 可用数据或动作 |
| --- | --- |
| 无额外动作权限 | `ui.openPlayer`、`ui.closePlayer`、`ui.toggleQueue`、`ui.restoreDefault`（恢复当前槽位）、`ui.toggleFocus`（限启用纯享模式的播放页） |
| `playback.read` | 当前歌曲、封面、时间、音量、循环状态、可视化和歌词高亮。无授权时隐藏进度和音量，隐去歌曲信息 |
| `playback.control` | `playback.toggle`、`playback.play`、`playback.pause`、`playback.next`、`playback.previous`、`playback.like`、`playback.cycleRepeat`、`playback.toggleShuffle`，以及音量修改 |
| `playback.seek` | 拖动进度条、点击歌词跳转。进度条显示还需要 `playback.read` |
| `lyrics.read` | 歌词文本与 `lyrics.toggleSubline`。同步高亮另需 `playback.read` |
| `queue.read` | 队列摘要。打开宿主队列抽屉可直接用 `ui.toggleQueue` |

`ActionButton.icon` 支持 `list`、`play`、`pause`、`next`、`previous`、`heart`、`heart-solid`、`shuffle`、`repeat`、`repeat-1`、`volume`、`volume-mute`、`arrow-up`、`arrow-down`、`expand` 和 `x`。`expand` 对应 `arrow-up`。

当前宿主将 `player.background`、`player.actions`、`player.progress.markers` 以及 `queue.write`、`visualization.read`、`network.fetch`、`files.selected` 标为规划中。将规划中能力作为必需项会导致安装失败。`policy.next` 和 `plugin.*` 动作依赖脚本运行时，纯主题无需声明脚本入口。

## 资源

以下对象写入清单顶层，与 `contributes` 同级。

```json
{
  "assets": {
    "font": "assets/barlow.woff2",
    "background": "assets/mist.png",
    "texture": "assets/dots.png",
    "icons": { "play": "assets/play.png" }
  }
}
```

| 用途 | 格式 | 单文件上限 | 最大单边 |
| --- | --- | --- | --- |
| `font` | WOFF2 | 1 MiB | 解压后字体数据最多 8 MiB |
| `background` | PNG、JPEG、WebP | 2 MiB | 4096 px |
| `texture` | PNG、JPEG、WebP | 512 KiB | 1024 px |
| `icons` | PNG、WebP 透明蒙版 | 128 KiB | 512 px |

- 文件置于 `assets/`，按路径去重后最多 3 MiB。复用文件按最严格用途校验。最多 64 个图标，名称匹配 `^[a-z][a-z0-9-]{0,47}$`。蒙版使用透明通道，颜色跟随控件前景。
- `asset.backgroundOpacity`、`asset.textureOpacity` 写入全局样式文件，取 `"0"` 至 `"1"`，最多三位小数，默认分别为 `"0.25"` 和 `"0.12"`。用户背景、窗口材质和当前封面背景优先。
- 宿主按需加载选中的全局主题资源。原生端在主窗口校验档案、授权与文件摘要，切换主题或撤权后释放旧资源。主题作者只需声明路径。

## 动效

| 全局键 | 可选值 |
| --- | --- |
| `motion.page` | `none / fade / rise / slide / zoom` |
| `motion.lyrics` | `none / rise / focus / slide`，作用于当前歌词行 |
| `motion.hover` | `none / lift / glow / scale`，限支持悬浮的设备 |
| `motion.duration` | `"10ms"` 至 `"999ms"`，默认 `"260ms"` |
| `motion.curve`、`motion.lyricCurve` | 用逗号分隔的四个贝塞尔坐标，如 `"0.18,0.7,0.3,1"`。每个值为 0–1，最多三位小数。歌词默认沿用通用曲线，通用曲线默认 `ease-out` |

系统选择减少动态效果时，主题转场和律动停用。`Visualizer` 用播放时间占总时长的比例着色，波形和柱条用 CSS 律动，暂停或隐藏时停止。它不采集音频频谱。

## 校验与回退

- 包使用标准单卷 ZIP，压缩方法为存储或 Deflate，扩展名 `.ypmplugin`。压缩包上限 4 MiB，最多 128 个条目，解压总量 12 MiB，单文件 2 MiB。使用 UTF-8 JSON 和相对路径，文件名建议使用 ASCII，路径最长 240 字节。
- 避免加密、符号链接、重名和仅大小写不同的路径。分隔符用 `/`，禁止绝对路径、空段、`.`、`..`、反斜线、冒号和控制字符。
- 主题仅可声明受支持的字段与数值。页面操作由宿主处理，播放动作由权限决定。安全模式、禁用、隔离或视图运行错误会触发内置布局回退。资源读取失败时检查包内文件并重新导入。
- 「恢复默认界面」清除当前平台全部槽位选择，包括选曲策略。若只需恢复单页，在对应槽位选择内置项。

字段定义以[共享协议](../contracts/plugins/v1.json)为准，当前可用范围见[宿主能力表](../contracts/plugins/host-capabilities.v1.json)。排查双端差异时可查阅 [Web 校验器](../src/extensions/contract.js) 和 [Rust 校验器](../src-tauri/src/extensions/manifest.rs)。
