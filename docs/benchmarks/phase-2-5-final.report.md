# Windows 音频基准持续报告

## 1. 运行概览与环境

- 生成时间：`2026-12-18T19:00:27+08:00`
- 原始结果：`docs\benchmarks\phase-2-5-final.json`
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
| prepare IPC 桥接 (`prepareBridgeMs`) | 样本充足 | 100 | 0.468 ms | 1.285 ms | +0.785 ms (+157.00%)，需复测 | - |
| prepare 端到端往返 (`prepareRoundTripMs`) | 样本充足 | 100 | 0.700 ms | 1.500 ms | +0.800 ms (+114.29%)，需复测 | - |
| start 发起到 fetch (`startToFetchMs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| start WebView2 fetch 请求 (`startFetchMs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| start WebView2 回调 (`startCallbackMs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| start IPC 桥接 (`startBridgeMs`) | 样本充足 | 100 | 0.434 ms | 1.467 ms | +0.981 ms (+201.85%)，需复测 | - |
| start 端到端往返 (`startRoundTripMs`) | 样本充足 | 100 | 0.700 ms | 2.000 ms | +1.200 ms (+150.00%)，需复测 | - |

## 4. 独立进程冷启动分段（样本充足，轮数=30）

| 指标 | 状态 | 样本数 | 中位数 | P95 | 基线对照 (P95) | 备注 |
| --- | --- | ---: | ---: | ---: | --- | --- |
| 进程进入应用到初始化 (`runToSetupUs`) | 样本充足 | 30 | 229407.500 us (229.407 ms) | 244496.000 us (244.496 ms) | -14936.000 us (-5.76%) | - |
| 初始化到创建窗口 (`setupToBuildUs`) | 样本充足 | 30 | 2611.500 us (2.611 ms) | 3369.000 us (3.369 ms) | +474.000 us (+16.37%)，需复测 | - |
| WebView 窗口创建 (`webviewBuildUs`) | 样本充足 | 30 | 421887.000 us (421.887 ms) | 505159.000 us (505.159 ms) | -87931.000 us (-14.83%) | - |
| 页面导航到开始扫描 (`navigationToScanMs`) | 样本充足 | 30 | 108.750 ms | 347.700 ms | +218.600 ms (+169.33%)，需复测 | - |
| 素材扫描 (`scanMs`) | 样本充足 | 30 | 16.700 ms | 20.100 ms | -1.700 ms (-7.80%) | - |
| 进程启动到文档请求 (`launchToDocumentMs`) | 样本充足 | 30 | 769.246 ms | 1065.277 ms | +68.705 ms (+6.89%) | - |
| 文档到脚本请求 (`documentToScriptMs`) | 样本充足 | 30 | 12.069 ms | 59.590 ms | +35.248 ms (+144.80%)，需复测 | - |
| 脚本到首次 first 上报 (`scriptToFirstReportMs`) | 样本充足 | 30 | 42.767 ms | 57.999 ms | -1.887 ms (-3.15%) | - |
| 进程启动到首次 first 上报总耗时 (`launchToFirstPhaseReportMs`) | 样本充足 | 30 | 826.506 ms | 1094.041 ms | +33.181 ms (+3.13%) | - |
| 冷启动 ready (`readyMs`) | 样本充足 | 30 | 132.500 ms | 151.500 ms | -0.700 ms (-0.46%) | - |
| 冷启动 start (`startMs`) | 样本充足 | 30 | 133.400 ms | 153.500 ms | +0.100 ms (+0.07%) | - |
| 播放请求到播放确认 (`intentMs`) | 样本充足 | 30 | 133.400 ms | 153.500 ms | +0.100 ms (+0.07%) | - |
| 冷启动首次时钟推进 (`clockMs`) | 样本充足 | 30 | 133.950 ms | 154.700 ms | +0.200 ms (+0.13%) | - |

## 5. WASAPI 初始化（样本充足）

| 指标 | 状态 | 样本数 | 中位数 | P95 | 基线对照 (P95) | 备注 |
| --- | --- | ---: | ---: | ---: | --- | --- |
| reopen WASAPI 初始化 (`initializeUs`) | 样本充足 | 30 | 136672.000 us (136.672 ms) | 178558.000 us (178.558 ms) | +38020.000 us (+27.05%)，需复测 | - |
| reopen 设备复检 (`recheckUs`) | 样本充足 | 30 | 0.000 us (0.000 ms) | 0.000 us (0.000 ms) | 0.000 us | - |
| 冷启动 WASAPI 初始化 (`initializeUs`) | 样本充足 | 30 | 118821.000 us (118.821 ms) | 135968.000 us (135.968 ms) | -310.000 us (-0.23%) | - |
| 矩阵直开 WASAPI 初始化 (`initializeUs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| 矩阵复用设备复检 (`recheckUs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| 矩阵预开 WASAPI 初始化 (`initializeUs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |
| 矩阵续租 WASAPI 初始化 (`initializeUs`) | 指标缺失 | 0 | 缺失 | 缺失 | 双方缺失 | 本轮未采集该指标 |

## 6. 持续播放 CPU（样本充足）

- 持续时长：`45.465 s`（最小阈值 `10.0 s`）
- 原生主进程单核 CPU：`0.206 %` | 进程树单核 CPU：`0.825 %`
- HTML 对照单核 CPU：主进程 `0.103 %` | 进程树 `2.407 %`
- 基线对照：主进程 -0.172 % (-45.50%) | 进程树 +0.310 % (+60.19%)，需复测
- 主要线程 CPU 耗时：`unnamed`=62.5 ms，`ypm-wasapi-events`=31.25 ms，`main`=0.0 ms，`tokio-rt-worker`=0.0 ms，`MojoThread`=0.0 ms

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
