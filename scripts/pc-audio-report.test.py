"""Phase 5 Windows 音频基准持续报告离线回归测试（不依赖历史归档路径，不执行真实基准）。"""

from __future__ import annotations

import importlib.util
import json
import tempfile
import unittest
from pathlib import Path

SCRIPTS_DIR = Path(__file__).resolve().parent


def _load_module(name: str, filename: str):
    path = SCRIPTS_DIR / filename
    spec = importlib.util.spec_from_file_location(name, path)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


report_mod = _load_module("pc_audio_report_test_target", "pc-audio-report.py")
bench_mod = _load_module("pc_audio_bench_test_target", "pc-audio-benchmark.py")


def _make_full_payload(
    *,
    git_head: str = "aaaa1111",
    build: str = "audio-benchmark/release",
    audio_ipc: str = "message",
    sample_rate: int = 48000,
    switch_count: int = 30,
    cold_count: int = 30,
    steady_seconds: float = 30.0,
    base_latency: float = 1.0,
    cpu_tree: float = 1.4,
    underrun_steady: int = 0,
) -> dict:
    switch_rows = [
        {
            "prepareToFetchMs": 0.12 * base_latency + idx * 0.01,
            "prepareFetchMs": 0.85 * base_latency + idx * 0.05,
            "prepareCallbackMs": 0.31 * base_latency + idx * 0.02,
            "prepareBridgeMs": 0.92 * base_latency + idx * 0.03,
            "prepareRoundTripMs": 1.35 * base_latency + idx * 0.05,
            "startToFetchMs": 0.11 * base_latency + idx * 0.01,
            "startFetchMs": 0.72 * base_latency + idx * 0.04,
            "startCallbackMs": 0.28 * base_latency + idx * 0.02,
            "startBridgeMs": 0.81 * base_latency + idx * 0.03,
            "startRoundTripMs": 1.18 * base_latency + idx * 0.04,
            "underruns": 0,
        }
        for idx in range(switch_count)
    ]
    reopen_rows = [
        {
            "initializeUs": 4200.0 * base_latency + idx * 100.0,
            "recheckUs": 180.0 * base_latency + idx * 10.0,
            "underruns": 0,
        }
        for idx in range(30)
    ]
    cold_rows = [
        {
            "launchToDocumentMs": 180.0 * base_latency + idx * 5.0,
            "documentToScriptMs": 22.0 * base_latency + idx * 2.0,
            "scriptToFirstReportMs": 95.0 * base_latency + idx * 4.0,
            "launchToFirstPhaseReportMs": 297.0 * base_latency + idx * 11.0,
            "readyMs": 18.0 * base_latency + idx,
            "startMs": 24.0 * base_latency + idx,
            "intentMs": 24.5 * base_latency + idx,
            "clockMs": 31.0 * base_latency + idx,
            "initializeUs": 5100.0 * base_latency + idx * 120.0,
            "underruns": 0,
        }
        for idx in range(cold_count)
    ]
    return {
        "started": "2026-12-18T12:00:00+08:00",
        "gitHead": git_head,
        "build": build,
        "exeSha256": "deadbeef",
        "mediaSha256": "short-wav",
        "longMediaSha256": "long-wav",
        "format": "wav",
        "sampleRateHz": sample_rate,
        "sourceDelayMs": 0,
        "preopen": False,
        "preopenDelayMs": 0,
        "soakSeconds": 0,
        "steadySeconds": int(steady_seconds),
        "steadyProfile": "plain",
        "deviceMatrix": False,
        "idleGapMs": 0,
        "profileRender": False,
        "scanTracks": 2,
        "system": "Windows-11-10.0.26100",
        "cpu": "AMD64 Family 25",
        "logicalCores": 16,
        "ramBytes": 34359738368,
        "html": {
            "steadyCpuPctOneCore": {"main": 0.4, "tree": 3.2, "elapsedSeconds": steady_seconds},
        },
        "native": {
            "audioIpc": audio_ipc,
            "webviewVersion": "131.0.2903.112",
            "switchFetchMatched": {"prepare": True, "start": True},
            "output": {
                "actualDeviceName": "Speakers (Realtek)",
                "sampleRateHz": sample_rate,
                "bitDepth": 32,
                "channels": 2,
                "backend": "wasapi",
                "mode": "shared",
            },
            "phases": {
                "reopen": reopen_rows,
                "measured": [{"underruns": 0}],
                "switch": switch_rows,
            },
            "coldStarts": cold_rows,
            "steady": [{"elapsedMs": 5000, "positionMs": 5000, "underruns": underrun_steady}],
            "steadyCpuPctOneCore": {
                "main": 0.85,
                "tree": cpu_tree,
                "elapsedSeconds": steady_seconds,
            },
            "steadyThreadCpuMs": {
                "wasapi-render": 112.5,
                "audio-decode": 48.2,
            },
        },
    }


class TestPcAudioReport(unittest.TestCase):
    def test_full_schema_and_comparable_baseline(self):
        baseline = _make_full_payload(git_head="base0001", base_latency=1.0, cpu_tree=1.5, underrun_steady=0)
        current = _make_full_payload(git_head="curr0002", base_latency=1.2, cpu_tree=1.2, underrun_steady=1)

        report = report_mod.build_continuous_report(
            current,
            baseline_raw=baseline,
            current_path="curr.json",
            baseline_path="base.json",
        )

        self.assertEqual(report["schemaVersion"], report_mod.REPORT_SCHEMA_VERSION)
        self.assertEqual(report["baseline"]["status"], "comparable")
        self.assertTrue(report["baseline"]["comparability"]["comparable"])
        self.assertEqual(report["domains"]["webview2TailLatency"]["status"], "ok")
        self.assertEqual(report["domains"]["coldStartStages"]["status"], "ok")
        self.assertEqual(report["domains"]["wasapiInit"]["status"], "ok")
        self.assertEqual(report["domains"]["steadyCpu"]["status"], "ok")
        self.assertEqual(report["domains"]["underruns"]["status"], "ok")
        self.assertEqual(report["domains"]["underruns"]["totalAcrossBuckets"], 1)
        self.assertEqual(report["baseline"]["domains"]["steadyCpu"]["nativeTreePct"]["delta"], -0.3)
        self.assertEqual(report["rawData"]["current"], current)
        self.assertEqual(report["rawData"]["baseline"], baseline)

        markdown = report_mod.render_markdown(report)
        self.assertIn("需复测", markdown)
        self.assertIn("样本充足", markdown)
        self.assertIn("# Windows 音频基准持续报告", markdown)
        self.assertIn("WebView2 请求/回调尾延迟", markdown)
        self.assertIn("独立进程冷启动分段", markdown)
        self.assertIn("WASAPI 初始化", markdown)
        self.assertIn("持续播放 CPU", markdown)
        self.assertIn("播放 Underrun", markdown)
        self.assertIn("可比", markdown)

    def test_legacy_schema_missing_and_insufficient_samples(self):
        legacy = {
            "started": "2026-10-01T10:00:00+08:00",
            "gitHead": "old0000",
            "build": "audio-benchmark/release",
            "format": "wav",
            "sampleRateHz": 48000,
            "native": {
                "phases": {
                    "switch": [
                        {"prepareRoundTripMs": 2.0, "startRoundTripMs": 1.8},
                        {"prepareRoundTripMs": 2.4, "startRoundTripMs": 2.1},
                    ],
                },
                "summary": {
                    "reopen": {"initializeUs": {"median": 4500.0, "p95": 5200.0}},
                },
            },
        }
        report = report_mod.build_continuous_report(legacy)
        self.assertEqual(report["baseline"]["status"], "no_baseline")
        self.assertEqual(report["domains"]["webview2TailLatency"]["status"], "insufficient_samples")
        self.assertEqual(report["domains"]["coldStartStages"]["status"], "missing")
        self.assertEqual(report["domains"]["wasapiInit"]["status"], "insufficient_samples")
        self.assertEqual(report["domains"]["steadyCpu"]["status"], "missing")
        self.assertEqual(report["domains"]["underruns"]["status"], "missing")
        self.assertEqual(report["rawData"]["current"], legacy)

        markdown = report_mod.render_markdown(report)
        self.assertIn("样本不足", markdown)
        self.assertIn("指标缺失", markdown)
        self.assertIn("无基线", markdown)

    def test_short_runs_do_not_publish_deltas(self):
        report = report_mod.build_continuous_report(
            _make_full_payload(switch_count=2, steady_seconds=1),
            baseline_raw=_make_full_payload(),
        )
        domains = report["baseline"]["domains"]
        self.assertIsNone(domains["steadyCpu"]["nativeTreePct"]["delta"])
        row = domains["webview2TailLatency"][0]
        self.assertEqual(row["comparisonStatus"], "insufficient_samples")
        self.assertIsNone(row["p95"]["deltaPct"])
        self.assertIn("样本不足", report_mod.render_markdown(report))

    def test_incomparable_baseline_blocks_delta(self):
        baseline = _make_full_payload(audio_ipc="standard", sample_rate=48000)
        current = _make_full_payload(audio_ipc="message", sample_rate=44100)

        report = report_mod.build_continuous_report(current, baseline_raw=baseline)
        self.assertEqual(report["baseline"]["status"], "incomparable")
        self.assertFalse(report["baseline"]["comparability"]["comparable"])
        self.assertTrue(len(report["baseline"]["comparability"]["globalReasons"]) >= 2)

        wv_row = report["baseline"]["domains"]["webview2TailLatency"][0]
        self.assertEqual(wv_row["comparisonStatus"], "incomparable")
        self.assertIsNone(wv_row["p95"]["delta"])
        self.assertIsNone(report["baseline"]["domains"]["steadyCpu"]["nativeTreePct"]["delta"])

        markdown = report_mod.render_markdown(report)
        self.assertIn("不可比", markdown)

    def test_cumulative_counters_and_webview_versions(self):
        current = _make_full_payload()
        native = current["native"]
        native["steady"] = [{"underruns": count} for count in (0, 1, 1, 2)]
        native["visible"] = [{"underruns": count} for count in (1, 1)]
        native["hidden"] = [{"underruns": 2}]
        native["webviewVersion"] = "other"
        report = report_mod.build_continuous_report(current, baseline_raw=_make_full_payload())
        self.assertEqual(report["domains"]["underruns"]["totalAcrossBuckets"], 5)
        self.assertEqual(report["baseline"]["status"], "incomparable")

    def test_cli_and_benchmark_emit_compatibility(self):
        with tempfile.TemporaryDirectory(prefix="ypm-report-test-") as tmp:
            root = Path(tmp)
            base_path = root / "baseline.json"
            curr_path = root / "current.v2.json"
            base_path.write_text(json.dumps(_make_full_payload(git_head="b1")), encoding="utf-8")
            curr_payload = _make_full_payload(git_head="c2")
            curr_path.write_text(json.dumps(curr_payload), encoding="utf-8")

            rc = report_mod.main([str(curr_path), "--baseline", str(base_path)])
            self.assertEqual(rc, 0)
            md_path, json_path = report_mod.default_report_paths(curr_path)
            self.assertTrue(md_path.is_file())
            self.assertTrue(json_path.is_file())
            saved = json.loads(json_path.read_text(encoding="utf-8"))
            self.assertEqual(json_path.name, "current.v2.report.json")
            self.assertEqual(saved["metadata"]["gitHead"], "c2")
            self.assertEqual(saved["baseline"]["metadata"]["gitHead"], "b1")
            self.assertNotIn("rawData", saved)
            with self.assertRaises(ValueError):
                report_mod.main([str(curr_path), "--json", str(curr_path)])
            self.assertEqual(json.loads(curr_path.read_text(encoding="utf-8")), curr_payload)

            # 验证 pc-audio-benchmark.py 兼容现有 --release-dir / --output 及新增报告参数
            out_path = root / "round-output.json"
            parser = bench_mod.build_parser()
            args = parser.parse_args([
                "--release-dir", str(root),
                "--output", str(out_path),
                "--baseline", str(base_path),
            ])
            self.assertEqual(args.release_dir, root)
            self.assertEqual(args.output, out_path)
            self.assertEqual(args.baseline, base_path)
            emitted = bench_mod.emit_continuous_report(args, curr_payload)
            self.assertIsNotNone(emitted)
            self.assertTrue(emitted[0].is_file())
            self.assertTrue(emitted[1].is_file())

            no_report_args = parser.parse_args(["--output", str(out_path), "--no-report"])
            self.assertIsNone(bench_mod.emit_continuous_report(no_report_args, curr_payload))


if __name__ == "__main__":
    unittest.main()
