# Windows 音频基准持续报告

## 1. 运行概览与环境

- 生成时间：`2026-12-18T19:06:33+08:00`
- 原始结果：`docs\benchmarks\phase-2-5-confirm.json`
- Git Head：`c4984fe327e41cec23318430e2ff8a6dda337ab0` | 构建：`audio-benchmark/release` | 格式：`wav` @ `48000 Hz`
- 音频 IPC：`message` | WebView2：`160.0.4443.21`
- 硬件/系统：`Windows-10-10.0.26300-SP0` | CPU：`AMD64 Family 25 Model 97 Stepping 2, AuthenticAMD` (32 逻辑核)

## 2. 显式基线对照与可比性

- 基线来源：`docs\benchmarks\phase-2-5-paired-before.json` (Git Head: `c4984fe327e41cec23318430e2ff8a6dda337ab0`)
- 全局可比性：**可比**

## 3. WebView2 请求/回调尾延迟（样本充足）

| 指标 | 状态 | 样本数 | 中位数 | P95 | 基线对照 (P95) | 备注 |
| --- | --- | ---: | ---: | ---: | --- | --- |
| prepare 发起到 fetch (`prepareToFetchMs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| prepare WebView2 fetch 请求 (`prepareFetchMs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| prepare WebView2 回调 (`prepareCallbackMs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| prepare IPC 桥接 (`prepareBridgeMs`) | 样本充足 | 100 | 1.063 ms | 2.642 ms | +2.142 ms (+428.40%)，需复测 | - |
| prepare 端到端往返 (`prepareRoundTripMs`) | 样本充足 | 100 | 1.600 ms | 3.000 ms | +2.300 ms (+328.57%)，需复测 | - |
| start 发起到 fetch (`startToFetchMs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| start WebView2 fetch 请求 (`startFetchMs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| start WebView2 回调 (`startCallbackMs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| start IPC 桥接 (`startBridgeMs`) | 样本充足 | 100 | 0.902 ms | 2.633 ms | +2.147 ms (+441.77%)，需复测 | - |
| start 端到端往返 (`startRoundTripMs`) | 样本充足 | 100 | 1.500 ms | 3.400 ms | +2.600 ms (+325.00%)，需复测 | - |

## 4. 独立进程冷启动分段（样本充足，轮数=30）

| 指标 | 状态 | 样本数 | 中位数 | P95 | 基线对照 (P95) | 备注 |
| --- | --- | ---: | ---: | ---: | --- | --- |
| 进程进入应用到初始化 (`runToSetupUs`) | 样本充足 | 30 | 266469.000 us (266.469 ms) | 329449.000 us (329.449 ms) | +70017.000 us (+26.99%)，需复测 | - |
| 初始化到创建窗口 (`setupToBuildUs`) | 样本充足 | 30 | 3513.000 us (3.513 ms) | 5909.000 us (5.909 ms) | +3014.000 us (+104.11%)，需复测 | - |
| WebView 窗口创建 (`webviewBuildUs`) | 样本充足 | 30 | 593673.000 us (593.673 ms) | 1578054.000 us (1578.054 ms) | +984964.000 us (+166.07%)，需复测 | - |
| 页面导航到开始扫描 (`navigationToScanMs`) | 样本充足 | 30 | 137.950 ms | 217.700 ms | +88.600 ms (+68.63%)，需复测 | - |
| 素材扫描 (`scanMs`) | 样本充足 | 30 | 25.950 ms | 37.100 ms | +15.300 ms (+70.18%)，需复测 | - |
| 进程启动到文档请求 (`launchToDocumentMs`) | 样本充足 | 30 | 917.601 ms | 1983.732 ms | +987.160 ms (+99.06%)，需复测 | - |
| 文档到脚本请求 (`documentToScriptMs`) | 样本充足 | 30 | 46.815 ms | 133.107 ms | +108.765 ms (+446.82%)，需复测 | - |
| 脚本到首次 first 上报 (`scriptToFirstReportMs`) | 样本充足 | 30 | 64.725 ms | 112.158 ms | +52.272 ms (+87.29%)，需复测 | - |
| 进程启动到首次 first 上报总耗时 (`launchToFirstPhaseReportMs`) | 样本充足 | 30 | 1097.690 ms | 2138.673 ms | +1077.813 ms (+101.60%)，需复测 | - |
| 冷启动 ready (`readyMs`) | 样本充足 | 30 | 100.950 ms | 118.300 ms | -33.900 ms (-22.27%) | - |
| 冷启动 start (`startMs`) | 样本充足 | 30 | 102.950 ms | 120.300 ms | -33.100 ms (-21.58%) | - |
| 播放请求到播放确认 (`intentMs`) | 样本充足 | 30 | 102.950 ms | 120.300 ms | -33.100 ms (-21.58%) | - |
| 冷启动首次时钟推进 (`clockMs`) | 样本充足 | 30 | 105.350 ms | 123.300 ms | -31.200 ms (-20.19%) | - |

## 5. WASAPI 初始化（样本充足）

| 指标 | 状态 | 样本数 | 中位数 | P95 | 基线对照 (P95) | 备注 |
| --- | --- | ---: | ---: | ---: | --- | --- |
| reopen WASAPI 初始化 (`initializeUs`) | 样本充足 | 30 | 106799.000 us (106.799 ms) | 118335.000 us (118.335 ms) | -22203.000 us (-15.80%) | - |
| reopen 设备复检 (`recheckUs`) | 样本充足 | 30 | 0.000 us (0.000 ms) | 0.000 us (0.000 ms) | 0.000 us | - |
| 冷启动 WASAPI 初始化 (`initializeUs`) | 样本充足 | 30 | 81637.000 us (81.637 ms) | 94470.000 us (94.470 ms) | -41808.000 us (-30.68%) | - |
| 矩阵直开 WASAPI 初始化 (`initializeUs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| 矩阵复用设备复检 (`recheckUs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| 矩阵预开 WASAPI 初始化 (`initializeUs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| 矩阵续租 WASAPI 初始化 (`initializeUs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |

## 6. 持续播放 CPU（样本充足）

- 持续时长：`45.488 s`（最小阈值 `10.0 s`）
- 原生主进程单核 CPU：`0.962 %` | 进程树单核 CPU：`2.336 %`
- HTML 对照单核 CPU：主进程 `0.137 %` | 进程树 `2.440 %`
- 基线对照：主进程 +0.584 % (+154.50%)，需复测 | 进程树 +1.821 % (+353.59%)，需复测
- 主要线程 CPU 耗时：`unnamed`=140.625 ms，`ypm-wasapi-render`=125.0 ms，`main`=93.75 ms，`ypm-wasapi-events`=31.25 ms，`ypm-decode-native-238`=31.25 ms

## 7. 播放 Underrun（样本充足）

- 观测样本数：`235` | 总计：`0` | 单样本最大：`0`
- 基线对照：总计 0.000 | 单样本最大 0.000

| 阶段 | 状态 | 样本数 | 合计 | 最大值 |
| --- | --- | ---: | ---: | ---: |
| `reopen` | 样本充足 | 30 | 0 | 0 |
| `measured` | 样本充足 | 30 | 0 | 0 |
| `switch` | 样本充足 | 100 | 0 | 0 |
| `coldStarts` | 样本充足 | 30 | 0 | 0 |
| `steady` | 样本充足 | 45 | 0 | 0 |
| `soak.visible` | 指标缺失 | 0 | 缺失 | 缺失 |
| `soak.hidden` | 指标缺失 | 0 | 缺失 | 缺失 |
| `matrixOpen` | 指标缺失 | 0 | 缺失 | 缺失 |
| `matrixReuse` | 指标缺失 | 0 | 缺失 | 缺失 |
| `matrixPreopen` | 指标缺失 | 0 | 缺失 | 缺失 |
| `matrixRenew` | 指标缺失 | 0 | 缺失 | 缺失 |
