//! Windows WASAPI 共享模式输出、设备枚举与输出端点监测。
//!
//! 实时渲染线程严格遵守 ARCHITECTURE.md 6.2 节边界：
//! 预分配帧缓冲，仅通过无锁 SPSC 环形缓冲拉取样本并更新原子计数，零阻塞锁、零堆分配、零 I/O。

use crate::audio::dsp::{GainControl, OutputGain};
use crate::audio::ring::SpscRing;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[cfg(all(windows, feature = "audio-benchmark"))]
use super::benchmark::render;
#[cfg(feature = "audio-benchmark")]
use super::benchmark::{lap, OpenTimes};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioDeviceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
    pub sample_rate_hz: Option<u32>,
    pub channels: Option<u32>,
    pub bit_depth: Option<u32>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NegotiatedFormat {
    #[cfg(feature = "audio-benchmark")]
    #[serde(skip)]
    pub(super) open: OpenTimes,
    pub device_id: String,
    pub device_name: String,
    pub sample_rate_hz: u32,
    pub channels: u32,
    pub bit_depth: u32,
    pub is_float: bool,
    pub buffer_frames: u32,
}

const STREAMING: u8 = 0;
const FLUSH_REQUESTED: u8 = 1;
const FLUSHED: u8 = 2;

// 等待者先取序号再检查业务条件。即使确认早于入睡，地址比较也会立即返回。
#[derive(Default)]
struct ControlAck(AtomicUsize);

impl ControlAck {
    fn signal(&self) {
        self.0.fetch_add(1, Ordering::Release);
        #[cfg(windows)]
        unsafe {
            windows::Win32::System::Threading::WakeByAddressAll(self.0.as_ptr().cast());
        }
    }

    fn wait(&self, ready: impl Fn() -> bool, deadline: Option<Instant>) -> bool {
        loop {
            let seen = self.0.load(Ordering::Acquire);
            if ready() {
                return true;
            }
            let timeout = match deadline {
                Some(end) => match end.checked_duration_since(Instant::now()) {
                    Some(left) => left.as_millis() as u32 + 1,
                    None => return false,
                },
                None => u32::MAX,
            };
            #[cfg(windows)]
            unsafe {
                // 原子量和序号均由当前调用持有，虚假唤醒后重新检查条件。
                let _ = windows::Win32::System::Threading::WaitOnAddress(
                    self.0.as_ptr().cast(),
                    std::ptr::from_ref(&seen).cast(),
                    std::mem::size_of::<usize>(),
                    timeout,
                );
            }
            #[cfg(not(windows))]
            if self.0.load(Ordering::Acquire) == seen {
                thread::sleep(Duration::from_millis(u64::from(timeout.min(1))));
            }
        }
    }
}

pub struct SinkRuntime {
    pub(super) spectrum: super::spectrum::SpectrumTap,
    renderer: OnceLock<Arc<dyn Fn() + Send + Sync>>,
    observer: OnceLock<thread::Thread>,
    event_pending: AtomicBool,
    refill_below: AtomicUsize,
    listener: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    pub playing: AtomicBool,
    seek_state: AtomicU8,
    seek_ack: ControlAck,
    pub stop: AtomicBool,
    stopped: AtomicBool,
    generation: AtomicU64,
    pub gain: GainControl,
    pub limiter_active: AtomicBool,
    pub eof: AtomicBool,
    pub ended: AtomicBool,
    pub decode_failed: AtomicBool,
    pub device_lost: AtomicBool,
    pub buffering: AtomicBool,
    pub played_frames: AtomicU64,
    pub total_frames: AtomicU64,
    pub transition_started: AtomicBool,
    pub transition_completed: AtomicBool,
    end_at: AtomicU64,
    pub underruns: AtomicU64,
}

impl SinkRuntime {
    pub fn new() -> Self {
        Self {
            spectrum: super::spectrum::SpectrumTap::new(),
            renderer: OnceLock::new(),
            observer: OnceLock::new(),
            event_pending: AtomicBool::new(false),
            refill_below: AtomicUsize::new(0),
            listener: Mutex::new(None),
            playing: AtomicBool::new(false),
            seek_state: AtomicU8::new(STREAMING),
            seek_ack: ControlAck::default(),
            stop: AtomicBool::new(true),
            stopped: AtomicBool::new(true),
            generation: AtomicU64::new(0),
            gain: GainControl::new(),
            limiter_active: AtomicBool::new(false),
            eof: AtomicBool::new(false),
            ended: AtomicBool::new(false),
            decode_failed: AtomicBool::new(false),
            device_lost: AtomicBool::new(false),
            buffering: AtomicBool::new(false),
            played_frames: AtomicU64::new(0),
            total_frames: AtomicU64::new(0),
            transition_started: AtomicBool::new(false),
            transition_completed: AtomicBool::new(false),
            end_at: AtomicU64::new(u64::MAX),
            underruns: AtomicU64::new(0),
        }
    }

    fn reset(&self) {
        self.spectrum.reset();
        self.refill_below.store(0, Ordering::Release);
        self.event_pending.store(false, Ordering::Release);
        self.playing.store(false, Ordering::Release);
        self.seek_state.store(STREAMING, Ordering::Release);
        self.eof.store(false, Ordering::Release);
        self.ended.store(false, Ordering::Release);
        self.decode_failed.store(false, Ordering::Release);
        self.device_lost.store(false, Ordering::Release);
        self.buffering.store(false, Ordering::Release);
        self.played_frames.store(0, Ordering::Release);
        self.total_frames.store(0, Ordering::Release);
        self.transition_started.store(false, Ordering::Release);
        self.transition_completed.store(false, Ordering::Release);
        self.end_at.store(u64::MAX, Ordering::Release);
        self.underruns.store(0, Ordering::Release);
        self.gain.set(1.0, false, 0);
        self.generation.fetch_add(1, Ordering::Release);
        self.stop.store(false, Ordering::Release);
        self.stopped.store(false, Ordering::Release);
    }

    fn wake_renderer(&self) {
        if let Some(renderer) = self.renderer.get() {
            renderer();
        }
    }

    // 先发布低水位，再由解码线程复查命令与缓冲。0 表示无需等待。
    pub(super) fn arm_refill(&self, samples: usize) {
        self.refill_below.store(samples, Ordering::SeqCst);
    }

    pub(super) fn wake_decoder(&self) {
        if self.refill_below.swap(0, Ordering::SeqCst) != 0 {
            #[cfg(windows)]
            unsafe {
                windows::Win32::System::Threading::WakeByAddressSingle(
                    self.refill_below.as_ptr().cast(),
                );
            }
        }
    }

    pub(super) fn wait_for_refill(&self, samples: usize) {
        #[cfg(windows)]
        {
            use windows::Win32::System::Threading::{WaitOnAddress, INFINITE};
            // 槽位的 Arc 在等待期间持有该原子量，命令先到时值已变为 0，立即返回。
            unsafe {
                let _ = WaitOnAddress(
                    self.refill_below.as_ptr().cast(),
                    std::ptr::from_ref(&samples).cast(),
                    std::mem::size_of::<usize>(),
                    INFINITE,
                );
            }
        }
        #[cfg(not(windows))]
        if self.refill_below.load(Ordering::Acquire) == samples {
            thread::sleep(Duration::from_millis(8));
        }
    }

    fn notify(&self) {
        if !self.event_pending.swap(true, Ordering::AcqRel) {
            if let Some(observer) = self.observer.get() {
                observer.unpark();
            }
        }
    }

    // 订阅与派发只在控制线程和设备观察线程执行。渲染线程只设置标志并唤醒。
    pub(super) fn listen(&self, listener: impl Fn() + Send + Sync + 'static) {
        *self.listener.lock().unwrap() = Some(Arc::new(listener));
        self.dispatch_pending();
    }

    pub(super) fn unlisten(&self) {
        self.listener.lock().unwrap().take();
    }

    fn dispatch_pending(&self) {
        if !self.event_pending.load(Ordering::Acquire) {
            return;
        }
        let listener = {
            let listener = self.listener.lock().unwrap();
            if listener.is_none() || !self.event_pending.swap(false, Ordering::AcqRel) {
                return;
            }
            listener.clone()
        };
        if let Some(listener) = listener {
            listener();
        }
    }

    pub(super) fn complete_transition(&self) {
        if !self.transition_completed.swap(true, Ordering::AcqRel) {
            self.notify();
        }
    }

    fn has_pending_output(&self) -> bool {
        self.played_frames.load(Ordering::Acquire) > 0 && !self.ended.load(Ordering::Acquire)
    }

    pub fn fail_decode(&self) {
        self.playing.store(false, Ordering::Release);
        self.buffering.store(false, Ordering::Release);
        self.decode_failed.store(true, Ordering::Release);
        self.notify();
    }

    // 定位和用户播放意图独立。等待仅发生在解码线程，渲染线程负责清空旧帧。
    pub fn begin_seek(&self) -> Result<(), String> {
        self.seek_state.store(FLUSH_REQUESTED, Ordering::Release);
        self.wake_renderer();
        let deadline = Instant::now() + Duration::from_secs(1);
        let stopped =
            || self.stop.load(Ordering::Acquire) || self.device_lost.load(Ordering::Acquire);
        if !self.seek_ack.wait(
            || stopped() || self.seek_state.load(Ordering::Acquire) == FLUSHED,
            Some(deadline),
        ) {
            self.end_seek();
            return Err("SEEK_FAILED: 等待输出清空超时".into());
        }
        if stopped() {
            self.end_seek();
            return Err("DEVICE_LOST: 输出线程已停止".into());
        }
        Ok(())
    }

    pub fn end_seek(&self) {
        self.end_at.store(u64::MAX, Ordering::Release);
        self.seek_state.store(STREAMING, Ordering::Release);
        self.wake_renderer();
    }

    #[cfg(test)]
    pub fn waiting_for_flush(&self) -> bool {
        self.seek_state.load(Ordering::Acquire) == FLUSH_REQUESTED
    }
}

struct OutputLane {
    ring: Arc<SpscRing>,
    runtime: Arc<SinkRuntime>,
    leased: AtomicBool,
}

impl OutputLane {
    fn new(ring: Arc<SpscRing>) -> Self {
        Self {
            ring,
            runtime: Arc::new(SinkRuntime::new()),
            leased: AtomicBool::new(false),
        }
    }
}

// 两条 lane 在设备打开时固定，控制线程只发布原子命令。
struct OutputShared {
    #[cfg(all(windows, feature = "audio-benchmark"))]
    profile: Option<render::Counters>,
    lanes: [OutputLane; 2],
    stop: AtomicBool,
    finished: AtomicBool,
    failed: AtomicBool,
    device_lost: AtomicBool,
    paused: AtomicBool,
    pause_ack: AtomicBool,
    control_ack: ControlAck,
    command: AtomicU64,
    observed_command: AtomicU64,
    fade_started: AtomicBool,
}

const COMMAND_SHIFT: u32 = 34;
const COMMAND_SCHEDULE: u64 = 1 << 33;

impl OutputShared {
    fn new(ring: Arc<SpscRing>) -> Self {
        Self {
            #[cfg(all(windows, feature = "audio-benchmark"))]
            profile: std::env::var_os("YPM_BENCH_RENDER").map(|_| render::Counters::default()),
            lanes: [
                OutputLane::new(ring),
                OutputLane::new(Arc::new(SpscRing::new(192_000 * 2))),
            ],
            stop: AtomicBool::new(false),
            finished: AtomicBool::new(false),
            failed: AtomicBool::new(false),
            device_lost: AtomicBool::new(false),
            paused: AtomicBool::new(true),
            pause_ack: AtomicBool::new(true),
            control_ack: ControlAck::default(),
            command: AtomicU64::new(0),
            observed_command: AtomicU64::new(0),
            fade_started: AtomicBool::new(false),
        }
    }

    fn bind_renderer(&self, wake: impl Fn() + Send + Sync + 'static) {
        let wake = Arc::new(wake);
        for lane in &self.lanes {
            lane.runtime.renderer.get_or_init(|| wake.clone());
        }
    }

    fn publish(&self, lane: usize, fade_frames: Option<u32>) -> u64 {
        let flags = ((lane as u64) << 32)
            | fade_frames.map_or(0, |frames| COMMAND_SCHEDULE | u64::from(frames));
        let old = self
            .command
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |old| {
                Some(((old >> COMMAND_SHIFT).wrapping_add(1) << COMMAND_SHIFT) | flags)
            })
            .unwrap();
        self.lanes[lane].runtime.wake_renderer();
        ((old >> COMMAND_SHIFT).wrapping_add(1) << COMMAND_SHIFT) | flags
    }

    fn wait_for(&self, ready: impl Fn() -> bool) {
        self.control_ack
            .wait(|| ready() || self.finished.load(Ordering::Acquire), None);
    }

    fn acknowledge_pause(&self) {
        // 淡化可能在暂停请求发出时刚好启动。设备静默后统一确认两路状态。
        if !self.pause_ack.load(Ordering::Acquire) {
            for lane in &self.lanes {
                lane.runtime.playing.store(false, Ordering::Release);
            }
            self.pause_ack.store(true, Ordering::Release);
            self.control_ack.signal();
        }
    }

    fn needs_flush(&self) -> bool {
        self.lanes.iter().any(|lane| {
            let rt = &lane.runtime;
            (rt.seek_state.load(Ordering::Acquire) == FLUSH_REQUESTED
                || (rt.stop.load(Ordering::Acquire) && !rt.stopped.load(Ordering::Acquire)))
                && rt.has_pending_output()
        })
    }

    fn stop_render(&self, handle: JoinHandle<()>) {
        self.stop.store(true, Ordering::Release);
        self.lanes[0].runtime.wake_renderer();
        let _ = handle.join();
    }

    fn finish(&self) {
        let lost = self.device_lost.load(Ordering::Acquire);
        for lane in &self.lanes {
            lane.runtime.playing.store(false, Ordering::Release);
            lane.runtime.device_lost.store(lost, Ordering::Release);
            lane.runtime.stopped.store(true, Ordering::Release);
            lane.runtime.seek_ack.signal();
            if lost {
                lane.runtime.notify();
            }
        }
        self.pause_ack.store(true, Ordering::Release);
        self.finished.store(true, Ordering::Release);
        self.control_ack.signal();
        if let Some(observer) = self.lanes[0].runtime.observer.get() {
            observer.unpark();
        }
    }
}

struct OutputFinish(Arc<OutputShared>);

impl Drop for OutputFinish {
    fn drop(&mut self) {
        if thread::panicking() {
            self.0.failed.store(true, Ordering::Release);
            self.0.device_lost.store(true, Ordering::Release);
        }
        self.0.finish();
    }
}

pub(super) struct OutputDevice {
    format: NegotiatedFormat,
    shared: Arc<OutputShared>,
    render: Option<JoinHandle<()>>,
    observer: Option<JoinHandle<()>>,
    #[cfg(test)]
    captured: Option<Arc<std::sync::Mutex<Vec<f32>>>>,
}

impl Drop for OutputDevice {
    fn drop(&mut self) {
        if let Some(handle) = self.render.take() {
            self.shared.stop_render(handle);
        }
        if let Some(handle) = self.observer.take() {
            let _ = handle.join();
        }
    }
}

impl OutputDevice {
    // 旧槽位退出后才能重新取得输出。默认端点可能在两次设备监测之间改变。
    pub(super) fn reopen(self: Arc<Self>, requested: Option<&str>) -> Option<OutputSink> {
        #[cfg(feature = "audio-benchmark")]
        let mut timer = Instant::now();
        #[cfg(windows)]
        if !win_wasapi::matches_endpoint(requested, &self.format.device_id) {
            return None;
        }
        #[cfg(not(windows))]
        let _ = requested;
        let sink = OutputSink::claim(self, 0).ok()?;
        #[cfg(feature = "audio-benchmark")]
        let sink = {
            let mut sink = sink;
            sink.format.open.recheck_us = lap(&mut timer);
            sink
        };
        Some(sink)
    }
}

pub struct OutputSink {
    pub format: NegotiatedFormat,
    pub runtime: Arc<SinkRuntime>,
    device: Arc<OutputDevice>,
    lane: usize,
    #[cfg(test)]
    pub captured: Option<Arc<std::sync::Mutex<Vec<f32>>>>,
}

impl OutputSink {
    #[cfg(all(windows, feature = "audio-benchmark"))]
    pub(super) fn render_snapshot(&self) -> Option<render::Snapshot> {
        self.device
            .shared
            .profile
            .as_ref()
            .map(render::Counters::snapshot)
    }

    fn claim(device: Arc<OutputDevice>, index: usize) -> Result<Self, String> {
        let lane = &device.shared.lanes[index];
        lane.leased
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| "DEVICE_BUSY: 双路输出仍在使用".to_owned())?;
        // 上一个生产者已经退出，消费者已确认停止，才允许复用固定 lane。
        lane.ring.clear();
        lane.runtime.reset();
        // 重置会清理旧槽位状态，必须在此之后核对设备级终态。
        if device.shared.device_lost.load(Ordering::Acquire)
            || device.shared.finished.load(Ordering::Acquire)
        {
            lane.leased.store(false, Ordering::Release);
            return Err("DEVICE_LOST: 输出设备已断开".into());
        }
        Ok(Self {
            format: device.format.clone(),
            runtime: lane.runtime.clone(),
            lane: index,
            #[cfg(test)]
            captured: device.captured.clone(),
            device,
        })
    }

    pub fn ring(&self) -> Arc<SpscRing> {
        self.device.shared.lanes[self.lane].ring.clone()
    }

    pub(super) fn reusable_device(&self) -> Option<Arc<OutputDevice>> {
        // 暂停确认后的后端交接、双路输出和未起播的预备槽都必须正常释放。
        (self.runtime.playing.load(Ordering::Acquire)
            && !self.device.shared.paused.load(Ordering::Acquire)
            && Arc::strong_count(&self.device) == 1)
            .then(|| self.device.clone())
    }

    pub fn prepare_peer(&self) -> Result<Self, String> {
        Self::claim(self.device.clone(), 1 - self.lane)
    }

    pub fn same_device(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.device, &other.device)
    }

    #[cfg(any(windows, test))]
    pub fn has_scheduled_peer(&self, next: &Self) -> bool {
        let shared = &self.device.shared;
        let command = shared.command.load(Ordering::Acquire);
        self.same_device(next)
            && command & COMMAND_SCHEDULE != 0
            && ((command >> 32) & 1) == self.lane as u64
            && shared.observed_command.load(Ordering::Acquire) == command
            && !next.runtime.transition_started.load(Ordering::Acquire)
            && !next.runtime.decode_failed.load(Ordering::Acquire)
            && !next.runtime.stop.load(Ordering::Acquire)
    }

    pub fn schedule(&self, next: &Self, fade_ms: u32) -> Result<(), String> {
        if !self.same_device(next) || self.lane == next.lane {
            return Err("UNSUPPORTED: 衔接需要使用同一个输出设备".into());
        }
        if next.runtime.stop.load(Ordering::Acquire)
            || next.runtime.decode_failed.load(Ordering::Acquire)
            || next.runtime.device_lost.load(Ordering::Acquire)
        {
            return Err("STALE_SESSION: 后继槽位不可用".into());
        }
        let frames = (u64::from(fade_ms) * u64::from(self.format.sample_rate_hz) / 1000)
            .min(u64::from(u32::MAX)) as u32;
        let flags = ((self.lane as u64) << 32) | COMMAND_SCHEDULE | u64::from(frames);
        if !next.runtime.transition_started.load(Ordering::Acquire)
            && self.device.shared.command.load(Ordering::Acquire) & ((1 << COMMAND_SHIFT) - 1)
                != flags
        {
            self.device.shared.publish(self.lane, Some(frames));
        }
        Ok(())
    }

    pub fn request_cancel_transition(&self) -> Option<u64> {
        let shared = &self.device.shared;
        let current = shared.command.load(Ordering::Acquire);
        if current & COMMAND_SCHEDULE == 0
            && shared.observed_command.load(Ordering::Acquire) == current
        {
            return None;
        }
        Some(shared.publish(self.lane, None))
    }

    pub fn cancel_transition(&self) {
        if let Some(command) = self.request_cancel_transition() {
            let shared = &self.device.shared;
            shared.wait_for(|| shared.observed_command.load(Ordering::Acquire) >= command);
        }
    }

    pub fn start(&self) {
        let shared = &self.device.shared;
        self.runtime.playing.store(true, Ordering::Release);
        if shared.fade_started.load(Ordering::Acquire) {
            for lane in &shared.lanes {
                if !lane.runtime.stop.load(Ordering::Acquire)
                    && !lane.runtime.ended.load(Ordering::Acquire)
                {
                    lane.runtime.playing.store(true, Ordering::Release);
                }
            }
        }
        shared.paused.store(false, Ordering::Release);
        self.runtime.wake_renderer();
    }

    pub fn pause(&self) {
        let shared = &self.device.shared;
        shared.pause_ack.store(false, Ordering::Release);
        shared.paused.store(true, Ordering::Release);
        for lane in &shared.lanes {
            lane.runtime.playing.store(false, Ordering::Release);
        }
        self.runtime.wake_renderer();
        shared.wait_for(|| shared.pause_ack.load(Ordering::Acquire));
    }

    pub fn stop_and_join(&mut self) -> thread::Result<()> {
        if self.runtime.stopped.load(Ordering::Acquire) {
            return Ok(());
        }
        self.runtime.playing.store(false, Ordering::Release);
        self.runtime.stop.store(true, Ordering::Release);
        let shared = &self.device.shared;
        shared.publish(1 - self.lane, None);
        shared.wait_for(|| self.runtime.stopped.load(Ordering::Acquire));
        if shared.failed.load(Ordering::Acquire) {
            return Err(Box::new("输出线程异常退出"));
        }
        Ok(())
    }

    /// 虚拟设备复用正式混音器，以内存接收样本，不访问宿主机声卡。
    #[cfg(test)]
    pub fn open_virtual(sample_rate_hz: u32, ring: Arc<SpscRing>, capture_samples: bool) -> Self {
        let shared = Arc::new(OutputShared::new(ring));
        let rt = shared.clone();
        let captured = capture_samples.then(|| Arc::new(std::sync::Mutex::new(Vec::new())));
        let cap = captured.clone();
        let handle = thread::spawn(move || {
            let _finish = OutputFinish(rt.clone());
            let renderer = thread::current();
            rt.bind_renderer(move || renderer.unpark());
            let mut mixer = RenderMixer::new(sample_rate_hz, 480);
            let mut scratch = vec![0.0; 480 * 2];
            let mut submitted = 0;
            while !rt.stop.load(Ordering::Acquire) {
                if rt.device_lost.load(Ordering::Acquire) {
                    break;
                }
                mixer.service_controls(&rt, true);
                mixer.acknowledge(&rt, submitted);
                if rt.paused.load(Ordering::Acquire) {
                    rt.acknowledge_pause();
                    thread::park();
                    continue;
                }
                let got = mixer.render(&rt, &mut scratch, submitted);
                if got > 0 {
                    if let Some(ref capture) = cap {
                        capture
                            .lock()
                            .unwrap()
                            .extend_from_slice(&scratch[..got * 2]);
                    }
                    submitted += got as u64;
                } else {
                    thread::sleep(Duration::from_millis(1));
                }
            }
        });
        let device = Arc::new(OutputDevice {
            format: NegotiatedFormat {
                #[cfg(feature = "audio-benchmark")]
                open: OpenTimes::default(),
                device_id: "virtual-test".into(),
                device_name: "Virtual Acoustic Sink".into(),
                sample_rate_hz,
                channels: 2,
                bit_depth: 32,
                is_float: true,
                buffer_frames: 480,
            },
            shared,
            render: Some(handle),
            observer: None,
            captured,
        });
        Self::claim(device, 0).unwrap()
    }
}

impl Drop for OutputSink {
    fn drop(&mut self) {
        let _ = self.stop_and_join();
        self.device.shared.lanes[self.lane]
            .leased
            .store(false, Ordering::Release);
    }
}

struct Fade {
    from: usize,
    total: u64,
    progress: u64,
    started: bool,
}

// 唯一渲染线程持有，循环只读原子命令和固定的两个 SPSC。
struct RenderMixer {
    rate: u32,
    gains: [OutputGain; 2],
    generations: [u64; 2],
    scratch: Vec<f32>,
    command: u64,
    fade: Option<Fade>,
}

impl RenderMixer {
    fn new(rate: u32, frames: usize) -> Self {
        Self {
            rate,
            gains: [OutputGain::new(rate), OutputGain::new(rate)],
            generations: [0; 2],
            scratch: vec![0.0; frames * 2],
            command: 0,
            fade: None,
        }
    }

    fn service_controls(&mut self, shared: &OutputShared, flushed: bool) {
        let mut changed = false;
        for (index, lane) in shared.lanes.iter().enumerate() {
            let rt = &lane.runtime;
            let generation = rt.generation.load(Ordering::Acquire);
            if generation != self.generations[index] {
                self.generations[index] = generation;
                self.gains[index] = OutputGain::new(self.rate);
            }
            // 在设备检查后到达的定位或停止请求必须等下一轮清空，不能提前确认。
            if rt.stop.load(Ordering::Acquire)
                && !rt.stopped.load(Ordering::Acquire)
                && (flushed || !rt.has_pending_output())
            {
                lane.ring.clear();
                rt.stopped.store(true, Ordering::Release);
                if rt.seek_state.load(Ordering::Acquire) == FLUSH_REQUESTED {
                    rt.seek_ack.signal();
                }
                changed = true;
            }
            if rt.seek_state.load(Ordering::Acquire) == FLUSH_REQUESTED
                && (flushed || !rt.has_pending_output())
            {
                lane.ring.clear();
                self.gains[index].reset();
                rt.buffering.store(false, Ordering::Release);
                rt.seek_state.store(FLUSHED, Ordering::Release);
                rt.seek_ack.signal();
            }
        }
        let command = shared.command.load(Ordering::Acquire);
        if command != self.command {
            self.command = command;
            let lane = ((command >> 32) & 1) as usize;
            if command & COMMAND_SCHEDULE != 0 {
                shared.fade_started.store(false, Ordering::Release);
                self.fade = Some(Fade {
                    from: lane,
                    total: command as u32 as u64,
                    progress: 0,
                    started: false,
                });
            } else {
                if shared.fade_started.swap(false, Ordering::AcqRel) {
                    shared.lanes[1 - lane]
                        .runtime
                        .playing
                        .store(false, Ordering::Release);
                }
                self.fade = None;
            }
            shared.observed_command.store(command, Ordering::Release);
            changed = true;
        }
        if changed {
            shared.control_ack.signal();
        }
    }

    fn acknowledge(&self, shared: &OutputShared, consumed: u64) {
        for lane in &shared.lanes {
            let rt = &lane.runtime;
            let end_at = rt.end_at.load(Ordering::Acquire);
            if end_at != u64::MAX && end_at <= consumed && !rt.ended.load(Ordering::Acquire) {
                rt.playing.store(false, Ordering::Release);
                rt.ended.store(true, Ordering::Release);
                rt.notify();
            }
        }
        if let Some(fade) = self.fade.as_ref().filter(|fade| fade.started) {
            if shared.lanes[fade.from]
                .runtime
                .ended
                .load(Ordering::Acquire)
            {
                if shared.fade_started.swap(false, Ordering::AcqRel) {
                    shared.lanes[1 - fade.from].runtime.complete_transition();
                }
            }
        }
    }

    fn ready(shared: &OutputShared, lane: usize) -> bool {
        let input = &shared.lanes[lane];
        input.ring.available_read() > 0
            && !input.runtime.stop.load(Ordering::Acquire)
            && !input.runtime.decode_failed.load(Ordering::Acquire)
            && input.runtime.seek_state.load(Ordering::Acquire) == STREAMING
    }

    fn wants_output(&self, shared: &OutputShared) -> bool {
        shared.lanes.iter().any(|lane| {
            lane.runtime.playing.load(Ordering::Acquire)
                && lane.runtime.seek_state.load(Ordering::Acquire) == STREAMING
        }) || self.fade.as_ref().is_some_and(|fade| {
            !fade.started
                && Self::ready(shared, 1 - fade.from)
                && (shared.lanes[fade.from]
                    .runtime
                    .playing
                    .load(Ordering::Acquire)
                    || shared.lanes[fade.from]
                        .runtime
                        .ended
                        .load(Ordering::Acquire))
        })
    }

    fn consume(input: &OutputLane, gain: &mut OutputGain, samples: &mut [f32], at: u64) -> usize {
        let rt = &input.runtime;
        if !rt.playing.load(Ordering::Acquire)
            || rt.stop.load(Ordering::Acquire)
            || rt.seek_state.load(Ordering::Acquire) != STREAMING
        {
            samples.fill(0.0);
            return 0;
        }
        let frames = samples.len() / 2;
        let got = input.ring.pop_slice(samples) / 2;
        samples[got * 2..].fill(0.0);
        gain.process(
            &mut samples[..got * 2],
            &rt.gain,
            rt.limiter_active.load(Ordering::Relaxed),
        );
        rt.spectrum.capture(&samples[..got * 2]);
        rt.played_frames.fetch_add(got as u64, Ordering::Relaxed);
        let low = rt.refill_below.load(Ordering::Acquire);
        if low != 0 && input.ring.available_read() <= low {
            rt.wake_decoder();
        }
        let eof = rt.eof.load(Ordering::Acquire);
        if eof && input.ring.available_read() == 0 {
            let _ = rt.end_at.compare_exchange(
                u64::MAX,
                at + got as u64,
                Ordering::Release,
                Ordering::Relaxed,
            );
        }
        let buffering = got < frames && !eof;
        rt.buffering.store(buffering, Ordering::Release);
        if buffering {
            rt.underruns.fetch_add(1, Ordering::Relaxed);
        }
        got
    }

    // 预约可能持续整首歌。重叠区以外的单路直接输出，暂停期间仍保留淡化包络。
    fn render_segment(&mut self, shared: &OutputShared, output: &mut [f32], at: u64) -> usize {
        let mixing = self.fade.as_mut().filter(|fade| fade.started);
        if let Some(fade) = mixing.as_ref() {
            // 包络走完时原曲仍可能有未确认的尾帧。短后继先结束也不能恢复原曲增益。
            if shared.lanes[fade.from]
                .runtime
                .ended
                .load(Ordering::Acquire)
                && fade.progress >= fade.total
            {
                let next = 1 - fade.from;
                return Self::consume(&shared.lanes[next], &mut self.gains[next], output, at);
            }
        } else {
            let lane = usize::from(shared.lanes[1].runtime.playing.load(Ordering::Acquire));
            if !shared.lanes[1 - lane]
                .runtime
                .playing
                .load(Ordering::Acquire)
            {
                return Self::consume(&shared.lanes[lane], &mut self.gains[lane], output, at);
            }
        }
        let other = &mut self.scratch[..output.len()];
        let first = Self::consume(&shared.lanes[0], &mut self.gains[0], output, at);
        let second = Self::consume(&shared.lanes[1], &mut self.gains[1], other, at);
        let extent = first.max(second);
        if let Some(fade) = mixing {
            for (frame, (a, b)) in output
                .chunks_exact_mut(2)
                .zip(other.chunks_exact(2))
                .enumerate()
            {
                let phase = if fade.total == 0 {
                    1.0
                } else {
                    ((fade.progress + frame as u64 + 1) as f32 / fade.total as f32).min(1.0)
                };
                let (gain_a, gain_b) = if fade.from == 0 {
                    (1.0 - phase, phase)
                } else {
                    (phase, 1.0 - phase)
                };
                a[0] = a[0] * gain_a + b[0] * gain_b;
                a[1] = a[1] * gain_a + b[1] * gain_b;
            }
            fade.progress += extent as u64;
        } else {
            for (a, b) in output.iter_mut().zip(other.iter()) {
                *a += *b;
            }
        }
        extent
    }

    fn render(&mut self, shared: &OutputShared, output: &mut [f32], at: u64) -> usize {
        if self.fade.is_none() {
            return self.render_segment(shared, output, at);
        }
        let (mut offset, mut produced) = (0, 0);
        let frames = output.len() / 2;
        while offset < frames {
            let mut count = frames - offset;
            if let Some(fade) = self.fade.as_mut() {
                let from = &shared.lanes[fade.from];
                let next = &shared.lanes[1 - fade.from];
                if !fade.started
                    && (from.runtime.playing.load(Ordering::Acquire)
                        || from.runtime.ended.load(Ordering::Acquire))
                {
                    let eof = from.runtime.eof.load(Ordering::Acquire);
                    let total = from.runtime.total_frames.load(Ordering::Acquire);
                    let played = from.runtime.played_frames.load(Ordering::Acquire);
                    let remaining = if eof {
                        from.ring.available_read() as u64 / 2
                    } else {
                        total.saturating_sub(played)
                    };
                    let next_frames = next.runtime.total_frames.load(Ordering::Acquire);
                    if next_frames > 0 {
                        fade.total = fade.total.min(next_frames);
                    }
                    // 只有衔接点落在本批次内才查后继环缓。提前到达 EOF 仍走下方补齐逻辑。
                    let ready = (total > 0 || eof)
                        && remaining.saturating_sub(fade.total) < count as u64
                        && Self::ready(shared, 1 - fade.from);
                    let boundary = if fade.total == 0 {
                        eof && remaining == 0
                    } else {
                        remaining <= fade.total
                    };
                    if ready && boundary && !shared.paused.load(Ordering::Acquire) {
                        fade.total = fade.total.min(remaining);
                        fade.started = true;
                        next.runtime
                            .transition_started
                            .store(true, Ordering::Release);
                        next.runtime.playing.store(true, Ordering::Release);
                        shared.fade_started.store(true, Ordering::Release);
                        next.runtime.notify();
                    } else if ready && remaining > fade.total {
                        count = (remaining - fade.total) as usize;
                    }
                }
            }
            let extent = self.render_segment(
                shared,
                &mut output[offset * 2..(offset + count) * 2],
                at + offset as u64,
            );
            if extent > 0 {
                produced = offset + extent;
            }
            offset += count;
            // EOF 落在设备批次中间时，后继从真实尾帧之后接续。
            if extent < count {
                if self.fade.as_ref().is_some_and(|fade| {
                    extent > 0
                        && !fade.started
                        && shared.lanes[fade.from].runtime.eof.load(Ordering::Acquire)
                        && shared.lanes[fade.from].ring.available_read() == 0
                        && Self::ready(shared, 1 - fade.from)
                }) {
                    offset -= count - extent;
                    continue;
                }
                output[offset * 2..].fill(0.0);
                break;
            }
        }
        produced
    }
}

#[cfg(test)]
mod mixer_tests {
    use super::*;

    fn fixture(first_frames: usize, next_frames: usize) -> (OutputShared, RenderMixer) {
        let shared = OutputShared::new(Arc::new(SpscRing::new(4096)));
        for (index, frames) in [first_frames, next_frames].into_iter().enumerate() {
            let lane = &shared.lanes[index];
            lane.runtime.reset();
            lane.ring
                .push_slice(&vec![if index == 0 { 0.25 } else { -0.5 }; frames * 2]);
            lane.runtime
                .total_frames
                .store(frames as u64, Ordering::Release);
            lane.runtime.eof.store(true, Ordering::Release);
        }
        shared.lanes[0]
            .runtime
            .playing
            .store(true, Ordering::Release);
        shared.paused.store(false, Ordering::Release);
        (shared, RenderMixer::new(48_000, 480))
    }

    fn collect(shared: &OutputShared, mixer: &mut RenderMixer) -> Vec<f32> {
        let mut result = Vec::new();
        let mut scratch = [0.0; 960];
        for _ in 0..30 {
            mixer.service_controls(shared, true);
            mixer.acknowledge(shared, result.len() as u64 / 2);
            let frames = mixer.render(shared, &mut scratch, result.len() as u64 / 2);
            result.extend_from_slice(&scratch[..frames * 2]);
            if shared.lanes.iter().all(|lane| {
                lane.runtime.ended.load(Ordering::Acquire)
                    || !lane.runtime.playing.load(Ordering::Acquire)
            }) && frames == 0
            {
                break;
            }
        }
        result
    }

    #[test]
    fn cancelled_open_joins_the_silent_render_thread() {
        let shared = Arc::new(OutputShared::new(Arc::new(SpscRing::new(4096))));
        let rt = shared.clone();
        let render = thread::spawn(move || {
            let _finish = OutputFinish(rt.clone());
            let current = thread::current();
            rt.bind_renderer(move || current.unpark());
            while !rt.stop.load(Ordering::Acquire) {
                thread::park();
            }
        });
        let (_tx, ready) = std::sync::mpsc::channel();
        drop(OpeningOutput {
            ready,
            shared: shared.clone(),
            render: Some(render),
            #[cfg(windows)]
            follow_default: true,
        });
        assert!(shared.finished.load(Ordering::Acquire));
    }

    #[cfg(windows)]
    #[test]
    fn missing_explicit_endpoint_never_falls_back_to_default() {
        let pending = open_shared_sink(Some("ypm-missing-output".into())).unwrap();
        assert!(matches!(pending.finish(), Err(e) if e.starts_with("DEVICE_LOST:")));
    }

    #[test]
    fn seek_only_cancels_an_outstanding_transition() {
        let sink = OutputSink::open_virtual(48_000, Arc::new(SpscRing::new(4096)), false);
        assert!(sink.request_cancel_transition().is_none());
        let next = sink.prepare_peer().unwrap();
        sink.schedule(&next, 0).unwrap();
        assert!(sink.request_cancel_transition().is_some());
        sink.cancel_transition();
        assert!(sink.request_cancel_transition().is_none());
        assert!(!sink.has_scheduled_peer(&next));
    }

    #[test]
    fn notifications_are_coalesced_and_do_not_cross_lane_reuse() {
        let rt = SinkRuntime::new();
        rt.reset();
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        rt.listen(move || {
            counter.fetch_add(1, Ordering::Relaxed);
        });
        rt.notify();
        rt.complete_transition();
        rt.dispatch_pending();
        rt.complete_transition();
        rt.dispatch_pending();
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        rt.unlisten();
        rt.fail_decode();
        rt.dispatch_pending();
        rt.reset();
        rt.listen(|| panic!("下一代收到旧槽位事件"));
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn render_wakes_decoder_only_at_the_watermark() {
        let (shared, mut mixer) = fixture(960, 0);
        let rt = &shared.lanes[0].runtime;
        rt.eof.store(false, Ordering::Release);
        rt.arm_refill(960);
        let mut batch = [0.0; 480];
        assert_eq!(mixer.render(&shared, &mut batch, 0), 240);
        assert_eq!(rt.refill_below.load(Ordering::Acquire), 960);
        assert_eq!(mixer.render(&shared, &mut batch, 240), 240);
        assert_eq!(rt.refill_below.load(Ordering::Acquire), 0);
    }

    #[test]
    fn gapless_fills_the_same_device_batch_at_the_exact_eof_frame() {
        let (shared, mut mixer) = fixture(701, 883);
        shared.publish(0, Some(0));
        let samples = collect(&shared, &mut mixer);
        assert_eq!(samples.len(), (701 + 883) * 2);
        assert!(samples[..701 * 2].iter().all(|sample| *sample == 0.25));
        assert!(samples[701 * 2..].iter().all(|sample| *sample == -0.5));
        assert!(shared.lanes[1]
            .runtime
            .transition_started
            .load(Ordering::Acquire));
        assert_eq!(
            shared.lanes[0]
                .runtime
                .played_frames
                .load(Ordering::Acquire),
            701
        );
        assert_eq!(
            shared.lanes[1]
                .runtime
                .played_frames
                .load(Ordering::Acquire),
            883
        );
    }

    #[test]
    fn early_successor_end_never_restores_the_faded_source() {
        let (shared, mut mixer) = fixture(960, 160);
        let source = &shared.lanes[0].runtime;
        source.eof.store(false, Ordering::Release);
        source.total_frames.store(160, Ordering::Release);
        shared.publish(0, Some(160));
        mixer.service_controls(&shared, true);
        let mut batch = [0.0; 320];
        assert_eq!(mixer.render(&shared, &mut batch, 0), 160);
        assert_eq!(batch[319], -0.5);
        mixer.acknowledge(&shared, 160);
        assert!(shared.lanes[1].runtime.ended.load(Ordering::Acquire));
        assert_eq!(mixer.render(&shared, &mut batch, 160), 160);
        assert!(batch.iter().all(|&sample| sample == 0.0));
    }

    #[test]
    fn reverse_transition_only_touches_mix_buffer_during_overlap() {
        let (shared, mut mixer) = fixture(1200, 640);
        shared.lanes[0]
            .runtime
            .playing
            .store(false, Ordering::Release);
        shared.lanes[1]
            .runtime
            .playing
            .store(true, Ordering::Release);
        shared.publish(1, Some(160));
        mixer.service_controls(&shared, true);
        mixer.scratch.fill(f32::NAN);
        let mut batch = [0.0; 960];
        assert_eq!(mixer.render(&shared, &mut batch, 0), 480);
        assert!(batch.iter().all(|&s| s == -0.5));
        assert!(mixer.scratch.iter().all(|s| s.is_nan()));
        assert_eq!(shared.lanes[0].ring.available_read(), 2400);

        assert_eq!(mixer.render(&shared, &mut batch, 480), 480);
        for (i, pair) in batch.chunks_exact(2).enumerate() {
            let t = ((i + 1) as f32 / 160.0).min(1.0);
            assert_eq!(pair, [0.25 * t - 0.5 * (1.0 - t); 2]);
        }
        mixer.acknowledge(&shared, 640);
        mixer.scratch.fill(f32::NAN);
        assert_eq!(mixer.render(&shared, &mut batch, 960), 480);
        assert!(batch.iter().all(|&s| s == 0.25));
        assert!(mixer.scratch.iter().all(|s| s.is_nan()));
    }

    #[test]
    fn crossfade_uses_exact_overlap_and_linear_frame_gains() {
        let (shared, mut mixer) = fixture(1700, 1300);
        shared.publish(0, Some(480));
        let samples = collect(&shared, &mut mixer);
        assert_eq!(samples.len(), (1700 + 1300 - 480) * 2);
        assert!(samples[..1220 * 2].iter().all(|sample| *sample == 0.25));
        for frame in 0..480 {
            let phase = (frame + 1) as f32 / 480.0;
            let expected = 0.25 * (1.0 - phase) - 0.5 * phase;
            assert!((samples[(1220 + frame) * 2] - expected).abs() < 0.00001);
            assert_eq!(samples[(1220 + frame) * 2], samples[(1220 + frame) * 2 + 1]);
        }
        assert!(samples[1700 * 2..].iter().all(|sample| *sample == -0.5));
        assert_eq!(
            shared.lanes[0]
                .runtime
                .played_frames
                .load(Ordering::Acquire),
            1700
        );
        assert_eq!(
            shared.lanes[1]
                .runtime
                .played_frames
                .load(Ordering::Acquire),
            1300
        );
    }

    #[test]
    fn short_successor_clamps_overlap_before_the_boundary() {
        let (shared, mut mixer) = fixture(1000, 100);
        shared.publish(0, Some(480));
        let samples = collect(&shared, &mut mixer);
        assert_eq!(samples.len(), 1000 * 2);
        assert!(samples[..900 * 2].iter().all(|sample| *sample == 0.25));
        assert_eq!(*samples.last().unwrap(), -0.5);
    }

    #[test]
    fn unknown_duration_uses_the_actual_eof_tail() {
        let (shared, mut mixer) = fixture(277, 333);
        shared.lanes[0]
            .runtime
            .total_frames
            .store(0, Ordering::Release);
        shared.publish(0, Some(120));
        let samples = collect(&shared, &mut mixer);
        assert_eq!(samples.len(), (277 + 333 - 120) * 2);
    }

    #[test]
    fn unapproved_preload_is_silent_and_cancellation_does_not_start_it() {
        let (shared, mut mixer) = fixture(701, 883);
        shared.publish(0, Some(0));
        shared.publish(0, None);
        let samples = collect(&shared, &mut mixer);
        assert_eq!(samples.len(), 701 * 2);
        assert!(samples.iter().all(|sample| *sample == 0.25));
        assert_eq!(
            shared.lanes[1]
                .runtime
                .played_frames
                .load(Ordering::Acquire),
            0
        );
        assert!(!shared.lanes[1]
            .runtime
            .transition_started
            .load(Ordering::Acquire));
    }

    #[test]
    fn terminal_event_waits_until_device_consumes_the_final_frame() {
        let (shared, mut mixer) = fixture(277, 333);
        let mut samples = [0.0; 960];
        mixer.service_controls(&shared, true);
        assert_eq!(mixer.render(&shared, &mut samples, 0), 277);
        mixer.acknowledge(&shared, 276);
        assert!(!shared.lanes[0].runtime.ended.load(Ordering::Acquire));
        mixer.acknowledge(&shared, 277);
        assert!(shared.lanes[0].runtime.ended.load(Ordering::Acquire));
    }

    #[test]
    fn crossfade_completion_waits_for_the_last_source_frame() {
        let (shared, mut mixer) = fixture(1700, 1300);
        shared.publish(0, Some(480));
        mixer.service_controls(&shared, true);
        let mut samples = [0.0; 960];
        let mut submitted = 0;
        while submitted < 1700 {
            submitted += mixer.render(&shared, &mut samples, submitted) as u64;
        }
        assert!(shared.lanes[1]
            .runtime
            .transition_started
            .load(Ordering::Acquire));
        mixer.acknowledge(&shared, 1699);
        assert!(!shared.lanes[1]
            .runtime
            .transition_completed
            .load(Ordering::Acquire));
        mixer.acknowledge(&shared, 1700);
        assert!(shared.lanes[1]
            .runtime
            .transition_completed
            .load(Ordering::Acquire));
        assert!(shared.lanes[0].runtime.ended.load(Ordering::Acquire));
        assert!(!shared.fade_started.load(Ordering::Acquire));
    }

    #[test]
    fn pausing_mid_fade_preserves_the_frame_envelope_for_resume() {
        let (shared, mut mixer) = fixture(1000, 1000);
        shared.publish(0, Some(400));
        mixer.service_controls(&shared, true);
        let mut prefix = [0.0; 960];
        assert_eq!(mixer.render(&shared, &mut prefix, 0), 480);
        let mut middle = [0.0; 640];
        assert_eq!(mixer.render(&shared, &mut middle, 480), 320);
        assert_eq!(mixer.fade.as_ref().unwrap().progress, 200);
        shared.paused.store(true, Ordering::Release);
        for lane in &shared.lanes {
            lane.runtime.playing.store(false, Ordering::Release);
        }
        let before = shared.lanes[1]
            .runtime
            .played_frames
            .load(Ordering::Acquire);
        let mut silent = [0.0; 640];
        assert_eq!(mixer.render(&shared, &mut silent, 800), 0);
        assert_eq!(mixer.fade.as_ref().unwrap().progress, 200);
        assert_eq!(
            shared.lanes[1]
                .runtime
                .played_frames
                .load(Ordering::Acquire),
            before
        );
        shared.paused.store(false, Ordering::Release);
        for lane in &shared.lanes {
            lane.runtime.playing.store(true, Ordering::Release);
        }
        let mut resumed = [0.0; 400];
        assert_eq!(mixer.render(&shared, &mut resumed, 800), 200);
        let phase = 201.0 / 400.0;
        assert!((resumed[0] - (0.25 * (1.0 - phase) - 0.5 * phase)).abs() < 0.00001);
    }

    #[test]
    fn reclaimed_lane_has_no_old_pcm_and_rejects_lost_device() {
        let sink = OutputSink::open_virtual(48_000, Arc::new(SpscRing::new(4096)), false);
        let device = sink.device.clone();
        sink.ring().push_slice(&[0.5; 960]);
        drop(sink);
        let fresh = OutputSink::claim(device.clone(), 0).unwrap();
        assert_eq!(fresh.ring().available_read(), 0);
        assert!(!fresh.runtime.playing.load(Ordering::Acquire));
        drop(fresh);
        device.shared.device_lost.store(true, Ordering::Release);
        assert!(OutputSink::claim(device.clone(), 0).is_err());
        assert!(!device.shared.lanes[0].leased.load(Ordering::Acquire));
    }

    #[test]
    fn pause_at_eof_never_retries_an_empty_batch() {
        let (shared, mut mixer) = fixture(0, 100);
        shared.publish(0, Some(0));
        mixer.service_controls(&shared, true);
        shared.paused.store(true, Ordering::Release);
        let mut samples = [1.0; 960];
        assert_eq!(mixer.render(&shared, &mut samples, 0), 0);
        assert!(samples.iter().all(|s| *s == 0.0));
        assert_eq!(shared.lanes[1].ring.available_read(), 200);
    }

    #[test]
    fn only_submitted_audio_requires_a_device_reset() {
        let (shared, mut mixer) = fixture(960, 960);
        let mut samples = [0.0; 960];
        assert_eq!(mixer.render(&shared, &mut samples, 0), 480);
        let prepared = &shared.lanes[1].runtime;
        prepared.stop.store(true, Ordering::Release);
        assert!(!shared.needs_flush());
        mixer.service_controls(&shared, false);
        assert!(prepared.stopped.load(Ordering::Acquire));
        let active = &shared.lanes[0].runtime;
        active.stop.store(true, Ordering::Release);
        mixer.service_controls(&shared, false);
        assert!(shared.needs_flush());
        assert!(!active.stopped.load(Ordering::Acquire));
        mixer.service_controls(&shared, true);
        assert!(active.stopped.load(Ordering::Acquire));
    }

    #[test]
    fn empty_successor_cannot_spin_the_render_callback() {
        let (shared, mut mixer) = fixture(277, 0);
        shared.publish(0, Some(0));
        let samples = collect(&shared, &mut mixer);
        assert_eq!(samples.len(), 277 * 2);
        assert!(!shared.lanes[1]
            .runtime
            .transition_started
            .load(Ordering::Acquire));
    }
}

#[cfg(windows)]
mod win_wasapi {
    use super::*;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::ptr;
    use std::sync::mpsc;
    use windows::core::{w, GUID, PCWSTR};
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
    use windows::Win32::Media::Audio::{
        eConsole, eRender, IAudioClient, IAudioRenderClient, IMMDevice, IMMDeviceEnumerator,
        MMDeviceEnumerator, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
        DEVICE_STATE_ACTIVE, WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
    };
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
        COINIT_MULTITHREADED, STGM_READ,
    };
    use windows::Win32::System::Threading::{
        CreateEventW, SetEvent, WaitForMultipleObjects, WaitForSingleObject, INFINITE,
    };

    fn auto_reset_event() -> windows::core::Result<OwnedHandle> {
        // CreateEventW 成功后将句柄唯一所有权交给 OwnedHandle，初始化失败也能回收。
        unsafe {
            let event = CreateEventW(None, false, false, w!(""))?;
            Ok(OwnedHandle::from_raw_handle(event.0))
        }
    }

    const WAVE_FORMAT_PCM_TAG: u16 = 1;
    const WAVE_FORMAT_IEEE_FLOAT_TAG: u16 = 3;
    const WAVE_FORMAT_EXTENSIBLE_TAG: u16 = 0xFFFE;
    const KSDATAFORMAT_SUBTYPE_PCM: GUID = GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);
    const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: GUID =
        GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);

    struct ComGuard(bool);
    impl ComGuard {
        fn init() -> Self {
            Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() })
        }
    }
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    fn is_default_output(
        devices: &IMMDeviceEnumerator,
        expected: impl Iterator<Item = u16>,
    ) -> bool {
        // 观察线程复用目标端点的 UTF-16 编码。GetId 的缓冲由 COM 分配且只借用至释放前。
        unsafe {
            let Ok(device) = devices.GetDefaultAudioEndpoint(eRender, eConsole) else {
                return false;
            };
            let Ok(id) = device.GetId() else {
                return false;
            };
            let matches = !id.is_null() && *id.0 != 0 && id.as_wide().iter().copied().eq(expected);
            CoTaskMemFree(Some(id.0 as _));
            matches
        }
    }

    pub(super) fn matches_endpoint(requested: Option<&str>, actual_id: &str) -> bool {
        let _com = ComGuard::init();
        unsafe {
            let Ok(enumerator) =
                CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
            else {
                return false;
            };
            if let Some(id) = requested.filter(|id| !id.is_empty() && *id != "default") {
                let wide: Vec<u16> = id.encode_utf16().chain(std::iter::once(0)).collect();
                return id == actual_id
                    && enumerator
                        .GetDevice(PCWSTR(wide.as_ptr()))
                        .and_then(|d| d.GetState())
                        .is_ok_and(|state| state == DEVICE_STATE_ACTIVE);
            }
            is_default_output(&enumerator, actual_id.encode_utf16())
        }
    }

    // 整台设备共用一个观察线程。状态变更立即派发，端点探测按独立期限执行。
    pub(super) fn spawn_device_watcher(
        watched_id: String,
        follow_default: bool,
        runtime: Arc<OutputShared>,
    ) -> Result<JoinHandle<()>, String> {
        thread::Builder::new()
            .name("ypm-wasapi-events".into())
            .spawn(move || {
                for lane in &runtime.lanes {
                    let _ = lane.runtime.observer.set(thread::current());
                }
                let _com = ComGuard::init();
                let enumerator = unsafe {
                    CoCreateInstance::<_, IMMDeviceEnumerator>(
                        &MMDeviceEnumerator,
                        None,
                        CLSCTX_ALL,
                    )
                };
                let wide: Vec<u16> = watched_id
                    .encode_utf16()
                    .chain(std::iter::once(0))
                    .collect();
                let interval = Duration::from_millis(220);
                let mut check_at = Instant::now() + interval;
                loop {
                    let finished = runtime.finished.load(Ordering::Acquire);
                    for lane in &runtime.lanes {
                        lane.runtime.dispatch_pending();
                    }
                    if finished {
                        break;
                    }
                    if Instant::now() >= check_at {
                        let active = enumerator.as_ref().is_ok_and(|devices| unsafe {
                            if follow_default {
                                is_default_output(devices, wide[..wide.len() - 1].iter().copied())
                            } else {
                                devices
                                    .GetDevice(PCWSTR(wide.as_ptr()))
                                    .and_then(|d| d.GetState())
                                    .is_ok_and(|state| state == DEVICE_STATE_ACTIVE)
                            }
                        });
                        if !active {
                            runtime.device_lost.store(true, Ordering::Release);
                            runtime.lanes[0].runtime.wake_renderer();
                        }
                        check_at = Instant::now() + interval;
                    }
                    thread::park_timeout(check_at.saturating_duration_since(Instant::now()));
                }
            })
            .map_err(|e| format!("DEVICE_BUSY: 无法启动设备观察线程 ({e})"))
    }

    fn device_id_string(dev: &IMMDevice) -> String {
        unsafe {
            dev.GetId()
                .ok()
                .map(|pw| {
                    let s = pw.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(pw.0 as _));
                    s
                })
                .unwrap_or_default()
        }
    }

    fn device_friendly_name(dev: &IMMDevice) -> String {
        unsafe {
            dev.OpenPropertyStore(STGM_READ)
                .ok()
                .and_then(|store| store.GetValue(&PKEY_Device_FriendlyName).ok())
                .map(|v| v.to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Windows 音频设备".into())
        }
    }

    unsafe fn inspect_wave_format(fmt: *const WAVEFORMATEX) -> (u32, u32, u32, bool) {
        let wf = &*fmt;
        let sr = wf.nSamplesPerSec;
        let ch = wf.nChannels as u32;
        let bits = wf.wBitsPerSample as u32;
        let is_float = match wf.wFormatTag {
            WAVE_FORMAT_IEEE_FLOAT_TAG => true,
            WAVE_FORMAT_PCM_TAG => false,
            WAVE_FORMAT_EXTENSIBLE_TAG => {
                let ext = &*(fmt as *const WAVEFORMATEXTENSIBLE);
                ptr::read_unaligned(ptr::addr_of!(ext.SubFormat)) == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT
            }
            _ => false,
        };
        (sr, ch, bits, is_float)
    }

    unsafe fn is_supported_wave_format(fmt: *const WAVEFORMATEX) -> bool {
        let wf = &*fmt;
        if wf.nChannels == 0 {
            return false;
        }
        let bits = wf.wBitsPerSample as u32;
        match wf.wFormatTag {
            WAVE_FORMAT_PCM_TAG => matches!(bits, 16 | 24 | 32),
            WAVE_FORMAT_IEEE_FLOAT_TAG => bits == 32,
            WAVE_FORMAT_EXTENSIBLE_TAG => {
                let ext = &*(fmt as *const WAVEFORMATEXTENSIBLE);
                match ptr::read_unaligned(ptr::addr_of!(ext.SubFormat)) {
                    KSDATAFORMAT_SUBTYPE_PCM => matches!(bits, 16 | 24 | 32),
                    KSDATAFORMAT_SUBTYPE_IEEE_FLOAT => bits == 32,
                    _ => false,
                }
            }
            _ => false,
        }
    }

    pub fn enumerate_devices() -> Vec<AudioDeviceInfo> {
        let _com = ComGuard::init();
        let mut out = Vec::new();
        unsafe {
            let Ok(enumerator) =
                CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
            else {
                return out;
            };
            let default_id = enumerator
                .GetDefaultAudioEndpoint(eRender, eConsole)
                .ok()
                .map(|d| device_id_string(&d))
                .unwrap_or_default();
            let Ok(collection) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else {
                return out;
            };
            let count = collection.GetCount().unwrap_or(0);
            for i in 0..count {
                let Ok(dev) = collection.Item(i) else {
                    continue;
                };
                let id = device_id_string(&dev);
                let name = device_friendly_name(&dev);
                let (sr, ch, bits) = dev
                    .Activate::<IAudioClient>(CLSCTX_ALL, None)
                    .ok()
                    .and_then(|ac| ac.GetMixFormat().ok())
                    .map(|ptr| {
                        let (sr, ch, bits, _) = inspect_wave_format(ptr);
                        CoTaskMemFree(Some(ptr as _));
                        (Some(sr), Some(ch), Some(bits))
                    })
                    .unwrap_or((None, None, None));
                out.push(AudioDeviceInfo {
                    is_default: !default_id.is_empty() && id == default_id,
                    id,
                    name,
                    sample_rate_hz: sr,
                    channels: ch,
                    bit_depth: bits,
                });
            }
        }
        out
    }

    fn write_converted_frames(
        dst: *mut u8,
        src_stereo: &[f32],
        frames: usize,
        out_ch: usize,
        bits: u32,
        is_float: bool,
    ) {
        unsafe {
            if is_float && bits == 32 {
                let out = std::slice::from_raw_parts_mut(dst as *mut f32, frames * out_ch);
                if out_ch == 2 {
                    out.copy_from_slice(&src_stereo[..frames * 2]);
                    return;
                }
                for f in 0..frames {
                    for c in 0..out_ch {
                        out[f * out_ch + c] = output_sample(src_stereo, f, c, out_ch);
                    }
                }
            } else if !is_float && bits == 16 {
                let out = std::slice::from_raw_parts_mut(dst as *mut i16, frames * out_ch);
                for f in 0..frames {
                    for c in 0..out_ch {
                        out[f * out_ch + c] = (output_sample(src_stereo, f, c, out_ch)
                            .clamp(-1.0, 1.0)
                            * 32767.0) as i16;
                    }
                }
            } else if !is_float && bits == 24 {
                let out = std::slice::from_raw_parts_mut(dst, frames * out_ch * 3);
                for f in 0..frames {
                    for c in 0..out_ch {
                        let sample = (output_sample(src_stereo, f, c, out_ch).clamp(-1.0, 1.0)
                            * 8_388_607.0) as i32;
                        let offset = (f * out_ch + c) * 3;
                        out[offset] = sample as u8;
                        out[offset + 1] = (sample >> 8) as u8;
                        out[offset + 2] = (sample >> 16) as u8;
                    }
                }
            } else if !is_float && bits == 32 {
                let out = std::slice::from_raw_parts_mut(dst as *mut i32, frames * out_ch);
                for f in 0..frames {
                    for c in 0..out_ch {
                        out[f * out_ch + c] = (output_sample(src_stereo, f, c, out_ch)
                            .clamp(-1.0, 1.0)
                            * 2_147_483_647.0) as i32;
                    }
                }
            } else {
                let bytes_per_frame = out_ch * (bits as usize / 8).max(2);
                ptr::write_bytes(dst, 0, frames * bytes_per_frame);
            }
        }
    }

    fn output_sample(src_stereo: &[f32], frame: usize, channel: usize, out_ch: usize) -> f32 {
        let left = src_stereo[frame * 2];
        let right = src_stereo[frame * 2 + 1];
        if out_ch == 1 {
            (left + right) * 0.5
        } else {
            match channel {
                0 => left,
                1 => right,
                _ => 0.0,
            }
        }
    }

    #[cfg(test)]
    mod format_tests {
        use super::*;

        #[test]
        fn converts_packed_pcm24_and_downmixes_mono() {
            let stereo = [0.5, -0.5];
            let mut pcm24 = [0u8; 6];
            write_converted_frames(pcm24.as_mut_ptr(), &stereo, 1, 2, 24, false);
            assert_eq!(pcm24, [0xff, 0xff, 0x3f, 0x01, 0x00, 0xc0]);

            let mono = [0.8, -0.4];
            assert!((output_sample(&mono, 0, 0, 1) - 0.2).abs() < f32::EPSILON);
        }
    }

    pub(super) fn open_wasapi_shared(
        requested_device_id: Option<String>,
    ) -> Result<OpeningOutput, String> {
        let runtime = Arc::new(OutputShared::new(Arc::new(SpscRing::new(192_000 * 2))));
        let rt_clone = runtime.clone();
        let (tx, rx) = mpsc::sync_channel::<Result<NegotiatedFormat, String>>(1);

        let follow_default = requested_device_id
            .as_deref()
            .is_none_or(|id| id.is_empty() || id == "default");
        let handle = thread::Builder::new()
            .name("ypm-wasapi-render".into())
            .spawn(move || {
                let _finish = OutputFinish(rt_clone.clone());
                #[cfg(feature = "audio-benchmark")]
                let mut timer = Instant::now();
                let _com = ComGuard::init();
                unsafe {
                    let enumerator: IMMDeviceEnumerator =
                        match CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) {
                            Ok(e) => e,
                            Err(e) => {
                                let _ = tx
                                    .send(Err(format!("DEVICE_LOST: 无法初始化音频枚举器 ({e})")));
                                return;
                            }
                        };
                    #[cfg(feature = "audio-benchmark")]
                    let enumerate_us = lap(&mut timer);
                    let device: IMMDevice = if follow_default {
                        match enumerator.GetDefaultAudioEndpoint(eRender, eConsole) {
                            Ok(d) => d,
                            Err(e) => {
                                let _ = tx.send(Err(format!(
                                    "DEVICE_LOST: 无可用默认音频输出设备 ({e})"
                                )));
                                return;
                            }
                        }
                    } else {
                        let wide: Vec<u16> = requested_device_id
                            .as_deref()
                            .unwrap_or_default()
                            .encode_utf16()
                            .chain(std::iter::once(0))
                            .collect();
                        match enumerator.GetDevice(PCWSTR(wide.as_ptr())) {
                            Ok(d) => d,
                            Err(e) => {
                                let _ =
                                    tx.send(Err(format!("DEVICE_LOST: 指定输出设备已断开 ({e})")));
                                return;
                            }
                        }
                    };

                    let actual_id = device_id_string(&device);
                    #[cfg(feature = "audio-benchmark")]
                    let endpoint_us = lap(&mut timer);
                    let actual_name = device_friendly_name(&device);
                    #[cfg(feature = "audio-benchmark")]
                    let properties_us = lap(&mut timer);

                    let audio_client: IAudioClient = match device.Activate(CLSCTX_ALL, None) {
                        Ok(c) => c,
                        Err(e) => {
                            let _ = tx.send(Err(format!("DEVICE_BUSY: 无法激活音频设备 ({e})")));
                            return;
                        }
                    };
                    #[cfg(feature = "audio-benchmark")]
                    let activate_us = lap(&mut timer);
                    let mix_fmt = match audio_client.GetMixFormat() {
                        Ok(f) => f,
                        Err(e) => {
                            let _ = tx.send(Err(format!("UNSUPPORTED: 无法获取混音格式 ({e})")));
                            return;
                        }
                    };
                    if !is_supported_wave_format(mix_fmt) {
                        CoTaskMemFree(Some(mix_fmt as _));
                        let _ = tx.send(Err(
                            "UNSUPPORTED: WASAPI mix format must be float32 or PCM16/24/32".into(),
                        ));
                        return;
                    }
                    let (sr, ch, bits, is_float) = inspect_wave_format(mix_fmt);
                    // 已撤销的预开无需再进入可能阻塞数百毫秒的驱动初始化。
                    if rt_clone.stop.load(Ordering::Acquire) {
                        CoTaskMemFree(Some(mix_fmt as _));
                        return;
                    }
                    #[cfg(feature = "audio-benchmark")]
                    let mix_format_us = lap(&mut timer);
                    let init_res = audio_client.Initialize(
                        AUDCLNT_SHAREMODE_SHARED,
                        AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                        250_000, // 25ms
                        0,
                        mix_fmt,
                        None,
                    );
                    CoTaskMemFree(Some(mix_fmt as _));
                    if let Err(e) = init_res {
                        let _ =
                            tx.send(Err(format!("DEVICE_BUSY: WASAPI 共享模式初始化失败 ({e})")));
                        return;
                    }
                    #[cfg(feature = "audio-benchmark")]
                    let initialize_us = lap(&mut timer);
                    let (Ok(control), Ok(audio)) = (auto_reset_event(), auto_reset_event()) else {
                        let _ = tx.send(Err("DEVICE_BUSY: 创建音频事件失败".into()));
                        return;
                    };
                    // 控制优先于音频。播放中也能立即处理暂停、定位和停止。
                    let events = [
                        HANDLE(control.as_raw_handle()),
                        HANDLE(audio.as_raw_handle()),
                    ];
                    rt_clone.bind_renderer(move || {
                        let _ = SetEvent(HANDLE(control.as_raw_handle()));
                    });
                    if let Err(e) = audio_client.SetEventHandle(events[1]) {
                        let _ = tx.send(Err(format!("DEVICE_BUSY: 绑定音频事件失败 ({e})")));
                        return;
                    }
                    let buffer_frames = audio_client.GetBufferSize().unwrap_or(1024);
                    let render_client: IAudioRenderClient = match audio_client.GetService() {
                        Ok(r) => r,
                        Err(e) => {
                            let _ = tx.send(Err(format!("DEVICE_BUSY: 获取渲染接口失败 ({e})")));
                            return;
                        }
                    };

                    // 驱动初始化可能耗时数百毫秒，交付前用同一个枚举器确认输出未改变。
                    #[cfg(feature = "audio-benchmark")]
                    let service_us = lap(&mut timer);
                    if follow_default && !is_default_output(&enumerator, actual_id.encode_utf16()) {
                        let _ = tx.send(Err("DEVICE_LOST: 默认输出设备已改变".into()));
                        return;
                    }
                    let negotiated = NegotiatedFormat {
                        #[cfg(feature = "audio-benchmark")]
                        open: OpenTimes {
                            enumerate_us,
                            endpoint_us,
                            properties_us,
                            activate_us,
                            mix_format_us,
                            initialize_us,
                            service_us,
                            verify_us: lap(&mut timer),
                            recheck_us: 0,
                        },
                        device_id: actual_id,
                        device_name: actual_name,
                        sample_rate_hz: sr,
                        channels: ch,
                        bit_depth: bits,
                        is_float,
                        buffer_frames,
                    };
                    let _ = tx.send(Ok(negotiated));

                    // 设备及双路混音缓冲只在初始化时分配。
                    let mut scratch = vec![0.0f32; buffer_frames as usize * 2];
                    let mut mixer = RenderMixer::new(sr, buffer_frames as usize);
                    let mut stream_running = false;
                    let mut submitted = 0u64;
                    #[cfg(feature = "audio-benchmark")]
                    let profile = rt_clone.profile.as_ref();

                    while !rt_clone.stop.load(Ordering::Acquire) {
                        if rt_clone.device_lost.load(Ordering::Acquire) {
                            break;
                        }
                        let flush = rt_clone.needs_flush();
                        if flush {
                            if (stream_running && audio_client.Stop().is_err())
                                || audio_client.Reset().is_err()
                            {
                                rt_clone.device_lost.store(true, Ordering::Release);
                                break;
                            }
                            stream_running = false;
                            submitted = 0;
                            for lane in &rt_clone.lanes {
                                lane.runtime.end_at.store(u64::MAX, Ordering::Release);
                            }
                        }
                        mixer.service_controls(&rt_clone, flush);
                        if rt_clone.paused.load(Ordering::Acquire) || !mixer.wants_output(&rt_clone)
                        {
                            if stream_running {
                                if audio_client.Stop().is_err() {
                                    rt_clone.device_lost.store(true, Ordering::Release);
                                    break;
                                }
                                stream_running = false;
                            }
                            if rt_clone.paused.load(Ordering::Acquire) {
                                rt_clone.acknowledge_pause();
                            }
                            if WaitForSingleObject(events[0], INFINITE) != WAIT_OBJECT_0 {
                                rt_clone.device_lost.store(true, Ordering::Release);
                                break;
                            }
                            continue;
                        }
                        // 新设备或 Reset 后先填满首批，再回到循环检查暂停、定位和停止。
                        // 暂停保留已提交的帧，恢复时直接启动，避免重复消费环缓。
                        if !stream_running && submitted > 0 {
                            if audio_client.Start().is_err() {
                                rt_clone.device_lost.store(true, Ordering::Release);
                                break;
                            }
                            stream_running = true;
                        }
                        if stream_running {
                            #[cfg(feature = "audio-benchmark")]
                            let waiting = profile.map(|p| p.wait.start());
                            let signaled = WaitForMultipleObjects(&events, false, 40);
                            #[cfg(feature = "audio-benchmark")]
                            {
                                drop(waiting);
                                if let Some(p) = profile {
                                    if signaled == WAIT_OBJECT_0 {
                                        p.controls.fetch_add(1, Ordering::Relaxed);
                                    } else if signaled == WAIT_TIMEOUT {
                                        p.timeouts.fetch_add(1, Ordering::Relaxed);
                                    }
                                }
                            }
                            if signaled == WAIT_OBJECT_0 || signaled == WAIT_TIMEOUT {
                                continue;
                            }
                            if signaled.0 != WAIT_OBJECT_0.0 + 1 {
                                rt_clone.device_lost.store(true, Ordering::Release);
                                break;
                            }
                        }
                        // 首批预填不属于设备事件，避免混入稳态每次唤醒的统计。
                        #[cfg(feature = "audio-benchmark")]
                        let profile = profile.filter(|_| stream_running);
                        #[cfg(feature = "audio-benchmark")]
                        let _service = profile.map(|p| {
                            p.audio_events.fetch_add(1, Ordering::Relaxed);
                            p.service.start()
                        });
                        let padding = match audio_client.GetCurrentPadding() {
                            Ok(p) => p,
                            Err(_) => {
                                rt_clone.device_lost.store(true, Ordering::Release);
                                break;
                            }
                        };
                        mixer.acknowledge(&rt_clone, submitted.saturating_sub(u64::from(padding)));
                        let available = buffer_frames.saturating_sub(padding) as usize;
                        if available == 0 {
                            continue;
                        }
                        #[cfg(feature = "audio-benchmark")]
                        let mixing = profile.map(|p| p.mix.start());
                        let got = mixer.render(&rt_clone, &mut scratch[..available * 2], submitted);
                        #[cfg(feature = "audio-benchmark")]
                        drop(mixing);
                        if got == 0 && padding > 0 {
                            continue;
                        }
                        if got == 0 && !mixer.wants_output(&rt_clone) {
                            continue;
                        }
                        match render_client.GetBuffer(available as u32) {
                            Ok(dst) => {
                                write_converted_frames(
                                    dst,
                                    &scratch[..available * 2],
                                    available,
                                    ch as usize,
                                    bits,
                                    is_float,
                                );
                                if render_client.ReleaseBuffer(available as u32, 0).is_err() {
                                    rt_clone.device_lost.store(true, Ordering::Release);
                                    break;
                                }
                                submitted += available as u64;
                                #[cfg(feature = "audio-benchmark")]
                                if let Some(p) = profile {
                                    p.frames.fetch_add(available as u64, Ordering::Relaxed);
                                }
                            }
                            Err(_) => {
                                rt_clone.device_lost.store(true, Ordering::Release);
                                break;
                            }
                        }
                    }
                    if stream_running {
                        let _ = audio_client.Stop();
                    }
                }
            })
            .map_err(|e| format!("DEVICE_BUSY: 无法启动 WASAPI 渲染线程 ({e})"))?;

        Ok(OpeningOutput {
            ready: rx,
            shared: runtime,
            render: Some(handle),
            follow_default,
        })
    }
}

pub fn enumerate_output_devices() -> Vec<AudioDeviceInfo> {
    #[cfg(windows)]
    {
        win_wasapi::enumerate_devices()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

// 打开期间只拥有静默的渲染线程，直到音源就绪后才将所有权移交给设备。
pub(super) struct OpeningOutput {
    ready: std::sync::mpsc::Receiver<Result<NegotiatedFormat, String>>,
    shared: Arc<OutputShared>,
    render: Option<JoinHandle<()>>,
    #[cfg(windows)]
    follow_default: bool,
}

impl OpeningOutput {
    pub(super) fn finish(mut self) -> Result<OutputSink, String> {
        let format = match self.ready.try_recv() {
            Ok(result) => {
                let format = result?;
                #[cfg(feature = "audio-benchmark")]
                let mut timer = Instant::now();
                // 音源探测比设备打开更慢时，默认端点可能在等待期间已经切换。
                #[cfg(windows)]
                if !win_wasapi::matches_endpoint(
                    (!self.follow_default).then_some(format.device_id.as_str()),
                    &format.device_id,
                ) {
                    return Err("DEVICE_LOST: 输出设备已改变".into());
                }
                #[cfg(feature = "audio-benchmark")]
                let format = {
                    let mut format = format;
                    format.open.recheck_us = lap(&mut timer);
                    format
                };
                format
            }
            Err(_) => self
                .ready
                .recv()
                .map_err(|_| "DEVICE_LOST: WASAPI 初始化通道意外关闭".to_owned())??,
        };
        let mut device = OutputDevice {
            format,
            shared: self.shared.clone(),
            render: self.render.take(),
            observer: None,
            #[cfg(test)]
            captured: None,
        };
        #[cfg(windows)]
        {
            device.observer = Some(win_wasapi::spawn_device_watcher(
                device.format.device_id.clone(),
                self.follow_default,
                device.shared.clone(),
            )?);
        }
        // 初始化时间只归属于首次领取的槽位，不能在重播或切歌时重复计入。
        #[cfg(feature = "audio-benchmark")]
        let open = std::mem::take(&mut device.format.open);
        let sink = OutputSink::claim(Arc::new(device), 0)?;
        #[cfg(feature = "audio-benchmark")]
        let sink = {
            let mut sink = sink;
            sink.format.open = open;
            sink
        };
        Ok(sink)
    }
}

impl Drop for OpeningOutput {
    fn drop(&mut self) {
        if let Some(render) = self.render.take() {
            self.shared.stop_render(render);
        }
    }
}

pub(super) fn open_shared_sink(
    requested_device_id: Option<String>,
) -> Result<OpeningOutput, String> {
    #[cfg(windows)]
    {
        win_wasapi::open_wasapi_shared(requested_device_id)
    }
    #[cfg(not(windows))]
    {
        let _ = requested_device_id;
        Err("UNSUPPORTED: 当前平台暂未启用 WASAPI 共享输出".into())
    }
}
