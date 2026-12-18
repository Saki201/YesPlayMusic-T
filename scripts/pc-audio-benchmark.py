"""Windows 播放槽基准。使用隔离的便携目录和全零 PCM，不修改系统音量。"""

import argparse
import ctypes
import hashlib
import importlib.util
import json
import math
import os
import platform
import secrets
import shutil
import socket
import statistics
import subprocess
import tempfile
import threading
import time
import wave
from datetime import datetime
from http.client import HTTPConnection
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import psutil

ROOT = Path(__file__).resolve().parents[1]
CODECS = {"wav": "pcm_s16le", "mp3": "libmp3lame", "m4a": "aac", "flac": "flac"}
HOST = "127.0.0.1"
PORT = 20201
MEASURED_PHASES = ("reopen", "measured", "switch", "steady")


def bundle(session):
    code = """
    import {build} from 'vite';
    import {resolve} from 'node:path';
    import vue from '@vitejs/plugin-vue';
    const session = process.argv[1] === 'session';
    const compile = async entry => {
      const result = await build({
        configFile: false,
        logLevel: 'error',
        plugins: [vue()],
        resolve: { alias: { '@': resolve('src') } },
        define: {'process.env.IS_TAURI': 'true', 'process.env.IS_ELECTRON': 'true',
                 'process.env.IS_ANDROID': 'false', 'process.env.NODE_ENV': '"production"',
                 'process.env': '{}'},
        build: {
          write: false,
          rollupOptions: { output: { inlineDynamicImports: true } },
          lib: { entry, formats: ['es'] }
        }
      });
      return [result].flat()[0].output[0].code;
    };
    if (session) {
      const {writeFile} = await import('node:fs/promises');
      for (const [entry, method, name] of [
        ['src/extensions/practicePlugin.js', 'buildPracticePluginZipBytes', 'practice'],
        ['scripts/pc-audio-policy.mjs', 'buildProbe', 'probe']
      ]) {
        const code = await compile(entry);
        const url = 'data:text/javascript;base64,' + Buffer.from(code).toString('base64');
        const plugin = await import(url);
        await writeFile(resolve(process.argv[2], name + '.ypmplugin'), plugin[method](), {flag:'wx'});
      }
    }
    process.stdout.write(await compile(session ? 'scripts/pc-audio-session.mjs' :
                                                'scripts/pc-audio-benchmark.mjs'));
    """
    args = ["session", str(session)] if session else []
    return subprocess.check_output(["node", "--input-type=module", "-e", code, *args], cwd=ROOT)


def fixture(path, seconds, rate):
    source = path.parent.parent / "source.wav"
    with wave.open(str(source), "wb") as wav:
        wav.setparams((2, 2, 48000, 0, "NONE", "PCM"))
        silence = bytes(48000 * 4)
        for _ in range(seconds):
            wav.writeframesraw(silence)
    if path.suffix == ".wav" and rate == 48000:
        source.rename(path)
    else:
        subprocess.run(["ffmpeg", "-v", "error", "-nostdin", "-i", str(source),
                        "-ar", str(rate), "-c:a", CODECS[path.suffix[1:]], str(path)], check=True)
    return digest(path)


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def handler(config, script, state):
    lock = threading.Lock()
    html = (
        '<!doctype html><meta charset="utf-8"><title>PC 音频基准</title>'
        '<p>正在测试临时静音样本，完成后自动关闭。</p>'
        f'<script>window.benchmark={json.dumps(config)}</script>'
        '<script>window.onerror=message=>fetch(window.benchmark.reportUrl,'
        '{method:"POST",body:JSON.stringify({error:String(message)})})</script>'
        '<script type="module" src="/benchmark.js"></script>'
    ).encode()

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, *args):
            pass

        def do_GET(self):
            if config["coldOnly"] and self.path in ("/", "/benchmark.js"):
                with lock:
                    state.setdefault(self.path, time.perf_counter())
            if self.path == "/":
                mime, data = "text/html", html
            elif self.path == "/benchmark.js":
                mime, data = "text/javascript", script
            elif self.path.startswith("/local/lyric?") and config["backend"] == "session":
                # 调试窗口与内置媒体服务器端口不同，和正式应用一样提供同源歌词入口。
                media = HTTPConnection(HOST, 27232, timeout=5)
                try:
                    media.request("GET", self.path)
                    response = media.getresponse()
                    if response.status != 200:
                        return self.send_error(response.status)
                    mime, data = "application/json", response.read()
                finally:
                    media.close()
            else:
                return self.send_error(404)
            self.send_response(200)
            self.send_header("Content-Type", mime)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def do_POST(self):
            try:
                size = int(self.headers.get("Content-Length", 0))
            except ValueError:
                return self.send_error(400)
            if self.path != config["reportUrl"] or not 0 < size <= 1024 * 1024:
                return self.send_error(400)
            body = self.rfile.read(size)
            if len(body) != size:
                return self.send_error(400)
            try:
                message = json.loads(body)
            except ValueError:
                return self.send_error(400)
            # 客户端只上报一个阶段、结果或错误，采集端的时间戳与 CPU 快照由本进程持有。
            if not isinstance(message, dict) or len(message) != 1:
                return self.send_error(400)
            key, value = next(iter(message.items()))
            if key not in ("phase", "result", "error"):
                return self.send_error(400)
            if not isinstance(value, dict if key == "result" else str):
                return self.send_error(400)
            # 在阶段切换的同步请求内取累计 CPU，避免 200 ms 采样跨越短阶段。
            phase = state.get("phase")
            if phase in MEASURED_PHASES or message.get("phase") in MEASURED_PHASES:
                current = cpu_snapshot(self.server.client)
                if phase in MEASURED_PHASES:
                    before = state["cpuStart"]
                    delta = {k: t - before.get(k, 0) for k, t in current.items()}
                    state.setdefault("cpuTotals", {})[phase] = (
                        delta[self.server.client.pid], sum(delta.values()))
                    if phase == "steady":
                        state["steadyElapsed"] = time.perf_counter() - state["steadyStart"]
                        state["threadCpuMs"], state["threadCycles"] = thread_costs(
                            self.server.client, state.pop("threadsStart"))
                if message.get("phase") == "steady":
                    state["steadyStart"] = time.perf_counter()
                    state["threadsStart"] = thread_snapshot(self.server.client)
                state["cpuStart"] = current
            if "result" in message or "error" in message:
                # 客户端收到响应后立即退出，提前记录本次隔离会话的 WebView 子进程。
                state["children"] = self.server.client.children(recursive=True)
            with lock:
                if "result" not in state and "error" not in state:
                    if config["coldOnly"] and message.get("phase") == "first":
                        state.setdefault("firstPhaseAt", time.perf_counter())
                    state[key] = value
            print(config["backend"], message.get("phase", "结束"), flush=True)
            self.send_response(204)
            self.end_headers()

    return Handler


def thread_snapshot(process, *, names=False):
    # 只在窗口边界采集。周期数用于同机负载对照，不按标称频率折算为毫秒。
    kernel = ctypes.windll.kernel32
    kernel.OpenThread.restype = ctypes.c_void_p
    snapshot = {}
    for thread in process.threads():
        key = "unnamed"
        handle = ctypes.c_void_p(kernel.OpenThread(0x0800, False, thread.id))
        cycles = None
        if handle:
            name = ctypes.c_wchar_p()
            try:
                count = ctypes.c_ulonglong()
                if kernel.QueryThreadCycleTime(handle, ctypes.byref(count)):
                    cycles = count.value
                if names and kernel.GetThreadDescription(handle, ctypes.byref(name)) >= 0:
                    key = name.value or key
            finally:
                if name:
                    kernel.LocalFree(name)
                kernel.CloseHandle(handle)
        snapshot[thread.id] = (thread.user_time + thread.system_time, cycles, key)
    return snapshot


def thread_costs(process, before):
    costs, cycles = {}, {}
    for tid, (seconds, count, key) in thread_snapshot(process, names=True).items():
        if tid not in before:
            continue
        previous, start, _ = before[tid]
        if seconds < previous:
            continue
        costs[key] = costs.get(key, 0) + seconds - previous
        if count is not None and start is not None and count >= start:
            cycles[key] = cycles.get(key, 0) + count - start
    return {key: round(value * 1000, 3) for key, value in costs.items()}, cycles


def cpu_snapshot(process):
    snapshot = {}
    for child in [process, *process.children(recursive=True)]:
        try:
            times = child.cpu_times()
            snapshot[child.pid] = times.user + times.system
        except psutil.NoSuchProcess:
            continue
    return snapshot


def resources(process, state, timeout):
    previous = {}
    rows = []
    main = (process.pid, process.create_time())
    start = last = time.perf_counter()
    while process.is_running() and "result" not in state and "error" not in state:
        current = {}
        rss = 0
        for child in [process, *process.children(recursive=True)]:
            try:
                with child.oneshot():
                    if child is process:
                        threads = child.num_threads()
                    times = child.cpu_times()
                    rss += child.memory_info().rss
                    current[(child.pid, child.create_time())] = times.user + times.system
                    if "webviewVersion" not in state and child.name() == "msedgewebview2.exe":
                        state["webviewVersion"] = Path(child.exe()).parent.name
            except psutil.NoSuchProcess:
                continue
        now = time.perf_counter()
        if now - start > timeout:
            raise TimeoutError(f"基准超时，当前阶段 {state.get('phase')}")
        if previous:
            cpu = sum(val - previous.get(key, 0) for key, val in current.items())
            main_cpu = current.get(main, 0) - previous.get(main, 0)
            rows.append([state.get("phase", "boot"), round((now - start) * 1000),
                         round(cpu * 100 / (now - last), 2), rss, len(current),
                         round(main_cpu * 100 / (now - last), 2), threads])
        previous, last = current, now
        time.sleep(1 if state.get("phase") in ("visible", "hidden") else 0.2)
    return rows


def network(path):
    # 只统计走过实际 HTTP 事务的本地音频请求，排除 WebView 缓存直接返回的读取。
    if not path.exists():
        return None
    try:
        log = json.loads(path.read_bytes())
    except ValueError:
        return None
    kinds = log["constants"]["logEventTypes"]
    ids = set()
    transactions = set()
    total = requests = 0
    for event in log["events"]:
        params = event.get("params", {})
        source = event["source"]["id"]
        if params.get("url", "").startswith("http://127.0.0.1:27232/local/audio?"):
            ids.add(source)
        if source in ids:
            if event["type"] == kinds["HTTP_TRANSACTION_SEND_REQUEST_HEADERS"]:
                requests += 1
                transactions.add(source)
            if source in transactions and event["type"] == kinds["URL_REQUEST_JOB_FILTERED_BYTES_READ"]:
                total += params["byte_count"]
    return {"requests": requests, "bodyBytes": total if total or not requests else None}


def summarize(samples):
    metrics = {}
    for key in samples[0]:
        values = sorted(row[key] for row in samples)
        metrics[key] = dict(median=round(statistics.median(values), 3),
                            p95=round(values[math.ceil(len(values) * 0.95) - 1], 3))
    return metrics


def run(client, backend, folder, script, args, cold_only=False):
    if any(p.info["name"] == client.name for p in psutil.process_iter(["name"])):
        raise RuntimeError("已有客户端运行，终止测试以保护当前会话")
    with socket.socket() as probe:
        probe.bind((HOST, 27232))
    home = folder / backend
    data = home / "data"
    data.mkdir(parents=True)
    settings = {"enableGlobalShortcut": False, "closeAppOption": "minimizeToTray"}
    (data / "settings.json").write_text(json.dumps({"settings": settings}))
    exe = shutil.copyfile(client, home / client.name)
    soak_seconds, steady_seconds = (0, 0) if cold_only else (args.soak_seconds, args.steady_seconds)
    config = dict(backend=backend, mediaDir=str(folder / "media"), soakSeconds=soak_seconds,
                  format=args.format, rate=args.rate, sourceDelayMs=args.source_delay_ms,
                  preopen=args.preopen, preopenDelayMs=args.preopen_delay_ms,
                  deviceMatrix=args.device_matrix and not cold_only, idleGapMs=args.idle_gap_ms,
                  steadyProfile=args.steady_profile, audioIpc=args.audio_ipc, scanTracks=args.scan_tracks,
                  steadySeconds=steady_seconds, coldOnly=cold_only,
                  reportUrl="/" + secrets.token_hex(24))
    state = {}
    if backend == "session":
        config["pluginPath"] = str(folder / "practice.ypmplugin")
        config["probePath"] = str(folder / "probe.ypmplugin")
    log = home / "net.json"
    env = dict(os.environ, APPDATA=str(home), LOCALAPPDATA=str(home),
               WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=
               f'--autoplay-policy=no-user-gesture-required --log-net-log="{log}"')
    env.pop("YPM_BENCH_RENDER", None)
    if args.profile_render and backend == "native" and steady_seconds:
        env["YPM_BENCH_RENDER"] = "1"
    with ThreadingHTTPServer((HOST, PORT), handler(config, script, state)) as server:
        launch_start = time.perf_counter()
        process = psutil.Popen([str(exe)], cwd=home, env=env)
        server.client = process
        threading.Thread(target=server.serve_forever, daemon=True).start()
        try:
            try:
                rows = resources(process, state, 240 + 2 * soak_seconds + steady_seconds)
                if "error" not in state:
                    process.wait(timeout=10)
            finally:
                if process.is_running():
                    process.terminate()
                    process.wait(timeout=5)
                psutil.wait_procs(state.get("children", []), timeout=10)
        finally:
            server.shutdown()
    if "result" not in state:
        raise RuntimeError(state.get("error", "客户端未返回结果"))
    result = state["result"]
    result["webviewVersion"] = state.get("webviewVersion")
    result["localHttp"] = network(log)
    result["processSamples"] = rows
    if backend == "session":
        return result
    if cold_only:
        if not all(key in state for key in ("/", "/benchmark.js", "firstPhaseAt")):
            raise RuntimeError("冷启动缺少文档、脚本请求或经校验的 first 阶段报告")
        document, script_at, first = state["/"], state["/benchmark.js"], state["firstPhaseAt"]
        if not launch_start <= document <= script_at <= first:
            raise RuntimeError("冷启动请求时序异常")
        result["phases"]["first"][0].update(
            launchToDocumentMs=round((document - launch_start) * 1000, 3),
            documentToScriptMs=round((script_at - document) * 1000, 3),
            scriptToFirstReportMs=round((first - script_at) * 1000, 3))
        # 进程创建、WebView 加载、素材扫描和首次阶段上报均在创建播放槽之前完成。
        result["launchToFirstPhaseReportMs"] = round(
            (state["firstPhaseAt"] - launch_start) * 1000, 3)
        return result
    if steady_seconds:
        if args.profile_render and backend == "native":
            snapshots = [row.get("render") for row in result["steady"]]
            if not all(snapshots):
                raise RuntimeError("缺少渲染采样，请使用支持 --profile-render 的基准构建")
            totals = {key: sum(row[key] for row in snapshots) for key in snapshots[0]}
            if totals["cycleFailures"] or not totals["audioEvents"] or not totals["frames"]:
                raise RuntimeError(f"渲染周期采样无效 {totals}")
            result["steadyRender"] = totals
        result["steadyThreadCpuMs"] = state["threadCpuMs"]
        result["steadyThreadCycles"] = state["threadCycles"]
        main, tree = state["cpuTotals"]["steady"]
        elapsed = state["steadyElapsed"]
        result["steadyCpuPctOneCore"] = dict(
            main=round(main * 100 / elapsed, 3), tree=round(tree * 100 / elapsed, 3),
            elapsedSeconds=round(elapsed, 3))
    result["summary"] = {}
    result["cpuMsPerOperation"] = {}
    for phase, samples in result["phases"].items():
        if phase in MEASURED_PHASES:
            main_cpu, tree_cpu = state["cpuTotals"][phase]
            result["cpuMsPerOperation"][phase] = dict(
                main=round(main_cpu * 1000 / len(samples), 3),
                tree=round(tree_cpu * 1000 / len(samples), 3))
        elif phase not in ("matrixOpen", "matrixReuse", "matrixPreopen", "matrixRenew"):
            continue
        result["summary"][phase] = summarize(samples)
    print(result["summary"], result["localHttp"], flush=True)
    return result


def load_report_module():
    report_script = Path(__file__).resolve().with_name("pc-audio-report.py")
    spec = importlib.util.spec_from_file_location("pc_audio_report", report_script)
    if spec is None or spec.loader is None:
        raise RuntimeError(f"无法加载持续报告模块: {report_script}")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def emit_continuous_report(args, report):
    if args.session or args.no_report:
        return None
    module = load_report_module()
    default_md, default_json = module.default_report_paths(args.output)
    md_path = args.report_md if args.report_md is not None else default_md
    json_path = args.report_json if args.report_json is not None else default_json
    module.write_continuous_report(
        report,
        current_path=args.output,
        baseline_path=args.baseline,
        markdown_path=md_path,
        json_path=json_path,
    )
    print(f"持续报告已生成: {md_path} | {json_path}", flush=True)
    return md_path, json_path


def build_parser():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--release", action="store_true", help="使用独立的 audio-benchmark Release 构建")
    parser.add_argument("--release-dir", type=Path, help="指定已保存的基准 Release 目录，交替复测同一构建")
    parser.add_argument("--format", choices=CODECS, default="wav")
    parser.add_argument("--rate", type=int, choices=(44100, 48000, 96000), default=48000)
    parser.add_argument("--source-delay-ms", type=int, default=0, help="首次播放及设备重开时模拟来源解析耗时")
    parser.add_argument("--preopen", action="store_true", help="在模拟解析开始时预开原生设备")
    parser.add_argument("--preopen-delay-ms", type=int, default=0,
                        help="在来源总等待时间内延后预开，用于模拟等待歌单返回后才预开")
    parser.add_argument("--soak-seconds", type=int, default=0)
    parser.add_argument("--steady-seconds", type=int, default=0, help="额外测量持续播放 CPU")
    parser.add_argument("--profile-render", action="store_true", help="对原生设备等待、服务和混音分段计时")
    parser.add_argument("--steady-profile", choices=("plain", "scheduled", "scheduled-eq"),
                        default="plain", help="原生持续播放时预约后继，可选三段 EQ")
    parser.add_argument("--device-matrix", action="store_true",
                        help="原生额外交替测量设备重开、短时复用及带来源等待的预开")
    parser.add_argument("--idle-gap-ms", type=int, default=0,
                        help="设备矩阵额外测量回收期限前再次请求播放的等待间隔")
    parser.add_argument("--cold-runs", type=int, default=0,
                        help="额外启动独立进程测量原生首次播放及至首个 first 报告的进程就绪耗时")
    parser.add_argument("--scan-tracks", type=int, default=2, help="独立进程扫描的静音素材数量（2 至 1000）")
    parser.add_argument("--audio-ipc", choices=("auto", "standard", "message"), default="auto",
                        help="原生短命令传输，指定 message 时要求 WebView2 消息通道可用")
    parser.add_argument("--session", action="store_true", help="实测练习插件、托盘挂起与原生后继")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--baseline", type=Path, help="可选：显式可比基线 JSON 路径，用于每轮生成对照持续报告")
    parser.add_argument("--report-md", type=Path, help="可选：持续报告 Markdown 输出路径（默认伴生在 --output 同目录）")
    parser.add_argument("--report-json", type=Path, help="可选：持续报告结构化 JSON 输出路径（默认伴生在 --output 同目录）")
    parser.add_argument("--no-report", action="store_true", help="仅保存原始 JSON，不生成伴生持续报告")
    return parser


def main(argv=None):
    parser = build_parser()
    args = parser.parse_args(argv)
    if args.baseline is not None and not args.baseline.is_file():
        parser.error(f"基线文件不存在: {args.baseline}")
    if not 2 <= args.scan_tracks <= 1000 or (args.scan_tracks != 2 and not args.cold_runs):
        parser.error("改变扫描曲数需要独立进程测试，曲数范围为 2 至 1000")
    if args.session and args.audio_ipc != "auto":
        parser.error("会话联调沿用正式播放入口的传输选择")
    if args.profile_render and not args.steady_seconds:
        parser.error("渲染采样需要指定持续播放时长")
    if args.steady_profile != "plain" and not args.steady_seconds:
        parser.error("预约后继需要指定持续播放时长")
    if args.device_matrix and (not 0 < args.source_delay_ms < 1000 or args.preopen or args.cold_runs):
        parser.error("交替测量需在 1 秒租期内指定 --source-delay-ms，不与预开开关或独立进程测量混用")
    if args.idle_gap_ms and (not args.device_matrix or not 0 < args.idle_gap_ms < 1000
                             or args.idle_gap_ms + args.source_delay_ms <= 1000):
        parser.error("空闲间隔需配合设备矩阵，在 1 秒内再次请求播放且来源等待结束时已超过 1 秒")
    if args.preopen_delay_ms and (not args.preopen or not 0 < args.preopen_delay_ms <= args.source_delay_ms):
        parser.error("延后预开需要启用 --preopen，延迟应在来源总等待时间内")
    if args.format == "mp3" and args.rate == 96000:
        parser.error("MP3 基准请使用 44100 或 48000 Hz")
    if args.output.exists() or min(args.soak_seconds, args.steady_seconds, args.cold_runs, args.source_delay_ms) < 0:
        parser.error("请选择未使用的输出路径和非负时长")
    if args.session and (args.soak_seconds or args.steady_seconds or args.cold_runs or
                         args.format != "wav" or args.rate != 48000 or args.source_delay_ms or args.preopen):
        parser.error("会话联调和性能测量应分别运行")
    build = "audio-benchmark/release" if args.release or args.release_dir else "debug"
    client = (args.release_dir or ROOT / "src-tauri/target" / build) / "yesplaymusic-t.exe"
    report = dict(
        started=datetime.now().astimezone().isoformat(timespec="seconds"),
        gitHead=subprocess.check_output(["git", "log", "-1", "--format=%H"], cwd=ROOT,
                                        text=True).strip(),
        build=build, exeSha256=digest(client), format=args.format, sampleRateHz=args.rate,
        sourceDelayMs=args.source_delay_ms, preopen=args.preopen, preopenDelayMs=args.preopen_delay_ms,
        system=platform.platform(), cpu=platform.processor(), logicalCores=os.cpu_count(),
        ramBytes=psutil.virtual_memory().total, soakSeconds=args.soak_seconds,
        steadySeconds=args.steady_seconds, steadyProfile=args.steady_profile,
        deviceMatrix=args.device_matrix, idleGapMs=args.idle_gap_ms,
        profileRender=args.profile_render, scanTracks=args.scan_tracks,
        processColumns=["phase", "elapsedMs", "cpuPctOneCore", "rssBytes", "processes",
                        "mainCpuPctOneCore", "mainThreads"],
    )
    with tempfile.TemporaryDirectory(prefix="ypm-benchmark-") as temp:
        folder = Path(temp)
        script = bundle(folder if args.session else None)
        report["scriptSha256"] = hashlib.sha256(script).hexdigest()
        media = folder / "media"
        media.mkdir()
        a, b = (media / f"{name}.{args.format}" for name in ("a", "b"))
        report["mediaSha256"] = fixture(a, 30 if args.session else 4, args.rate)
        shutil.copyfile(a, b)
        if args.session:
            for name in ("a.lrc", "b.lrc"):
                (media / name).write_text("[00:00.00]测试行\n[00:01.00]第二行", encoding="utf-8")
        duration = max(args.soak_seconds, args.steady_seconds)
        if duration:
            report["longMediaSha256"] = fixture(media / f"long.{args.format}", duration + 30, args.rate)
        try:
            for backend in (("session",) if args.session else ("html", "native")):
                report[backend] = run(client, backend, folder, script, args)
            if args.cold_runs:
                cold = report["native"]["coldStarts"] = []
                for i in range(args.cold_runs):
                    print("独立进程", i + 1, flush=True)
                    with tempfile.TemporaryDirectory(dir=folder) as temp_run:
                        home = Path(temp_run)
                        (home / "media").mkdir()
                        for track in (a, b):
                            shutil.copyfile(track, home / "media" / track.name)
                        for n in range(2, args.scan_tracks):
                            shutil.copyfile(a, home / "media" / f"scan-{n}.{args.format}")
                        result = run(client, "native", home, script, args, cold_only=True)
                        if result["audioIpc"] != report["native"]["audioIpc"]:
                            raise RuntimeError("冷启动期间音频传输方式变更")
                        if result["output"] != report["native"]["output"]:
                            raise RuntimeError("冷启动期间输出设备变更")
                        cold.append({
                            **result["phases"]["first"][0],
                            "launchToFirstPhaseReportMs": result["launchToFirstPhaseReportMs"],
                        })
                report["native"]["coldStartsSummary"] = summarize(cold)
        except (RuntimeError, TimeoutError, psutil.TimeoutExpired) as error:
            # 失败报告与合格样本分开，保留已完成的各轮数据及首个故障。
            report["error"] = str(error)
            save_report(args.output.with_suffix(".failed.json"), report)
            raise
        save_report(args.output, report)
        emit_continuous_report(args, report)


def save_report(path, report):
    with path.open("x", encoding="utf-8") as out:
        json.dump(report, out, ensure_ascii=False, indent=2)
        out.write("\n")


if __name__ == "__main__":
    main()
