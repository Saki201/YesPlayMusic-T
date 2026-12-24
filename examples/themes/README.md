# 整套主题包

**主题引擎 3.0**　[经典 · 默认桌面界面](Default.ypmplugin) 可直接导入支持 `client.interface` 的构建。参阅[制作教程](../../docs/THEME-INTERFACE.md)与[模板速查表](../../docs/THEME-TEMPLATES.md)。

**主题引擎 2.0 示例**　[澄光 · Lumi 2](Lumi-2.ypmplugin) 支持桌面与移动端。使用前请阅读[兼容范围与制作方法](../../docs/THEME-V2.md)。它和旧版澄光共用 ID，安装后会更新已有澄光。客户端 v2.0.1 同时兼容 v1、v2 和 v3 主题。

[主题引擎 3.0 桌面布局与外部样式](../../docs/THEME-V3.md)

[从两个文件开始制作](../../docs/THEME-GUIDE.md) · [主题接口参考](../../docs/THEME-API.md) · [下载 v2.0.1](https://github.com/Saki201/YesPlayMusic-T/releases/tag/v2.0.1)

在设置的「插件与外观」里导入 [松墨 · Pine](Pine.ypmplugin)，核对权限后点「安装并应用」。在已安装的主题卡片上点「应用整套主题」也可以随时切换。整套切换会启用包并选择当前平台的全局主题和包内播放视图，缺少的播放视图回到宿主默认。自动选曲策略和另一平台的槽位单独管理。只想改配色和页面布局时，在启用后仅选择「全局主题与布局」。

## 制作自己的主题

桌面端可直接导入 [余晖 · Ember](Ember.ypmplugin)。解压后，分别修改 `client.navigation.json`、`client.home.json`、`player.bar.json` 和 `player.page.json` 即可重新编排导航、首页、播放栏和播放页。整套应用时，上一套主题独有的布局会自动恢复默认。切换单个槽位时可以保留其他布局。

把示例作为 ZIP 解压，在根目录修改 `manifest.json` 的 `id`、`name` 和 `version`。保留自己需要的贡献与权限。以下最小主题只需两个 UTF-8 文件。直接将这两个文件打成 ZIP 并改名为 `.ypmplugin`，打开压缩包第一层应能看到清单。

### manifest.json

```json
{
  "manifestVersion": 1,
  "sdk": { "min": 1, "max": 1 },
  "id": "org.example.ink",
  "name": "纸墨",
  "version": "1.0.0",
  "targets": ["windows", "android", "web"],
  "permissions": ["ui.contribute"],
  "contributes": [{ "slot": "theme.tokens", "scope": "global", "tokens": "theme.json" }]
}
```

### theme.json

```json
{
  "--color-primary": "#195943",
  "--color-body-bg": "#fcfaf2",
  "dark.--color-primary": "#8edaba",
  "dark.--color-body-bg": "#13241f",
  "layout.navigation": "rail",
  "layout.content": "wide",
  "layout.cards": "list",
  "layout.tabs": "floating",
  "heading.font": "serif",
  "card.background": "#ffffff",
  "dark.card.background": "#22342f",
  "card.radius": "12px",
  "card.shadow": "soft",
  "osd.start": "#42bc95",
  "osd.end": "#ffd891"
}
```

## 规则

- 同一包可以多次贡献 `theme.tokens`。按清单顺序合并，后写的键覆盖前面的同名键。在贡献里用 `platform` 指定 `desktop` 或 `mobile`，省略表示两端共用。深色模式在合并后叠加 `dark.` 前缀的规则。
- `layout.navigation` 可选 `top` 或 `rail`，`layout.content` 可选 `wide` 或 `inset`。桌面宽度达到 1050 像素后支持侧栏、`layout.hero` 的 `trailing` 右置封面与 `layout.settings` 的 `right` 右置设置栏。移动端可用 `layout.tabs` 的 `floating` 或 `full`。
- `layout.cards` 的 `list` 将桌面封面网格与移动发现页改成横向图文卡片。默认值为 `grid`。`layout.motion` 可选 `lift` 或 `still`，悬浮上移尊重系统减少动画设置。
- 用「区域.属性」组合规则。区域包括 `canvas`、`navigation`、`home`、`library`、`hero`、`track`、`playerBar`、`settings` 等。属性包括背景、渐变叠色、文字色、轮廓、圆角、阴影、字体、字重和字距。颜色支持十六进制、RGB 和 HSL。圆角为 0 至 48px。所有值均用字符串。完整键名与可选值见 [共享协议](../../contracts/plugins/v1.json) 的 `themeTokens` 和 `clientTheme`。
- `osd.start` 和 `osd.end` 接受六位十六进制颜色。可选 `osd.font` 跟随主题使用系统字体方案。移除主题后恢复用户保存的桌面歌词偏好。
- 播放页、播放栏可独立贡献声明式布局，详见示例的四个视图文件。局部 `scope` 只接受原有 CSS 变量白名单。宿主生成实际选择器和样式，主题文件中的任意 CSS、网址和自定义选择器会被拒绝。
- 这些示例适用于 v2.0.0 正式发布版。如果使用较早的同版本测试构建遇到未知槽位或未知主题键，请升级到正式发布版。

## 桌面布局

在清单中声明 `ui.layout.replace` 权限，将下列贡献加入 `contributes`。整套应用还需要全局主题贡献和 `ui.contribute` 权限。

```json
[
  { "slot": "client.navigation", "platform": "desktop", "view": "client.navigation.json" },
  { "slot": "client.home", "platform": "desktop", "view": "client.home.json" }
]
```

例如，以下首页先展示推荐和每日歌曲，再显示可横向翻页的新专辑。

```json
{
  "type": "Column", "gap": 28,
  "children": [
    { "type": "Row", "gap": 20, "children": [
      { "type": "Region", "name": "featured", "weight": 2 },
      { "type": "Region", "name": "daily" }
    ] },
    { "type": "Region", "name": "albums", "display": "strip", "limit": 8 }
  ]
}
```

- 页面容器支持 `Column`、`Row` 和 `Card`。使用整数设置间距 `gap`（0–80 px）、内边距 `padding` 与圆角 `radius`（0–48 px）、行内剩余空间分配权重 `weight`（1–12）。`tone` 可选 `accent` 或 `muted`。每个区域只可使用一次，最多 8 层、96 个节点。区域仅使用宿主数据和点击行为。
- 导航必须含 `home`、`explore`、`library`、`settings`，还可添加 `daily`、`liked`、`albums`、`playlists`（前 60 个歌单）。根节点可设 `"edge": "right"` 右置、`"search": "dock"` 移入搜索框。宽度小于 1050 px 时回到顶栏。设置 `"backdrop": "cover"` 并授予 `playback.read` 后可使用当前封面作为背景，用户自定义背景与窗口材质优先。
- 首页可组合 `greeting`、`featured`、`daily`、`fm` 和五种内容架 `playlists`、`albums`、`artists`、`charts`、`editorial`。内容架支持标题 `title`（最多 80 字符）、起始偏移 `offset`、数量 `limit`、网格列数 `columns`（2–8）或横排 `"display": "strip"`。
- 桌面播放栏根节点可设 `"variant": "capsule"`，行内可伸展容器设 `"grow": true`。播放页根节点设 `"focusMode": true` 后，子节点用 `"when": "lyrics"` 或 `"when": "focus"` 分配到两种模式，省略时两种模式都显示。可点击封面通过 `"action": "ui.toggleFocus"` 切换模式，尺寸支持 `adaptive` 和 `focus`。`LyricsView` 支持 `"follow": true` 跟随当前行。播放页的 `backdrop` 可独立设置为 `cover`。

## 海岬主题与桌面分区

在「设置 → 插件与外观」导入 [海岬 · Cape](Cape.ypmplugin)，选择「安装并应用」。示例把设置导航移到右侧、将搜索结果中的歌曲放在最上面，并用同一套封面和按钮模板贯穿各页。要单独试用某个页面，可以在槽位列表里选择该页的来源。点击「恢复默认界面」即可退出整套主题。

在清单的 `contributes` 中为每一页声明独立的桌面视图，例如 `{"slot":"client.settings","platform":"desktop","view":"client.settings.json"}`。需要 `ui.layout.replace` 权限。五页共用上面的行列、卡片和区域协议。

| 页面槽位 | 可用区域（按补全顺序排列） |
| --- | --- |
| client.playlist | hero、toolbar、tracks |
| client.album | hero、tracks、credits、related |
| client.search | artists、albums、tracks、videos、playlists |
| client.library | profile、liked、songs、tabs、collections |
| client.settings | navigation、content |

每页可只写一部分区域。宿主按表中顺序把其余可用区域补在末尾，跳过无数据的搜索分类。搜索分类详情也会使用对应区域。宽度小于 1050 px 的桌面窗口将分区纵向排列。以下是海岬的设置页文件。

```json
{
  "type": "Row",
  "gap": 22,
  "children": [
    { "type": "Region", "name": "content", "weight": 4 },
    { "type": "Region", "name": "navigation" }
  ]
}
```

### 组件模板

在全局主题文件中分别选择桌面模板，例如 `"template.cover": "overlay"`。省略的组件沿用宿主排版。支持 `dark.` 前缀。歌曲行共用原有虚拟列表行高、选择和拖动逻辑。

| 键 | 可选布局 |
| --- | --- |
| template.track | `actions-first` 操作前置、`cover-end` 封面后置、`split` 歌名与艺人分栏 |
| template.cover | `caption-top` 标题在上、`overlay` 叠加字幕、`side` 左图右文。艺人保留圆形头像 |
| template.button | `icon-end` 图标后置、`stacked` 上下排列、`leading` 左对齐。用于图文按钮 |
| template.progress | `times-below`、`times-above`、`times-end`，控制声明式非紧凑进度条的时间标签位置 |
| template.dialog | `close-start` 关闭键前置、`actions-top` 操作区上移、`side` 侧置操作区。后两项用于带底部操作区的普通弹窗 |

### 随包资源

在 `manifest.json` 的顶层添加 `assets`，同时声明全局 `theme.tokens` 贡献和 `ui.contribute` 权限。所有文件都放在包内 `assets/` 目录中。海岬的 Barlow 字体附带 `assets/OFL.txt`。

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

- 字体支持一个 WOFF2 文件，最大 1 MiB。背景和纹理支持 PNG、JPEG、WebP。背景最大 2 MiB，单边至多 4096 px。纹理最大 512 KiB，单边至多 1024 px。
- 图标最多 64 个，使用 PNG 或 WebP 透明蒙版，跟随控件前景色。单个最大 128 KiB，单边至多 512 px。键对应宿主图标名，以小写字母开头，最多 48 个小写字母、数字或短横线。窗口控制、播放页返回栏与授权面板使用宿主控件。
- 去重后总上限 3 MiB。共享图片遵守各用途里最严格的限制。在全局主题文件中用 `asset.backgroundOpacity` 和 `asset.textureOpacity` 设置透明度，范围为字符串 `"0"` 到 `"1"`，最多三位小数。用户背景、窗口材质与当前封面背景优先。主题资源仅在对应平台启用，切换或撤销权限时释放。

### 动效与进度可视化

在全局主题中设置 `motion.page`（`fade`、`rise`、`slide`、`zoom`）、`motion.hover`（`lift`、`glow`、`scale`）和 `motion.lyrics`（`rise`、`focus`、`slide`）。三项均可选 `none`。`motion.duration` 支持 `10ms` 至 `999ms`。`motion.curve` 和单独的 `motion.lyricCurve` 使用四个逗号分隔的贝塞尔坐标，每项在 0 到 1 之间，最多三位小数，如 `"0.18,0.7,0.3,1"`。动效遵守系统的减少动态效果偏好。

将 `{"type":"Visualizer","variant":"wave","count":48}` 放入播放页或播放栏的 `children`，并申请 `playback.read`。可选 `wave` 波形、`bars` 柱条或 `ring` 环形。波形和柱条数量限制在 8 至 64。着色表示播放进度，律动来自 CSS，暂停或隐藏时停止。此组件只使用播放时间和曲目时长。
