//! Windows Rust 原生音频引擎：槽位世代隔离、静默预备、解码泵、DSP 与真实音频信号链。
//!
//! 实现 ARCHITECTURE.md 第 6.1 / 6.2 / 6.4 节 `AudioBackend` 契约，
//! 任一时刻仅允许一个活动槽位持有输出权，支持无缝交接与零残声释放。

use crate::audio::decoder::{AudioDecoder, DecodedTrackInfo};
use crate::audio::dsp::{DspParams, DspPipeline, StereoResampler};
use crate::audio::ring::SpscRing;
use crate::audio::source::{DecodeCancel, HttpRangeSource, LocalFileSource};
use crate::audio::timeline::{RangeLoop, Timeline};
use crate::audio::wasapi::{
    enumerate_output_devices, open_shared_sink, AudioDeviceInfo, OpeningOutput, OutputDevice,
    OutputSink, SinkRuntime,
};
use crate::playback::cache::AudioCache;
use crate::{local_music, net_guard};
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Condvar, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use symphonia::core::io::MediaSource;
use tauri::{AppHandle, Emitter, Manager};

#[cfg(feature = "audio-benchmark")]
use super::benchmark::{lap, Dispatch, OpenTimes};

// 仅基准构建采集。控制与解码分段随已有时钟返回，渲染线程另按需统计。
#[cfg(feature = "audio-benchmark")]
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct StageTimes {
    #[serde(flatten)]
    device: OpenTimes,
    resolve_us: u64,
    probe_us: u64,
    output_wait_us: u64,
    prefill_us: u64,
    worker_us: u64,
    stop_output_us: u64,
    join_worker_us: u64,
    seek_flush_us: u64,
    seek_reset_us: u64,
    seek_fill_us: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioCapabilities {
    pub backend: String,
    pub available: bool,
    pub mode: String,
    pub seek: bool,
    pub eq: bool,
    pub normalization: bool,
    pub device_select: bool,
    pub device_hotplug_pause: bool,
    pub exclusive: bool,
    pub bit_perfect: bool,
    pub gapless: bool,
    pub crossfade: bool,
    pub native_scheduling: bool,
    pub range_loop: bool,
    pub supported_formats: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioSignalChain {
    pub input: SignalInput,
    pub decode: SignalDecode,
    pub processing: SignalProcessing,
    pub output: SignalOutput,
    pub verification: SignalVerification,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SignalInput {
    pub source_kind: String,
    pub container: String,
    pub codec: String,
    pub quality: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SignalDecode {
    pub sample_rate_hz: u32,
    pub bit_depth: Option<u32>,
    pub channels: u32,
    pub trim_start_frames: u32,
    pub trim_end_frames: u32,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SignalProcessing {
    pub mix_sample_rate_hz: u32,
    pub resampled: bool,
    pub eq_enabled: bool,
    pub normalization_db: f32,
    pub volume: f32,
    pub muted: bool,
    pub limiter_active: bool,
    pub dsp_order: Vec<String>,
    pub estimated_latency_ms: u32,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SignalOutput {
    pub backend: String,
    pub mode: String,
    pub requested_device_id: Option<String>,
    pub actual_device_id: String,
    pub actual_device_name: String,
    pub sample_rate_hz: u32,
    pub bit_depth: u32,
    pub channels: u32,
    pub is_float: bool,
    pub underruns: u64,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SignalVerification {
    pub verified_bit_perfect: bool,
    pub status: String,
    pub notes: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PrepareRequest {
    pub request_id: u64,
    pub source_url: String,
    #[serde(default)]
    pub local_track_id: Option<String>,
    #[serde(default)]
    pub native_cache_grant: Option<String>,
    #[serde(default)]
    pub ext_hint: Option<String>,
    #[serde(default)]
    pub quality: Option<String>,
    #[serde(default)]
    pub initial_position_ms: u64,
    #[serde(default)]
    pub device_id: Option<String>,
    #[serde(default)]
    pub volume: Option<f32>,
    #[serde(default)]
    pub muted: Option<bool>,
    #[serde(default)]
    pub eq_enabled: Option<bool>,
    #[serde(default)]
    pub eq_gains: Option<Vec<f32>>,
    #[serde(default)]
    pub normalization_db: Option<f32>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedSlot {
    #[cfg(feature = "audio-benchmark")]
    pub(super) dispatch: Option<Dispatch>,
    pub slot_id: String,
    pub duration_ms: u64,
    pub position_ms: u64,
    pub signal_chain: AudioSignalChain,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClockReading {
    // 槽内读钟序号独立于前端会话修订，迟到的读钟结果不能覆盖后发控制回执。
    pub revision: u64,
    // 最近一次已受理的定位序号，供前端拦截早于定位完成的迟到推送事件。
    pub seek_seq: u64,
    #[cfg(feature = "audio-benchmark")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) dispatch: Option<Dispatch>,
    // 仅在手动启动新槽、旧槽已完成静默和回收后随本次应答返回。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retired_slot_id: Option<String>,
    #[cfg(feature = "audio-benchmark")]
    #[serde(skip_serializing_if = "Option::is_none")]
    stages: Option<StageTimes>,
    #[cfg(all(windows, feature = "audio-benchmark"))]
    #[serde(skip_serializing_if = "Option::is_none")]
    render: Option<super::benchmark::render::Snapshot>,
    pub slot_id: String,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub playing: bool,
    pub buffering: bool,
    pub ended: bool,
    pub decode_failed: bool,
    pub device_lost: bool,
    pub underruns: u64,
    pub transition_started: bool,
    pub transition_completed: bool,
    pub from_slot_id: Option<String>,
}

enum Reposition {
    Seek(u64),
    SetLoop(Option<RangeLoop>),
}

enum DecodeCommand {
    Reposition {
        target: Reposition,
        reply: mpsc::SyncSender<Result<u64, String>>,
    },
    UpdateDsp(DspParams),
    Stop,
}

/// 预热、定位和后台解码共用同一组缓冲。环缓写满时，保留本包未写入的偏移量。
struct DecodePump {
    #[cfg(feature = "audio-benchmark")]
    stages: Arc<Mutex<StageTimes>>,
    decoder: AudioDecoder,
    resampler: StereoResampler,
    dsp: DspPipeline,
    raw: Vec<f32>,
    converted: Vec<f32>,
    pending: usize,
    written_frames: u64,
    timeline: Timeline,
    next_boundary: Option<u64>,
}

impl DecodePump {
    fn reset_decoder(&mut self, position_ms: u64) -> Result<u64, String> {
        self.converted.clear();
        self.pending = 0;
        self.resampler.reset();
        self.dsp.reset();
        self.decoder.seek_ms(position_ms)
    }

    fn fill(
        &mut self,
        ring: &SpscRing,
        runtime: &SinkRuntime,
        target: usize,
    ) -> Result<(), String> {
        // 固定本次生产量，避免消费者持续读出时循环音源占住命令处理线程。
        let requested = target.saturating_sub(ring.available_read());
        let target_frames = self.written_frames + (requested / 2) as u64;
        while self.written_frames < target_frames {
            if runtime.stop.load(Ordering::Acquire) {
                break;
            }
            // 在解码侧拼接 B 前最后一帧与 A。输出线程持续读同一个环缓。
            if let (Some(boundary), Some(rule)) = (self.next_boundary, self.timeline.rule) {
                if self.written_frames == boundary {
                    let landed = self.reset_decoder(rule.start_ms)?;
                    if landed.abs_diff(rule.start_ms) > 1 {
                        return Err("SEEK_FAILED: 无法准确返回区间起点".into());
                    }
                    self.next_boundary = Some(boundary + self.timeline.period(rule));
                }
            }
            if self.pending == self.converted.len() {
                let decoded = if self.resampler.is_bypass() {
                    self.decoder.decode_next_stereo(&mut self.converted)?
                } else {
                    let decoded = self.decoder.decode_next_stereo(&mut self.raw)?;
                    if decoded {
                        self.resampler.process(&self.raw, &mut self.converted);
                    }
                    decoded
                };
                if !decoded && !self.resampler.finish(&mut self.converted) {
                    if self.next_boundary.is_some() {
                        return Err("DECODE_FAILED: 音源提前结束，无法完成区间循环".into());
                    }
                    runtime
                        .total_frames
                        .store(self.written_frames, Ordering::Release);
                    runtime.eof.store(true, Ordering::Release);
                    break;
                }
                self.dsp.process_stereo(&mut self.converted);
                self.pending = 0;
            }
            let mut samples = &self.converted[self.pending..];
            if let Some(boundary) = self.next_boundary {
                let frames = (boundary - self.written_frames).min((samples.len() / 2) as u64);
                samples = &samples[..frames as usize * 2];
            }
            let written = ring.push_slice(samples);
            self.pending += written;
            self.written_frames += written as u64 / 2;
            if written < samples.len() {
                break;
            }
        }
        Ok(())
    }

    fn reposition(
        &mut self,
        target: Reposition,
        ring: &SpscRing,
        runtime: &SinkRuntime,
        clock: &Mutex<Timeline>,
        rate: u32,
    ) -> Result<u64, String> {
        #[cfg(feature = "audio-benchmark")]
        let mut timer = std::time::Instant::now();
        runtime.begin_seek()?;
        #[cfg(feature = "audio-benchmark")]
        let flush = lap(&mut timer);
        let (position_ms, rule) = match target {
            Reposition::Seek(ms) => (ms, self.timeline.rule),
            Reposition::SetLoop(rule) => (
                self.timeline
                    .position_ms(runtime.played_frames.load(Ordering::Acquire)),
                rule,
            ),
        };
        let position_ms = match rule {
            Some(range) if position_ms >= range.end_ms => range.start_ms,
            _ => position_ms,
        };
        self.written_frames = 0;
        runtime.eof.store(false, Ordering::Release);
        runtime.ended.store(false, Ordering::Release);
        runtime.decode_failed.store(false, Ordering::Release);
        let result = self.reset_decoder(position_ms).and_then(|actual| {
            if rule.is_some_and(|range| actual >= range.end_ms) {
                return Err("SEEK_FAILED: 定位超出区间".into());
            }
            self.timeline = Timeline::new(actual, rate, rule);
            self.next_boundary = self.timeline.first_boundary();
            {
                let mut current = clock.lock().unwrap();
                *current = self.timeline;
                runtime.played_frames.store(0, Ordering::Release);
            }
            runtime.total_frames.store(
                self.decoder
                    .info
                    .duration_ms
                    .unwrap_or(0)
                    .saturating_sub(actual)
                    * u64::from(rate)
                    / 1000,
                Ordering::Release,
            );
            #[cfg(feature = "audio-benchmark")]
            let reset = lap(&mut timer);
            self.fill(ring, runtime, 4096)?;
            #[cfg(feature = "audio-benchmark")]
            {
                let mut times = self.stages.lock().unwrap();
                times.seek_flush_us = flush;
                times.seek_reset_us = reset;
                times.seek_fill_us = lap(&mut timer);
            }
            Ok(actual)
        });
        if result.is_err() {
            runtime.fail_decode();
        }
        runtime.end_seek();
        result
    }
}

struct ActiveSlot {
    #[cfg(feature = "audio-benchmark")]
    stages: Arc<Mutex<StageTimes>>,
    slot_id: String,
    source_kind: String,
    quality: Option<String>,
    requested_device_id: Option<String>,
    decoded: DecodedTrackInfo,
    sink: OutputSink,
    cancelled: Arc<DecodeCancel>,
    timeline: Arc<Mutex<Timeline>>,
    pending_loop_updates: usize,
    last_seek_seq: u64,
    clock_revision: AtomicU64,
    dsp_params: DspParams,
    cmd_tx: mpsc::Sender<DecodeCommand>,
    decode_thread: Option<JoinHandle<()>>,
    transition_from: Option<String>,
}

impl ActiveSlot {
    fn current_position_ms(&self) -> u64 {
        let timeline = self.timeline.lock().unwrap();
        let played = self.sink.runtime.played_frames.load(Ordering::Relaxed);
        let pos = timeline.position_ms(played);
        match self.decoded.duration_ms {
            Some(dur) if dur > 0 => pos.min(dur),
            _ => pos,
        }
    }

    fn clock(&self) -> ClockReading {
        let rt = &self.sink.runtime;
        let playing = rt.playing.load(Ordering::Acquire);
        ClockReading {
            revision: self.clock_revision.fetch_add(1, Ordering::Relaxed) + 1,
            seek_seq: self.last_seek_seq,
            #[cfg(feature = "audio-benchmark")]
            dispatch: None,
            retired_slot_id: None,
            #[cfg(feature = "audio-benchmark")]
            stages: None,
            #[cfg(all(windows, feature = "audio-benchmark"))]
            render: None,
            slot_id: self.slot_id.clone(),
            position_ms: self.current_position_ms(),
            duration_ms: self.decoded.duration_ms.unwrap_or(0),
            playing,
            buffering: playing && rt.buffering.load(Ordering::Acquire),
            ended: rt.ended.load(Ordering::Acquire),
            decode_failed: rt.decode_failed.load(Ordering::Acquire),
            device_lost: rt.device_lost.load(Ordering::Acquire),
            underruns: rt.underruns.load(Ordering::Relaxed),
            transition_started: rt.transition_started.load(Ordering::Acquire),
            transition_completed: rt.transition_completed.load(Ordering::Acquire),
            from_slot_id: self.transition_from.clone(),
        }
    }

    fn build_signal_chain(&self) -> AudioSignalChain {
        let fmt = &self.sink.format;
        let resampled = self.decoded.sample_rate_hz != fmt.sample_rate_hz;
        let mut dsp_order = Vec::new();
        if resampled {
            dsp_order.push(format!(
                "CubicResampler ({}Hz -> {}Hz)",
                self.decoded.sample_rate_hz, fmt.sample_rate_hz
            ));
        }
        if self.dsp_params.normalization_db.abs() >= 0.01 {
            dsp_order.push(format!(
                "ReplayGain ({:+.1} dB)",
                self.dsp_params.normalization_db
            ));
        }
        if self.dsp_params.eq_active(fmt.sample_rate_hz) {
            dsp_order.push("10-Band Biquad EQ".into());
        }
        dsp_order.push(if self.dsp_params.muted {
            "Master Gain (Muted)".into()
        } else {
            format!("Master Gain ({:.0}%)", self.dsp_params.volume * 100.0)
        });
        let limiter_active = self.dsp_params.limiter_active(fmt.sample_rate_hz);
        if limiter_active {
            dsp_order.push("Soft-Knee Limiter (-1.5 dBFS)".into());
        }
        let est_latency_ms =
            ((fmt.buffer_frames as u64 * 1000) / fmt.sample_rate_hz.max(1) as u64) as u32;
        AudioSignalChain {
            input: SignalInput {
                source_kind: self.source_kind.clone(),
                container: self.decoded.container.clone(),
                codec: self.decoded.codec.clone(),
                quality: self.quality.clone(),
            },
            decode: SignalDecode {
                sample_rate_hz: self.decoded.sample_rate_hz,
                bit_depth: self.decoded.bit_depth,
                channels: self.decoded.channels,
                trim_start_frames: self.decoded.trim_start_frames,
                trim_end_frames: self.decoded.trim_end_frames,
            },
            processing: SignalProcessing {
                mix_sample_rate_hz: fmt.sample_rate_hz,
                resampled,
                eq_enabled: self.dsp_params.eq_enabled,
                normalization_db: self.dsp_params.normalization_db,
                volume: self.dsp_params.volume,
                muted: self.dsp_params.muted,
                limiter_active,
                dsp_order,
                estimated_latency_ms: est_latency_ms,
            },
            output: SignalOutput {
                backend: "wasapi-shared".into(),
                mode: "shared".into(),
                requested_device_id: self.requested_device_id.clone(),
                actual_device_id: fmt.device_id.clone(),
                actual_device_name: fmt.device_name.clone(),
                sample_rate_hz: fmt.sample_rate_hz,
                bit_depth: fmt.bit_depth,
                channels: fmt.channels,
                is_float: fmt.is_float,
                underruns: self.sink.runtime.underruns.load(Ordering::Relaxed),
            },
            verification: SignalVerification {
                verified_bit_perfect: false,
                status: "shared-mixer".into(),
                notes: "Windows WASAPI 共享模式经过系统混音器；硬时钟由输出已播帧计数同步。".into(),
            },
        }
    }

    fn set_gain(&mut self, volume: f32, muted: bool, fade_ms: u32) {
        self.dsp_params.volume = volume;
        self.dsp_params.muted = muted;
        self.sink.runtime.gain.set(volume, muted, fade_ms);
    }

    fn command(&self, cmd: DecodeCommand) -> Result<(), String> {
        self.cmd_tx
            .send(cmd)
            .map_err(|_| "STALE_SESSION: 解码线程已停止".to_owned())?;
        self.sink.runtime.wake_decoder();
        Ok(())
    }

    fn shutdown(&mut self) -> Result<(), String> {
        self.sink.runtime.unlisten();
        let _ = self.command(DecodeCommand::Stop);
        self.cancelled.cancel();
        #[cfg(feature = "audio-benchmark")]
        let mut timer = std::time::Instant::now();
        let output = self.sink.stop_and_join();
        #[cfg(feature = "audio-benchmark")]
        let stop = lap(&mut timer);
        let decoder = self.decode_thread.take().map_or(Ok(()), JoinHandle::join);
        #[cfg(feature = "audio-benchmark")]
        {
            let mut times = self.stages.lock().unwrap();
            times.stop_output_us = stop;
            times.join_worker_us = lap(&mut timer);
        }
        output
            .and(decoder)
            .map_err(|_| "RELEASE_FAILED: 音频工作线程异常退出".to_owned())
    }
}

impl Drop for ActiveSlot {
    fn drop(&mut self) {
        if self.decode_thread.is_some() {
            let _ = self.shutdown();
        }
    }
}

enum Standby {
    Opening(OpeningOutput),
    Ready(Arc<OutputDevice>),
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutputLease {
    lease_id: u64,
    valid_for_ms: u64,
}

struct IdleOutput {
    device: Standby,
    lease_id: u64,
    requested_id: Option<String>,
    expires: tokio::time::Instant,
}

impl IdleOutput {
    fn claim(self, requested: &Option<String>) -> Option<Standby> {
        (self.requested_id == *requested && self.expires > tokio::time::Instant::now())
            .then_some(self.device)
    }
}

#[derive(Default)]
struct Slots {
    idle: Option<IdleOutput>,
    active: Option<ActiveSlot>,
    prepared: Option<ActiveSlot>,
    fading: Option<ActiveSlot>,
    releasing: bool,
}

impl Slots {
    fn cold(&self) -> bool {
        self.active.is_none() && self.prepared.is_none() && self.fading.is_none()
    }

    fn promote_transition(&mut self) {
        if let Some(next) = self
            .prepared
            .take_if(|slot| slot.sink.runtime.transition_started.load(Ordering::Acquire))
        {
            self.fading = self.active.replace(next);
        }
    }

    fn get_mut(&mut self, id: &str) -> Option<&mut ActiveSlot> {
        self.active
            .iter_mut()
            .chain(&mut self.prepared)
            .chain(&mut self.fading)
            .find(|slot| slot.slot_id == id)
    }
}

pub struct NativeAudioEngine {
    seq: AtomicU64,
    preparing: Mutex<Option<(u64, std::sync::Weak<DecodeCancel>)>>,
    slots: Arc<Mutex<Slots>>,
    released: Condvar,
    dsp_defaults: Mutex<DspParams>,
    preferred_device_id: Mutex<Option<String>>,
}

impl NativeAudioEngine {
    pub fn new() -> Self {
        Self {
            seq: AtomicU64::new(0),
            preparing: Mutex::new(None),
            slots: Arc::new(Mutex::new(Slots::default())),
            released: Condvar::new(),
            dsp_defaults: Mutex::new(DspParams::default()),
            preferred_device_id: Mutex::new(None),
        }
    }

    pub fn capabilities(&self) -> AudioCapabilities {
        let available = cfg!(windows);
        AudioCapabilities {
            backend: if available {
                "wasapi-shared".into()
            } else {
                "unavailable".into()
            },
            available,
            mode: "shared".into(),
            seek: available,
            eq: available,
            normalization: available,
            device_select: available,
            device_hotplug_pause: available,
            exclusive: false,
            bit_perfect: false,
            gapless: available,
            crossfade: available,
            native_scheduling: available,
            range_loop: available,
            supported_formats: vec![
                "mp3".into(),
                "flac".into(),
                "aac".into(),
                "m4a".into(),
                "wav".into(),
                "ogg".into(),
                "alac".into(),
            ],
        }
    }

    pub fn list_devices(&self) -> Vec<AudioDeviceInfo> {
        enumerate_output_devices()
    }

    fn next_slot_id(&self) -> String {
        let n = self.seq.fetch_add(1, Ordering::Relaxed) + 1;
        format!("native-{n}")
    }

    fn resolve_media_source(
        app: &AppHandle,
        req: &PrepareRequest,
        rt: tokio::runtime::Handle,
        cancelled: Arc<DecodeCancel>,
    ) -> Result<(Box<dyn MediaSource>, String, Option<String>), String> {
        // 1. 优先直读本地曲库文件（零 HTTP 往返）
        if let Some(local_id) = req.local_track_id.as_deref().filter(|s| !s.is_empty()) {
            if let Some(path) = local_music::resolve_local_track_path(app, &rt, local_id) {
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(str::to_ascii_lowercase);
                let file = File::open(&path)
                    .map_err(|e| format!("MEDIA_ACCESS_LOST: 无法打开本地音频 ({e})"))?;
                let src = LocalFileSource::open(file)
                    .map_err(|e| format!("MEDIA_ACCESS_LOST: 读取本地文件长度失败 ({e})"))?;
                return Ok((
                    Box::new(src),
                    "local".into(),
                    ext.or_else(|| req.ext_hint.clone()),
                ));
            }
        }

        // 2. 次优直读原生音频缓存文件（零网络开销）
        if let Some(grant) = req.native_cache_grant.as_deref().filter(|s| !s.is_empty()) {
            if let Some(net_guard::AudioProxyRoute::Playback(media)) =
                net_guard::lookup_audio_grant(grant).map(|g| g.proxy)
            {
                if media.active() {
                    if let Some((file, mime)) = app.state::<Arc<AudioCache>>().open(&media) {
                        if let Ok(src) = LocalFileSource::open(file) {
                            let ext = mime
                                .rsplit('/')
                                .next()
                                .map(|s| match s {
                                    "mpeg" => "mp3",
                                    "mp4" => "m4a",
                                    other => other,
                                })
                                .map(str::to_owned);
                            return Ok((
                                Box::new(src),
                                "cache".into(),
                                ext.or_else(|| req.ext_hint.clone()),
                            ));
                        }
                    }
                }
            }
        }

        // 3. 本地 file:// 或绝对路径
        if let Some(rest) = req.source_url.strip_prefix("file:///") {
            let p = PathBuf::from(rest);
            if p.is_file() {
                let ext = p
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(str::to_ascii_lowercase);
                let file =
                    File::open(&p).map_err(|e| format!("MEDIA_ACCESS_LOST: 无法打开文件 ({e})"))?;
                let src =
                    LocalFileSource::open(file).map_err(|e| format!("MEDIA_ACCESS_LOST: {e}"))?;
                return Ok((
                    Box::new(src),
                    "local".into(),
                    ext.or_else(|| req.ext_hint.clone()),
                ));
            }
        }

        // 4. 本地服务 /audio-proxy 或直接 HTTP(S) Range 流
        let full_url = if req.source_url.starts_with('/') {
            format!("http://127.0.0.1:27232{}", req.source_url)
        } else if req.source_url.starts_with("http://") || req.source_url.starts_with("https://") {
            req.source_url.clone()
        } else {
            return Err("UNSUPPORTED: 原生引擎暂不支持该临时媒体地址".into());
        };
        let src = HttpRangeSource::open(full_url, rt, cancelled)?;
        Ok((Box::new(src), "stream".into(), req.ext_hint.clone()))
    }

    fn spawn_slot(
        &self,
        slot_id: String,
        source_kind: String,
        quality: Option<String>,
        requested_device_id: Option<String>,
        mut decoder: AudioDecoder,
        initial_position_ms: u64,
        dsp_params: DspParams,
        sink: OutputSink,
        cancelled: Arc<DecodeCancel>,
    ) -> Result<ActiveSlot, String> {
        let mut landed_ms = 0u64;
        if initial_position_ms > 0 {
            landed_ms = decoder.seek_ms(initial_position_ms)?;
        }
        let decoded_info = decoder.info.clone();
        let out_rate = sink.format.sample_rate_hz;
        let timeline = Timeline::new(landed_ms, out_rate, None);
        let (cmd_tx, cmd_rx) = mpsc::channel::<DecodeCommand>();

        let ring = sink.ring();
        let sink_rt = sink.runtime.clone();
        sink_rt.gain.set(dsp_params.volume, dsp_params.muted, 0);
        sink_rt
            .limiter_active
            .store(dsp_params.limiter_active(out_rate), Ordering::Release);
        let cancel_prod = cancelled.clone();
        let clock = Arc::new(Mutex::new(timeline));
        let decoder_clock = clock.clone();
        #[cfg(feature = "audio-benchmark")]
        let stages = Arc::<Mutex<StageTimes>>::default();
        let mut pump = DecodePump {
            #[cfg(feature = "audio-benchmark")]
            stages: stages.clone(),
            resampler: StereoResampler::new(decoded_info.sample_rate_hz, out_rate),
            decoder,
            dsp: DspPipeline::new(out_rate, &dsp_params),
            raw: Vec::new(),
            converted: Vec::new(),
            pending: 0,
            written_frames: 0,
            timeline,
            next_boundary: None,
        };
        let remaining = decoded_info.total_frames.unwrap_or(0) as u128 * u128::from(out_rate)
            / u128::from(decoded_info.sample_rate_hz);
        sink_rt.total_frames.store(
            (remaining as u64).saturating_sub(landed_ms * u64::from(out_rate) / 1000),
            Ordering::Release,
        );
        // 首次只等待 80 ms PCM。后台分批补齐，本地保留 320 ms，网络流保留一秒。
        let samples_per_second = out_rate as usize * 2;
        let prefill = samples_per_second * 80 / 1000;
        let high_water = if source_kind == "stream" {
            samples_per_second
        } else {
            prefill * 4
        }
        .min(ring.capacity());
        // 极短本地素材直接确认 EOF，使首个设备批次即可使用精确尾帧安排交接。
        let frames = sink_rt.total_frames.load(Ordering::Acquire);
        let initial = if source_kind != "stream" && frames > 0 && frames < (high_water / 2) as u64 {
            (frames as usize + 1) * 2
        } else {
            prefill
        };
        #[cfg(feature = "audio-benchmark")]
        let mut timer = std::time::Instant::now();
        pump.fill(&ring, &sink_rt, initial)?;
        #[cfg(feature = "audio-benchmark")]
        let prefill_us = lap(&mut timer);
        let decode_thread = thread::Builder::new()
            .name(format!("ypm-decode-{slot_id}"))
            .spawn(move || {
                while !cancel_prod.is_cancelled() {
                    let buffered = ring.available_read();
                    let cmd = if sink_rt.eof.load(Ordering::Acquire)
                        || sink_rt.decode_failed.load(Ordering::Acquire)
                    {
                        // 终态只等待定位、设置或释放，无需定时轮询。
                        cmd_rx.recv().ok()
                    } else if buffered >= high_water {
                        let low = high_water / 2;
                        sink_rt.arm_refill(low);
                        match cmd_rx.try_recv() {
                            Ok(cmd) => {
                                sink_rt.arm_refill(0);
                                Some(cmd)
                            }
                            Err(mpsc::TryRecvError::Disconnected) => break,
                            Err(mpsc::TryRecvError::Empty) => {
                                if ring.available_read() > low {
                                    sink_rt.wait_for_refill(low);
                                }
                                continue;
                            }
                        }
                    } else {
                        cmd_rx.try_recv().ok()
                    };
                    match cmd {
                        Some(DecodeCommand::Stop) => break,
                        Some(DecodeCommand::UpdateDsp(params)) => pump.dsp.apply_params(&params),
                        Some(DecodeCommand::Reposition { target, reply }) => {
                            let result =
                                pump.reposition(target, &ring, &sink_rt, &decoder_clock, out_rate);
                            let _ = reply.send(result);
                        }
                        None => {
                            let target = (buffered + 4096).min(high_water);
                            if pump.fill(&ring, &sink_rt, target).is_err() {
                                sink_rt.fail_decode();
                            }
                        }
                    }
                }
            })
            .map_err(|e| format!("DECODE_FAILED: 无法启动解码线程 ({e})"))?;

        #[cfg(feature = "audio-benchmark")]
        {
            let mut times = stages.lock().unwrap();
            times.prefill_us = prefill_us;
            times.worker_us = lap(&mut timer);
        }

        Ok(ActiveSlot {
            #[cfg(feature = "audio-benchmark")]
            stages,
            slot_id,
            source_kind,
            quality,
            requested_device_id,
            decoded: decoded_info,
            sink,
            cancelled,
            timeline: clock,
            pending_loop_updates: 0,
            last_seek_seq: 0,
            clock_revision: AtomicU64::new(0),
            dsp_params,
            cmd_tx,
            decode_thread: Some(decode_thread),
            transition_from: None,
        })
    }

    // 播放意图只申请一个短时静默设备。重复申请转移取消权，不重复启动渲染线程。
    pub(super) fn preopen(&self, device_id: Option<String>) -> Option<OutputLease> {
        let id = device_id.or_else(|| self.preferred_device_id.lock().unwrap().clone());
        let mut slots = self.slots.lock().unwrap();
        if slots.releasing
            || !slots.cold()
            || self
                .preparing
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|(_, c)| c.strong_count() > 0)
        {
            return None;
        }
        let device = match slots.idle.take() {
            Some(output) => {
                // 刚归还的静默设备也可接管新播放意图，避免在解析音源期间过期重开。
                // 真正领取时 reopen 仍同步确认端点和设备状态。
                if output.requested_id != id {
                    slots.idle = Some(output);
                    return None;
                }
                output.device
            }
            None => Standby::Opening(open_shared_sink(id.clone()).ok()?),
        };
        Some(self.keep_output(&mut slots, device, id))
    }

    pub(super) fn cancel_preopen(&self, lease_id: u64) {
        let output = self
            .slots
            .lock()
            .unwrap()
            .idle
            .take_if(|output| output.lease_id == lease_id);
        drop(output);
    }

    // 在派发阻塞任务前登记，取消与提交在同一把锁内决定归属。
    pub(super) fn begin_prepare(&self, request_id: u64) -> Arc<DecodeCancel> {
        let cancelled = Arc::new(DecodeCancel::default());
        let mut pending = self.preparing.lock().unwrap();
        if let Some(previous) = pending
            .replace((request_id, Arc::downgrade(&cancelled)))
            .and_then(|(_, c)| c.upgrade())
        {
            previous.cancel();
        }
        cancelled
    }

    pub(super) fn cancel_prepare(&self, request_id: Option<u64>) {
        let mut pending = self.preparing.lock().unwrap();
        if let Some(cancel) = pending
            .take_if(|(id, _)| request_id.is_none_or(|r| r == *id))
            .and_then(|(_, c)| c.upgrade())
        {
            cancel.cancel();
        }
    }

    pub(super) fn prepare(
        &self,
        app: &AppHandle,
        req: PrepareRequest,
        rt: tokio::runtime::Handle,
        cancelled: Arc<DecodeCancel>,
    ) -> Result<PreparedSlot, String> {
        let dev_id = req
            .device_id
            .clone()
            .or_else(|| self.preferred_device_id.lock().unwrap().clone());
        // 首次播放让设备协商和音源探测并行。已有槽位或短时复用机会时不提前开设备。
        let (cold, idle) = {
            let mut slots = self.ready_slots();
            if cancelled.is_cancelled() {
                return Err("SUPERSEDED".into());
            }
            (slots.cold(), slots.idle.take())
        };
        // 一旦准备任务接管设备，慢速网络探测不再受空闲回收计时器影响。
        let standby = idle.and_then(|output| output.claim(&dev_id));
        let opening = (cold && standby.is_none())
            .then(|| open_shared_sink(dev_id.clone()))
            .transpose()?;
        #[cfg(feature = "audio-benchmark")]
        let mut timer = std::time::Instant::now();
        let (media, source_kind, ext_hint) =
            Self::resolve_media_source(app, &req, rt, cancelled.clone())?;
        #[cfg(feature = "audio-benchmark")]
        let resolve_us = lap(&mut timer);
        let decoder = AudioDecoder::open(media, ext_hint.as_deref())?;
        #[cfg(feature = "audio-benchmark")]
        let probe_us = lap(&mut timer);

        let mut dsp_params = self.dsp_defaults.lock().unwrap().clone();
        if let Some(v) = req.volume {
            dsp_params.volume = v.clamp(0.0, 1.0);
        }
        if let Some(m) = req.muted {
            dsp_params.muted = m;
        }
        if let Some(eq) = req.eq_enabled {
            dsp_params.eq_enabled = eq;
        }
        if let Some(gains) = &req.eq_gains {
            if gains.len() == 10 {
                for (i, g) in gains.iter().enumerate() {
                    dsp_params.eq_gains[i] = g.clamp(-12.0, 12.0);
                }
            }
        }
        if let Some(ndb) = req.normalization_db {
            dsp_params.normalization_db = ndb.clamp(-14.0, 6.0);
        }

        let sink = {
            let mut slots = self.ready_slots();
            if cancelled.is_cancelled() {
                return Err("SUPERSEDED".into());
            }
            slots = self.reap_completed_transition(slots)?;
            if slots.fading.is_some() {
                return Err("DEVICE_BUSY: 上一首仍在淡化输出".into());
            }
            if let Some(retired) = slots.prepared.take() {
                slots = self.retire(slots, [retired])?;
            }
            if cancelled.is_cancelled() {
                return Err("SUPERSEDED".into());
            }
            let peer = slots
                .active
                .as_ref()
                .filter(|active| active.requested_device_id == dev_id)
                .and_then(|active| active.sink.prepare_peer().ok());
            // 探测期间旧槽可能已经退出并交还了设备。
            let returned = slots.idle.take();
            drop(slots);
            let reused = peer.or_else(|| match standby.or_else(|| returned?.claim(&dev_id))? {
                Standby::Ready(device) => device.reopen(dev_id.as_deref()),
                Standby::Opening(device) => device.finish().ok(),
            });
            match reused {
                Some(sink) => sink,
                None => match opening {
                    Some(output) => output,
                    None => open_shared_sink(dev_id.clone())?,
                }
                .finish()?,
            }
        };
        if cancelled.is_cancelled() {
            return Err("SUPERSEDED".into());
        }
        #[cfg(feature = "audio-benchmark")]
        let output_wait_us = lap(&mut timer);
        let slot_id = self.next_slot_id();
        let slot = self.spawn_slot(
            slot_id.clone(),
            source_kind,
            req.quality,
            dev_id,
            decoder,
            req.initial_position_ms,
            dsp_params,
            sink,
            cancelled,
        )?;
        #[cfg(feature = "audio-benchmark")]
        {
            let mut times = slot.stages.lock().unwrap();
            times.device = slot.sink.format.open.clone();
            times.resolve_us = resolve_us;
            times.probe_us = probe_us;
            times.output_wait_us = output_wait_us;
        }
        let out = PreparedSlot {
            #[cfg(feature = "audio-benchmark")]
            dispatch: None,
            slot_id,
            duration_ms: slot.decoded.duration_ms.unwrap_or(0),
            position_ms: slot.current_position_ms(),
            signal_chain: slot.build_signal_chain(),
        };
        let mut slots = self.ready_slots();
        // 在同一次加锁中核对并移交取消权，后续准备不能再取消已提交的解码器。
        self.preparing
            .lock()
            .unwrap()
            .take_if(|(_, current)| current.as_ptr() == Arc::as_ptr(&slot.cancelled))
            .ok_or("SUPERSEDED")?;
        let handle = app.clone();
        let id = slot.slot_id.clone();
        let emit_queued = Arc::new(AtomicBool::new(false));
        slot.sink.runtime.listen(move || {
            // 合并在途唤醒并在恢复后读取最新时钟快照直推前端，省去事件后二次读钟 IPC 且避免重放过期终态。
            if emit_queued.swap(true, Ordering::AcqRel) {
                return;
            }
            let id = id.clone();
            let queued = emit_queued.clone();
            crate::dispatch_after_resume(&handle, move |app| {
                queued.store(false, Ordering::Release);
                let engine = app.state::<NativeAudioEngine>();
                // 设备切换可能占用槽锁。主线程只尝试读取，繁忙时由前端合并补读。
                if let Ok(mut slots) = engine.slots.try_lock() {
                    slots.promote_transition();
                    let clock = slots.get_mut(&id).map(|slot| slot.clock());
                    drop(slots);
                    if let Some(clock) = clock {
                        let _ = app.emit_to("main", "native-audio-event", &clock);
                    }
                } else {
                    let _ = app.emit_to("main", "native-audio-event", serde_json::json!({"slotId": id}));
                };
            });
        });
        slots.prepared = Some(slot);
        Ok(out)
    }

    #[cfg(test)]
    fn stage(&self, slot: ActiveSlot) -> Result<(), String> {
        let mut slots = self.ready_slots();
        if let Some(previous) = slots.prepared.take() {
            slots = self.retire(slots, [previous])?;
        }
        slots.prepared = Some(slot);
        Ok(())
    }

    // 只有改变输出权的操作需要等待旧设备退出，读时钟和发送定位请求仍可进行。
    fn ready_slots(&self) -> MutexGuard<'_, Slots> {
        self.released
            .wait_while(self.slots.lock().unwrap(), |slots| slots.releasing)
            .unwrap()
    }

    fn retire<'a>(
        &'a self,
        mut slots: MutexGuard<'a, Slots>,
        retired: impl IntoIterator<Item = ActiveSlot>,
    ) -> Result<MutexGuard<'a, Slots>, String> {
        slots.releasing = true;
        drop(slots);
        let mut result = Ok(());
        for mut slot in retired {
            result = result.and(slot.shutdown());
        }
        let mut slots = self.slots.lock().unwrap();
        slots.releasing = false;
        self.released.notify_all();
        result.map(|()| slots)
    }

    pub fn start(&self, slot_id: &str) -> Result<ClockReading, String> {
        let mut slots = self.ready_slots();
        let mut retired_slot_id = None;
        slots.promote_transition();
        if let Some(next) = slots.prepared.take_if(|slot| slot.slot_id == slot_id) {
            next.sink.cancel_transition();
            if let Some(mut old) = slots.active.replace(next) {
                retired_slot_id = Some(std::mem::take(&mut old.slot_id));
                #[cfg(feature = "audio-benchmark")]
                let previous = old.stages.clone();
                slots = self.retire(slots, [old])?;
                #[cfg(feature = "audio-benchmark")]
                {
                    let prior = previous.lock().unwrap();
                    let active = slots.active.as_ref().unwrap();
                    let mut times = active.stages.lock().unwrap();
                    times.stop_output_us = prior.stop_output_us;
                    times.join_worker_us = prior.join_worker_us;
                }
            }
        }
        let slot = slots
            .active
            .as_ref()
            .filter(|slot| slot.slot_id == slot_id)
            .ok_or("STALE_SESSION: 音频槽位不存在或已被释放")?;
        if slot.sink.runtime.device_lost.load(Ordering::Acquire) {
            return Err("DEVICE_LOST: 输出设备已断开".into());
        }
        if slot.sink.runtime.decode_failed.load(Ordering::Acquire) {
            return Err("DECODE_FAILED: 音频解码失败".into());
        }
        slot.sink.start();
        Ok(ClockReading {
            retired_slot_id,
            ..slot.clock()
        })
    }

    pub fn schedule_transition(
        &self,
        from_slot_id: &str,
        to_slot_id: &str,
        fade_ms: u32,
    ) -> Result<ClockReading, String> {
        let mut slots = self.ready_slots();
        slots.promote_transition();
        if let Some(active) = slots.active.as_ref().filter(|slot| {
            slot.slot_id == to_slot_id && slot.transition_from.as_deref() == Some(from_slot_id)
        }) {
            return Ok(active.clock());
        }
        let Slots {
            active, prepared, ..
        } = &mut *slots;
        let from = active
            .as_ref()
            .filter(|slot| slot.slot_id == from_slot_id)
            .ok_or("STALE_SESSION: 活动槽位不存在")?;
        let next = prepared
            .as_mut()
            .filter(|slot| slot.slot_id == to_slot_id)
            .ok_or("STALE_SESSION: 预备槽位不存在")?;
        if from.pending_loop_updates != 0 || from.timeline.lock().unwrap().rule.is_some() {
            return Err("INVALID_ARGUMENT: 区间循环期间禁止自动衔接".into());
        }
        from.sink.schedule(&next.sink, fade_ms)?;
        next.transition_from = Some(from_slot_id.to_owned());
        Ok(next.clock())
    }

    pub fn cancel_transition(&self, slot_id: &str) -> Result<ClockReading, String> {
        let mut slots = self.ready_slots();
        slots.promote_transition();
        // 后继开始出声后，取消淡化保留已经接管的后继。
        let keep_id = if slots
            .fading
            .as_ref()
            .is_some_and(|slot| slot.slot_id == slot_id)
        {
            slots.active.as_ref().unwrap().slot_id.clone()
        } else {
            slot_id.to_owned()
        };
        slots
            .get_mut(&keep_id)
            .ok_or("STALE_SESSION: 槽位不存在")?
            .sink
            .cancel_transition();
        if slots
            .active
            .as_ref()
            .is_some_and(|slot| slot.slot_id == keep_id)
        {
            if let Some(old) = slots.fading.take() {
                slots = self.retire(slots, [old])?;
            }
        }
        let slot = slots.get_mut(&keep_id).ok_or("STALE_SESSION: 槽位不存在")?;
        if slot.sink.runtime.transition_started.load(Ordering::Acquire) {
            slot.sink.runtime.complete_transition();
        }
        Ok(slot.clock())
    }

    pub fn pause(&self, slot_id: &str) -> Result<ClockReading, String> {
        let mut slots = self.ready_slots();
        let slot = slots
            .get_mut(slot_id)
            .ok_or("STALE_SESSION: 音频槽位不存在")?;
        slot.sink.pause();
        Ok(slot.clock())
    }

    pub fn seek(&self, slot_id: &str, position_ms: u64, seek_seq: u64) -> Result<u64, String> {
        self.reposition(slot_id, Reposition::Seek(position_ms), seek_seq)
    }

    pub fn set_range_loop(&self, slot_id: &str, rule: Option<RangeLoop>) -> Result<u64, String> {
        self.reposition(slot_id, Reposition::SetLoop(rule), 0)
    }

    fn reposition(&self, slot_id: &str, target: Reposition, seek_seq: u64) -> Result<u64, String> {
        let mut slots = self.slots.lock().unwrap();
        slots.promote_transition();
        if slots
            .fading
            .as_ref()
            .is_some_and(|slot| slot.slot_id == slot_id)
        {
            return Err("STALE_SESSION: 后继已经接管输出".into());
        }
        let slot = slots
            .get_mut(slot_id)
            .ok_or("STALE_SESSION: 音频槽位不存在")?;
        if let Reposition::SetLoop(Some(rule)) = target {
            rule.validate(slot.decoded.duration_ms)?;
        }
        if seek_seq > 0 && seek_seq < slot.last_seek_seq {
            return Err("SUPERSEDED".into());
        }
        if seek_seq > 0 {
            slot.last_seek_seq = seek_seq;
        }
        // 预约与规则提交共用槽位锁，解码线程等待输出清空期间也不能重新预约。
        let updating_loop = matches!(target, Reposition::SetLoop(_));
        slot.sink.request_cancel_transition();
        let (tx, rx) = mpsc::sync_channel(1);
        slot.command(DecodeCommand::Reposition { target, reply: tx })?;
        if updating_loop {
            slot.pending_loop_updates += 1;
        }
        drop(slots);
        let result = rx
            .recv()
            .unwrap_or_else(|_| Err("SEEK_FAILED: 定位响应中断".into()));
        let mut slots = self.ready_slots();
        slots.promote_transition();
        if let Some(slot) = slots.get_mut(slot_id) {
            if updating_loop {
                slot.pending_loop_updates -= 1;
            }
            // 推进槽内读钟版本，确保定位/区间变更前发出的事件在版本顺序上严格落后。
            slot.clock_revision.fetch_add(1, Ordering::Relaxed);
        }
        if slots
            .active
            .as_ref()
            .is_some_and(|slot| slot.slot_id == slot_id)
        {
            if let Some(old) = slots.fading.take() {
                slots = self.retire(slots, [old])?;
            }
            if let Some(active) = slots
                .active
                .as_ref()
                .filter(|slot| slot.sink.runtime.transition_started.load(Ordering::Acquire))
            {
                active.sink.runtime.complete_transition();
            }
        }
        result
    }

    pub fn set_gain(
        &self,
        slot_id: Option<&str>,
        volume: f32,
        muted: bool,
        fade_ms: u32,
    ) -> Result<(), String> {
        let volume = volume.clamp(0.0, 1.0);
        if let Some(id) = slot_id {
            let mut slots = self.slots.lock().unwrap();
            slots.promote_transition();
            let update_fading = slots
                .active
                .as_ref()
                .is_some_and(|active| active.slot_id == id);
            let slot = slots.get_mut(id).ok_or("STALE_SESSION: 音频槽位不存在")?;
            slot.set_gain(volume, muted, fade_ms);
            if update_fading {
                if let Some(fading) = slots.fading.as_mut() {
                    fading.set_gain(volume, muted, fade_ms);
                }
            }
            return Ok(());
        }
        // 兼容旧客户端的全局音量指令。
        {
            let mut defaults = self.dsp_defaults.lock().unwrap();
            defaults.volume = volume;
            defaults.muted = muted;
        }
        let mut slots = self.slots.lock().unwrap();
        let Slots {
            active,
            prepared,
            fading,
            ..
        } = &mut *slots;
        for slot in active.iter_mut().chain(prepared).chain(fading) {
            slot.set_gain(volume, muted, fade_ms);
        }
        Ok(())
    }

    pub fn configure_dsp(&self, eq_enabled: bool, eq_gains: &[f32], normalization_db: f32) {
        let mut defaults = self.dsp_defaults.lock().unwrap();
        defaults.eq_enabled = eq_enabled;
        if eq_gains.len() == 10 {
            for (i, g) in eq_gains.iter().enumerate() {
                defaults.eq_gains[i] = g.clamp(-12.0, 12.0);
            }
        }
        defaults.normalization_db = normalization_db.clamp(-14.0, 6.0);
        let updated = defaults.clone();
        drop(defaults);

        let mut slots = self.slots.lock().unwrap();
        let Slots {
            active,
            prepared,
            fading,
            ..
        } = &mut *slots;
        for slot in active.iter_mut().chain(prepared).chain(fading) {
            slot.dsp_params.eq_enabled = updated.eq_enabled;
            slot.dsp_params.eq_gains = updated.eq_gains;
            slot.dsp_params.normalization_db = updated.normalization_db;
            slot.sink.runtime.limiter_active.store(
                slot.dsp_params
                    .limiter_active(slot.sink.format.sample_rate_hz),
                Ordering::Release,
            );
            let _ = slot.command(DecodeCommand::UpdateDsp(slot.dsp_params.clone()));
        }
    }

    pub fn set_preferred_device(&self, device_id: Option<String>) {
        *self.preferred_device_id.lock().unwrap() =
            device_id.filter(|s| !s.is_empty() && s != "default");
    }

    fn reap_completed_transition<'a>(
        &'a self,
        mut slots: MutexGuard<'a, Slots>,
    ) -> Result<MutexGuard<'a, Slots>, String> {
        slots.promote_transition();
        let completed = slots.active.as_ref().is_some_and(|slot| {
            slot.sink
                .runtime
                .transition_completed
                .load(Ordering::Acquire)
        });
        if completed {
            if let Some(old) = slots.fading.take() {
                slots = self.retire(slots, [old])?;
            }
        }
        Ok(slots)
    }

    #[cfg(any(windows, test))]
    pub(crate) fn can_run_in_background(&self, slot_id: &str) -> bool {
        // 主线程不能等待解码、释放或设备确认。挂起前和完成回调都核对真实输出权。
        let Ok(slots) = self.slots.try_lock() else {
            return false;
        };
        let Some(active) = slots.active.as_ref() else {
            return false;
        };
        let rt = &active.sink.runtime;
        if slots.releasing
            || slots.fading.is_some()
            || active.slot_id != slot_id
            || active.pending_loop_updates != 0
            || !rt.playing.load(Ordering::Acquire)
            || rt.buffering.load(Ordering::Acquire)
            || rt.device_lost.load(Ordering::Acquire)
            || rt.decode_failed.load(Ordering::Acquire)
        {
            return false;
        }
        active.timeline.try_lock().is_ok_and(|t| t.rule.is_some())
            || slots.prepared.as_ref().is_some_and(|next| {
                next.transition_from.as_deref() == Some(slot_id)
                    && active.sink.has_scheduled_peer(&next.sink)
            })
    }

    pub fn read_spectrum(&self, slot_id: &str) -> Option<Vec<u8>> {
        let samples = {
            // 交接或定位持锁时直接跳帧，不与播放命令争抢。
            let slots = self.slots.try_lock().ok()?;
            let active = slots.active.as_ref()?;
            let rt = &active.sink.runtime;
            if active.slot_id != slot_id || !rt.playing.load(Ordering::Acquire) {
                return None;
            }
            rt.spectrum.take()?
        };
        Some(super::spectrum::summarize(samples))
    }

    pub fn read_clock(&self, slot_id: &str) -> Result<ClockReading, String> {
        let mut slots = self.slots.lock().unwrap();
        slots.promote_transition();
        let slot = slots.get_mut(slot_id).ok_or("STALE_SESSION")?;
        let clock = slot.clock();
        #[cfg(feature = "audio-benchmark")]
        let clock = ClockReading {
            stages: Some(slot.stages.lock().unwrap().clone()),
            #[cfg(windows)]
            render: slot.sink.render_snapshot(),
            ..clock
        };
        Ok(clock)
    }

    pub fn signal_chain(&self) -> Option<AudioSignalChain> {
        let mut slots = self.slots.lock().unwrap();
        slots.promote_transition();
        slots
            .active
            .as_ref()
            .or(slots.prepared.as_ref())
            .map(ActiveSlot::build_signal_chain)
    }

    // 短时复用只保留已清空的共享输出。超时任务不持有引擎或设备的强引用。
    fn keep_output(&self, slots: &mut Slots, device: Standby, id: Option<String>) -> OutputLease {
        let lease_id = self.seq.fetch_add(1, Ordering::Relaxed) + 1;
        let valid_for_ms = 1000;
        let expires = tokio::time::Instant::now() + Duration::from_millis(valid_for_ms);
        slots.idle = Some(IdleOutput {
            device,
            lease_id,
            requested_id: id,
            expires,
        });
        let weak = Arc::downgrade(&self.slots);
        tokio::spawn(async move {
            tokio::time::sleep_until(expires).await;
            if let Some(slots) = weak.upgrade() {
                let idle = slots
                    .lock()
                    .unwrap()
                    .idle
                    .take_if(|o| o.lease_id == lease_id);
                if let Some(output) = idle {
                    tokio::task::spawn_blocking(move || drop(output));
                }
            }
        });
        OutputLease {
            lease_id,
            valid_for_ms,
        }
    }

    /// 确认旧槽位静默且解码线程退出。全量释放同时关闭空闲设备和设备观察线程。
    pub fn dispose(&self, slot_id: Option<&str>) -> Result<(), String> {
        if slot_id.is_none() {
            self.cancel_prepare(None);
        }
        let mut slots = self.ready_slots();
        let idle = if slot_id.is_none() {
            slots.idle.take()
        } else {
            None
        };
        let matches = |slot: &mut ActiveSlot| slot_id.is_none_or(|id| id == slot.slot_id);
        let active = slots.active.take_if(matches);
        let prepared = slots.prepared.take_if(matches);
        let fading = slots.fading.take_if(matches);
        if active.is_some() || prepared.is_some() || fading.is_some() {
            let reuse = if slot_id.is_some()
                && slots.prepared.is_none()
                && slots.fading.is_none()
                && tokio::runtime::Handle::try_current().is_ok()
            {
                active.as_ref().and_then(|slot| {
                    Some((
                        slot.sink.reusable_device()?,
                        slot.requested_device_id.clone(),
                    ))
                })
            } else {
                None
            };
            slots = self.retire(slots, active.into_iter().chain(prepared).chain(fading))?;
            if let Some((device, id)) = reuse {
                self.keep_output(&mut slots, Standby::Ready(device), id);
            }
        }
        drop(slots);
        drop(idle);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::decoder::build_test_wav;
    use crate::audio::source::MemorySource;

    #[cfg(target_os = "windows")]
    mod practice;

    #[cfg(feature = "audio-benchmark")]
    mod formats;

    fn prepare_virtual(
        engine: &NativeAudioEngine,
        sample_rate: u32,
        frames: usize,
        out_rate: u32,
        initial_ms: u64,
        capture: bool,
    ) -> (String, Option<Arc<Mutex<Vec<f32>>>>) {
        let wav = build_test_wav(sample_rate, frames, 440.0);
        let decoder = AudioDecoder::open(Box::new(MemorySource::new(wav)), Some("wav")).unwrap();
        let sink = {
            let slots = engine.slots.lock().unwrap();
            slots
                .active
                .as_ref()
                .filter(|active| {
                    active.sink.format.sample_rate_hz == out_rate
                        && !active.sink.runtime.device_lost.load(Ordering::Acquire)
                })
                .and_then(|active| active.sink.prepare_peer().ok())
                .unwrap_or_else(|| {
                    OutputSink::open_virtual(
                        out_rate,
                        Arc::new(SpscRing::new(192_000 * 2)),
                        capture,
                    )
                })
        };
        let cap = sink.captured.clone();
        let slot_id = engine.next_slot_id();
        let dsp = engine.dsp_defaults.lock().unwrap().clone();
        let slot = engine
            .spawn_slot(
                slot_id.clone(),
                "local".into(),
                Some("lossless".into()),
                None,
                decoder,
                initial_ms,
                dsp,
                sink,
                Arc::new(DecodeCancel::default()),
            )
            .unwrap();
        engine.stage(slot).unwrap();
        (slot_id, cap)
    }

    #[test]
    fn range_loop_matches_pcm_across_packet_boundaries_and_releases_on_clear() {
        let engine = NativeAudioEngine::new();
        let (id, capture) = prepare_virtual(&engine, 48_000, 96_000, 48_000, 0, true);
        let capture = capture.unwrap();
        let rule = RangeLoop {
            start_ms: 137,
            end_ms: 1279,
        };
        engine.set_range_loop(&id, Some(rule)).unwrap();
        let first = 1279 * 48 * 2;
        let start = 137 * 48 * 2;
        let period = first - start;
        engine.start(&id).unwrap();
        wait_until(|| capture.lock().unwrap().len() >= first + period * 2);
        let paused = engine.pause(&id).unwrap();
        assert!(!paused.ended && !paused.decode_failed);
        {
            let samples = capture.lock().unwrap();
            assert_eq!(&samples[start..first], &samples[first..first + period]);
            assert_eq!(
                &samples[start..first],
                &samples[first + period..first + period * 2]
            );
            assert_eq!(
                paused.position_ms,
                137 + ((samples.len() - first) % period / 96) as u64
            );
        }
        assert_eq!(engine.seek(&id, 1500, 2).unwrap(), 137);
        assert_eq!(engine.set_range_loop(&id, None).unwrap(), 137);
        assert_eq!(engine.seek(&id, 100, 1).unwrap_err(), "SUPERSEDED");
        assert!(!engine.read_clock(&id).unwrap().playing);
        capture.lock().unwrap().clear();
        engine.start(&id).unwrap();
        wait_until(|| engine.read_clock(&id).unwrap().ended);
        assert_eq!(capture.lock().unwrap().len(), (2000 - 137) * 96);
        engine.dispose(None).unwrap();
        assert!(engine.set_range_loop(&id, Some(rule)).is_err());
    }

    #[test]
    fn range_loop_blocks_transitions_and_rejects_invalid_bounds() {
        let engine = NativeAudioEngine::new();
        let (id, capture) = prepare_virtual(&engine, 44_100, 88_200, 48_000, 0, true);
        let capture = capture.unwrap();
        for (start_ms, end_ms) in [(0, 999), (1500, 1200), (1000, 2001)] {
            let rule = RangeLoop { start_ms, end_ms };
            assert!(engine.set_range_loop(&id, Some(rule)).is_err());
        }
        let rule = RangeLoop {
            start_ms: 500,
            end_ms: 2000,
        };
        engine.set_range_loop(&id, Some(rule)).unwrap();
        engine.start(&id).unwrap();
        wait_until(|| capture.lock().unwrap().len() >= 5000 * 96);
        {
            let samples = capture.lock().unwrap();
            assert_eq!(
                &samples[2000 * 96..3500 * 96],
                &samples[3500 * 96..5000 * 96]
            );
        }
        assert!(!engine.read_clock(&id).unwrap().decode_failed);
        let (next, _) = prepare_virtual(&engine, 48_000, 96_000, 48_000, 0, false);
        assert!(engine.schedule_transition(&id, &next, 500).is_err());
        assert!(!engine.read_clock(&next).unwrap().playing);
        engine.dispose(None).unwrap();
    }

    #[test]
    fn master_gain_reaches_prebuffered_pcm_and_isolated_slots() {
        let engine = NativeAudioEngine::new();
        engine.set_gain(None, 0.0, true, 0).unwrap();
        let (first, capture) = prepare_virtual(&engine, 48_000, 9600, 48_000, 0, true);
        engine.set_gain(Some(&first), 0.5, false, 0).unwrap();
        engine.start(&first).unwrap();
        wait_until(|| engine.read_clock(&first).unwrap().ended);
        let capture = capture.unwrap();
        let samples = capture.lock().unwrap();
        let peak = samples.iter().copied().fold(0.0_f32, f32::max);
        assert!((peak - 0.25).abs() < 0.001);
        assert_eq!(samples.len(), 9600 * 2);
        drop(samples);
        capture.lock().unwrap().clear();
        let (next, next_capture) = prepare_virtual(&engine, 48_000, 9600, 48_000, 0, true);
        engine.set_gain(Some(&next), 0.8, true, 0).unwrap();
        assert_eq!(engine.signal_chain().unwrap().processing.volume, 0.5);
        let started = engine.start(&next).unwrap();
        assert_eq!(started.retired_slot_id.as_deref(), Some(first.as_str()));
        assert!(engine.read_clock(&next).unwrap().retired_slot_id.is_none());
        assert!(engine.set_gain(Some(&first), 1.0, false, 0).is_err());
        wait_until(|| engine.read_clock(&next).unwrap().ended);
        let capture = next_capture.unwrap();
        let samples = capture.lock().unwrap();
        assert_eq!(samples.len(), 9600 * 2);
        assert!(samples.iter().all(|sample| *sample == 0.0));
    }

    #[test]
    fn silent_prepare_handoff_seek_dsp_and_device_lost_pause() {
        let engine = NativeAudioEngine::new();
        // 1. 静默预备（不输出任何样本）
        let (s1, cap1) = prepare_virtual(&engine, 48_000, 24_000, 48_000, 0, true);
        thread::sleep(Duration::from_millis(25));
        assert!(cap1.as_ref().unwrap().lock().unwrap().is_empty());

        // 2. 启动后推进硬件时钟与产出真实 PCM，验证信号链字段完整
        let c = engine.start(&s1).unwrap();
        assert!(c.playing);
        let chain = engine.signal_chain().unwrap();
        assert_eq!(chain.decode.sample_rate_hz, 48_000);
        assert!(!chain.processing.resampled);
        assert_eq!(chain.output.backend, "wasapi-shared");

        // 3. 精确 Seek 与过时 seek_seq 拒绝
        let landed = engine.seek(&s1, 250, 2).unwrap();
        assert!((landed as i64 - 250).abs() <= 10);
        assert_eq!(engine.seek(&s1, 100, 1).unwrap_err(), "SUPERSEDED");

        // 4. 在线切换 EQ 与音量，信号链立即反映处理图顺序
        engine.configure_dsp(
            true,
            &[3.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
            -2.0,
        );
        engine.set_gain(None, 0.5, false, 0).unwrap();
        let chain2 = engine.signal_chain().unwrap();
        assert!(chain2.processing.eq_enabled);
        assert!(chain2.processing.limiter_active);
        assert!((chain2.processing.volume - 0.5).abs() < 0.01);

        // 5. 模拟设备断开（WIN-01）：自动暂停且拒绝继续 start
        {
            let slots = engine.slots.lock().unwrap();
            let rt = &slots.active.as_ref().unwrap().sink.runtime;
            rt.device_lost.store(true, Ordering::Release);
            rt.playing.store(false, Ordering::Release);
        }
        assert!(engine.read_clock(&s1).unwrap().device_lost);
        assert!(engine.start(&s1).unwrap_err().contains("DEVICE_LOST"));

        // 6. 新槽位启动时原子接管并释放旧槽位，幂等 dispose 归零
        let (s2, _) = prepare_virtual(&engine, 44_100, 22_050, 48_000, 0, false);
        assert!(engine.start(&s2).unwrap().playing);
        assert!(engine.signal_chain().unwrap().processing.resampled);
        assert!(engine.read_clock(&s1).is_err());

        engine.dispose(None).unwrap();
        engine.dispose(None).unwrap();
        assert!(engine.signal_chain().is_none());
    }

    #[test]
    fn background_requires_the_current_slot_and_an_observed_live_plan() {
        let engine = NativeAudioEngine::new();
        let (id, capture) = prepare_virtual(&engine, 48_000, 96_000, 48_000, 0, true);
        engine.start(&id).unwrap();
        engine.pause(&id).unwrap();
        let (next, _) = prepare_virtual(&engine, 48_000, 96_000, 48_000, 0, false);
        engine.schedule_transition(&id, &next, 0).unwrap();
        assert!(!engine.can_run_in_background(&id));
        let capture = capture.unwrap();
        let held = capture.lock().unwrap();
        engine.start(&id).unwrap();
        wait_until(|| engine.can_run_in_background(&id));
        assert!(!engine.can_run_in_background(&next));
        {
            let slots = engine.slots.lock().unwrap();
            slots
                .active
                .as_ref()
                .unwrap()
                .sink
                .request_cancel_transition();
        }
        assert!(!engine.can_run_in_background(&id));
        drop(held);
        engine.dispose(None).unwrap();
    }

    #[test]
    fn range_loop_blocks_late_transition_while_waiting_for_output() {
        let engine = NativeAudioEngine::new();
        let (id, capture) = prepare_virtual(&engine, 48_000, 96_000, 48_000, 0, true);
        let capture = capture.unwrap();
        let held = capture.lock().unwrap();
        engine.start(&id).unwrap();
        let runtime = {
            let slots = engine.slots.lock().unwrap();
            slots.active.as_ref().unwrap().sink.runtime.clone()
        };
        wait_until(|| runtime.played_frames.load(Ordering::Acquire) > 0);
        let (next, _) = prepare_virtual(&engine, 48_000, 96_000, 48_000, 0, false);
        let rule = RangeLoop {
            start_ms: 200,
            end_ms: 1400,
        };
        thread::scope(|scope| {
            let update = scope.spawn(|| engine.set_range_loop(&id, Some(rule)));
            wait_until(|| runtime.waiting_for_flush());
            assert!(!engine.can_run_in_background(&id));
            let reservation = engine.schedule_transition(&id, &next, 500);
            drop(held);
            assert!(reservation.unwrap_err().contains("INVALID_ARGUMENT"));
            update.join().unwrap().unwrap();
        });
        wait_until(|| engine.can_run_in_background(&id));
        engine.set_range_loop(&id, None).unwrap();
        assert!(!engine.can_run_in_background(&id));
        engine.schedule_transition(&id, &next, 500).unwrap();
        engine.dispose(None).unwrap();
    }

    #[test]
    fn pause_during_seek_survives_output_flush() {
        let engine = NativeAudioEngine::new();
        let (id, capture) = prepare_virtual(&engine, 48_000, 48_000, 48_000, 0, true);
        let capture = capture.unwrap();
        // 将渲染线程停在首批帧写入处，确保暂停发生在定位等待清空的窗口内。
        let held = capture.lock().unwrap();
        let runtime = {
            let slots = engine.slots.lock().unwrap();
            slots.prepared.as_ref().unwrap().sink.runtime.clone()
        };
        engine.start(&id).unwrap();
        wait_until(|| runtime.played_frames.load(Ordering::Acquire) > 0);
        thread::scope(|scope| {
            let seek = scope.spawn(|| engine.seek(&id, 350, 1));
            wait_until(|| runtime.waiting_for_flush());
            let pause = scope.spawn(|| engine.pause(&id));
            wait_until(|| !runtime.playing.load(Ordering::Acquire));
            drop(held);
            assert_eq!(seek.join().unwrap().unwrap(), 350);
            assert!(!pause.join().unwrap().unwrap().playing);
        });
        let clock = engine.read_clock(&id).unwrap();
        assert!(!clock.playing);
        assert_eq!(clock.position_ms, 350);
        engine.dispose(None).unwrap();
    }

    fn wait_until(ready: impl Fn() -> bool) {
        let deadline = std::time::Instant::now() + Duration::from_millis(800);
        while !ready() {
            assert!(std::time::Instant::now() < deadline, "等待音频线程超时");
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn release_waits_for_output_without_holding_slot_lock() {
        let engine = NativeAudioEngine::new();
        let (old, capture) = prepare_virtual(&engine, 48_000, 48_000, 48_000, 0, true);
        let capture = capture.unwrap();
        let held = capture.lock().unwrap();
        let runtime = {
            let slots = engine.slots.lock().unwrap();
            slots.prepared.as_ref().unwrap().sink.runtime.clone()
        };
        engine.start(&old).unwrap();
        wait_until(|| runtime.played_frames.load(Ordering::Acquire) > 0);
        let (next, _) = prepare_virtual(&engine, 48_000, 48_000, 48_000, 0, false);
        thread::scope(|scope| {
            let release = scope.spawn(|| engine.dispose(Some(&old)));
            wait_until(|| runtime.stop.load(Ordering::Acquire));
            assert!(!release.is_finished());
            let start = scope.spawn(|| engine.start(&next));
            assert!(!engine.read_clock(&next).unwrap().playing);
            let seek = scope.spawn(|| engine.seek(&next, 20, 1));
            assert!(!seek.is_finished());
            assert!(!start.is_finished());
            drop(held);
            release.join().unwrap().unwrap();
            seek.join().unwrap().unwrap();
            start.join().unwrap().unwrap();
        });
        assert!(engine.read_clock(&old).is_err());
        engine.dispose(None).unwrap();
    }

    #[test]
    fn failed_worker_join_is_reported_after_releasing_all_slots() {
        let engine = NativeAudioEngine::new();
        let (id, _) = prepare_virtual(&engine, 48_000, 24_000, 48_000, 0, false);
        engine.start(&id).unwrap();
        prepare_virtual(&engine, 48_000, 24_000, 48_000, 0, false);
        {
            let mut slots = engine.slots.lock().unwrap();
            let active = slots.active.as_mut().unwrap();
            let decoder = active.decode_thread.take().unwrap();
            active.decode_thread = Some(thread::spawn(move || {
                decoder.join().unwrap();
                panic!("模拟解码线程退出失败");
            }));
        }
        assert!(engine.dispose(None).unwrap_err().contains("RELEASE_FAILED"));
        assert!(engine.signal_chain().is_none());
        engine.dispose(None).unwrap();
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn preopen_transfers_cancellation_without_reopening_or_retaining_output() {
        let engine = NativeAudioEngine::new();
        let id = Some("ypm-test-missing-endpoint".to_owned());
        let old = engine.preopen(id.clone()).unwrap();
        let before = tokio::time::Instant::now();
        let newer = engine.preopen(id).unwrap();
        assert_ne!(old.lease_id, newer.lease_id);
        assert!(engine.preopen(None).is_none());
        engine.cancel_preopen(old.lease_id);
        {
            let slots = engine.slots.lock().unwrap();
            let output = slots.idle.as_ref().unwrap();
            assert_eq!(output.lease_id, newer.lease_id);
            assert!(output.expires >= before + Duration::from_millis(newer.valid_for_ms));
        }
        engine.cancel_preopen(newer.lease_id);
        assert!(engine.slots.lock().unwrap().idle.is_none());
    }

    #[test]
    fn late_cancellation_cannot_stop_the_next_prepare() {
        let engine = NativeAudioEngine::new();
        let old = engine.begin_prepare(1);
        let current = engine.begin_prepare(2);
        assert!(old.is_cancelled());
        engine.cancel_prepare(Some(1));
        assert!(!current.is_cancelled());
        engine.cancel_prepare(Some(2));
        assert!(current.is_cancelled());
        let last = engine.begin_prepare(3);
        engine.dispose(None).unwrap();
        assert!(last.is_cancelled());
    }

    #[tokio::test]
    async fn new_play_intent_renews_an_idle_device_and_owns_its_cancellation() {
        let engine = NativeAudioEngine::new();
        let (id, _) = prepare_virtual(&engine, 48_000, 192_000, 48_000, 0, false);
        engine.start(&id).unwrap();
        engine.dispose(Some(&id)).unwrap();
        let device = {
            let slots = engine.slots.lock().unwrap();
            let Standby::Ready(device) = &slots.idle.as_ref().unwrap().device else {
                panic!("归还的设备应当就绪")
            };
            Arc::downgrade(device)
        };
        let old = engine.preopen(None).unwrap();
        assert!(engine.preopen(Some("other".into())).is_none());
        let current = engine.preopen(None).unwrap();
        engine.cancel_preopen(old.lease_id);
        assert!(device.upgrade().is_some());
        engine.cancel_preopen(current.lease_id);
        assert!(device.upgrade().is_none());
    }

    #[tokio::test]
    async fn idle_output_expires_and_handoff_never_retains_it() {
        let engine = NativeAudioEngine::new();
        let play = || {
            let (id, _) = prepare_virtual(&engine, 48_000, 192_000, 48_000, 0, false);
            engine.start(&id).unwrap();
            id
        };
        let id = play();
        engine.pause(&id).unwrap();
        engine.dispose(Some(&id)).unwrap();
        assert!(engine.slots.lock().unwrap().idle.is_none());

        let id = play();
        engine.dispose(Some(&id)).unwrap();
        assert!(engine.read_clock(&id).is_err());
        assert!(engine.slots.lock().unwrap().idle.is_some());
        engine.dispose(None).unwrap();
        assert!(engine.slots.lock().unwrap().idle.is_none());

        let id = play();
        engine.dispose(Some(&id)).unwrap();
        let device = {
            let slots = engine.slots.lock().unwrap();
            let Standby::Ready(device) = &slots.idle.as_ref().unwrap().device else {
                panic!("已释放的输出应保留就绪设备")
            };
            Arc::downgrade(device)
        };
        tokio::time::timeout(Duration::from_secs(3), async {
            while device.upgrade().is_some() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await
        .unwrap();
        assert!(engine.slots.lock().unwrap().idle.is_none());
    }

    #[test]
    fn prepared_slot_limits_local_read_ahead_without_decoding_to_eof() {
        let engine = NativeAudioEngine::new();
        prepare_virtual(&engine, 48_000, 192_000, 48_000, 0, false);
        let slots = engine.slots.lock().unwrap();
        let sink = &slots.prepared.as_ref().unwrap().sink;
        let ring = sink.ring();
        wait_until(|| ring.available_read() >= 320 * 96);
        assert!(ring.available_read() < 400 * 96);
        assert!(!sink.runtime.eof.load(Ordering::Acquire));
        assert_eq!(sink.runtime.played_frames.load(Ordering::Acquire), 0);
    }

    #[test]
    fn au02_exact_frame_count_rendered_to_eof() {
        let engine = NativeAudioEngine::new();
        let (sid, cap) = prepare_virtual(&engine, 48_000, 9_600, 48_000, 0, true);
        engine.start(&sid).unwrap();
        for _ in 0..80 {
            if engine.read_clock(&sid).unwrap().ended {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let clock = engine.read_clock(&sid).unwrap();
        assert!(clock.ended);
        assert_eq!(clock.underruns, 0);
        let rendered_frames = cap.unwrap().lock().unwrap().len() / 2;
        assert_eq!(rendered_frames, 9_600);
        engine.dispose(None).unwrap();
    }
}
