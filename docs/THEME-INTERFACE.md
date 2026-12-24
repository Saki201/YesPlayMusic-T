# 用公开 API 制作桌面界面

[默认主题包](../examples/themes/Default.ypmplugin) · [全部模板与动作](THEME-TEMPLATES.md) · [节点定义](../contracts/plugins/interface.v3.json) · [导航和样式](THEME-V3.md)

本文适用于v2.0.1 提供的主题引擎 3.0 接口 `client.interface`，在 Windows 和 Web 桌面布局生效。已发布的 v2.0.0 及只支持 `client.navigation` 的早期 3.0 构建无法加载本接口。Android 和 Web 移动布局继续使用原有协议。

## 复现默认桌面

1. 打开「设置 → 插件与外观」，恢复默认界面。记录当前浅色或深色模式、缩放、字体和用户配色。
2. 导入 [Default.ypmplugin](../examples/themes/Default.ypmplugin)，选择「安装并应用」。全局主题与桌面界面要同时指向该包。界面应维持原样。
3. 用 ZIP 工具解压，修改清单的 ID、名称和发布者。将 `interface.json` 中 `navigation.links` 的数组反转，重新压缩并应用。首页与音乐库应交换位置。使用同一 ID 更新时需提高版本并保持发布者一致。
4. 按 **Ctrl+Shift+F8** 进入安全模式，或在设置中恢复默认、停用或卸载主题。内置布局无需安装任何包即可运行。

默认包由[五组公开模板](../src/extensions/interface/)和[桌面歌词参数](../contracts/plugins/osd.v3.json)组成。内置布局和外部包走同一个渲染器。外部包通过公开的 `Part` 使用宿主提供的控件、基础样式和业务行为。空的 `theme.json` 继承宿主外观和用户偏好。包中不包含 Vue、宿主应用源码、任意脚本或登录凭据。宿主新增控件时仍需先提供对应部件。

## 可直接安装的示例

以下三个 UTF-8 文件放在 ZIP 根目录，压缩后改扩展名为 `.ypmplugin`。本例反转导航，调整首页顺序，加入可展开的推荐标题和玻璃动效，替换歌曲标题并修改弹出菜单。

### manifest.json

```json
{
  "manifestVersion": 3,
  "sdk": { "min": 3, "max": 3 },
  "id": "org.example.terrace",
  "name": "露台",
  "publisher": "示例作者",
  "version": "1.0.0",
  "targets": ["windows", "web"],
  "permissions": ["ui.contribute", "ui.layout.replace"],
  "contributes": [
    { "slot": "theme.tokens", "scope": "global", "platform": "desktop", "tokens": "theme.json" },
    { "slot": "client.interface", "platform": "desktop", "view": "interface.json" }
  ],
  "themeEngine": { "material": { "quality": "high", "blur": 8 } }
}
```

### theme.json

```json
{}
```

### interface.json

```json
{
  "type": "Interface",
  "templates": {
    "navigation.links": [
      { "type": "Part", "name": "library" },
      { "type": "Part", "name": "explore" },
      { "type": "Part", "name": "home" }
    ],
    "page.home": [
      {
        "type": "Glass", "className": "terrace", "radius": 16,
        "durationMs": 320, "frames": [{ "y": 12, "opacity": 0 }, { "y": 0, "opacity": 100 }],
        "children": [
          { "type": "Text", "bind": "greeting", "label": "今日推荐" },
          { "type": "Button", "label": "显示或收起推荐", "toggle": "expanded" },
          { "type": "When", "bind": "state.expanded", "children": [
            { "type": "Each", "bind": "recommendations", "children": [
              { "type": "Text", "bind": "item" }
            ] }
          ] }
        ]
      },
      { "type": "Part", "name": "playlists" },
      { "type": "Part", "name": "editorial" },
      { "type": "Part", "name": "forYou" },
      { "type": "Part", "name": "artists" },
      { "type": "Part", "name": "albums" },
      { "type": "Part", "name": "charts" }
    ],
    "track.metadata": [
      { "type": "Omit", "name": "title" },
      { "type": "Text", "bind": "title", "size": 17 },
      { "type": "Part", "name": "artist" }
    ]
  },
  "rules": [
    { "selector": "& .terrace", "style": "display:flex;flex-wrap:wrap;gap:10px;padding:12px" },
    { "target": "menu", "selector": "& .menu", "style": "border-radius:18px" }
  ],
  "osd": { "align": "center", "gap": 8, "motion": "rise", "durationMs": 220 }
}
```

## 组合与交互

未列出的模板沿用默认定义。覆盖某个模板时，须将它的每个部件各声明一次，使用 `Part` 保留或 `Omit` 省略。受保护部件见[速查表](THEME-TEMPLATES.md)。没有匹配数据、权限或业务条件时，部件可能为空。父级部件被省略后，内部子模板也不会挂载。替换带交互的控件时请保留等价操作及键盘可达性。

| 节点 | 用法 |
| --- | --- |
| Part、Omit | `name` 取本模板的部件名。只有 `menu.content` 的 `items` 支持 `index`，将从 0 起算的指定项提到最前。 |
| Box、Row、Column、Glass | `children` 排列节点。Row、Column 使用弹性布局。Glass 采用清单中的材质，列表等高频区域不创建独立折射镜片。 |
| Text、Icon、Spacer | 文本从 `bind` 取标量，空时使用 `label`。Icon 用 `icon` 引用宿主图标名，Spacer 占据剩余空间。 |
| Button | `action` 调用当前模板公开的无参动作，如 `player.tools` 的 `queue`。也可用 `toggle` 翻转组件实例内的布尔值，切换主题后清空。禁止在 slider、button 模板中嵌套按钮。 |
| When、Each | `When` 按 `bind` 的真值显示子项，`reverse` 可反转。`Each` 遍历数组，提供 `item` 和 `index`。两者内部都不能声明 Part 或 Omit。 |

绑定路径最多四段，只读取当前模板明确提供的数据。动作不接受代码或参数。支持指针的独立节点可设置 `swipeLeft`、`swipeRight` 引用本地动作。横向位移至少 48 px 且超过纵向位移两倍时触发。未知或未授权的动作不会执行。

| 需要的能力 | 申请的额外权限 |
| --- | --- |
| 修改 player、queue、lyrics 下的模板 | `ui.player.replace` |
| 绑定播放状态及歌曲行的 playing、loading | `playback.read` |
| 绑定 player.panel、歌词行 | `lyrics.read` |
| 绑定队列数目和条目 | `queue.read` |
| 调用 player、lyrics 动作，以及 play、enqueue 等播放操作 | `playback.control` |

例如在清单中追加 `ui.player.replace` 和 `queue.read`，就可将 `templates` 中的 `queue.header` 设为下列数组，保留关窗等操作。

```json
[
  { "type": "Omit", "name": "title" },
  { "type": "Text", "bind": "total" },
  { "type": "Button", "label": "定位当前曲目", "action": "locate" },
  { "type": "Part", "name": "actions" }
]
```

登录与设置页不向模板提供表单数据或回调。授权对话框、文件选择、原生窗口操作和下载执行继续由宿主控制。宿主仅对已授权、已启用且与全局主题同包的桌面模板应用外观。安装包的必需权限被撤销时须重新授权并启用。

## 材质、样式与动效

- `rules` 使用[桌面作用域样式](THEME-V3.md)的白名单。选择器以 `&` 开头，默认限于应用根节点，弹出菜单使用 `target: "menu"`。建议通过自定义 `className` 定位新节点。基础控件的内部类可能随版本变化。
- 在独立节点上选用 `motion` 的 fade、rise、zoom、slide、lift、pulse 之一，或指定 2–16 个等间距的 `frames`。两种方式互斥。触发时机 `trigger` 取 enter、hover、press。持续时间最多 2400 ms，延迟最多 1200 ms。曲线支持 linear、ease 系列和控制点均为 0–1 的 `cubic-bezier(0.2,0,0.3,1)`。
- 每帧可写整数 x、y（±320 px）、rotate（±360°）、opacity（0–100%）、scale（25–250%）。用户开启减少动态效果时停用动画。玻璃质量设置和系统透明度偏好优先。字体、图片与主题资源继续使用[已有资源接口](THEME-API.md#资源)。
- Windows 独立歌词窗口用 `osd` 覆盖[默认参数](../contracts/plugins/osd.v3.json)，可调整主副行顺序、对齐、单行或双行、预设字体、字号、字重、色彩、间距及动画。支持 none、fade、rise、zoom，时长 0–900 ms。窗口不执行主题脚本或主页面 CSS。

每份视图最多 256 个模板、2048 个声明节点，最大深度 8，每层数组 1–96 项。循环禁止嵌套，每次最多 64 项。单个布局实例一次渲染最多展开 512 个模板节点。校验错误会阻止安装，运行中展开超限会回退到默认部件。

## 维护与验收

```sh
node scripts/build-default-theme.mjs
node scripts/build-default-theme.mjs --check
pnpm exec vitest run src/__tests__/interfaceRuntime.test.ts src/__tests__/interfaceCoverage.test.ts
cargo test --locked --manifest-path src-tauri/Cargo.toml --lib desktop_interface
```

第一条重新生成示例包，其余命令检查产物一致性、注册表与 Vue 插槽的对应关系、示例安装、不同插件 ID 复用、重启、权限及回退。新增模板时同步更新速查表。截图比对时请固定数据、窗口大小、主题偏好和播放位置，再用不同 ID 的修改包验证布局确实可替换。
