# Windows 音频基准持续报告

## 1. 运行概览与环境

- 生成时间：`2026-12-18T17:58:11+08:00`
- 原始结果：`docs\benchmarks\phase-2-5-after.json`
- Git Head：`c4984fe327e41cec23318430e2ff8a6dda337ab0` | 构建：`audio-benchmark/release` | 格式：`wav` @ `48000 Hz`
- 音频 IPC：`message` | WebView2：`160.0.4443.21`
- 硬件/系统：`Windows-10-10.0.26300-SP0` | CPU：`AMD64 Family 25 Model 97 Stepping 2, AuthenticAMD` (32 逻辑核)

## 2. 显式基线对照与可比性

- 基线来源：`docs\benchmarks\phase-2-5-before.json` (Git Head: `c4984fe327e41cec23318430e2ff8a6dda337ab0`)
- 全局可比性：**可比**

## 3. WebView2 请求/回调尾延迟（样本充足）

| 指标 | 状态 | 样本数 | 中位数 | P95 | 基线对照 (P95) | 备注 |
| --- | --- | ---: | ---: | ---: | --- | --- |
| prepare 发起到 fetch (`prepareToFetchMs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| prepare WebView2 fetch 请求 (`prepareFetchMs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| prepare WebView2 回调 (`prepareCallbackMs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| prepare IPC 桥接 (`prepareBridgeMs`) | 样本充足 | 100 | 0.683 ms | 1.154 ms | +0.610 ms (+112.13%)，需复测 | - |
| prepare 端到端往返 (`prepareRoundTripMs`) | 样本充足 | 100 | 0.900 ms | 1.500 ms | +0.700 ms (+87.50%)，需复测 | - |
| start 发起到 fetch (`startToFetchMs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| start WebView2 fetch 请求 (`startFetchMs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| start WebView2 回调 (`startCallbackMs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| start IPC 桥接 (`startBridgeMs`) | 样本充足 | 100 | 0.590 ms | 1.149 ms | +0.661 ms (+135.45%)，需复测 | - |
| start 端到端往返 (`startRoundTripMs`) | 样本充足 | 100 | 1.000 ms | 1.600 ms | +0.700 ms (+77.78%)，需复测 | - |

## 4. 独立进程冷启动分段（样本充足，轮数=30）

| 指标 | 状态 | 样本数 | 中位数 | P95 | 基线对照 (P95) | 备注 |
| --- | --- | ---: | ---: | ---: | --- | --- |
| 进程进入应用到初始化 (`runToSetupUs`) | 样本充足 | 30 | 229769.000 us (229.769 ms) | 257269.000 us (257.269 ms) | +9387.000 us (+3.79%) | - |
| 初始化到创建窗口 (`setupToBuildUs`) | 样本充足 | 30 | 2704.500 us (2.704 ms) | 3535.000 us (3.535 ms) | +99.000 us (+2.88%) | - |
| WebView 窗口创建 (`webviewBuildUs`) | 样本充足 | 30 | 417209.500 us (417.209 ms) | 630932.000 us (630.932 ms) | -15431.000 us (-2.39%) | - |
| 页面导航到开始扫描 (`navigationToScanMs`) | 样本充足 | 30 | 103.950 ms | 479.100 ms | +260.100 ms (+118.77%)，需复测 | - |
| 素材扫描 (`scanMs`) | 样本充足 | 30 | 16.700 ms | 23.000 ms | -3.300 ms (-12.55%) | - |
| 进程启动到文档请求 (`launchToDocumentMs`) | 样本充足 | 30 | 787.000 ms | 1685.368 ms | +594.086 ms (+54.44%)，需复测 | - |
| 文档到脚本请求 (`documentToScriptMs`) | 样本充足 | 30 | 11.482 ms | 34.866 ms | +4.210 ms (+13.73%)，需复测 | - |
| 脚本到首次 first 上报 (`scriptToFirstReportMs`) | 样本充足 | 30 | 32.176 ms | 74.823 ms | -1.340 ms (-1.76%) | - |
| 进程启动到首次 first 上报总耗时 (`launchToFirstPhaseReportMs`) | 样本充足 | 30 | 829.945 ms | 1717.015 ms | +598.302 ms (+53.48%)，需复测 | - |
| 冷启动 ready (`readyMs`) | 样本充足 | 30 | 133.050 ms | 180.600 ms | +9.100 ms (+5.31%) | - |
| 冷启动 start (`startMs`) | 样本充足 | 30 | 134.000 ms | 182.000 ms | +8.100 ms (+4.66%) | - |
| 播放请求到播放确认 (`intentMs`) | 样本充足 | 30 | 134.050 ms | 182.000 ms | +8.100 ms (+4.66%) | - |
| 冷启动首次时钟推进 (`clockMs`) | 样本充足 | 30 | 134.400 ms | 182.700 ms | +8.200 ms (+4.70%) | - |

## 5. WASAPI 初始化（样本充足）

| 指标 | 状态 | 样本数 | 中位数 | P95 | 基线对照 (P95) | 备注 |
| --- | --- | ---: | ---: | ---: | --- | --- |
| reopen WASAPI 初始化 (`initializeUs`) | 样本充足 | 30 | 133400.500 us (133.400 ms) | 155898.000 us (155.898 ms) | -17091.000 us (-9.88%) | - |
| reopen 设备复检 (`recheckUs`) | 样本充足 | 30 | 0.000 us (0.000 ms) | 0.000 us (0.000 ms) | 0.000 us | - |
| 冷启动 WASAPI 初始化 (`initializeUs`) | 样本充足 | 30 | 118127.000 us (118.127 ms) | 162579.000 us (162.579 ms) | +11405.000 us (+7.54%) | - |
| 矩阵直开 WASAPI 初始化 (`initializeUs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| 矩阵复用设备复检 (`recheckUs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| 矩阵预开 WASAPI 初始化 (`initializeUs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| 矩阵续租 WASAPI 初始化 (`initializeUs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |

## 6. 持续播放 CPU（样本充足）

- 持续时长：`30.383 s`（最小阈值 `10.0 s`）
- 原生主进程单核 CPU：`0.411 %` | 进程树单核 CPU：`0.720 %`
- HTML 对照单核 CPU：主进程 `0.052 %` | 进程树 `1.443 %`
- 基线对照：主进程 -0.103 % (-20.04%) | 进程树 -0.669 % (-48.16%)
- 主要线程 CPU 耗时：`ypm-wasapi-render`=46.875 ms，`main`=31.25 ms，`ypm-wasapi-events`=31.25 ms，`ypm-decode-native-238`=15.625 ms，`unnamed`=0.0 ms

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
