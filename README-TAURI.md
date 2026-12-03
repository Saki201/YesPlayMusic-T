# YesPlayMusic-T Tauri 版（Windows）

YesPlayMusic-T 是面向 Windows 10/11 的 Tauri 2 + Vue 3.5 + Vite 6 桌面重构版，本文档涵盖 Tauri 端架构、原生集成与桌面歌词设计。

## 环境要求

- Node.js >= 18（已升级至 Vite 6 + Vue 3.5，不再需要 `--openssl-legacy-provider`）
- pnpm
- Rust stable（MSVC 工具链）+ Visual Studio C++ 构建工具
- WebView2 Runtime（Windows 11 自带）

## 常用命令

```bash
pnpm tauri:install          # 按锁文件安装前端构建依赖
pnpm tauri:dev              # 开发模式（自动起 Vite dev server + Rust 编译 + 打开窗口）
pnpm tauri:build            # 产出 NSIS 安装包（src-tauri/target/release/bundle/nsis/）
pnpm lint                   # ESLint 前端检查
cargo test --locked --manifest-path src-tauri/Cargo.toml
```

开发端口读取 Tauri 配置，API 默认使用同源 `/api`。`.env` 可按需配置，`dist/` 由打包命令生成。

## 架构

本地服务全部同源承载在 `127.0.0.1:27232`：

| 原 Electron 实现 | Tauri 2 当前实现 |
|---|---|
| `@neteaseapireborn/api`（Node，端口 10754） | `ncm-api-rs` crate（Rust 原生，挂在 axum `/api` 下，支持 `/api/song/url/v1`） |
| Express（27232：静态 + /api 代理 + /player） | axum（27232：`rust-embed` 静态 + `/api` + `/scrobble-eapi` + `/local/*` + `/audio-proxy` + `/player`） |
| 窗口加载 `http://localhost:27232` | 同源加载 `http://127.0.0.1:27232`（Cookie 行为一致） |
| `ipcRenderer` | `src/utils/tauriBridge.js` 桥接至 `src-tauri/src/ipc.rs` |
| `@unblockneteasemusic/rust-napi` | 底层 `unm_engine` 系列 crate 直接集成 |
| electron-store | `%APPDATA%/com.qier222.yesplaymusic-t/settings.json` |
| electron-updater + 弹窗开 Releases 页 | GitHub API 查版本 + 弹窗开 Releases 页 |

关键文件：

- `src-tauri/src/lib.rs` —— 应用入口：Tokio 精简工作线程池、Win32 堆整理与冷工作集修剪、WebView2 精简启动参数、单渲染进程合并、`SetMemoryUsageTargetLevel(LOW)` 动态回收、窗口、插件、托盘、快捷键、更新检查
- `src-tauri/src/server.rs` —— 本地 27232 服务（静态资源、`/api`、`/scrobble-eapi`、`/local/audio`、`/local/cover`、`/audio-proxy`、`/lastfm/callback`、`/player`）
- `src-tauri/src/ncbl.rs` —— 纯 Rust NCBL v3 加密日志上传（ChaCha20 + 256-bit RSA KeyWrap + Zstd 帧，`_plv` / `_pld` 真实播放时长同步）
- `src-tauri/src/ipc.rs` —— 前端 IPC 分发中心（含异步播放状态同步）
- `src-tauri/src/osd.rs` —— 桌面歌词窗口（事件驱动 `osdStateChanged`）
- `src-tauri/src/local_music.rs` —— 本地音乐扫描与 `lofty` 元信息/内嵌封面解析
- `src-tauri/src/smtc.rs` —— Windows 原生 SMTC 媒体控制（`souvlaki`）
- `src-tauri/src/taskbar.rs` —— Win32 任务栏缩略图切歌按钮、实时播放进度条与 Win11 云母去重影子类化
- `src-tauri/src/unm.rs` —— 解灰（默认音源 `ytdl / bilibili / pyncm / kugou`）
- `src/utils/tauriBridge.js` —— 前端桥（必须保持为 `main.js` 第一个 import）
- `public/osd-lyrics.html` —— 桌面歌词页面（随 `public/` 进 `dist`，由本地服务托管）
- `vite.config.mjs` —— `TAURI_BUILD=1` 时注入 `IS_ELECTRON / IS_TAURI / process.platform` 编译期常量与开发代理

## 桌面歌词（Tauri 版新增）

Electron 版在 Windows 没有桌面歌词（osdlyrics 仅 Linux）；Tauri 版用第二个
WebView 窗口（label `lyrics`）实现：

- **入口**：托盘右键菜单「开启/关闭桌面歌词」，开关状态跨启动保留
- **窗口**：无边框、透明、置顶、不占任务栏；文本区域可拖拽移动，四边与四角热区支持原生 `start_resize_dragging` 自由调整宽高（缩放时自动重算长句滚动宽度），位置尺寸由 window-state 插件持久化
- **悬停控制条**：上一首 / 播放暂停 / 下一首（直接广播 `previous`/`play`/`next`
  事件，与托盘菜单同一路径）、字号增减、锁定、关闭
- **锁定 = 鼠标点击穿透**（`set_ignore_cursor_events`），锁定后从托盘菜单
  「解锁桌面歌词」恢复
- **数据流与长句跟随**：主窗口每秒推送播放状态（`update_player_state`，取 Howler 实时
  进度）→ Rust 以 `osd-state` 事件转发；拖动进度条经 `seeked` channel 即时下发
  `osd-seek`；歌词文本由页面自行请求同源 `/api/lyric/new` 并按同轴优先（`yrc` 配 `ytlrc`、`lrc` 配 `tlyric`）解析合并翻译；
  超长句采用高亮光标跟随滚动与亚像素词宽对齐，开场超长「歌名 - 歌手」支持平滑往返滚动，暂停时自动停滚并停掉 60fps 渲染循环省电
- **配置**：settings.json 顶层 `osdLyrics` 键（`enabled`/`locked`/`fontSize`）。
  注意不能放进 `settings` 子树——前端每次变更会整体覆写该子树

## 与 Electron 版的已知差异

- **关闭询问对话框**无"记住我的选择"勾选框（可在设置页选择关闭行为）；Esc 等同"直接退出"
- **Last.fm 授权**：通过本地 axum 服务 `/lastfm/callback` 接住系统浏览器回调并转发给主窗口完成授权；其余外链正常走系统浏览器
- **代理设置**：API 请求代理即时生效（随请求参数下发）；WebView2 媒体流量代理需重启应用生效
- **解灰音源**注册了 ytdl/bilibili/pyncm/kugou 四个默认源（qq/joox/kuwo/migu 未注册）；ytdl 源需要系统安装 yt-dlp
- macOS（Touch Bar/dock）、Linux（MPRIS/osdlyrics）专属功能不适用，相关 IPC 为 no-op

## 上游依赖修正记录

- `plyr` 钉死 3.7.8（3.8+ 仅有 `exports` 字段，webpack 4 无法解析）
- `winapi` 显式启用 `winbase` feature（修复 `unm_engine_ytdl` 0.4.0 在 Windows 的上游 bug）
