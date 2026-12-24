# 制作第一个 YesPlayMusic-T 主题

v2.0.1 的[桌面界面模板](THEME-INTERFACE.md) 提供[默认主题包](../examples/themes/Default.ypmplugin)和[全部部件与动作](THEME-TEMPLATES.md)。

[主题引擎 3.0](THEME-V3.md) 支持独立的桌面导航、队列样式和主题配色包。

> 使用 v2.0.1 时，可在完成第 2 步后按[主题引擎 2.0 制作与迁移](THEME-V2.md)添加玻璃材质和播放动效。已经安装的 v1 主题可以保持原样。

本教程适用于 v2.0.0 和 v2.0.1。第一步只需文本编辑器和 ZIP 工具。先做一个桌面与移动共用的「海盐」配色包，再为桌面添加搜索布局和播放栏。每个阶段都可直接导入客户端测试。

[查接口与限制](THEME-API.md) · [查看完整示例](../examples/themes/README.md) · [下载客户端](https://github.com/Saki201/YesPlayMusic-T/releases/tag/v2.0.1)

## 1. 建立最小主题

新建空文件夹 `SeaSalt`，在里面创建下列两个文件。用 UTF-8 无 BOM 保存，打开系统的文件扩展名显示，确认文件以 `.json` 结尾。JSON 使用英文双引号，最后一个字段后省略逗号。

### manifest.json

清单把全局样式槽位 `theme.tokens` 指向 `theme.json`。这份包只申请外观权限。在分发前，请把 `org.example.seasalt` 改成自己长期使用的唯一 ID。

```json
{
  "manifestVersion": 1,
  "sdk": { "min": 1, "max": 1 },
  "id": "org.example.seasalt",
  "name": "海盐",
  "version": "1.0.0",
  "targets": ["windows", "android", "web"],
  "permissions": ["ui.contribute"],
  "contributes": [
    { "slot": "theme.tokens", "scope": "global", "tokens": "theme.json" }
  ]
}
```

### theme.json

这里用深青色强调按钮，用浅色底区分卡片。`dark.` 前缀覆盖夜间配色。主题值都写成字符串。

```json
{
  "--color-primary": "#12645e",
  "--color-primary-bg": "#d3efea",
  "--color-body-bg": "#f4f9f7",
  "--color-text": "#183331",
  "dark.--color-primary": "#83dfce",
  "dark.--color-primary-bg": "#17423e",
  "dark.--color-body-bg": "#0e201f",
  "dark.--color-text": "#e1f5ef",
  "card.radius": "14px",
  "cover.radius": "12px",
  "heading.font": "sans",
  "motion.page": "fade",
  "motion.duration": "240ms"
}
```

## 2. 打包和安装

在 `SeaSalt` 文件夹内选中两个文件，压缩成普通 ZIP，再把扩展名改成 `.ypmplugin`。打开压缩包第一层应直接看到 `manifest.json` 和 `theme.json`。若第一层只有 `SeaSalt/` 文件夹，请进入该文件夹，重新选择里面的文件打包。

安装了 Python 3 时，也可以在 `SeaSalt` 目录中执行以下命令。输出放在上一级，避免下次打包时把旧包带进去。

```powershell
python -m zipfile -c ../SeaSalt.ypmplugin manifest.json theme.json
python -m zipfile -l ../SeaSalt.ypmplugin
python -m zipfile -t ../SeaSalt.ypmplugin
```

1. 打开 **设置 → 插件与外观 → 导入 .ypmplugin**，选择 `SeaSalt.ypmplugin`。
2. 核对名称、版本和必需权限。此时只会看到「扩展主题与外观」。点击「安装并应用」。
3. 切换浅色和深色，检查页面背景与主按钮。重启客户端检查主题选择。
4. 若选择了「导入（默认停用）」，在已安装列表中找到海盐，点「应用整套主题」。

只想制作配色包时，到这里就可以分发。整套应用会将当前平台缺少的页面及播放视图恢复为内置布局。需要保留已有布局时，启用包并单独选择全局主题槽位。

## 3. 为桌面增加布局与播放栏

保留 `theme.json`，把清单更新为下方的 `1.1.0` 版本。相同 ID 让客户端识别出更新。全局配色仍供双端使用，两个新视图都标记为 `desktop`。权限按包申请，面向只需配色的用户可单独提供第一步的版本。

### manifest.json

```json
{
  "manifestVersion": 1,
  "sdk": { "min": 1, "max": 1 },
  "id": "org.example.seasalt",
  "name": "海盐",
  "version": "1.1.0",
  "targets": ["windows", "android", "web"],
  "permissions": [
    "ui.contribute", "ui.layout.replace", "ui.player.replace",
    "playback.read", "playback.control", "playback.seek"
  ],
  "contributes": [
    { "slot": "theme.tokens", "scope": "global", "tokens": "theme.json" },
    { "slot": "client.search", "platform": "desktop", "view": "search.json" },
    { "slot": "player.bar", "platform": "desktop", "view": "bar.json" }
  ]
}
```

### search.json

歌曲排在最前面，下面将专辑与艺人并排。其余有结果的分类由客户端补在末尾。`Region` 使用原有搜索结果和点击行为，页面树的间距是整数像素。

```json
{
  "type": "Column",
  "gap": 24,
  "children": [
    { "type": "Region", "name": "tracks" },
    {
      "type": "Row",
      "gap": 20,
      "children": [
        { "type": "Region", "name": "albums", "weight": 3 },
        { "type": "Region", "name": "artists", "weight": 2 }
      ]
    }
  ]
}
```

### bar.json

播放节点的长度写成 `"12px"` 这样的字符串。封面打开播放页，歌名和进度条占用中间的剩余空间，右侧按钮打开宿主队列。读取曲目、切歌、拖动进度分别使用 `playback.read`、`playback.control`、`playback.seek`。

```json
{
  "type": "Row",
  "variant": "capsule",
  "gap": "16px",
  "children": [
    { "type": "Cover", "size": "44px", "radius": "10px", "clickable": true },
    {
      "type": "Column",
      "grow": true,
      "gap": "4px",
      "children": [
        { "type": "TrackInfo", "compact": true },
        { "type": "ProgressBar", "compact": true }
      ]
    },
    { "type": "PlaybackControls", "compact": true },
    { "type": "ActionButton", "label": "队列", "icon": "list", "action": "ui.toggleQueue" }
  ]
}
```

执行以下命令，或用第一阶段的图形界面方法选择全部四个文件。再次导入，核对新增权限后点击「更新并应用」。

```powershell
python -m zipfile -c ../SeaSalt-1.1.0.ypmplugin manifest.json theme.json search.json bar.json
python -m zipfile -t ../SeaSalt-1.1.0.ypmplugin
```

搜索一位有歌曲和专辑的艺人，确认歌曲在上方。播放任意曲目，验证封面、暂停、切歌、拖动进度和队列按钮。将窗口缩至 1050 px 以下，确认搜索分区纵向排列。播放页继续使用内置视图。

## 4. 继续定制

从下面选择需要的改动。每次增加文件都要在清单中声明并重新打包。更新时保持 `id` 和发布者一致，递增版本号。

### 改歌曲行、封面和弹窗

把以下键合并进 `theme.json` 的同一个对象。非紧凑进度条上的时间标签会移到下方。第三步的紧凑栏隐藏时间标签，想查看效果可在全屏播放页使用 `ProgressBar`。

```json
{
  "template.track": "split",
  "template.cover": "overlay",
  "template.button": "icon-end",
  "template.progress": "times-below",
  "template.dialog": "close-start",
  "motion.hover": "glow",
  "motion.lyrics": "slide",
  "motion.curve": "0.18,0.7,0.3,1",
  "motion.lyricCurve": "0.23,0.8,0.15,1"
}
```

### 带上自己的字体、图标和背景

在 `SeaSalt/assets/` 放入有分发许可的字体和图片。把下面的 `assets` 字段放在 `manifest.json` 顶层，移除未使用的字段。`play.png` 使用透明背景，图形的不透明部分会跟随按钮前景色。优先检查用户是否启用了自定义背景或窗口材质，这些选项会覆盖主题背景。

```json
{
  "assets": {
    "font": "assets/title.woff2",
    "background": "assets/coast.webp",
    "texture": "assets/grain.png",
    "icons": { "play": "assets/play.png" }
  }
}
```

```powershell
python -m zipfile -c ../SeaSalt-assets.ypmplugin manifest.json theme.json search.json bar.json assets
```

可在 `theme.json` 中用 `"asset.textureOpacity": "0.08"` 减弱纹理。资源限额和格式见[资源表](THEME-API.md#资源)。一并分发字体或图片所要求的许可证。

### 播放页、歌词与手机布局

- **歌词与纯享切换**。解压 [Ember](../examples/themes/Ember.ypmplugin)，查看 `player.page.json` 中的 `focusMode`、`when` 和 `ui.toggleFocus`。复制文件后，在清单的 `contributes` 中增加对应的 `player.page` 项，并在 `permissions` 增加 `lyrics.read`。
- **可视化**。在播放页容器的 `children` 里加入 `{"type":"Visualizer","variant":"wave","count":48}`。它用歌曲进度着色，暂停时停止律动。其他模式见 [Cape](../examples/themes/Cape.ypmplugin)。
- **移动端**。参考 [Pine](../examples/themes/Pine.ypmplugin) 的 `mobile-page.json` 和 `mobile-bar.json`。在清单中使用 `"platform": "mobile"`，保留相应的 `android` 或 `web` 目标。手机上验证窄屏、底部安全区和横竖屏切换。

## 5. 发布前自测与排错

检查普通窗口、窄窗口、浅色、深色、暂停与无歌词曲目。检查关闭播放页、恢复单个槽位、开启安全模式、重启后重新选择。发布包建议附上版本、支持平台、需要的权限、更新说明及资源授权信息。

| 现象 | 检查与处理 |
| --- | --- |
| `INVALID_ARCHIVE` | 检查 ZIP 是否可解压、有无重复文件、反斜线、加密、超限资源。若环境缺少 Deflate 支持，使用 ZIP 的存储模式 |
| `INVALID_MANIFEST` | 查看错误指出的文件。检查根目录清单、JSON 语法、键名大小写、颜色与长度、文件路径和重复区域 |
| `INCOMPATIBLE_VERSION` | 清单版本为 1，SDK 的 `min` 与 `max` 区间需要包含 1。早期测试版用户请升级至正式版 |
| `UNSUPPORTED_CAPABILITY` | 对照[能力表](../contracts/plugins/host-capabilities.v1.json)，移除尚未开放的必需权限和槽位 |
| `PLUGIN_DENIED` 或按钮不可用 | 检查槽位所需权限是否放在必需数组，在当前账号的「管理权限」复核授权 |
| `STALE_PREVIEW` | 预览后文件发生了变化，重新选择刚生成的包 |
| 只有配色或看不到布局 | 检查是否只选了全局主题、对应平台的 `view` 是否已选择、是否处于安全模式 |
| 希望退回原界面 | 在「插件与外观」中选择「恢复默认界面」。此操作清空当前平台的全部槽位选择。若仅某一页有问题，单独切回该槽位即可 |

开发者可在仓库根目录执行 `pnpm exec vitest run src/__tests__/clientTheme.test.ts src/__tests__/themeMotion.test.ts` 复测宿主示例与权限行为。自己的主题仍需走客户端导入流程，核对预览和实际效果。
