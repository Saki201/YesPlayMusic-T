# Windows 音频基准持续报告

## 1. 运行概览与环境

- 生成时间：`2026-12-18T17:58:12+08:00`
- 原始结果：`docs\benchmarks\phase-2-5-standard-repeat-after.json`
- Git Head：`c4984fe327e41cec23318430e2ff8a6dda337ab0` | 构建：`audio-benchmark/release` | 格式：`wav` @ `48000 Hz`
- 音频 IPC：`standard` | WebView2：`160.0.4443.21`
- 硬件/系统：`Windows-10-10.0.26300-SP0` | CPU：`AMD64 Family 25 Model 97 Stepping 2, AuthenticAMD` (32 逻辑核)

## 2. 显式基线对照与可比性

- 基线来源：`docs\benchmarks\phase-2-5-standard-repeat-before.json` (Git Head: `c4984fe327e41cec23318430e2ff8a6dda337ab0`)
- 全局可比性：**可比**

## 3. WebView2 请求/回调尾延迟（样本充足）

| 指标 | 状态 | 样本数 | 中位数 | P95 | 基线对照 (P95) | 备注 |
| --- | --- | ---: | ---: | ---: | --- | --- |
| prepare 发起到 fetch (`prepareToFetchMs`) | 样本充足 | 100 | 0.100 ms | 0.200 ms | -0.100 ms (-33.33%) | - |
| prepare WebView2 fetch 请求 (`prepareFetchMs`) | 样本充足 | 100 | 1.000 ms | 1.200 ms | -1.900 ms (-61.29%) | - |
| prepare WebView2 回调 (`prepareCallbackMs`) | 样本充足 | 100 | 0.400 ms | 0.600 ms | -0.500 ms (-45.45%) | - |
| prepare IPC 桥接 (`prepareBridgeMs`) | 样本充足 | 100 | 1.289 ms | 1.641 ms | -2.283 ms (-58.18%) | - |
| prepare 端到端往返 (`prepareRoundTripMs`) | 样本充足 | 100 | 1.500 ms | 1.900 ms | -2.300 ms (-54.76%) | - |
| start 发起到 fetch (`startToFetchMs`) | 样本充足 | 100 | 0.100 ms | 0.200 ms | -0.100 ms (-33.33%) | - |
| start WebView2 fetch 请求 (`startFetchMs`) | 样本充足 | 100 | 1.000 ms | 1.300 ms | -2.500 ms (-65.79%) | - |
| start WebView2 回调 (`startCallbackMs`) | 样本充足 | 100 | 0.400 ms | 0.600 ms | -0.400 ms (-40.00%) | - |
| start IPC 桥接 (`startBridgeMs`) | 样本充足 | 100 | 1.285 ms | 1.513 ms | -2.362 ms (-60.95%) | - |
| start 端到端往返 (`startRoundTripMs`) | 样本充足 | 100 | 1.600 ms | 1.800 ms | -2.800 ms (-60.87%) | - |

## 4. 独立进程冷启动分段（指标缺失，轮数=0）

| 指标 | 状态 | 样本数 | 中位数 | P95 | 基线对照 (P95) | 备注 |
| --- | --- | ---: | ---: | ---: | --- | --- |
| 进程进入应用到初始化 (`runToSetupUs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| 初始化到创建窗口 (`setupToBuildUs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| WebView 窗口创建 (`webviewBuildUs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| 页面导航到开始扫描 (`navigationToScanMs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| 素材扫描 (`scanMs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| 进程启动到文档请求 (`launchToDocumentMs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| 文档到脚本请求 (`documentToScriptMs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| 脚本到首次 first 上报 (`scriptToFirstReportMs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| 进程启动到首次 first 上报总耗时 (`launchToFirstPhaseReportMs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| 冷启动 ready (`readyMs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| 冷启动 start (`startMs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| 播放请求到播放确认 (`intentMs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| 冷启动首次时钟推进 (`clockMs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |

## 5. WASAPI 初始化（样本充足）

| 指标 | 状态 | 样本数 | 中位数 | P95 | 基线对照 (P95) | 备注 |
| --- | --- | ---: | ---: | ---: | --- | --- |
| reopen WASAPI 初始化 (`initializeUs`) | 样本充足 | 30 | 134238.500 us (134.238 ms) | 156253.000 us (156.253 ms) | -8505.000 us (-5.16%) | - |
| reopen 设备复检 (`recheckUs`) | 样本充足 | 30 | 0.000 us (0.000 ms) | 0.000 us (0.000 ms) | 0.000 us | - |
| 冷启动 WASAPI 初始化 (`initializeUs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| 矩阵直开 WASAPI 初始化 (`initializeUs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| 矩阵复用设备复检 (`recheckUs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| 矩阵预开 WASAPI 初始化 (`initializeUs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| 矩阵续租 WASAPI 初始化 (`initializeUs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |

## 6. 持续播放 CPU（指标缺失）

- 持续时长：`缺失`（最小阈值 `10.0 s`）
- 原生主进程单核 CPU：`缺失` | 进程树单核 CPU：`缺失`
- 备注：未启用 --steady-seconds 或旧版 schema 无 steadyCpuPctOneCore 字段
- 基线对照：主进程 双方缺失 | 进程树 双方缺失

## 7. 播放 Underrun（样本充足）

- 观测样本数：`160` | 总计：`0` | 单样本最大：`0`
- 基线对照：总计 0.000 | 单样本最大 0.000

| 阶段 | 状态 | 样本数 | 合计 | 最大值 |
| --- | --- | ---: | ---: | ---: |
| `reopen` | 样本充足 | 30 | 0 | 0 |
| `measured` | 样本充足 | 30 | 0 | 0 |
| `switch` | 样本充足 | 100 | 0 | 0 |
| `coldStarts` | 指标缺失 | 0 | 缺失 | 缺失 |
| `steady` | 指标缺失 | 0 | 缺失 | 缺失 |
| `soak.visible` | 指标缺失 | 0 | 缺失 | 缺失 |
| `soak.hidden` | 指标缺失 | 0 | 缺失 | 缺失 |
| `matrixOpen` | 指标缺失 | 0 | 缺失 | 缺失 |
| `matrixReuse` | 指标缺失 | 0 | 缺失 | 缺失 |
| `matrixPreopen` | 指标缺失 | 0 | 缺失 | 缺失 |
| `matrixRenew` | 指标缺失 | 0 | 缺失 | 缺失 |
