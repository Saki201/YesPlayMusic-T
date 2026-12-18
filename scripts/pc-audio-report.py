"""Windows 音频基准持续报告生成器（兼容各版 JSON schema，支持显式基线对照与离线回归）。"""

from __future__ import annotations

import argparse
import json
import math
import statistics
from datetime import datetime
from pathlib import Path
from typing import Any

REPORT_SCHEMA_VERSION = "pc-audio-continuous-report/v1"

DEFAULT_THRESHOLDS = {
    "minSwitchSamples": 30,
    "minReopenSamples": 30,
    "minColdRuns": 30,
    "minSteadySeconds": 10.0,
    "minMatrixSamples": 30,
}

STATUS_LABELS = {
    "ok": "样本充足",
    "insufficient_samples": "样本不足",
    "missing": "指标缺失",
    "comparable": "可比",
    "incomparable": "不可比",
    "no_baseline": "无基线",
    "missing_in_current": "当前缺失",
    "missing_in_baseline": "基线缺失",
    "missing_in_both": "双方缺失",
}


def _is_number(value: Any) -> bool:
    return isinstance(value, (int, float)) and not isinstance(value, bool) and math.isfinite(value)


def _round_num(value: float, digits: int = 3) -> float:
    return round(float(value), digits)


def _compute_stats(values: list[float]) -> dict[str, Any] | None:
    numeric = sorted(float(item) for item in values if _is_number(item))
    if not numeric:
        return None
    p95_index = max(0, math.ceil(len(numeric) * 0.95) - 1)
    return {
        "n": len(numeric),
        "min": _round_num(numeric[0]),
        "median": _round_num(statistics.median(numeric)),
        "p95": _round_num(numeric[p95_index]),
        "max": _round_num(numeric[-1]),
    }


def _extract_phase_metric(
    native: dict[str, Any], phase: str, metric_key: str, *,
    min_samples: int, unit: str, label: str,
) -> dict[str, Any]:
    if phase == "coldStarts":
        rows = native.get(phase)
        summary = native.get("coldStartsSummary")
    else:
        phases = native.get("phases")
        summaries = native.get("summary")
        rows = phases.get(phase) if isinstance(phases, dict) else None
        summary = summaries.get(phase) if isinstance(summaries, dict) else None

    values = [row.get(metric_key) for row in rows if isinstance(row, dict)] if isinstance(rows, list) else []
    stats = _compute_stats(values)
    legacy = summary.get(metric_key) if isinstance(summary, dict) else None
    count = 0
    status = "missing"
    note = "本轮未采集该指标"
    if stats:
        count = stats["n"]
        status = "ok" if count >= min_samples else "insufficient_samples"
        note = None if count >= min_samples else f"样本数 {count} 小于最小阈值 {min_samples}"
    elif isinstance(legacy, dict) and any(_is_number(legacy.get(k)) for k in ("median", "p95")):
        stats = {k: _round_num(legacy[k]) for k in ("median", "p95") if _is_number(legacy.get(k))}
        count = None
        status = "insufficient_samples"
        note = "仅有汇总，无法确认样本量"
    stats = stats or {}
    return {
        "label": label, "phase": phase, "metric": metric_key, "unit": unit,
        "status": status, "sampleCount": count, "minSamples": min_samples,
        "median": stats.get("median"), "p95": stats.get("p95"),
        "min": stats.get("min"), "max": stats.get("max"), "note": note,
    }


def _extract_metadata(raw: dict[str, Any], source_path: str | None) -> dict[str, Any]:
    native = raw.get("native") if isinstance(raw.get("native"), dict) else {}
    output = native.get("output") if isinstance(native.get("output"), dict) else None
    return {
        "sourcePath": source_path,
        "started": raw.get("started"),
        "gitHead": raw.get("gitHead"),
        "build": raw.get("build"),
        "exeSha256": raw.get("exeSha256"),
        "scriptSha256": raw.get("scriptSha256"),
        "mediaSha256": raw.get("mediaSha256"),
        "longMediaSha256": raw.get("longMediaSha256"),
        "format": raw.get("format"),
        "sampleRateHz": raw.get("sampleRateHz"),
        "sourceDelayMs": raw.get("sourceDelayMs"),
        "preopen": raw.get("preopen"),
        "preopenDelayMs": raw.get("preopenDelayMs"),
        "soakSeconds": raw.get("soakSeconds"),
        "steadySeconds": raw.get("steadySeconds"),
        "steadyProfile": raw.get("steadyProfile"),
        "deviceMatrix": raw.get("deviceMatrix"),
        "idleGapMs": raw.get("idleGapMs"),
        "profileRender": raw.get("profileRender"),
        "scanTracks": raw.get("scanTracks"),
        "audioIpc": native.get("audioIpc"),
        "webviewVersion": native.get("webviewVersion"),
        "output": output,
        "system": raw.get("system"),
        "cpu": raw.get("cpu"),
        "logicalCores": raw.get("logicalCores"),
        "ramBytes": raw.get("ramBytes"),
        "error": raw.get("error"),
    }


def _section_status(metrics: list[dict[str, Any]]) -> str:
    statuses = [item["status"] for item in metrics]
    if not statuses or all(status == "missing" for status in statuses):
        return "missing"
    if any(status == "insufficient_samples" for status in statuses):
        return "insufficient_samples"
    return "ok"


def _extract_webview2_tail_latency(
    native: dict[str, Any],
    thresholds: dict[str, Any],
) -> dict[str, Any]:
    min_switch = int(thresholds["minSwitchSamples"])
    specs = [
        ("prepareToFetchMs", "prepare 发起到 fetch", "ms"),
        ("prepareFetchMs", "prepare WebView2 fetch 请求", "ms"),
        ("prepareCallbackMs", "prepare WebView2 回调", "ms"),
        ("prepareBridgeMs", "prepare IPC 桥接", "ms"),
        ("prepareRoundTripMs", "prepare 端到端往返", "ms"),
        ("startToFetchMs", "start 发起到 fetch", "ms"),
        ("startFetchMs", "start WebView2 fetch 请求", "ms"),
        ("startCallbackMs", "start WebView2 回调", "ms"),
        ("startBridgeMs", "start IPC 桥接", "ms"),
        ("startRoundTripMs", "start 端到端往返", "ms"),
    ]
    metrics = [
        _extract_phase_metric(
            native,
            "switch",
            key,
            min_samples=min_switch,
            unit=unit,
            label=label,
        )
        for key, label, unit in specs
    ]
    fetch_matched = native.get("switchFetchMatched")
    notes = []
    if fetch_matched is not None and isinstance(fetch_matched, dict):
        unmatched = [stage for stage, ok in fetch_matched.items() if not ok]
        if unmatched:
            notes.append(f"switchFetchMatched 未完全匹配：{', '.join(unmatched)}（可能走消息通道或资源时间线缺失）")
    return {
        "title": "WebView2 请求/回调尾延迟",
        "status": _section_status(metrics),
        "audioIpc": native.get("audioIpc"),
        "switchFetchMatched": fetch_matched,
        "notes": notes,
        "metrics": metrics,
    }


def _extract_cold_start_stages(
    native: dict[str, Any],
    thresholds: dict[str, Any],
) -> dict[str, Any]:
    min_runs = int(thresholds["minColdRuns"])
    specs = [
        ("runToSetupUs", "进程进入应用到初始化", "us"),
        ("setupToBuildUs", "初始化到创建窗口", "us"),
        ("webviewBuildUs", "WebView 窗口创建", "us"),
        ("navigationToScanMs", "页面导航到开始扫描", "ms"),
        ("scanMs", "素材扫描", "ms"),
        ("launchToDocumentMs", "进程启动到文档请求", "ms"),
        ("documentToScriptMs", "文档到脚本请求", "ms"),
        ("scriptToFirstReportMs", "脚本到首次 first 上报", "ms"),
        ("launchToFirstPhaseReportMs", "进程启动到首次 first 上报总耗时", "ms"),
        ("readyMs", "冷启动 ready", "ms"),
        ("startMs", "冷启动 start", "ms"),
        ("intentMs", "播放请求到播放确认", "ms"),
        ("clockMs", "冷启动首次时钟推进", "ms"),
    ]
    metrics = [
        _extract_phase_metric(
            native,
            "coldStarts",
            key,
            min_samples=min_runs,
            unit=unit,
            label=label,
        )
        for key, label, unit in specs
    ]
    cold_rows = native.get("coldStarts") if isinstance(native.get("coldStarts"), list) else []
    return {
        "title": "独立进程冷启动分段",
        "status": _section_status(metrics),
        "coldRuns": len(cold_rows),
        "minColdRuns": min_runs,
        "metrics": metrics,
    }


def _extract_wasapi_init(
    native: dict[str, Any],
    thresholds: dict[str, Any],
) -> dict[str, Any]:
    min_reopen = int(thresholds["minReopenSamples"])
    min_matrix = int(thresholds["minMatrixSamples"])
    min_cold = int(thresholds["minColdRuns"])

    metrics = [
        _extract_phase_metric(
            native,
            "reopen",
            "initializeUs",
            min_samples=min_reopen,
            unit="us",
            label="reopen WASAPI 初始化",
        ),
        _extract_phase_metric(
            native,
            "reopen",
            "recheckUs",
            min_samples=min_reopen,
            unit="us",
            label="reopen 设备复检",
        ),
        _extract_phase_metric(
            native,
            "coldStarts",
            "initializeUs",
            min_samples=min_cold,
            unit="us",
            label="冷启动 WASAPI 初始化",
        ),
        _extract_phase_metric(
            native,
            "matrixOpen",
            "initializeUs",
            min_samples=min_matrix,
            unit="us",
            label="矩阵直开 WASAPI 初始化",
        ),
        _extract_phase_metric(
            native,
            "matrixReuse",
            "recheckUs",
            min_samples=min_matrix,
            unit="us",
            label="矩阵复用设备复检",
        ),
        _extract_phase_metric(
            native,
            "matrixPreopen",
            "initializeUs",
            min_samples=min_matrix,
            unit="us",
            label="矩阵预开 WASAPI 初始化",
        ),
        _extract_phase_metric(
            native,
            "matrixRenew",
            "initializeUs",
            min_samples=min_matrix,
            unit="us",
            label="矩阵续租 WASAPI 初始化",
        ),
    ]
    return {
        "title": "WASAPI 初始化",
        "status": _section_status(metrics),
        "output": native.get("output"),
        "metrics": metrics,
    }


def _extract_steady_cpu(
    raw: dict[str, Any],
    thresholds: dict[str, Any],
) -> dict[str, Any]:
    min_steady = float(thresholds["minSteadySeconds"])
    native = raw.get("native") if isinstance(raw.get("native"), dict) else {}
    html = raw.get("html") if isinstance(raw.get("html"), dict) else {}

    native_cpu = native.get("steadyCpuPctOneCore") if isinstance(native.get("steadyCpuPctOneCore"), dict) else None
    html_cpu = html.get("steadyCpuPctOneCore") if isinstance(html.get("steadyCpuPctOneCore"), dict) else None
    thread_cpu = native.get("steadyThreadCpuMs") if isinstance(native.get("steadyThreadCpuMs"), dict) else None
    steady_render = native.get("steadyRender") if isinstance(native.get("steadyRender"), dict) else None

    if not native_cpu or not (_is_number(native_cpu.get("main")) or _is_number(native_cpu.get("tree"))):
        return {
            "title": "持续播放 CPU",
            "status": "missing",
            "elapsedSeconds": None,
            "minSteadySeconds": min_steady,
            "nativeMainPct": None,
            "nativeTreePct": None,
            "htmlMainPct": _round_num(html_cpu["main"]) if html_cpu and _is_number(html_cpu.get("main")) else None,
            "htmlTreePct": _round_num(html_cpu["tree"]) if html_cpu and _is_number(html_cpu.get("tree")) else None,
            "topThreadsMs": [],
            "steadyRender": steady_render,
            "note": "未启用 --steady-seconds 或旧版 schema 无 steadyCpuPctOneCore 字段",
        }

    elapsed = float(native_cpu["elapsedSeconds"]) if _is_number(native_cpu.get("elapsedSeconds")) else None
    status = "ok"
    note = None
    if elapsed is None:
        status = "insufficient_samples"
        note = "缺少 steady elapsedSeconds，无法确认持续播放时长是否达标"
    elif elapsed < min_steady:
        status = "insufficient_samples"
        note = f"持续播放时长 {elapsed:.3f}s 小于最小阈值 {min_steady:.1f}s"

    top_threads = []
    if thread_cpu:
        numeric_threads = [
            (name, _round_num(val))
            for name, val in thread_cpu.items()
            if _is_number(val)
        ]
        numeric_threads.sort(key=lambda item: item[1], reverse=True)
        top_threads = [{"thread": name, "cpuMs": val} for name, val in numeric_threads[:5]]

    return {
        "title": "持续播放 CPU",
        "status": status,
        "elapsedSeconds": _round_num(elapsed) if elapsed is not None else None,
        "minSteadySeconds": min_steady,
        "nativeMainPct": _round_num(native_cpu["main"]) if _is_number(native_cpu.get("main")) else None,
        "nativeTreePct": _round_num(native_cpu["tree"]) if _is_number(native_cpu.get("tree")) else None,
        "htmlMainPct": _round_num(html_cpu["main"]) if html_cpu and _is_number(html_cpu.get("main")) else None,
        "htmlTreePct": _round_num(html_cpu["tree"]) if html_cpu and _is_number(html_cpu.get("tree")) else None,
        "topThreadsMs": top_threads,
        "steadyRender": steady_render,
        "note": note,
    }


def _collect_underrun_bucket(name: str, rows: Any) -> dict[str, Any]:
    values = [int(row["underruns"]) for row in rows if isinstance(row, dict) and _is_number(row.get("underruns"))] if isinstance(rows, list) else []
    if not values:
        return {"bucket": name, "status": "missing", "sampleCount": 0, "total": None, "max": None}
    return {
        "bucket": name,
        "status": "ok",
        "sampleCount": len(values),
        # 稳态和前后台持续采样复用同一个槽，读数是该槽的累计欠载次数。
        "total": max(values) if name in ("steady", "soak.visible", "soak.hidden") else sum(values),
        "max": max(values),
    }


def _extract_underruns(raw: dict[str, Any]) -> dict[str, Any]:
    native = raw.get("native") if isinstance(raw.get("native"), dict) else {}
    phases = native.get("phases") if isinstance(native.get("phases"), dict) else {}
    soak = native.get("soak") if isinstance(native.get("soak"), dict) else {}

    buckets = [
        _collect_underrun_bucket("reopen", phases.get("reopen")),
        _collect_underrun_bucket("measured", phases.get("measured")),
        _collect_underrun_bucket("switch", phases.get("switch")),
        _collect_underrun_bucket("coldStarts", native.get("coldStarts")),
        _collect_underrun_bucket("steady", native.get("steady")),
        _collect_underrun_bucket("soak.visible", native.get("visible", soak.get("visible"))),
        _collect_underrun_bucket("soak.hidden", native.get("hidden", soak.get("hidden"))),
        _collect_underrun_bucket("matrixOpen", phases.get("matrixOpen")),
        _collect_underrun_bucket("matrixReuse", phases.get("matrixReuse")),
        _collect_underrun_bucket("matrixPreopen", phases.get("matrixPreopen")),
        _collect_underrun_bucket("matrixRenew", phases.get("matrixRenew")),
    ]
    present = [bucket for bucket in buckets if bucket["status"] == "ok"]
    if not present:
        return {
            "title": "播放 Underrun",
            "status": "missing",
            "observedSamples": 0,
            "totalAcrossBuckets": None,
            "maxObserved": None,
            "buckets": buckets,
            "note": "未在任何阶段样本中找到 underruns 字段",
        }

    total_across = sum(bucket["total"] for bucket in present if bucket["total"] is not None)
    max_observed = max(bucket["max"] for bucket in present if bucket["max"] is not None)
    observed_samples = sum(bucket["sampleCount"] for bucket in present)
    return {
        "title": "播放 Underrun",
        "status": "ok",
        "observedSamples": observed_samples,
        "totalAcrossBuckets": total_across,
        "maxObserved": max_observed,
        "buckets": buckets,
        "note": None,
    }


def _compare_fields(
    current_meta: dict[str, Any],
    baseline_meta: dict[str, Any],
    fields: list[tuple[str, str]],
) -> list[str]:
    reasons = []
    for key, label in fields:
        cur_val = current_meta.get(key)
        base_val = baseline_meta.get(key)
        if cur_val != base_val:
            reasons.append(f"{label}不一致（当前={cur_val!r}，基线={base_val!r}）")
    return reasons


def _check_comparability(
    current_meta: dict[str, Any],
    baseline_meta: dict[str, Any],
) -> dict[str, Any]:
    global_fields = [
        ("build", "构建类型"),
        ("format", "音频格式"),
        ("sampleRateHz", "采样率"),
        ("audioIpc", "音频 IPC 传输"),
        ("webviewVersion", "WebView2 版本"),
        ("mediaSha256", "测试音频摘要"),
        ("output", "输出设备参数"),
        ("system", "操作系统"),
        ("cpu", "CPU 型号"),
        ("logicalCores", "逻辑核心数"),
    ]
    global_reasons = _compare_fields(current_meta, baseline_meta, global_fields)
    if current_meta.get("error") or baseline_meta.get("error"):
        global_reasons.append("存在未完成的基准运行")
    for key, label in global_fields:
        if current_meta.get(key) is None and baseline_meta.get(key) is None:
            global_reasons.append(f"双方均缺少{label}")

    domain_specs = {
        "webview2TailLatency": [
            ("sourceDelayMs", "音源等待延迟"),
            ("preopen", "设备预开"),
            ("preopenDelayMs", "延后预开延迟"),
        ],
        "coldStartStages": [
            ("scanTracks", "冷启动扫描曲目数"),
            ("sourceDelayMs", "音源等待延迟"),
            ("preopen", "设备预开"),
            ("preopenDelayMs", "延后预开延迟"),
        ],
        "wasapiInit": [
            ("sourceDelayMs", "音源等待延迟"),
            ("preopen", "设备预开"),
            ("preopenDelayMs", "延后预开延迟"),
            ("deviceMatrix", "设备矩阵开关"),
            ("idleGapMs", "设备矩阵空闲间隔"),
        ],
        "steadyCpu": [
            ("longMediaSha256", "持续播放素材摘要"),
            ("steadySeconds", "持续播放时长配置"),
            ("steadyProfile", "持续播放调度配置"),
            ("profileRender", "渲染周期采样开关"),
        ],
        "underruns": [
            ("steadySeconds", "持续播放时长配置"),
            ("steadyProfile", "持续播放调度配置"),
            ("soakSeconds", "浸泡时长配置"),
            ("deviceMatrix", "设备矩阵开关"),
        ],
    }

    domains = {}
    for domain, extra_fields in domain_specs.items():
        reasons = [*global_reasons, *_compare_fields(current_meta, baseline_meta, extra_fields)]
        domains[domain] = {
            "comparable": len(reasons) == 0,
            "status": "comparable" if not reasons else "incomparable",
            "reasons": reasons,
        }

    return {
        "comparable": len(global_reasons) == 0,
        "status": "comparable" if not global_reasons else "incomparable",
        "globalReasons": global_reasons,
        "domains": domains,
    }


def _diff_number(current: float | None, baseline: float | None) -> dict[str, Any]:
    if not _is_number(current) and not _is_number(baseline):
        return {"current": None, "baseline": None, "delta": None, "deltaPct": None, "status": "missing_in_both"}
    if not _is_number(current):
        return {"current": None, "baseline": _round_num(baseline), "delta": None, "deltaPct": None, "status": "missing_in_current"}
    if not _is_number(baseline):
        return {"current": _round_num(current), "baseline": None, "delta": None, "deltaPct": None, "status": "missing_in_baseline"}
    delta = _round_num(current - baseline)
    delta_pct = _round_num(((current - baseline) / baseline) * 100, 2) if baseline != 0 else None
    return {
        "current": _round_num(current),
        "baseline": _round_num(baseline),
        "delta": delta,
        "deltaPct": delta_pct,
        "status": "comparable",
    }


def _compare_metric_lists(
    current_metrics: list[dict[str, Any]],
    baseline_metrics: list[dict[str, Any]],
    domain_comp: dict[str, Any],
) -> list[dict[str, Any]]:
    base_map = {(item["phase"], item["metric"]): item for item in baseline_metrics}
    rows = []
    for cur in current_metrics:
        base = base_map.get((cur["phase"], cur["metric"]))
        median_diff = _diff_number(cur.get("median"), base.get("median") if base else None)
        p95_diff = _diff_number(cur.get("p95"), base.get("p95") if base else None)
        if not domain_comp["comparable"]:
            comp_status = "incomparable"
        elif base and "insufficient_samples" in (cur["status"], base["status"]):
            comp_status = "insufficient_samples"
        else:
            comp_status = p95_diff["status"] if p95_diff["status"] != "comparable" else median_diff["status"]
        if comp_status in ("incomparable", "insufficient_samples"):
            for diff in (median_diff, p95_diff):
                diff.update(status=comp_status, delta=None, deltaPct=None)
        rows.append({
            "label": cur["label"],
            "phase": cur["phase"],
            "metric": cur["metric"],
            "unit": cur["unit"],
            "currentStatus": cur["status"],
            "baselineStatus": base["status"] if base else "missing",
            "comparisonStatus": comp_status,
            "reasons": domain_comp["reasons"] if not domain_comp["comparable"] else [],
            "median": median_diff,
            "p95": p95_diff,
        })
    return rows


def build_continuous_report(
    current_raw: dict[str, Any],
    *,
    baseline_raw: dict[str, Any] | None = None,
    current_path: str | None = None,
    baseline_path: str | None = None,
    thresholds: dict[str, Any] | None = None,
    preserve_raw: bool = True,
) -> dict[str, Any]:
    """构建 Phase 5 Windows 基准持续报告结构化对象。"""
    active_thresholds = {**DEFAULT_THRESHOLDS, **(thresholds or {})}
    current_native = current_raw.get("native") if isinstance(current_raw.get("native"), dict) else {}
    current_meta = _extract_metadata(current_raw, current_path)

    domains = {
        "webview2TailLatency": _extract_webview2_tail_latency(current_native, active_thresholds),
        "coldStartStages": _extract_cold_start_stages(current_native, active_thresholds),
        "wasapiInit": _extract_wasapi_init(current_native, active_thresholds),
        "steadyCpu": _extract_steady_cpu(current_raw, active_thresholds),
        "underruns": _extract_underruns(current_raw),
    }

    baseline_section: dict[str, Any] = {
        "status": "no_baseline",
        "metadata": None,
        "comparability": None,
        "domains": None,
    }

    if baseline_raw is not None:
        baseline_native = baseline_raw.get("native") if isinstance(baseline_raw.get("native"), dict) else {}
        baseline_meta = _extract_metadata(baseline_raw, baseline_path)
        baseline_domains = {
            "webview2TailLatency": _extract_webview2_tail_latency(baseline_native, active_thresholds),
            "coldStartStages": _extract_cold_start_stages(baseline_native, active_thresholds),
            "wasapiInit": _extract_wasapi_init(baseline_native, active_thresholds),
            "steadyCpu": _extract_steady_cpu(baseline_raw, active_thresholds),
            "underruns": _extract_underruns(baseline_raw),
        }
        comparability = _check_comparability(current_meta, baseline_meta)

        steady_comp = comparability["domains"]["steadyCpu"]
        if "insufficient_samples" in (domains["steadyCpu"]["status"], baseline_domains["steadyCpu"]["status"]):
            steady_comp.update(comparable=False, status="insufficient_samples")
            steady_comp["reasons"].append("持续播放时长不足")
        steady_main = _diff_number(domains["steadyCpu"]["nativeMainPct"], baseline_domains["steadyCpu"]["nativeMainPct"])
        steady_tree = _diff_number(domains["steadyCpu"]["nativeTreePct"], baseline_domains["steadyCpu"]["nativeTreePct"])
        if not steady_comp["comparable"]:
            for diff_item in (steady_main, steady_tree):
                diff_item.update(status=steady_comp["status"], delta=None, deltaPct=None)

        underrun_comp = comparability["domains"]["underruns"]
        underrun_total = _diff_number(
            domains["underruns"]["totalAcrossBuckets"],
            baseline_domains["underruns"]["totalAcrossBuckets"],
        )
        underrun_max = _diff_number(
            domains["underruns"]["maxObserved"],
            baseline_domains["underruns"]["maxObserved"],
        )
        if not underrun_comp["comparable"]:
            for diff_item in (underrun_total, underrun_max):
                diff_item.update(status="incomparable", delta=None, deltaPct=None)

        baseline_section = {
            "status": comparability["status"],
            "metadata": baseline_meta,
            "comparability": comparability,
            "domains": {
                "webview2TailLatency": _compare_metric_lists(
                    domains["webview2TailLatency"]["metrics"],
                    baseline_domains["webview2TailLatency"]["metrics"],
                    comparability["domains"]["webview2TailLatency"],
                ),
                "coldStartStages": _compare_metric_lists(
                    domains["coldStartStages"]["metrics"],
                    baseline_domains["coldStartStages"]["metrics"],
                    comparability["domains"]["coldStartStages"],
                ),
                "wasapiInit": _compare_metric_lists(
                    domains["wasapiInit"]["metrics"],
                    baseline_domains["wasapiInit"]["metrics"],
                    comparability["domains"]["wasapiInit"],
                ),
                "steadyCpu": {
                    "comparisonStatus": steady_tree["status"],
                    "reasons": steady_comp["reasons"] if not steady_comp["comparable"] else [],
                    "nativeMainPct": steady_main,
                    "nativeTreePct": steady_tree,
                },
                "underruns": {
                    "comparisonStatus": "incomparable" if not underrun_comp["comparable"] else underrun_total["status"],
                    "reasons": underrun_comp["reasons"] if not underrun_comp["comparable"] else [],
                    "totalAcrossBuckets": underrun_total,
                    "maxObserved": underrun_max,
                },
            },
        }

    report: dict[str, Any] = {
        "schemaVersion": REPORT_SCHEMA_VERSION,
        "generatedAt": datetime.now().astimezone().isoformat(timespec="seconds"),
        "thresholds": active_thresholds,
        "metadata": current_meta,
        "domains": domains,
        "baseline": baseline_section,
    }
    if preserve_raw:
        report["rawData"] = {
            "current": current_raw,
            "baseline": baseline_raw,
        }
    return report


def _fmt_num(value: float | None, unit: str = "") -> str:
    if value is None:
        return "缺失"
    suffix = f" {unit}" if unit else ""
    if unit == "us":
        return f"{value:.3f} us ({value / 1000:.3f} ms)"
    return f"{value:.3f}{suffix}"


def _fmt_delta(diff: dict[str, Any] | None, unit: str = "", comparable: bool = True) -> str:
    if diff is None:
        return "-"
    if not comparable:
        base_text = _fmt_num(diff.get("baseline"), unit)
        return f"不可比（基线: {base_text}）"
    status = diff.get("status")
    if status != "comparable":
        return STATUS_LABELS.get(status, str(status))
    delta = diff.get("delta")
    pct = diff.get("deltaPct")
    sign = "+" if delta > 0 else ""
    pct_str = f" ({sign}{pct:.2f}%)" if pct is not None else ""
    # 架构文档 11.2 的复测线仅用于同条件、样本充足的耗时与资源数据。
    retest = "，需复测" if (pct is not None and pct >= 10) or (pct is None and delta > 0) else ""
    return f"{sign}{delta:.3f} {unit}{pct_str}{retest}".strip()


def _render_metric_table(
    metrics: list[dict[str, Any]],
    comparisons: list[dict[str, Any]] | None,
    domain_comp: dict[str, Any] | None,
) -> list[str]:
    comp_map = {(item["phase"], item["metric"]): item for item in comparisons} if comparisons else {}
    has_baseline = comparisons is not None
    lines = []
    if has_baseline:
        lines.append("| 指标 | 状态 | 样本数 | 中位数 | P95 | 基线对照 (P95) | 备注 |")
        lines.append("| --- | --- | ---: | ---: | ---: | --- | --- |")
    else:
        lines.append("| 指标 | 状态 | 样本数 | 中位数 | P95 | 备注 |")
        lines.append("| --- | --- | ---: | ---: | ---: | --- |")

    for item in metrics:
        status_text = STATUS_LABELS.get(item["status"], item["status"])
        sample_text = str(item["sampleCount"]) if item["sampleCount"] is not None else "未知"
        median_text = _fmt_num(item["median"], item["unit"])
        p95_text = _fmt_num(item["p95"], item["unit"])
        note_text = item.get("note") or "-"
        if has_baseline:
            comp = comp_map.get((item["phase"], item["metric"]))
            comparable = bool(domain_comp and domain_comp.get("comparable"))
            delta_text = _fmt_delta(comp["p95"] if comp else None, item["unit"], comparable=comparable)
            lines.append(
                f"| {item['label']} (`{item['metric']}`) | {status_text} | {sample_text} | {median_text} | {p95_text} | {delta_text} | {note_text} |"
            )
        else:
            lines.append(
                f"| {item['label']} (`{item['metric']}`) | {status_text} | {sample_text} | {median_text} | {p95_text} | {note_text} |"
            )
    return lines


def render_markdown(report: dict[str, Any]) -> str:
    """将持续报告结构化对象渲染为可读的简体中文 Markdown 报告。"""
    meta = report["metadata"]
    domains = report["domains"]
    baseline = report["baseline"]
    has_baseline = baseline["status"] != "no_baseline"
    comp_domains = baseline["comparability"]["domains"] if has_baseline else {}
    base_domains = baseline["domains"] if has_baseline else {}

    lines = [
        "# Windows 音频基准持续报告",
        "",
        "## 1. 运行概览与环境",
        "",
        f"- 生成时间：`{report['generatedAt']}`",
        f"- 原始结果：`{meta.get('sourcePath') or '内存对象'}`",
        f"- Git Head：`{meta.get('gitHead') or '缺失'}` | 构建：`{meta.get('build') or '缺失'}` | 格式：`{meta.get('format') or '缺失'}` @ `{meta.get('sampleRateHz') or '缺失'} Hz`",
        f"- 音频 IPC：`{meta.get('audioIpc') or '缺失'}` | WebView2：`{meta.get('webviewVersion') or '缺失'}`",
        f"- 硬件/系统：`{meta.get('system') or '缺失'}` | CPU：`{meta.get('cpu') or '缺失'}` ({meta.get('logicalCores') or '缺失'} 逻辑核)",
    ]
    if meta.get("error"):
        lines.append(f"- 运行异常：`{meta['error']}`")

    if has_baseline:
        base_meta = baseline["metadata"]
        comp = baseline["comparability"]
        lines.extend([
            "",
            "## 2. 显式基线对照与可比性",
            "",
            f"- 基线来源：`{base_meta.get('sourcePath') or '内存对象'}` (Git Head: `{base_meta.get('gitHead') or '缺失'}`)",
            f"- 全局可比性：**{STATUS_LABELS.get(comp['status'], comp['status'])}**",
        ])
        if comp["globalReasons"]:
            for reason in comp["globalReasons"]:
                lines.append(f"  - 不可比原因：{reason}")
    else:
        lines.extend([
            "",
            "## 2. 显式基线对照与可比性",
            "",
            "- 状态：**无基线**（未传入 `--baseline`，仅输出本轮指标并保留原始数据）",
        ])

    wv = domains["webview2TailLatency"]
    lines.extend([
        "",
        f"## 3. {wv['title']}（{STATUS_LABELS.get(wv['status'], wv['status'])}）",
        "",
    ])
    for note in wv.get("notes", []):
        lines.append(f"- 提示：{note}")
    if has_baseline and not comp_domains["webview2TailLatency"]["comparable"]:
        lines.append(f"- 基线对照状态：**不可比**（{'；'.join(comp_domains['webview2TailLatency']['reasons'])}）")
    lines.extend(_render_metric_table(
        wv["metrics"],
        base_domains.get("webview2TailLatency") if has_baseline else None,
        comp_domains.get("webview2TailLatency") if has_baseline else None,
    ))

    cold = domains["coldStartStages"]
    lines.extend([
        "",
        f"## 4. {cold['title']}（{STATUS_LABELS.get(cold['status'], cold['status'])}，轮数={cold['coldRuns']}）",
        "",
    ])
    if has_baseline and not comp_domains["coldStartStages"]["comparable"]:
        lines.append(f"- 基线对照状态：**不可比**（{'；'.join(comp_domains['coldStartStages']['reasons'])}）")
    lines.extend(_render_metric_table(
        cold["metrics"],
        base_domains.get("coldStartStages") if has_baseline else None,
        comp_domains.get("coldStartStages") if has_baseline else None,
    ))

    wasapi = domains["wasapiInit"]
    lines.extend([
        "",
        f"## 5. {wasapi['title']}（{STATUS_LABELS.get(wasapi['status'], wasapi['status'])}）",
        "",
    ])
    if has_baseline and not comp_domains["wasapiInit"]["comparable"]:
        lines.append(f"- 基线对照状态：**不可比**（{'；'.join(comp_domains['wasapiInit']['reasons'])}）")
    lines.extend(_render_metric_table(
        wasapi["metrics"],
        base_domains.get("wasapiInit") if has_baseline else None,
        comp_domains.get("wasapiInit") if has_baseline else None,
    ))

    cpu = domains["steadyCpu"]
    lines.extend([
        "",
        f"## 6. {cpu['title']}（{STATUS_LABELS.get(cpu['status'], cpu['status'])}）",
        "",
        f"- 持续时长：`{_fmt_num(cpu['elapsedSeconds'], 's')}`（最小阈值 `{cpu['minSteadySeconds']:.1f} s`）",
        f"- 原生主进程单核 CPU：`{_fmt_num(cpu['nativeMainPct'], '%')}` | 进程树单核 CPU：`{_fmt_num(cpu['nativeTreePct'], '%')}`",
    ])
    if cpu["htmlMainPct"] is not None or cpu["htmlTreePct"] is not None:
        lines.append(f"- HTML 对照单核 CPU：主进程 `{_fmt_num(cpu['htmlMainPct'], '%')}` | 进程树 `{_fmt_num(cpu['htmlTreePct'], '%')}`")
    if cpu.get("note"):
        lines.append(f"- 备注：{cpu['note']}")
    if has_baseline:
        cpu_comp = base_domains["steadyCpu"]
        comparable = comp_domains["steadyCpu"]["comparable"]
        lines.append(
            f"- 基线对照：主进程 {_fmt_delta(cpu_comp['nativeMainPct'], '%', comparable=comparable)} | "
            f"进程树 {_fmt_delta(cpu_comp['nativeTreePct'], '%', comparable=comparable)}"
        )
        if not comparable:
            lines.append(f"  - 不可比原因：{'；'.join(cpu_comp['reasons'])}")
    if cpu["topThreadsMs"]:
        top_str = "，".join(f"`{item['thread']}`={item['cpuMs']} ms" for item in cpu["topThreadsMs"])
        lines.append(f"- 主要线程 CPU 耗时：{top_str}")

    underruns = domains["underruns"]
    lines.extend([
        "",
        f"## 7. {underruns['title']}（{STATUS_LABELS.get(underruns['status'], underruns['status'])}）",
        "",
        f"- 观测样本数：`{underruns['observedSamples']}` | 总计：`{underruns['totalAcrossBuckets'] if underruns['totalAcrossBuckets'] is not None else '缺失'}` | 单样本最大：`{underruns['maxObserved'] if underruns['maxObserved'] is not None else '缺失'}`",
    ])
    if underruns.get("note"):
        lines.append(f"- 备注：{underruns['note']}")
    if has_baseline:
        ur_comp = base_domains["underruns"]
        comparable = comp_domains["underruns"]["comparable"]
        lines.append(
            f"- 基线对照：总计 {_fmt_delta(ur_comp['totalAcrossBuckets'], '', comparable=comparable)} | "
            f"单样本最大 {_fmt_delta(ur_comp['maxObserved'], '', comparable=comparable)}"
        )
        if not comparable:
            lines.append(f"  - 不可比原因：{'；'.join(ur_comp['reasons'])}")

    lines.extend([
        "",
        "| 阶段 | 状态 | 样本数 | 合计 | 最大值 |",
        "| --- | --- | ---: | ---: | ---: |",
    ])
    for bucket in underruns["buckets"]:
        lines.append(
            f"| `{bucket['bucket']}` | {STATUS_LABELS.get(bucket['status'], bucket['status'])} | "
            f"{bucket['sampleCount']} | {bucket['total'] if bucket['total'] is not None else '缺失'} | "
            f"{bucket['max'] if bucket['max'] is not None else '缺失'} |"
        )
    lines.append("")
    return "\n".join(lines)


def load_json(path: Path) -> dict[str, Any]:
    with path.open("r", encoding="utf-8") as stream:
        data = json.load(stream)
    if not isinstance(data, dict):
        raise ValueError(f"JSON 根节点必须是对象：{path}")
    return data


def default_report_paths(output_json: Path) -> tuple[Path, Path]:
    """根据原始 --output 路径推导伴生的持续报告 Markdown 与 JSON 路径。"""
    return output_json.with_suffix(".report.md"), output_json.with_suffix(".report.json")


def write_continuous_report(
    current_raw: dict[str, Any],
    *,
    current_path: Path | None = None,
    baseline_path: Path | None = None,
    markdown_path: Path | None = None,
    json_path: Path | None = None,
    thresholds: dict[str, Any] | None = None,
) -> dict[str, Any]:
    """生成并写出持续报告（Markdown 与结构化 JSON），保留原始数据。"""
    inputs = {p.resolve() for p in (current_path, baseline_path) if p is not None}
    outputs = [p.resolve() for p in (markdown_path, json_path) if p is not None]
    if inputs.intersection(outputs) or len(set(outputs)) != len(outputs):
        raise ValueError("报告输出路径须与原始样本、基线及其他报告路径分开")
    baseline_raw = load_json(baseline_path) if baseline_path else None
    report = build_continuous_report(
        current_raw,
        baseline_raw=baseline_raw,
        current_path=str(current_path) if current_path else None,
        baseline_path=str(baseline_path) if baseline_path else None,
        thresholds=thresholds,
        preserve_raw=False,
    )
    if json_path is not None:
        json_path.parent.mkdir(parents=True, exist_ok=True)
        with json_path.open("w", encoding="utf-8") as out:
            json.dump(report, out, ensure_ascii=False, indent=2)
            out.write("\n")
    if markdown_path is not None:
        markdown_path.parent.mkdir(parents=True, exist_ok=True)
        markdown_path.write_text(render_markdown(report), encoding="utf-8")
    return report


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("input", type=Path, help="本轮基准原始 JSON 文件路径")
    parser.add_argument("--baseline", type=Path, help="可选：显式可比基线 JSON 文件路径")
    parser.add_argument("--markdown", type=Path, help="可选：Markdown 报告输出路径（默认伴生在输入同目录）")
    parser.add_argument("--json", type=Path, dest="json_output", help="可选：结构化报告 JSON 输出路径")
    parser.add_argument("--min-switch-samples", type=int, default=DEFAULT_THRESHOLDS["minSwitchSamples"])
    parser.add_argument("--min-reopen-samples", type=int, default=DEFAULT_THRESHOLDS["minReopenSamples"])
    parser.add_argument("--min-cold-runs", type=int, default=DEFAULT_THRESHOLDS["minColdRuns"])
    parser.add_argument("--min-steady-seconds", type=float, default=DEFAULT_THRESHOLDS["minSteadySeconds"])
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    current_raw = load_json(args.input)
    default_md, default_json = default_report_paths(args.input)
    md_path = args.markdown if args.markdown is not None else default_md
    json_path = args.json_output if args.json_output is not None else default_json
    thresholds = {
        "minSwitchSamples": args.min_switch_samples,
        "minReopenSamples": args.min_reopen_samples,
        "minColdRuns": args.min_cold_runs,
        "minSteadySeconds": args.min_steady_seconds,
    }
    write_continuous_report(
        current_raw,
        current_path=args.input,
        baseline_path=args.baseline,
        markdown_path=md_path,
        json_path=json_path,
        thresholds=thresholds,
    )
    print(f"已生成持续报告: {md_path} | {json_path}", flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
