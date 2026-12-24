//! 每次观察仅请求一个窗口。渲染线程只预存单声道，不等待、不分配、不做 FFT。
//! 回执仅含 RMS、32 档频段峰值和 32 段时域包络，原始样本留在进程内。
use rustfft::{num_complex::Complex, Fft, FftPlanner};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

const N: usize = 1024;
const BANDS: usize = 32;
const IDLE: usize = N + 1;

pub(super) struct SpectrumTap {
    written: AtomicUsize,
    samples: [AtomicU32; N],
}

impl SpectrumTap {
    pub fn new() -> Self {
        Self {
            written: AtomicUsize::new(IDLE),
            samples: std::array::from_fn(|_| AtomicU32::new(0)),
        }
    }

    pub fn reset(&self) {
        self.written.store(IDLE, Ordering::Release);
    }

    // 单个 WASAPI 写者；窗口满后停止，直到下一次可见视图取样。
    pub fn capture(&self, stereo: &[f32]) {
        let start = self.written.load(Ordering::Acquire);
        if start >= N {
            return;
        }
        let count = (N - start).min(stereo.len() / 2);
        for (dest, pair) in self.samples[start..start + count]
            .iter()
            .zip(stereo.chunks_exact(2))
        {
            dest.store(((pair[0] + pair[1]) * 0.5).to_bits(), Ordering::Relaxed);
        }
        self.written.store(start + count, Ordering::Release);
    }

    // 读者由 slots 锁串行化。只复制已完成的窗口，解锁后分析。
    pub fn take(&self) -> Option<[f32; N]> {
        let written = self.written.load(Ordering::Acquire);
        if written < N {
            return None;
        }
        let samples = (written == N).then(|| {
            std::array::from_fn(|i| f32::from_bits(self.samples[i].load(Ordering::Relaxed)))
        });
        self.written.store(0, Ordering::Release);
        samples
    }
}

pub(super) fn summarize(samples: [f32; N]) -> Vec<u8> {
    static FFT: OnceLock<Arc<dyn Fft<f32>>> = OnceLock::new();
    static WINDOW: OnceLock<[f32; N]> = OnceLock::new();
    let fft = FFT.get_or_init(|| FftPlanner::new().plan_fft_forward(N));
    let win = WINDOW.get_or_init(|| {
        std::array::from_fn(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / N as f32).cos())
    });
    let mut frame = vec![0; 1 + 2 * BANDS];
    let mut power = 0.0;
    let mut bins = [Complex::default(); N];
    for (i, sample) in samples.iter().enumerate() {
        let x = if sample.is_finite() {
            sample.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        power += x * x;
        let idx = 1 + BANDS + i * BANDS / N;
        frame[idx] = frame[idx].max((x.abs() * 255.0).round() as u8);
        bins[i].re = x * win[i];
    }
    frame[0] = ((power / N as f32).sqrt() * 255.0).round() as u8;
    fft.process(&mut bins);
    let mut lo = 1;
    for b in 1..=BANDS {
        // 低频窄、高频宽。与 Web Audio 采用相同的二次频段映射。
        let hi = 1 + b + (N / 2 - BANDS - 1) * b * b / (BANDS * BANDS);
        let peak = bins[lo..hi]
            .iter()
            .map(|c| c.norm_sqr())
            .fold(0.0, f32::max);
        let db = 20.0 * (peak.sqrt() / (N as f32 * 0.5)).log10();
        frame[b] = ((db + 80.0) * 255.0 / 80.0).clamp(0.0, 255.0) as u8;
        lo = hi;
    }
    frame
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_requested_complete_windows_are_published() {
        let tap = SpectrumTap::new();
        tap.capture(&[1.0; 2 * N]);
        assert!(tap.take().is_none());
        tap.capture(&[0.5; N]);
        assert!(tap.take().is_none());
        tap.capture(&[0.25; N]);
        tap.capture(&[0.0; 2 * N]);
        let frame = tap.take().unwrap();
        assert_eq!((frame[0], frame[N - 1]), (0.5, 0.25));
        tap.capture(&[1.0; 2 * N]);
        tap.reset();
        assert!(tap.take().is_none());
    }

    #[test]
    fn silence_and_bin_64_produce_bounded_features() {
        assert_eq!(summarize([0.0; N]), vec![0; 65]);
        let frame = summarize(std::array::from_fn(|i| {
            (std::f32::consts::TAU * 64.0 * i as f32 / N as f32).sin()
        }));
        assert_eq!(frame.len(), 65);
        assert_eq!(frame[0], 180);
        assert!(frame[11] > 220);
        assert_eq!(frame[1], 0);
        assert!(frame[33..].iter().all(|x| *x == 255));
    }
}
