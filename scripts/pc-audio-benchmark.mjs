import { createAudioSlot } from '../src/utils/htmlAudioSlot.js';
import {
  createNativeAudioSlot,
  nativeAudioInvoke,
  preopenNativeOutput,
} from '../src/playback/native/nativeAudioSlot.js';

// 在独立 WebView 中加载正式播放槽。所有阶段标记均在计时区间之外发送。
const {
  backend,
  mediaDir,
  reportUrl,
  soakSeconds,
  steadySeconds,
  coldOnly,
  format,
  rate,
  sourceDelayMs,
  preopen,
  preopenDelayMs,
  deviceMatrix,
  idleGapMs,
  steadyProfile,
  audioIpc,
  scanTracks,
} = window.benchmark;
const native = backend === 'native';
const standard = window.__TAURI__?.core.invoke;
const invoke =
  native && audioIpc !== 'standard' ? nativeAudioInvoke() : standard;
const messageIpc = invoke !== standard;
let disposalCount = 0;
let outputFormat;

function checkOutput({ output }) {
  if (!outputFormat) {
    const {
      actualDeviceName,
      sampleRateHz,
      bitDepth,
      channels,
      backend,
      mode,
    } = output;
    outputFormat = {
      actualDeviceName,
      sampleRateHz,
      bitDepth,
      channels,
      backend,
      mode,
    };
  } else {
    for (const key in outputFormat) {
      if (outputFormat[key] !== output[key])
        throw new Error('测量期间输出变更 ' + key);
    }
  }
}

function traceCommands(trace, timings) {
  return (name, args) => {
    if (name === 'audio_dispose') disposalCount++;
    if (name === 'audio_seek') {
      return invoke(name, args).then(landed => {
        trace.seekLandingErrorMs = Math.abs(landed - args.positionMs);
        return landed;
      });
    }
    if (name !== 'audio_prepare' && name !== 'audio_start')
      return invoke(name, args);
    const stage = name === 'audio_prepare' ? 'prepare' : 'start';
    const before = now();
    return invoke(name, args).then(reply => {
      const elapsed = now() - before;
      timings?.[stage].push({ before, elapsed });
      trace[stage + 'RoundTripMs'] = elapsed;
      if (reply.dispatch) {
        const { queueUs, workUs } = reply.dispatch;
        trace[stage + 'QueueUs'] = queueUs;
        trace[stage + 'WorkUs'] = workUs;
        // 含命令编解码、运行时调度及两端传递，不等同于单向 IPC 耗时。
        trace[stage + 'BridgeMs'] = elapsed - (queueUs + workUs) / 1000;
        if (reply.dispatch.resumeUs != null) {
          trace[stage + 'SetupUs'] = reply.dispatch.setupUs;
          trace[stage + 'ResumeUs'] = reply.dispatch.resumeUs;
        }
      }
      return reply;
    });
  };
}

// 在切歌窗口关闭后统一读取 WebView 的资源时间线，避免查询本身进入切歌耗时。
// 协议回退或缺失记录时整组跳过，不能将后一条回执配给前一个命令。
function traceSwitchFetches(rows, timings) {
  const resources = performance.getEntriesByType('resource');
  const matched = {};
  for (const [stage, calls] of Object.entries(timings)) {
    const entries = resources.filter(
      entry =>
        entry.initiatorType === 'fetch' &&
        entry.name.endsWith('/audio_' + stage)
    );
    matched[stage] =
      entries.length === rows.length &&
      calls.length === rows.length &&
      entries.every(({ startTime, responseEnd }, i) => {
        const { before, elapsed } = calls[i];
        return (
          before <= startTime &&
          startTime <= responseEnd &&
          responseEnd <= before + elapsed
        );
      });
    if (!matched[stage]) continue;
    entries.forEach(({ startTime, responseEnd }, i) => {
      const { before, elapsed } = calls[i];
      rows[i][stage + 'ToFetchMs'] = startTime - before;
      rows[i][stage + 'FetchMs'] = responseEnd - startTime;
      rows[i][stage + 'CallbackMs'] = before + elapsed - responseEnd;
    });
  }
  return matched;
}

const now = () => performance.now();
const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
const command = channel => invoke('ipc_send', { channel, args: [] });
async function report(data) {
  const response = await fetch(reportUrl, {
    method: 'POST',
    body: JSON.stringify(data),
  });
  if (!response.ok) throw new Error('采样上报失败 ' + response.status);
}

async function readClock(slot) {
  if (!native) {
    return {
      positionMs: slot.node.currentTime * 1000,
      playing: !slot.node.paused,
    };
  }
  const clock = await invoke('audio_read_clock', { slotId: slot.slotId });
  if (clock.deviceLost || clock.decodeFailed) throw new Error('原生输出失败');
  return clock;
}

function slotOptions(id) {
  return {
    src: 'http://127.0.0.1:27232/local/audio?id=' + encodeURIComponent(id),
    localTrackId: id,
    extHint: format,
    volume: 1,
  };
}

async function sample(
  id,
  previous,
  seek,
  { cold, prepareOutput = preopen, renewIdle, eq, timings } = {}
) {
  const options = slotOptions(id);
  if (eq) {
    options.eqEnabled = true;
    options.eqGains = [3, 0, 0, 0, 0, -3, 0, 0, 0, 3];
  }
  const trace = {};
  if (native) options.invoke = traceCommands(trace, timings);
  const disposalsBefore = disposalCount;
  const intent = now();
  if (cold && native && prepareOutput) {
    if (preopenDelayMs) await sleep(preopenDelayMs);
    options.outputLease = preopenNativeOutput(null, invoke);
  }
  if (cold && sourceDelayMs) {
    const remaining = sourceDelayMs - (now() - intent);
    if (remaining > 0) await sleep(Math.ceil(remaining));
  }
  const start = now();
  const slot = native
    ? createNativeAudioSlot(options)
    : createAudioSlot(options);
  let timer;
  try {
    const ready = new Promise(resolve => {
      slot.onReady = resolve;
    });
    const failure = new Promise((_, reject) => {
      slot.onError = code => reject(new Error('音频错误 ' + code));
      slot.onInterrupted = () => reject(new Error('播放被中断'));
      slot.onDeviceLost = () => reject(new Error('设备已断开'));
      timer = setTimeout(() => reject(new Error('播放超时')), 10000);
    });
    await Promise.race([ready, failure]);
    const readyMs = now() - start;
    const started = new Promise(resolve => slot.play(resolve));
    await Promise.race([started, failure]);
    const startMs = now() - start;
    if (options.outputLease) {
      const registered = Boolean(await options.outputLease.ready);
      // 旧构建遇到已就绪的空闲设备时拒绝续租，保留实际重开结果用于对照。
      if (renewIdle) trace.leaseAccepted = Number(registered);
      else if (!registered) throw new Error('设备预开未登记');
    }
    await previous?.dispose();
    const cleanupMs = now() - start - startMs;
    let clock = await readClock(slot);
    while (clock.positionMs <= 0) {
      await Promise.race([sleep(5), failure]);
      clock = await readClock(slot);
    }
    const metrics = {
      readyMs,
      startMs,
      handoffMs: startMs - readyMs,
      intentMs: startMs + (start - intent),
      clockMs: now() - start,
      firstPositionMs: clock.positionMs,
    };
    if (seek) {
      const before = now();
      await Promise.race([slot.seekConfirmed(2000), failure]);
      metrics.seekMs = now() - before;
      const readAt = now();
      clock = await readClock(slot);
      metrics.seekReadMs = now() - readAt;
      metrics.seekErrorMs = Math.abs(clock.positionMs - 2000);
      if (metrics.seekErrorMs > 100 || trace.seekLandingErrorMs > 100) {
        throw new Error(
          '定位偏差超过 100 ms ' +
            JSON.stringify({
              ...metrics,
              ...trace,
              positionMs: clock.positionMs,
              stages: clock.stages,
            })
        );
      }
    }
    if (!clock.playing) throw new Error('未保持播放');
    if (native) {
      metrics.underruns = clock.underruns;
      if (previous) {
        metrics.cleanupMs = cleanupMs;
        metrics.disposeIpc = disposalCount - disposalsBefore;
      }
      // 复用本次播放或定位的最后一次时钟读取。旧基准版本没有分段字段。
      Object.assign(metrics, clock.stages, trace);
      metrics.clientMs =
        startMs - trace.prepareRoundTripMs - trace.startRoundTripMs;
      checkOutput(slot.signalChain);
    }
    return { slot, metrics };
  } catch (error) {
    await slot.dispose();
    throw error;
  } finally {
    clearTimeout(timer);
  }
}

async function soak(track, visibility) {
  if (visibility === 'hidden') await command('minimize');
  const deadline = now() + 5000;
  while (document.visibilityState !== visibility && now() < deadline)
    await sleep(100);
  if (document.visibilityState !== visibility)
    throw new Error('窗口可见性不符');
  const { slot } = await sample(track.id);
  try {
    await report({ phase: visibility });
    const start = now();
    const samples = [];
    let previous = 0;
    do {
      await sleep(5000);
      const { playing, positionMs, underruns } = await readClock(slot);
      if (!playing || positionMs <= previous) throw new Error('播放时钟停滞');
      if (document.visibilityState !== visibility)
        throw new Error('窗口可见性改变');
      samples.push({ elapsedMs: now() - start, positionMs, underruns });
      previous = positionMs;
    } while (now() - start < soakSeconds * 1000);
    return samples;
  } finally {
    await slot.dispose();
    if (visibility === 'hidden') await command('restoreWindow');
  }
}

async function measureDevices(id, phases) {
  await report({ phase: 'deviceMatrix' });
  const order = ['matrixOpen', 'matrixReuse', 'matrixPreopen'];
  for (const phase of order) phases[phase] = [];
  // 交替反转顺序，让短时复用分别领取普通打开和预开后归还的设备。
  for (let round = 0; round < 33; round++) {
    for (const phase of order) {
      if (phase !== 'matrixReuse')
        await invoke('audio_dispose', { slotId: null });
      const { slot, metrics } = await sample(id, null, false, {
        cold: true,
        prepareOutput: phase === 'matrixPreopen',
      });
      await slot.dispose();
      if (
        phase === 'matrixReuse' &&
        (metrics.initializeUs !== 0 || !metrics.recheckUs)
      ) {
        throw new Error('设备未实际复用 ' + JSON.stringify(metrics));
      }
      if (round >= 3) phases[phase].push(metrics);
    }
    order.reverse();
  }
  if (!idleGapMs) return;
  // 每次释放后等待用户再次播放，令来源准备跨过原来的设备回收期限。
  phases.matrixRenew = [];
  for (let round = 0; round < 33; round++) {
    const before = now();
    await sleep(idleGapMs);
    const gapMs = now() - before;
    const { slot, metrics } = await sample(id, null, false, {
      cold: true,
      prepareOutput: true,
      renewIdle: true,
    });
    await slot.dispose();
    if (round >= 3) phases.matrixRenew.push({ ...metrics, gapMs });
  }
}

async function steadyPlayback(track, successor) {
  const eq = native && steadyProfile === 'scheduled-eq';
  const { slot } = await sample(track.id, null, false, { eq });
  let next;
  try {
    if (native && steadyProfile !== 'plain') {
      if (slot.signalChain.processing.eqEnabled !== eq)
        throw new Error('EQ 配置未生效');
      next = createNativeAudioSlot({ ...slotOptions(successor.id), invoke });
      let timer;
      try {
        await new Promise((resolve, reject) => {
          next.onReady = resolve;
          next.onError = code => reject(new Error('后继准备失败 ' + code));
          timer = setTimeout(() => reject(new Error('后继准备超时')), 10000);
        });
      } finally {
        clearTimeout(timer);
      }
      checkOutput(next.signalChain);
      await slot.scheduleTransition(next, 1000, () => true);
    }
    await sleep(3000);
    const start = await readClock(slot);
    await report({ phase: 'steady' });
    const before = now();
    const samples = [];
    let previous = start;
    for (let i = 0; i < steadySeconds; i++) {
      await sleep(1000);
      const clock = await readClock(slot);
      const { playing, positionMs, underruns, render } = clock;
      if (!playing || positionMs <= previous.positionMs)
        throw new Error('持续播放时钟停滞');
      const row = { elapsedMs: now() - before, positionMs, underruns };
      if (render && previous.render) {
        row.render = {};
        for (const key of Object.keys(render)) {
          const delta = render[key] - previous.render[key];
          if (!Number.isSafeInteger(delta) || delta < 0)
            throw new Error('渲染计数异常 ' + key);
          row.render[key] = delta;
        }
      }
      samples.push(row);
      previous = clock;
    }
    await report({ phase: 'drain' });
    if (next) {
      const clock = await readClock(next);
      if (
        clock.playing ||
        clock.positionMs ||
        clock.fromSlotId !== slot.slotId
      ) {
        throw new Error('预约后继未保持静默或预约失效');
      }
    }
    return samples;
  } finally {
    try {
      await next?.dispose();
    } finally {
      await slot.dispose();
    }
  }
}

async function run() {
  if (!invoke) throw new Error('基准窗口缺少 Tauri IPC');
  if (native && audioIpc === 'message' && !messageIpc)
    throw new Error('未安装 WebView2 音频消息通道');
  const scanAt = now();
  const { tracks, startup } = await standard('scan_local_music', {
    dirs: [mediaDir],
  });
  const scanMs = now() - scanAt;
  if (coldOnly && tracks.length !== scanTracks)
    throw new Error('独立进程扫描曲数不符');
  const [a, b, longTrack] = ['a', 'b', 'long'].map(name =>
    tracks.find(track => track.name === name && track._ext === format)
  );
  if (!a || !b || ((soakSeconds || steadySeconds) && !longTrack)) {
    throw new Error('素材扫描失败');
  }
  const result = { phases: {}, userAgent: navigator.userAgent };
  if (native) result.audioIpc = messageIpc ? 'message' : 'standard';
  const switchTimings = { prepare: [], start: [] };
  let id = a.id;
  let active;
  try {
    for (const [phase, count] of [
      ['first', 1],
      ...(native
        ? [
            ['reopenWarmup', 3],
            ['reopen', 30],
          ]
        : []),
      ['warmup', 3],
      ['measured', 30],
      ['switchWarmup', 3],
      ['switch', 100],
    ]) {
      const rows = (result.phases[phase] = []);
      const reopen = phase === 'reopen' || phase === 'reopenWarmup';
      const switching = phase === 'switch' || phase === 'switchWarmup';
      if (native && phase === 'switch') {
        performance.clearResourceTimings();
        performance.setResourceTimingBufferSize(2048);
      }
      await report({ phase });
      for (let i = 0; i < count; i++) {
        // 全量释放在计时前完成，单独记录每次重新打开设备的成本。
        if (reopen) await invoke('audio_dispose', { slotId: null });
        if (switching) id = id === a.id ? b.id : a.id;
        const { slot, metrics } = await sample(id, active, !switching, {
          cold: !deviceMatrix && (phase === 'first' || reopen),
          timings: phase === 'switch' ? switchTimings : undefined,
        });
        active = slot;
        if (phase === 'first') {
          Object.assign(metrics, startup, {
            navigationToScanMs: scanAt,
            scanMs,
          });
        }
        rows.push(metrics);
        if (native && !result.output) {
          const { input, decode } = slot.signalChain;
          if (decode.sampleRateHz !== rate)
            throw new Error('解码采样率与素材不匹配');
          result.source = { input, decode };
          result.output = outputFormat;
        }
        // 正式测量的最后一次播放为连续切歌的起始槽。
        if (!switching && !(phase === 'measured' && i === count - 1)) {
          await active.dispose();
          active = null;
        }
      }
      if (coldOnly) break;
    }
  } finally {
    await active?.dispose();
  }
  // 切歌统计窗口在后继预约和 CPU 采样前关闭。
  await report({ phase: 'drain' });
  if (native && !messageIpc && result.phases.switch) {
    result.switchFetchMatched = traceSwitchFetches(
      result.phases.switch,
      switchTimings
    );
  }
  if (native && deviceMatrix) await measureDevices(a.id, result.phases);
  if (steadySeconds) result.steady = await steadyPlayback(longTrack, b);
  if (soakSeconds) {
    result.visible = await soak(longTrack, 'visible');
    result.hidden = await soak(longTrack, 'hidden');
  }
  return result;
}

run()
  .then(result => report({ result }))
  .catch(error => report({ error: String(error) }))
  .finally(() => command('exitApp'));
