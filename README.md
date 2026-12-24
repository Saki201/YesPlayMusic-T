# YesPlayMusic-T

YesPlayMusic-T 是基于 **Tauri 2、Rust 和 Vue 3** 的音乐播放器，支持 Windows 和 Android。你可以播放在线与本地音乐，管理歌单和下载，通过主题包重新编排界面。Windows 版集成桌面歌词、系统媒体控制和任务栏按钮，Android 版通过 Media3 接入后台播放与媒体控制。

[下载最新版](https://github.com/Saki201/YesPlayMusic-T/releases/latest) · [安装示例主题](#主题包) · [主题制作教程](docs/THEME-GUIDE.md) · [主题接口参考](docs/THEME-API.md) · [桌面界面模板](docs/THEME-INTERFACE.md)

## 下载与升级

在 [v2.0.1 发布页](https://github.com/Saki201/YesPlayMusic-T/releases/tag/v2.0.1) 的 **Assets** 中按设备选择文件。

| 设备 | 安装版文件后缀 | 便携版文件后缀 |
| --- | --- | --- |
| Windows 10 / 11，Intel 或 AMD 64 位 | `_x64-setup.exe` | `_x64-portable.zip` |
| Windows on ARM | `_arm64-setup.exe` | `_arm64-portable.zip` |
| Android ARM64 | `_android-arm64.apk` | — |

Windows 便携版请完整解压，升级前退出客户端，保留原有 `data` 目录。下载主题时选择 `.ypmplugin` 文件。

> **Android 升级**　如果新版 APK 的签名与旧版不同，系统会拒绝覆盖安装。卸载会清除应用私有数据，请先备份能导出的内容。首次安装不受影响。

## 主题包

v2.0.1 支持[主题引擎 3.0](docs/THEME-V3.md)，可从外部包加载[默认桌面界面](docs/THEME-INTERFACE.md)，也可调整导航、歌曲行、播放队列和桌面歌词。继续兼容[主题引擎 2.0](docs/THEME-V2.md)及 v1 主题。v2.0.0 用户可使用海岬、余晖和松墨。

打开 **设置 → 插件与外观 → 导入 .ypmplugin**，选中文件，核对权限后点「安装并应用」。已安装的主题可随时点「应用整套主题」。也可以单独切换某一页的来源，例如使用海岬的歌单布局和松墨的播放页。

| 示例 | 适用界面 | 可以体验的变化 |
| --- | --- | --- |
| [经典 · Default](https://github.com/Saki201/YesPlayMusic-T/releases/download/v2.0.1/Default.ypmplugin) | 桌面 | 通过公开模板复现默认桌面布局，附 127 个模板的完整定义 |
| [澄光 · Lumi 2](https://github.com/Saki201/YesPlayMusic-T/releases/download/v2.0.1/Lumi-2.ypmplugin) | 桌面、移动 | 玻璃材质、封面环境光、逐词歌词和可选音频可视化 |
| [海岬 · Cape](https://github.com/Saki201/YesPlayMusic-T/releases/download/v2.0.1/Cape.ypmplugin) | 桌面 | 歌单、专辑、搜索、音乐库、设置独立编排，内置字体、图标、背景、纹理和进度可视化 |
| [余晖 · Ember](https://github.com/Saki201/YesPlayMusic-T/releases/download/v2.0.1/Ember.ypmplugin) | 桌面 | 暖色侧栏、横向唱片架、歌词和纯享封面切换 |
| [松墨 · Pine](https://github.com/Saki201/YesPlayMusic-T/releases/download/v2.0.1/Pine.ypmplugin) | 桌面、移动 | 松绿与暖纸配色、深色模式、两端独立的播放栏和播放页 |

想暂时停用所有扩展，可打开「安全模式」。要清空当前平台的槽位选择，点击「恢复默认界面」。制作自己的主题可从两份 JSON 文件开始，或解压示例修改。

[从零制作主题](docs/THEME-GUIDE.md) · [查阅槽位、权限与字段](docs/THEME-API.md) · [示例包与布局片段](examples/themes/README.md)

## 功能亮点

### 播放音源

在 Windows 客户端打开 **设置 → 播放与音效 → 优先播放音源**，即可选择在线播放时先尝试哪个音源。默认使用网易云音乐。有可用缓存时优先播放缓存；需要联网时，播放器按下表依次尝试，并跳过未启用或未就绪的音源。更改从下次加载歌曲时生效。

| 首选音源 | 使用前的设置 | 在线尝试顺序 |
| --- | --- | --- |
| 网易云音乐 | 默认选项 | 网易云 → LX → UNM |
| LX 自定义音源 | 在「设置 → 解灰与网络」启用 LX，通过本地 `.js` 文件、在线链接或粘贴源码导入兼容 LX Music User API v2.0.0 的脚本，确认脚本已激活 | LX → 网易云 → UNM |
| UNM 解灰音源 | 在「设置 → 解灰与网络」启用 UnblockNeteaseMusic | UNM → 网易云 → LX |

![播放与音效页面中的优先播放音源设置](images/screenshots/v1.4.1/playback-settings.png)

### v2.0.1 更新

- 桌面主题可以组合具名部件，绑定列表数据和局部动作，定义关键帧动画。按 Ctrl+Shift+F8 可在外部桌面布局启用时进入安全模式。
- 修复 Windows 系统材质下歌手、专辑和歌单简介弹窗空白的问题，离开页面时释放滚动锁。

### v2.0.0 更新

- 新增整套主题安装、分页面选择、权限管理与安全模式。桌面端支持五类组件的 15 种布局，播放界面可显示随播放进度变化的波形、柱条或圆环。
- 播放会话统一处理命令结果、队列和存档，支持切换音频后端时的状态交接。
- 下载队列支持增量进度通知与批量落盘。本地曲库用增量日志记录单曲更新。
- 歌单、专辑和播放队列继续由客户端处理播放与数据操作，主题通过受控区域和节点调整界面。

### 播放、音质与预加载

- **真无损 / Hi-Res 音质链路**：接入标准 `/api/song/url/v1`（映射 `standard / higher / exhigh / lossless / hires`），接口异常或无可用链接时自动回退旧 `/song/url`
- **最高音质优先与按单曲动态音质菜单**：默认采用「最高音质优先（自动匹配）」，底栏与歌词页严格按当前歌曲真实的 `hr / sq / h / m / l` 元数据动态展示可用音质档位（如 `无损 FLAC · 935K`），支持单曲临时切换而不破坏全局策略；胶囊实时显示实际播放档位与悬浮真实码率
- **自动容错降级与缓存校验**：播放出现 `code 4 / code 3` 时自动清理坏缓存重拉、按 `hires → lossless → exhigh (320K)` 逐档降级并回退 UNM 解灰源；缓存写入前校验 HTTP `Content-Type` 与音频文件头魔数并保存真实 MIME，构造 `Blob` 显式携带 `type`
- **多首词图预热与无缝播放（Gapless）**：当前曲目播放稳定后静默预热下一首待命音源以及后续 4 首详情、封面与歌词，支持本地与已缓存曲目曲末零间隙无缝衔接（与 Crossfade 互斥可选）
- **音量均衡（响度归一化）**：自动读取网易云曲目自带响度参数（`vd`）与本地音频 ReplayGain 标签，经 Web Audio `GainNode` + 防削波限幅器统一响度（支持单曲 / 专辑 / 智能模式，关闭时直通零开销）
- **流畅进度控制**：自研轻量滑块 `VueSlider`，同步进度写入与异步 `Range` seek 宽限保护，播放态与暂停态拖动均即时跳转无回弹
- **10 段 Web Audio 均衡器（EQ）**：支持 31Hz ~ 16kHz 十段频谱调节与多种预设，开启时通过同源 `/audio-proxy` 绕过外部 CDN CORS 限制，关闭时直通零开销
- **更多播放与管理增强**：顶栏搜索框实时联想建议（防抖 + 键盘上下键导航 + 单曲即播）、全站歌曲列表与播放队列**单击即播**、队列与自建歌单原生指针拖拽排序（绕过 WebView2 OLE 拦截）、自建歌单名称/简介编辑、歌单/专辑/艺人卡片右键菜单、睡眠定时器（倒计时 / 播完本首，结束前 20 秒渐弱淡出）、后台切歌系统通知、音乐库默认页记忆、私人 FM、本地音乐增量索引持久化与外挂/内嵌 `.lrc` 歌词（兼容 UTF-8 / UTF-16 / GBK 与 `[offset:]`）

### 歌词、评论与账号

- **账号与听歌打卡**：支持扫码、手机、邮箱登录与登录态自动刷新；内置纯 Rust 官方桌面端 **NCBL v3 加密日志上报**（`clientlog3.music.163.com` → `interface3.music.163.com` → `music.163.com` 多端点防拦截自动故障转移，`_plv` 起播 + `_pld` 真实时长结算，含防重复与退出前 `sendBeacon` 补发），同步网易云「最近播放 / 听歌时长 / 听歌排行」，同时支持 Last.fm Scrobble
- **全屏歌词与新版评论**：支持 YRC 逐字歌词、同轴翻译/罗马音精准对齐（`yrc` 优先配对 `ytlrc / yromalrc`）、动态封面取色背景、新版评论区（推荐/最热/最新排序、楼层回复、点赞、评论与回复，评论切回歌词立刻居中当前句）以及与顶栏双向同步的窗口全屏切换
- **独立桌面歌词（OSD）**：无边框透明置顶悬浮窗，支持 YRC 逐字扫光、超长歌词高亮光标跟随滚动与开场超长「歌名 - 歌手」平滑往返滚动（亚像素词宽对齐 + 暂停停滚/停帧省电）、拖拽缩放、字号调节、悬停切歌与鼠标点击穿透锁定
- **解灰引擎**：内置 UnblockNeteaseMusic Rust 引擎（默认 `ytdl / bilibili / pyncm / kugou`）

### Windows 原生集成与性能

- **Windows 原生能力与外观自定义**：自绘无边框标题栏、Win11 云母（Mica）/ 深层云母（Mica Alt）/ 亚克力（Acrylic）整窗统一透出（顶栏、内容区与底栏无缝衔接，已消除原生幽灵按钮重影与双重叠白）、自定义本地背景图片、背景透明度与模糊度实时滑块、客户端全局字体自定义、Windows SMTC 媒体中心集成、任务栏缩略图切歌按钮与实时播放进度条、系统托盘与全局快捷键、Discord Rich Presence
- **流畅度与内存瘦身**：Rust 宿主限制 Tokio 工作线程、全局复用音频代理 HTTP 连接池、按需读取本地歌曲封面并在后台/空闲期执行 Win32 堆整理与冷工作集修剪；WebView2 同源单渲染进程合并、V8 省内存模式与磁盘/媒体缓存限额、官方 `SetMemoryUsageTargetLevel(LOW)` 后台动态回收、磁盘托管 IndexedDB `Blob` 零堆拷贝缓存（自动懒迁移旧 `ArrayBuffer` 缓存）；「首页 / 发现 / 音乐库」前台三页保持 0ms 秒切（移除非活跃页常驻 GPU 合成层，仅长时间隐藏至托盘后按需释放闲置页）；`Cargo.toml` 启用多线程 `lto = "thin"`
- **本地状态接口**：`127.0.0.1:27232/player` 对外提供当前播放状态 JSON

## 架构概览

Tauri 版复刻并增强了原桌面拓扑，让所有接口与静态资源同源运行在 `127.0.0.1:27232`：

| 职责 | 实现方式 |
|---|---|
| 桌面窗口 | Tauri 2 `WebviewWindow`（Win11 支持 Mica / Acrylic） |
| 本地静态与媒体服务 | `axum` `127.0.0.1:27232`（`rust-embed` 前端资源 + `/local/audio` + `/audio-proxy` + `/scrobble-eapi` + `/player`） |
| 网易云 API | `ncm-api-rs` Rust 原生服务，挂载于 `/api/*` |
| 前端 IPC 兼容层 | `src/utils/tauriBridge.js` 桥接至 `src-tauri/src/ipc.rs` |
| 本地音乐与系统媒体 | `lofty` 标签/封面解析、`souvlaki` SMTC、Win32 `ITaskbarList3` 任务栏按钮与进度 |
| 解灰引擎 | `unm_engine` 系列 Rust crate（`ytdl / bilibili / pyncm / kugou`） |
| 设置持久化 | `%APPDATA%/com.qier222.yesplaymusic-t/settings.json` |
| 更新检查 | 检查 GitHub Releases 最新版本并跳转下载页 |

关键文件：

- `vite.config.mjs`：Vite 6 配置，`TAURI_BUILD=1` 注入桌面编译常量与开发代理
- `src/main.js`：前端入口（最先加载 `src/utils/tauriBridge.js`）
- `src/utils/Player.js` 与 `src/playback/client/`：兼容入口、播放会话、队列、音源、预加载和后端交接
- `contracts/plugins/`、`src/extensions/` 与 `src-tauri/src/extensions/`：共享协议、主题渲染、归档校验、授权和资源加载
- `src/utils/audioFormat.js`：音质档位映射、音频魔数/MIME 校验与真实胶囊格式化
- `src/utils/audioEngine.js`：10 段 Web Audio 均衡器引擎
- `src/components/VueSlider.vue`：轻量无回弹进度/音量滑块组件
- `src/views/lyrics.vue`：全屏歌词（含 YRC）、评论面板与音质切换
- `src-tauri/src/lib.rs`：Tauri 入口、WebView2 精简启动参数与低内存目标调度、窗口、托盘、全局快捷键与自动更新检查
- `src-tauri/src/server.rs`：本地 27232 服务（静态资源、`/api`、`/scrobble-eapi`、`/local/*`、`/audio-proxy`、`/player`）
- `src-tauri/src/ncbl.rs`：纯 Rust 官方桌面端 NCBL v3 加密播放日志上报（`_plv` / `_pld`）
- `src-tauri/src/local_music.rs` / `smtc.rs` / `taskbar.rs` / `osd.rs`：本地音乐、SMTC、任务栏与桌面歌词

## 环境要求

- Windows 10 / 11 x64 或 Windows on ARM
- Node.js 22（与 CI 一致）
- pnpm（推荐 10.x）
- Rust stable（`x86_64-pc-windows-msvc` 或 `aarch64-pc-windows-msvc` 工具链）
- Visual Studio C++ Build Tools
- WebView2 Runtime（Windows 11 默认自带）

## 开发与构建命令

安装前端依赖（按锁文件）：

```bash
pnpm tauri:install
```

启动 Tauri 开发版：

```bash
pnpm tauri:dev
```

运行前端代码检查与 Rust 单元测试：

```bash
pnpm lint
pnpm test
cargo test --locked --manifest-path src-tauri/Cargo.toml
```

构建 Windows 正式版、NSIS 安装包与便携绿色版 `.zip`：

```bash
pnpm tauri:build
pnpm tauri:portable
```

Windows ARM64 使用 `pnpm tauri:build:arm64` 和 `pnpm tauri:portable:arm64`。Android APK 由 [GitHub Actions 工作流](.github/workflows/android-build.yml) 构建、测试和签名。

构建产物位置：

```text
src-tauri/target/release/yesplaymusic-t.exe
src-tauri/target/release/bundle/nsis/YesPlayMusic-T_*_x64-setup.exe
src-tauri/target/release/bundle/portable/YesPlayMusic-T_*_x64-portable.zip
```

仅启动 Web 前端开发服务器：

```bash
pnpm dev
```

更多 Tauri 桌面端架构与桌面歌词细节可参阅 [README-TAURI.md](README-TAURI.md)。

## 配置说明

常用环境变量位于 `.env.example`：

```text
VUE_APP_NETEASE_API_URL=/api
VUE_APP_ELECTRON_API_URL=/api
VUE_APP_ELECTRON_API_URL_DEV=/api
VUE_APP_LASTFM_API_KEY=...
VUE_APP_LASTFM_API_SHARED_SECRET=...
DEV_SERVER_PORT=20201
```

Tauri 开发与构建命令会设置 `TAURI_BUILD=1`，由 `vite.config.mjs` 自动注入桌面编译常量，前端桌面能力统一通过 `src/utils/tauriBridge.js` 转发至 Tauri IPC。

## 已知差异与说明

- 桌面歌词、任务栏和窗口材质属于 Windows 功能。移动端支持主题配色和独立播放视图，页面编排和组件模板限桌面端。
- Last.fm 授权走系统浏览器并通过本地 `127.0.0.1:27232/lastfm/callback` 回调回主窗口。
- API 请求代理即时生效；WebView2 媒体流量代理修改后需重启应用生效。
- 默认解灰源为 `ytdl / bilibili / pyncm / kugou`，其中 `ytdl` 需本机已安装 `yt-dlp`。
- Tauri 生产窗口依赖本地 `127.0.0.1:27232` 服务，若端口已被其他程序占用，应用会安全中止启动。

## 目录结构

```text
src/                    Vue 3 前端源码
src/api/                网易云 API 调用封装（含 /song/url/v1）
src/components/         通用 UI 组件（Player、VueSlider、PlayQueueDrawer 等）
src/extensions/         主题管理、声明式视图与资源装载
src/playback/           播放会话、控制器与原生后端适配
contracts/plugins/      插件协议和宿主能力清单
examples/themes/        可导入的示例主题
src/store/              Vuex 4 状态与本地持久化
src/utils/              播放器、音质/MIME 校验、EQ 引擎、缓存与 Tauri 桥接
src/views/              页面视图（首页、发现、音乐库、歌词/评论、设置等）
src-tauri/              Tauri 2 宿主、Android 原生源码与 Rust 本地服务
osd-lyrics.html         桌面歌词的 Vite 入口，Android 构建排除
public/                 原样复制的静态资源
scripts/                辅助构建脚本（任务栏图标生成等）
images/                 README 截图资源
```

## 许可和声明

本项目基于 YesPlayMusic 重构，仅供个人学习研究使用，禁止用于商业及非法用途。

原项目与相关开源生态：

- YesPlayMusic: https://github.com/qier222/YesPlayMusic
- NeteaseCloudMusicApi: https://github.com/Binaryify/NeteaseCloudMusicApi
- UnblockNeteaseMusic: https://github.com/UnblockNeteaseMusic/server
- 洛雪音乐助手桌面版（LX Music Desktop）: https://github.com/lyswhut/lx-music-desktop

本项目沿用 MIT License。

## Windows 桌面端截图

以下画面取自 Windows 上的独立 WebView2 窗口，加载本机 YesPlayMusic-T v1.4.1 客户端提供的界面资源。

### 首页

![首页展示精选歌单和推荐歌单](images/screenshots/v1.4.1/home.png)
