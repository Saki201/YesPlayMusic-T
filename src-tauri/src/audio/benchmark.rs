//! 仅供独立播放基准使用。命令和设备阶段用微秒，渲染窗口另计线程周期与纳秒。

use serde::Serialize;
use std::time::Instant;

pub(super) fn lap(start: &mut Instant) -> u64 {
    let end = Instant::now();
    let us = (end - *start).as_micros() as u64;
    *start = end;
    us
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Dispatch {
    setup_us: u64,
    queue_us: u64,
    work_us: u64,
    resume_us: u64,
}

pub(super) async fn measure<T: Send + 'static>(
    mut entered: Instant,
    run: impl FnOnce() -> Result<T, String> + Send + 'static,
    field: impl FnOnce(&mut T) -> &mut Option<Dispatch>,
) -> Result<T, String> {
    let setup_us = lap(&mut entered);
    let (reply, queue_us, work_us, finished) = tokio::task::spawn_blocking(move || {
        let queue_us = lap(&mut entered);
        let reply = run();
        let work_us = lap(&mut entered);
        (reply, queue_us, work_us, entered)
    })
    .await
    .map_err(|e| e.to_string())?;
    let resume_us = finished.elapsed().as_micros() as u64;
    let mut reply = reply?;
    *field(&mut reply) = Some(Dispatch {
        setup_us,
        queue_us,
        work_us,
        resume_us,
    });
    Ok(reply)
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct OpenTimes {
    pub enumerate_us: u64,
    pub endpoint_us: u64,
    pub properties_us: u64,
    pub activate_us: u64,
    pub mix_format_us: u64,
    pub initialize_us: u64,
    pub service_us: u64,
    pub verify_us: u64,
    pub recheck_us: u64,
}

#[cfg(windows)]
pub(super) mod render {
    use serde::Serialize;
    use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
    use std::time::Instant;
    use windows::Win32::System::{
        Threading::GetCurrentThread, WindowsProgramming::QueryThreadCycleTime,
    };

    fn thread_cycles() -> Option<u64> {
        let mut count = 0;
        // 当前线程的伪句柄仅在本次调用中使用，无需关闭。
        unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut count) }
            .ok()
            .map(|_| count)
    }

    #[derive(Default)]
    pub(crate) struct Meter {
        nanos: AtomicU64,
        cycles: AtomicU64,
        failures: AtomicU64,
    }

    pub(crate) struct Span<'a> {
        meter: &'a Meter,
        started: Instant,
        cycles: Option<u64>,
    }

    impl Meter {
        pub(crate) fn start(&self) -> Span<'_> {
            Span {
                meter: self,
                cycles: thread_cycles(),
                started: Instant::now(),
            }
        }
    }

    impl Drop for Span<'_> {
        fn drop(&mut self) {
            let nanos = self.started.elapsed().as_nanos() as u64;
            let elapsed = self
                .cycles
                .and_then(|start| thread_cycles()?.checked_sub(start));
            if let Some(cycles) = elapsed {
                self.meter.cycles.fetch_add(cycles, Relaxed);
            } else {
                self.meter.failures.fetch_add(1, Relaxed);
            }
            self.meter.nanos.fetch_add(nanos, Relaxed);
        }
    }

    // 单个渲染线程写入，控制线程只在读时钟时采集。各段跨窗口的误差最多一个在途批次。
    #[derive(Default)]
    pub(crate) struct Counters {
        pub wait: Meter,
        pub service: Meter,
        pub mix: Meter,
        pub audio_events: AtomicU64,
        pub controls: AtomicU64,
        pub timeouts: AtomicU64,
        pub frames: AtomicU64,
    }

    #[derive(Clone, Debug, Serialize)]
    #[serde(rename_all = "camelCase")]
    pub(crate) struct Snapshot {
        audio_events: u64,
        controls: u64,
        timeouts: u64,
        frames: u64,
        wait_ns: u64,
        service_ns: u64,
        mix_ns: u64,
        wait_cycles: u64,
        service_cycles: u64,
        mix_cycles: u64,
        cycle_failures: u64,
    }

    impl Counters {
        pub(crate) fn snapshot(&self) -> Snapshot {
            Snapshot {
                audio_events: self.audio_events.load(Relaxed),
                controls: self.controls.load(Relaxed),
                timeouts: self.timeouts.load(Relaxed),
                frames: self.frames.load(Relaxed),
                wait_ns: self.wait.nanos.load(Relaxed),
                service_ns: self.service.nanos.load(Relaxed),
                mix_ns: self.mix.nanos.load(Relaxed),
                wait_cycles: self.wait.cycles.load(Relaxed),
                service_cycles: self.service.cycles.load(Relaxed),
                mix_cycles: self.mix.cycles.load(Relaxed),
                cycle_failures: self.wait.failures.load(Relaxed)
                    + self.service.failures.load(Relaxed)
                    + self.mix.failures.load(Relaxed),
            }
        }
    }
}
