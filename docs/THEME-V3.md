# 主题引擎 3.0 · 桌面外观包

v2.0.1 的[桌面界面模板](THEME-INTERFACE.md) 提供[默认主题包](../examples/themes/Default.ypmplugin)和[全部部件与动作](THEME-TEMPLATES.md)。

3.0 将桌面导航、页面选项和局部样式放入包内的 `client.navigation` 视图。宿主提供可操作的控件、数据和权限检查。主题包不需要执行脚本。应用版本与引擎版本独立，旧版客户端须先升级到包含引擎 3.0 的构建。已有 v1、v2 包继续按对应清单校验。早期 v2 预览包的 `layout.shell` 标记不再启用内置外观，需导入带完整样式的新版包。

## 安装与恢复

进入「设置 → 插件与外观 → 导入 .ypmplugin」，核对发布者和所需权限，选择「安装并应用」。更新同一主题时保持 ID、发布者不变并提高包版本。选择「恢复默认界面」保留安装记录，选择「卸载」移除包和槽位绑定。勾选删除配置会一并移除当前账号的主题偏好。

本页的导航布局需要同一个已授权包同时提供全局主题与桌面导航。使用 `client.interface` 时可以省略 `client.navigation`。单独切换任一槽位、撤销布局权限、禁用主题或开启安全模式都会撤下样式。若桌面主题遮挡设置，可按 **Ctrl+Shift+F8** 进入安全模式，然后到插件与外观中恢复默认。主题可以改变界面可见性，请仅安装可信来源的包。

## 可打包的最小示例

把下列三个 UTF-8 文件放在 ZIP 根目录，压缩后将扩展名改为 `.ypmplugin`。该示例使用左侧简洁导航。修改最后一条规则即可独立更新队列宽度。

### manifest.json

```json
{
  "manifestVersion": 3,
  "sdk": { "min": 3, "max": 3 },
  "id": "org.example.pine",
  "name": "松林",
  "version": "1.0.0",
  "targets": ["windows", "web"],
  "permissions": ["ui.contribute", "ui.layout.replace"],
  "themeEngine": {},
  "contributes": [
    {"slot":"theme.tokens","scope":"global","platform":"desktop","tokens":"theme.json"},
    {"slot":"client.navigation","platform":"desktop","view":"nav.json"}
  ]
}
```

### theme.json

```json
{"--color-primary":"#126E54","dark.--color-primary":"#79DDB3"}
```

### nav.json

```json
{
  "type": "Column",
  "children": [
    {"type":"Region","name":"home"},
    {"type":"Region","name":"explore"},
    {"type":"Region","name":"library"},
    {"type":"Region","name":"settings"}
  ],
  "surface": {
    "groups": [
      {"id":"links","items":[
        {"action":"home","label":"首页"},
        {"action":"explore","label":"发现"},
        {"action":"library","label":"音乐库"},
        {"action":"settings","label":"设置"}
      ]}
    ],
    "queue": {"title":"即将播放","count":"共 {count} 首","scrollFocus":true},
    "rules": [
      {"selector":"& .surface-nav","style":"position:fixed;top:84px;left:12px;width:136px;z-index:12"},
      {"selector":"& .surface-nav .links","style":"display:grid;gap:18px;padding:12px"},
      {"selector":"& .surface-nav a","style":"color:var(--color-primary)"},
      {"selector":"& > main.main-stage","style":"left:158px"},
      {"selector":"& .queue-drawer","style":"width:380px"}
    ]
  }
}
```

## 布局字段

完整字段与取值范围以[跨端约束表](../contracts/plugins/surface.v3.json)为准。表中键名结尾的 `!` 表示必填，写入主题时去掉这个标记。数组形如 `["group",1,12]` 时，后两项指定最小和最大数量。数字表示非负整数的上限。

- `groups` 按顺序生成导航分组。每组的 `id` 唯一并成为类名，可用 `drag` 指定窗口拖动区，用 `indicator` 配合 `themeEngine.motion.selectionLens` 启用活动指示器。
- `items` 支持 `home / daily / explore / library / cloud / settings / preferences / playlists / profile / fm / search / back / toggle / title`。每项须有 `label`。可选 `id` 类名、`icon`（24×24 的 SVG 路径数据）、`hideLabel`、`hint` 和 `secondary`。必须有主页和设置入口。私人 FM 需要 `playback.control`。导航不执行包内 URL、HTML 或 JS。
- `preferences` 设置偏好面板副标题并在标题栏启用设置按钮。可提供最多 24 个 `palettes`，每项含名称 `name`、说明 `note`、明暗模式 `mode`、强调色 `accent`、渐变色数组 `colors` 和可选的封面氛围 `ambient`。使用六位十六进制颜色。可引用 `--surface-bg`、`--surface-opacity`、`--lyric-depth`。配色随主题卸载而退出，玻璃质量沿用宿主全局偏好。
- `home` 的 `calendar / banner / curated / counts` 控制日期问候、每日卡片、精选歌单来源与播放次数。首页的区域顺序另由 `client.home` 提供。
- `playlist / album` 支持封面尺寸、徽标与阴影，歌单另支持作者前缀和随机播放。队列使用 `queue` 设置标题、计数、键盘焦点、待播区折叠与边界跟踪。用 `drawerRadius` 让窗口遮罩匹配抽屉圆角，用 `exclusiveDrawers` 控制抽屉互斥。
- `rules` 最多 640 项。每项一个以 `&` 开头的相对选择器，宿主限定在桌面应用根下。按数组顺序层叠。声明之间使用分号，末尾不加分号，属性名不留空格。可加 `mode` 指定 `dark / light`，或 `media` 指定例如 `(max-width: 980px)`。不支持逗号选择器、外部 URL、转义、注释、任意函数或原始样式表。授权对话框打开期间暂停这些样式。优先使用稳定的 `.surface-nav`、`.surface-indicator`、`.surface-preferences`、`.queue-drawer` 和包自定义类名，依赖其他内部类名的样式需随宿主升级复测。

[材质、动效和播放页](THEME-V2.md)与[原有槽位、权限和资源](THEME-API.md)继续有效。桌面导航协议不接管移动端、系统原生窗口或插件授权界面。新增宿主动作、全新控件类型仍需扩展引擎。
