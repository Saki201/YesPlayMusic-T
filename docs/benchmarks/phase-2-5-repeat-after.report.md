# Windows 音频基准持续报告

## 1. 运行概览与环境

- 生成时间：`2026-12-18T17:58:11+08:00`
- 原始结果：`docs\benchmarks\phase-2-5-repeat-after.json`
- Git Head：`c4984fe327e41cec23318430e2ff8a6dda337ab0` | 构建：`audio-benchmark/release` | 格式：`wav` @ `48000 Hz`
- 音频 IPC：`message` | WebView2：`160.0.4443.21`
- 硬件/系统：`Windows-10-10.0.26300-SP0` | CPU：`AMD64 Family 25 Model 97 Stepping 2, AuthenticAMD` (32 逻辑核)

## 2. 显式基线对照与可比性

- 基线来源：`docs\benchmarks\phase-2-5-repeat-before.json` (Git Head: `c4984fe327e41cec23318430e2ff8a6dda337ab0`)
- 全局可比性：**可比**

## 3. WebView2 请求/回调尾延迟（样本充足）

| 指标 | 状态 | 样本数 | 中位数 | P95 | 基线对照 (P95) | 备注 |
| --- | --- | ---: | ---: | ---: | --- | --- |
| prepare 发起到 fetch (`prepareToFetchMs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| prepare WebView2 fetch 请求 (`prepareFetchMs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| prepare WebView2 回调 (`prepareCallbackMs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| prepare IPC 桥接 (`prepareBridgeMs`) | 样本充足 | 100 | 0.472 ms | 1.093 ms | -0.275 ms (-20.10%) | - |
| prepare 端到端往返 (`prepareRoundTripMs`) | 样本充足 | 100 | 0.700 ms | 1.300 ms | -0.500 ms (-27.78%) | - |
| start 发起到 fetch (`startToFetchMs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| start WebView2 fetch 请求 (`startFetchMs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| start WebView2 回调 (`startCallbackMs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| start IPC 桥接 (`startBridgeMs`) | 样本充足 | 100 | 0.439 ms | 1.113 ms | -0.546 ms (-32.91%) | - |
| start 端到端往返 (`startRoundTripMs`) | 样本充足 | 100 | 0.800 ms | 1.600 ms | -0.700 ms (-30.43%) | - |

## 4. 独立进程冷启动分段（样本充足，轮数=30）

| 指标 | 状态 | 样本数 | 中位数 | P95 | 基线对照 (P95) | 备注 |
| --- | --- | ---: | ---: | ---: | --- | --- |
| 进程进入应用到初始化 (`runToSetupUs`) | 样本充足 | 30 | 236087.500 us (236.088 ms) | 266005.000 us (266.005 ms) | +14194.000 us (+5.64%) | - |
| 初始化到创建窗口 (`setupToBuildUs`) | 样本充足 | 30 | 2683.500 us (2.683 ms) | 3805.000 us (3.805 ms) | +69.000 us (+1.85%) | - |
| WebView 窗口创建 (`webviewBuildUs`) | 样本充足 | 30 | 462819.000 us (462.819 ms) | 847208.000 us (847.208 ms) | +274405.000 us (+47.91%)，需复测 | - |
| 页面导航到开始扫描 (`navigationToScanMs`) | 样本充足 | 30 | 116.850 ms | 411.900 ms | +234.800 ms (+132.58%)，需复测 | - |
| 素材扫描 (`scanMs`) | 样本充足 | 30 | 18.500 ms | 25.400 ms | -3.200 ms (-11.19%) | - |
| 进程启动到文档请求 (`launchToDocumentMs`) | 样本充足 | 30 | 842.148 ms | 1295.208 ms | +314.115 ms (+32.02%)，需复测 | - |
| 文档到脚本请求 (`documentToScriptMs`) | 样本充足 | 30 | 12.659 ms | 30.404 ms | -13.569 ms (-30.86%) | - |
| 脚本到首次 first 上报 (`scriptToFirstReportMs`) | 样本充足 | 30 | 43.685 ms | 72.495 ms | +6.825 ms (+10.39%)，需复测 | - |
| 进程启动到首次 first 上报总耗时 (`launchToFirstPhaseReportMs`) | 样本充足 | 30 | 908.021 ms | 1323.911 ms | +262.018 ms (+24.67%)，需复测 | - |
| 冷启动 ready (`readyMs`) | 样本充足 | 30 | 141.650 ms | 175.500 ms | +8.700 ms (+5.22%) | - |
| 冷启动 start (`startMs`) | 样本充足 | 30 | 142.350 ms | 176.800 ms | +9.000 ms (+5.36%) | - |
| 播放请求到播放确认 (`intentMs`) | 样本充足 | 30 | 142.350 ms | 176.800 ms | +9.000 ms (+5.36%) | - |
| 冷启动首次时钟推进 (`clockMs`) | 样本充足 | 30 | 143.050 ms | 177.200 ms | +8.800 ms (+5.23%) | - |

## 5. WASAPI 初始化（样本充足）

| 指标 | 状态 | 样本数 | 中位数 | P95 | 基线对照 (P95) | 备注 |
| --- | --- | ---: | ---: | ---: | --- | --- |
| reopen WASAPI 初始化 (`initializeUs`) | 样本充足 | 30 | 137804.000 us (137.804 ms) | 166606.000 us (166.606 ms) | +1076.000 us (+0.65%) | - |
| reopen 设备复检 (`recheckUs`) | 样本充足 | 30 | 0.000 us (0.000 ms) | 0.000 us (0.000 ms) | 0.000 us | - |
| 冷启动 WASAPI 初始化 (`initializeUs`) | 样本充足 | 30 | 127556.500 us (127.556 ms) | 158025.000 us (158.025 ms) | +14768.000 us (+10.31%)，需复测 | - |
| 矩阵直开 WASAPI 初始化 (`initializeUs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| 矩阵复用设备复检 (`recheckUs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| 矩阵预开 WASAPI 初始化 (`initializeUs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| 矩阵续租 WASAPI 初始化 (`initializeUs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |

## 6. 持续播放 CPU（样本充足）

- 持续时长：`30.398 s`（最小阈值 `10.0 s`）
- 原生主进程单核 CPU：`0.771 %` | 进程树单核 CPU：`1.748 %`
- HTML 对照单核 CPU：主进程 `0.051 %` | 进程树 `1.386 %`
- 基线对照：主进程 +0.205 % (+36.22%)，需复测 | 进程树 +0.514 % (+41.65%)，需复测
- 主要线程 CPU 耗时：`unnamed`=93.75 ms，`ypm-wasapi-render`=62.5 ms，`ypm-wasapi-events`=46.875 ms，`main`=15.625 ms，`ypm-decode-native-238`=15.625 ms

## 7. 播放 Underrun（样本充足）

- 观测样本数：`220` | 总计：`0` | 单样本最大：`0`
- 基线对照：总计 0.000 | 单样本最大 0.000

| 阶段 | 状态 | 样本数 | 合计 | 最大值 |
| --- | --- | ---: | ---: | ---: |
| `reopen` | 样本充足 | 30 | 0 | 0 |
| `measured` | 样本充足 | 30 | 0 | 0 |
| `switch` | 样本充足 | 100 | 0 | 0 |
| `coldStarts` | 样本充足 | 30 | 0 | 0 |
| `steady` | 样本充足 | 30 | 0 | 0 |
| `soak.visible` | 指标缺失 | 0 | 缺失 | 缺失 |
| `soak.hidden` | 指标缺失 | 0 | 缺失 | 缺失 |
| `matrixOpen` | 指标缺失 | 0 | 缺失 | 缺失 |
| `matrixReuse` | 指标缺失 | 0 | 缺失 | 缺失 |
| `matrixPreopen` | 指标缺失 | 0 | 缺失 | 缺失 |
| `matrixRenew` | 指标缺失 | 0 | 缺失 | 缺失 |
