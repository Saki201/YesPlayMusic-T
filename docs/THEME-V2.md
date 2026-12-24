# 主题引擎 2.0 制作与迁移

引擎版本由主题清单决定。**已发布的客户端 v2.0.0 只识别 v1 清单**。请使用 v2.0.1 客户端加载 v2 主题。新宿主按清单版本分别校验 SDK，旧包可以继续使用 `manifestVersion: 1` 和 `sdk.max: 1`。

[下载澄光 · Lumi 2 示例](../examples/themes/Lumi-2.ypmplugin) · [基础字段与资源规范](THEME-API.md) · [参数表](../contracts/plugins/theme.v2.json)

需要自定义桌面导航和抽屉时，请看[主题引擎 3.0](THEME-V3.md)。

## 体验示例

1. 在「设置 → 插件与外观」导入 Lumi 2，确认权限，选择「安装并应用」。它与原版澄光共用 `org.ypm.lumi`，需要保留旧版时先备份安装包。制作独立主题时换用自己的 ID。
2. 在桌面端播放歌曲，滚动封面列表经过底部播放栏。依次选择「玻璃效果」中的标准和高，观察播放栏边缘的弯曲和分色。纯色背景很难看出区别。移动端最高使用标准档。
3. 点击播放栏封面进入歌词页，再点击封面切换纯享模式。选一首带逐词时间戳的歌曲检查填充。普通 LRC 只按行高亮。
4. 可选的「读取音频频谱」默认不勾选。允许后播放歌曲，观察纯享页对声音的响应。撤回此权限后，澄光继续显示进度。
5. 「恢复默认界面」清除当前平台选择。「安全模式」可暂时停用所有扩展。

## 从三个文件开始

下面是一个可独立导入的桌面示例。将三个 UTF-8 文件直接放在 ZIP 根目录，扩展名改为 `.ypmplugin`。无需脚本、网络权限、字体或图片。

### manifest.json

```json
{
  "manifestVersion": 2,
  "sdk": { "min": 2, "max": 2 },
  "id": "org.example.tidelight",
  "name": "潮光",
  "version": "1.0.0",
  "targets": ["windows", "web"],
  "permissions": [
    "ui.contribute", "ui.player.replace", "ui.layout.replace",
    "playback.read", "playback.control"
  ],
  "optionalPermissions": ["visualization.read"],
  "contributes": [
    { "slot": "theme.tokens", "scope": "global", "tokens": "theme.json" },
    { "slot": "player.bar", "platform": "desktop", "view": "bar.json" }
  ],
  "themeEngine": {
    "material": {
      "quality": "high", "blur": 10, "bevel": 18, "radius": 34,
      "strength": 0.07, "dispersion": 0.012, "opacity": 0.75
    },
    "ambient": { "enabled": true, "durationMs": 420 },
    "layout": { "barWidth": 780, "barHeight": 68, "barAlign": "center" }
  }
}
```

### theme.json

```json
{
  "--color-primary": "#165CB0",
  "--color-body-bg": "#EEF6FF",
  "dark.--color-primary": "#91D4FF",
  "dark.--color-body-bg": "#10192B"
}
```

### bar.json

```json
{
  "type": "Row",
  "align": "center",
  "gap": "12px",
  "children": [
    { "type": "Cover", "size": "44px", "clickable": true },
    { "type": "TrackInfo", "compact": true, "grow": true },
    { "type": "Visualizer", "source": "spectrum", "variant": "bars", "count": 24 },
    { "type": "PlaybackControls", "compact": true }
  ]
}
```

在这三个文件所在目录运行打包命令，或使用[基础教程](THEME-GUIDE.md)中的图形界面操作。

```powershell
python -m zipfile -c ../TideLight.ypmplugin manifest.json theme.json bar.json
```

## 从 v1 升级

- 保留原有 ID 和发布者，提升包的 `version`。设 `manifestVersion` 为 2，`sdk` 的整数范围必须包含 2。清单顶层加入 `themeEngine`，初次可以用空对象。
- v2 需要全局 `theme.tokens` 和相应的 `ui.contribute`。继续用旧版主题键、分区、组件模板和资源路径。页面布局树使用 `Region`，播放视图使用播放节点，两者不能混用。
- 加入 `layout` 需要必需权限 `ui.layout.replace`。启用环境光或声明频谱权限需要必需权限 `playback.read`。替换播放页或播放栏需要 `ui.player.replace`，操作权限仍按[动作表](THEME-API.md)申请。
- 全局材质、环境光、布局和侧栏选中动效跟随全局主题。播放页的弹簧、逐词和共享封面跟随该视图所属包。混搭时要分别检查全局和播放视图来源。
- 所有分组均可省略。引擎参数使用 JSON 数值、枚举与布尔值，不能粘贴 CSS、着色器或脚本。未知参数或越界值会导致校验失败。除标明小数的字段外，数值均为整数，范围包含两端。长度单位为 CSS 像素。

## 材质和环境光

| 分组 | 可用字段 | 说明 |
| --- | --- | --- |
| `material` | `quality` 为 `off / standard / high` | 默认标准。用户档位优先，跟随主题时使用包内设置 |
| | `blur` 0–32，`saturation` 0–2，`opacity` 0.2–1，`highlight` 0–1 | 后三项可用小数。控制模糊、饱和度、底色混合比例和边缘高光 |
| | `radius` 0–52，`bevel` 1–32 | 播放栏圆角和折射边缘宽度 |
| | `strength` 0–0.12，`dispersion` 0–0.04 | 允许小数。控制折射强度与色散。色散为 0 时只计算一次位移 |
| `ambient` | `enabled` 布尔，`opacity` 0–0.85，`durationMs` 0–1200，`saturation` 0–2 | 透明度、饱和度可用小数。按当前封面生成小尺寸模糊背景，切歌交叉淡入 |

播放视图中的 `{"type":"Glass","children":[{"type":"TrackInfo"}]}` 沿用 `Card` 的容器字段。声明材质后，玻璃卡片、侧栏、移动标签栏和自定义播放栏共享宿主材质。**桌面自定义播放栏与悬浮侧栏支持额外折射和 RGB 色散**。宿主按组件尺寸生成圆角位移图，不允许主题指定外部滤镜。连续缩放、缺少 SVG 滤镜支持或超过尺寸上限时保留基础毛玻璃。播放栏限制高度 180、面积 240000，悬浮侧栏限制宽度 320、面积 420000。关闭玻璃、系统要求减少透明度或强制颜色时使用实色底。用户壁纸和系统窗口材质优先于环境光。

## 布局与动效

| 分组 | 可用字段 | 用途 |
| --- | --- | --- |
| `layout` | `titleStyle` 为 `solid / floating`，`titleHeight` 52–84 | 桌面标题栏 |
| | `searchPosition` 为 `end / center / dock`，`searchWidth` 160–360 | 自定义桌面侧栏展开时的搜索位置与宽度 |
| | `dockWidth` 200–320，`collapseAt` 1050–1600 | 需同时提供 `client.navigation`。在 1050 至指定宽度之间自动收起，低于 1050 切回顶部导航 |
| | `barWidth` 480–1280，`barHeight` 56–104，`barInset` 8–48，`barAlign` 为 `start / center / end`，`compactAt` 720–1200 | 自定义桌面播放栏最大宽度、最小高度、边距、对齐与紧凑断点 |
| | `trackOrder` 为 `cover`、`title`、`actions` 三段用短横连接的任一排列 | 例如 `title-actions-cover` |
| | `coverPosition` 为 `top / bottom / start / end / overlay`，`coverGap` 0–24 | 封面相对标题的位置和卡片间距 |
| `motion` | `spring.stiffness` 40–420，`spring.damping` 5–50 | 切句弹簧刚度与阻尼，建议从 180 和 22 开始 |
| | `lyricAnchor` 0.25–0.75，`staggerMs` 0–80 | 前者可用小数，表示高亮行在视口内的相对位置。后者是相邻行的错峰时间 |
| | `wordHighlight`、`selectionLens`、`sharedCover` 均为布尔值 | 逐词填充、桌面侧栏选中背景和普通播放页与纯享模式之间的封面转场 |

`layout` 只编译到桌面端。移动端使用独立的 `platform: "mobile"` 播放视图。逐词需要 `lyrics.read`、`playback.read` 和带词级时间戳的歌词。歌词节点设为 `{"type":"LyricsView","follow":true}`。共享封面要求根节点启用 `focusMode`，两个模式各有可见封面。以下片段放入 `themeEngine`。

```json
{
  "motion": {
    "spring": { "stiffness": 180, "damping": 22 },
    "lyricAnchor": 0.46, "staggerMs": 24,
    "selectionLens": true, "sharedCover": true, "wordHighlight": true
  }
}
```

## 可视化与回退

`Visualizer.source` 默认 `progress`。设置为 `spectrum` 时，需在清单中声明 `visualization.read`。建议放入 `optionalPermissions`。宿主只在获得授权后绘制音频特征，脚本无法读取原始 PCM 或特征数组。柱条与波形的 `count` 建议取 8–64，默认 32。

| 模式 | 已授权且音频可用 | 拒绝可选权限 |
| --- | --- | --- |
| `bars` | 32 个频段插值为指定柱数 | 按进度着色 |
| `wave` | 32 段波形峰值包络 | 按进度着色 |
| `ring` | 按均方根幅度缩放 | 进度圆环 |

同一播放器的可见视图共用采样。暂停、静音、离屏、窗口隐藏和系统减少动态效果时停止采样。没有可读音频时保留静态显示，常见原因包括跨域限制、浏览器缺少音频捕获能力、Android 编码直通。Windows 原生输出和 Android Media3 使用各自的音频路径，浏览器预览只能验证 Web Audio 路径。
