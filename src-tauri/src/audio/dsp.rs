//! 原生 PCM DSP 处理管线：ReplayGain 响度补偿、10 段双二阶 EQ、平滑主增益/静音、
//! 软拐点限幅与三次插值重采样（同采样率零拷贝直通）。

use std::f64::consts::PI;
use std::sync::atomic::{AtomicU64, Ordering};

pub const EQ_BANDS: [f64; 10] = [
    31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];

#[derive(Clone, Debug)]
pub struct DspParams {
    pub eq_enabled: bool,
    pub eq_gains: [f32; 10],
    pub normalization_db: f32,
    pub volume: f32,
    pub muted: bool,
}

impl Default for DspParams {
    fn default() -> Self {
        Self {
            eq_enabled: false,
            eq_gains: [0.0; 10],
            normalization_db: 0.0,
            volume: 1.0,
            muted: false,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct BiquadCoeffs {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
}

#[derive(Clone, Copy, Default)]
struct BiquadState {
    z1: f64,
    z2: f64,
}

impl BiquadCoeffs {
    fn low_shelf(sample_rate: f64, freq: f64, gain_db: f64) -> Self {
        let a = 10.0_f64.powf(gain_db / 40.0);
        let w0 = 2.0 * PI * freq / sample_rate;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let alpha = sin_w0 / 2.0 * 2.0_f64.sqrt();
        let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;

        let b0 = a * ((a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha);
        let b1 = 2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w0);
        let b2 = a * ((a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha);
        let a0 = (a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha;
        let a1 = -2.0 * ((a - 1.0) + (a + 1.0) * cos_w0);
        let a2 = (a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha;
        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
        }
    }

    fn high_shelf(sample_rate: f64, freq: f64, gain_db: f64) -> Self {
        let a = 10.0_f64.powf(gain_db / 40.0);
        let w0 = 2.0 * PI * freq / sample_rate;
        let cos_w0 = w0.cos();
        let sin_w0 = w0.sin();
        let alpha = sin_w0 / 2.0 * 2.0_f64.sqrt();
        let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;

        let b0 = a * ((a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha);
        let b1 = -2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w0);
        let b2 = a * ((a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha);
        let a0 = (a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha;
        let a1 = 2.0 * ((a - 1.0) - (a + 1.0) * cos_w0);
        let a2 = (a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha;
        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
        }
    }

    fn peaking(sample_rate: f64, freq: f64, q: f64, gain_db: f64) -> Self {
        let a = 10.0_f64.powf(gain_db / 40.0);
        let w0 = 2.0 * PI * freq / sample_rate;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / (2.0 * q);

        let b0 = 1.0 + alpha * a;
        let b1 = -2.0 * cos_w0;
        let b2 = 1.0 - alpha * a;
        let a0 = 1.0 + alpha / a;
        let a1 = -2.0 * cos_w0;
        let a2 = 1.0 - alpha / a;
        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: a1 / a0,
            a2: a2 / a0,
        }
    }

    #[inline]
    fn process(&self, s: &mut BiquadState, x: f64) -> f64 {
        let y = self.b0 * x + s.z1;
        s.z1 = self.b1 * x - self.a1 * y + s.z2;
        s.z2 = self.b2 * x - self.a2 * y;
        y
    }
}

impl DspParams {
    fn active_bands(&self, sample_rate: u32) -> impl Iterator<Item = (usize, f64, f64)> + '_ {
        let cutoff = f64::from(sample_rate) * 0.48;
        EQ_BANDS
            .into_iter()
            .enumerate()
            .filter_map(move |(index, freq)| {
                let db = self.eq_gains[index].clamp(-12.0, 12.0);
                (self.eq_enabled && db.abs() >= 0.01 && freq < cutoff).then_some((
                    index,
                    freq,
                    f64::from(db),
                ))
            })
    }

    pub fn eq_active(&self, sample_rate: u32) -> bool {
        self.active_bands(sample_rate).next().is_some()
    }

    pub fn limiter_active(&self, sample_rate: u32) -> bool {
        self.normalization_db > 0.01 || self.eq_active(sample_rate)
    }
}

/// 控制线程一次发布增益和淡化时长。渲染线程每批取一次，避免同帧左右声道错位。
pub struct GainControl(AtomicU64);

impl GainControl {
    pub fn new() -> Self {
        Self(AtomicU64::new(1.0f32.to_bits() as u64))
    }

    pub fn set(&self, volume: f32, muted: bool, fade_ms: u32) {
        let gain = if muted { 0.0 } else { volume };
        let target = (u64::from(fade_ms) << 32) | u64::from(gain.to_bits());
        self.0.store(target, Ordering::Release);
    }
}

/// 仅由渲染线程持有，斜率按实际消费的立体声帧推进。
pub struct OutputGain {
    sample_rate: u32,
    command: u64,
    current: f32,
    target: f32,
    step: f32,
    remaining: u64,
    limiter_env: f32,
    attack: f32,
    release: f32,
}

impl OutputGain {
    pub fn new(sample_rate: u32) -> Self {
        let rate = sample_rate as f32;
        Self {
            sample_rate,
            command: 1.0f32.to_bits() as u64,
            current: 1.0,
            target: 1.0,
            step: 0.0,
            remaining: 0,
            limiter_env: 1.0,
            attack: (-1.0 / (0.003 * rate)).exp(),
            release: (-1.0 / (0.120 * rate)).exp(),
        }
    }

    pub fn reset(&mut self) {
        self.limiter_env = 1.0;
    }

    pub fn process(&mut self, samples: &mut [f32], gain: &GainControl, limit: bool) {
        const THRESHOLD: f32 = 0.841; // -1.5 dBFS
        let command = gain.0.load(Ordering::Acquire);
        if command != self.command {
            self.command = command;
            self.target = f32::from_bits(command as u32);
            self.remaining = (command >> 32) * u64::from(self.sample_rate) / 1000;
            if self.remaining == 0 {
                self.current = self.target;
            } else {
                self.step = (self.target - self.current) / self.remaining as f32;
            }
        }
        if self.remaining == 0 {
            if self.current == 0.0 {
                samples.fill(0.0);
                self.reset();
                return;
            }
            // 固定增益且限幅已释放时，整批低于阈值就无需逐帧更新包络和钳位。
            // 用实际增益相乘后判断，避免反推输入阈值在边界产生舍入差异。
            if !limit
                || (self.limiter_env >= 0.9999
                    && samples
                        .iter()
                        .all(|s| (s * self.current).abs() <= THRESHOLD))
            {
                if self.current != 1.0 {
                    for sample in samples {
                        *sample *= self.current;
                    }
                }
                return;
            }
        }
        for frame in samples.chunks_exact_mut(2) {
            if self.remaining > 0 {
                self.remaining -= 1;
                self.current = if self.remaining == 0 {
                    self.target
                } else {
                    self.current + self.step
                };
            }
            let mut fl = frame[0] * self.current;
            let mut fr = frame[1] * self.current;
            let peak = fl.abs().max(fr.abs());
            if limit && (peak > THRESHOLD || self.limiter_env < 0.9999) {
                let desired = if peak > THRESHOLD {
                    let over = peak / THRESHOLD;
                    let compressed = THRESHOLD * over.powf(1.0 / 12.0);
                    (compressed / peak).min(0.985 / peak)
                } else {
                    1.0
                };
                let coeff = if desired < self.limiter_env {
                    self.attack
                } else {
                    self.release
                };
                self.limiter_env = desired + coeff * (self.limiter_env - desired);
                fl *= self.limiter_env;
                fr *= self.limiter_env;
            }
            frame[0] = fl.clamp(-1.0, 1.0);
            frame[1] = fr.clamp(-1.0, 1.0);
        }
    }
}

#[derive(Clone, Copy, Default)]
struct EqBand {
    index: usize,
    coeffs: BiquadCoeffs,
    states: [BiquadState; 2],
}

pub struct DspPipeline {
    sample_rate: u32,
    bands: [EqBand; 10],
    active: usize,
    norm_gain: f32,
}

impl DspPipeline {
    pub fn new(sample_rate: u32, params: &DspParams) -> Self {
        let mut p = Self {
            sample_rate: sample_rate.max(8000),
            bands: [EqBand::default(); 10],
            active: 0,
            norm_gain: 1.0,
        };
        p.apply_params(params);
        p
    }

    pub fn apply_params(&mut self, params: &DspParams) {
        let sr = self.sample_rate as f64;
        // 只在参数变化时压紧有效频段。按原频段继承滤波历史，旁路后重新启用从零开始。
        let mut history = [[BiquadState::default(); 2]; 10];
        for band in &self.bands[..self.active] {
            history[band.index] = band.states;
        }
        self.active = 0;
        for (index, freq, db) in params.active_bands(self.sample_rate) {
            let coeffs = match index {
                0 => BiquadCoeffs::low_shelf(sr, freq, db),
                9 => BiquadCoeffs::high_shelf(sr, freq, db),
                _ => BiquadCoeffs::peaking(sr, freq, 1.4, db),
            };
            self.bands[self.active] = EqBand {
                index,
                coeffs,
                states: history[index],
            };
            self.active += 1;
        }

        let norm_db = params.normalization_db.clamp(-14.0, 6.0);
        self.norm_gain = if norm_db.abs() < 0.01 {
            1.0
        } else {
            10.0_f32.powf(norm_db / 20.0)
        };
    }

    pub fn reset(&mut self) {
        for band in &mut self.bands[..self.active] {
            band.states = [BiquadState::default(); 2];
        }
    }

    /// 就地处理立体声交错 PCM 帧（`samples.len() % 2 == 0`）。
    pub fn process_stereo(&mut self, samples: &mut [f32]) {
        if self.active == 0 {
            if self.norm_gain != 1.0 {
                for sample in samples {
                    *sample *= self.norm_gain;
                }
            }
            return;
        }
        let bands = &mut self.bands[..self.active];
        for frame in samples.chunks_exact_mut(2) {
            let mut l = frame[0] as f64 * self.norm_gain as f64;
            let mut r = frame[1] as f64 * self.norm_gain as f64;

            for band in &mut *bands {
                l = band.coeffs.process(&mut band.states[0], l);
                r = band.coeffs.process(&mut band.states[1], r);
            }

            frame[0] = l as f32;
            frame[1] = r as f32;
        }
    }
}

/// 轻量立体声三次 Hermite 重采样器；当 `src_rate == dst_rate` 时零拷贝旁路。
pub struct StereoResampler {
    src_rate: u32,
    dst_rate: u32,
    phase: u64,
    history: [[f32; 2]; 3],
    primed: usize,
}

impl StereoResampler {
    pub fn new(src_rate: u32, dst_rate: u32) -> Self {
        let sr = src_rate.max(8000);
        let dr = dst_rate.max(8000);
        Self {
            src_rate: sr,
            dst_rate: dr,
            phase: 0,
            history: [[0.0; 2]; 3],
            primed: 0,
        }
    }

    pub fn is_bypass(&self) -> bool {
        self.src_rate == self.dst_rate
    }

    pub fn reset(&mut self) {
        self.phase = 0;
        self.primed = 0;
    }

    #[inline]
    fn hermite(y0: f32, y1: f32, y2: f32, y3: f32, t: f32) -> f32 {
        let c0 = y1;
        let c1 = 0.5 * (y2 - y0);
        let c2 = y0 - 2.5 * y1 + 2.0 * y2 - 0.5 * y3;
        let c3 = 0.5 * (y3 - y0) + 1.5 * (y1 - y2);
        ((c3 * t + c2) * t + c1) * t + c0
    }

    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if self.is_bypass() {
            out.clear();
            out.extend_from_slice(input);
            return;
        }
        let in_frames = input.len() / 2;
        if in_frames == 0 {
            out.clear();
            return;
        }

        // 整数倍降采样的插值相位恒为零，Hermite 结果就是中心帧。
        // 跨包只保留距下个采样点的帧数，不再逐帧移动插值窗口。
        if self.src_rate % self.dst_rate == 0 {
            let stride = (self.src_rate / self.dst_rate) as usize;
            let offset = self.phase as usize;
            let count = in_frames.saturating_sub(offset).div_ceil(stride);
            out.resize(count * 2, 0.0);
            for (pair, frame) in out
                .chunks_exact_mut(2)
                .zip(input.chunks_exact(2).skip(offset).step_by(stride))
            {
                pair.copy_from_slice(frame);
            }
            self.phase = (offset + count * stride - in_frames) as u64;
            return;
        }

        // 首帧向左延拓一次，之后每包仅保存末尾三个立体声帧。
        let mut frames = input.chunks_exact(2);
        if self.primed == 0 {
            self.history[0] = [input[0], input[1]];
            self.primed = 1;
        }
        while self.primed < 3 {
            let Some(frame) = frames.next() else {
                out.clear();
                return;
            };
            self.history[self.primed] = [frame[0], frame[1]];
            self.primed += 1;
        }
        let [mut a, mut b, mut c] = self.history;
        let mut phase = self.phase;
        // 整包只计算一次输出长度，原地覆盖上包缓冲，避免逐样本扩容检查。
        let span = (frames.len() as u64 * u64::from(self.dst_rate)).saturating_sub(phase);
        out.resize(span.div_ceil(u64::from(self.src_rate)) as usize * 2, 0.0);
        let mut output = out.chunks_exact_mut(2);
        for frame in frames {
            let d = [frame[0], frame[1]];
            // 整数相位避免长曲或重复区间在采样率整比边界处多生成一帧。
            while phase < u64::from(self.dst_rate) {
                let t = phase as f32 / self.dst_rate as f32;
                let pair = output.next().unwrap();
                pair[0] = Self::hermite(a[0], b[0], c[0], d[0], t);
                pair[1] = Self::hermite(a[1], b[1], c[1], d[1], t);
                phase += u64::from(self.src_rate);
            }
            phase -= u64::from(self.dst_rate);
            (a, b, c) = (b, c, d);
        }
        self.history = [a, b, c];
        self.phase = phase;
    }

    pub fn finish(&mut self, out: &mut Vec<f32>) -> bool {
        if self.primed == 0 {
            return false;
        }
        let [left, right] = self.history[self.primed - 1];
        self.process(&[left, right, left, right], out);
        self.reset();
        !out.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{hint::black_box, time::Instant};

    fn measure_packets(label: &str, packets: usize, mut process: impl FnMut(&[f32])) {
        let packet: Vec<f32> = (0..2048).map(|i| (i as f32 * 0.02).sin()).collect();
        let mut times = Vec::new();
        for i in 0..33 {
            let start = Instant::now();
            for _ in 0..packets {
                process(black_box(&packet));
            }
            if i >= 3 {
                times.push(start.elapsed().as_nanos() as f64 / (packets * 1024) as f64);
            }
        }
        times.sort_by(f64::total_cmp);
        println!(
            "{label} 每输入帧耗时（ns）中位数 {:.3}，P95 {:.3}",
            (times[14] + times[15]) / 2.0,
            times[28]
        );
    }

    #[test]
    #[ignore = "手动运行优化构建，避免其他测试干扰计时"]
    fn eq_throughput() {
        let mut output = vec![0.0; 2048];
        for bands in [1, 3, 10] {
            let mut params = DspParams {
                eq_enabled: true,
                ..DspParams::default()
            };
            for &index in &[5, 0, 9, 1, 2, 3, 4, 6, 7, 8][..bands] {
                params.eq_gains[index] = 3.0;
            }
            let mut dsp = DspPipeline::new(48_000, &params);
            measure_packets(&format!("{bands} 段 EQ"), 256, |packet| {
                output.copy_from_slice(packet);
                dsp.process_stereo(&mut output);
                black_box(&output);
            });
        }
    }

    #[test]
    #[ignore = "手动运行优化构建，避免其他测试干扰计时"]
    fn resampler_throughput() {
        for (src, dst) in [(44_100, 48_000), (48_000, 44_100), (96_000, 48_000)] {
            let mut converter = StereoResampler::new(src, dst);
            let mut output = Vec::new();
            measure_packets(&format!("{src} → {dst}"), 1024, |packet| {
                converter.process(packet, &mut output);
                black_box(&output);
            });
        }
    }

    #[test]
    fn unity_dry_path_is_bit_transparent_and_eq_boosts_target_band() {
        let mut dsp = DspPipeline::new(48_000, &DspParams::default());
        let orig = vec![0.25f32, -0.5, 0.75, -0.125];
        let mut buf = orig.clone();
        dsp.process_stereo(&mut buf);
        assert_eq!(buf, orig);

        // 在 1000 Hz（索引 5）提升 +6 dB，验证 1 kHz 正弦波幅度明显上升且无 NaN/削波
        let mut params = DspParams {
            eq_enabled: true,
            ..DspParams::default()
        };
        params.eq_gains[5] = 6.0;
        dsp.apply_params(&params);
        let mut sine = Vec::with_capacity(4800 * 2);
        for i in 0..4800 {
            let v = 0.2 * (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / 48_000.0).sin();
            sine.push(v);
            sine.push(v);
        }
        let rms_in: f32 = (sine.iter().map(|v| v * v).sum::<f32>() / sine.len() as f32).sqrt();
        dsp.process_stereo(&mut sine);
        let rms_out: f32 =
            (sine[2400..].iter().map(|v| v * v).sum::<f32>() / (sine.len() - 2400) as f32).sqrt();
        assert!(rms_out > rms_in * 1.7 && rms_out < rms_in * 2.2);
        assert!(sine.iter().all(|v| v.is_finite() && v.abs() <= 1.0));
    }

    #[test]
    fn eq_history_follows_frequency_and_is_cleared_when_bypassed() {
        let mut params = DspParams {
            eq_enabled: true,
            ..DspParams::default()
        };
        params.eq_gains[5] = 4.0;
        let mut continuous = DspPipeline::new(48_000, &params);
        let mut switched = DspPipeline::new(48_000, &params);
        for dsp in [&mut continuous, &mut switched] {
            dsp.process_stereo(&mut [0.8, -0.4]);
        }
        // 新插入的低频段只收到静音，原 1 kHz 频段仍应输出相同的衰减尾部。
        params.eq_gains[0] = -3.0;
        switched.apply_params(&params);
        let mut expected = [0.0; 32];
        let mut actual = expected;
        continuous.process_stereo(&mut expected);
        switched.process_stereo(&mut actual);
        assert_ne!(expected[0], 0.0);
        assert_eq!(actual, expected);

        params.eq_enabled = false;
        switched.apply_params(&params);
        params.eq_enabled = true;
        switched.apply_params(&params);
        let mut silence = [0.0; 32];
        switched.process_stereo(&mut silence);
        assert_eq!(silence, [0.0; 32]);
    }

    #[test]
    fn normalization_without_active_bands_matches_stereo_gain() {
        let mut params = DspParams {
            eq_enabled: true,
            normalization_db: -4.0,
            ..DspParams::default()
        };
        params.eq_gains[9] = 6.0;
        assert!(!params.limiter_active(22_050));
        assert!(params.limiter_active(48_000));
        let mut dsp = DspPipeline::new(22_050, &params);
        assert_eq!(dsp.active, 0);
        let mut buf = [0.25, -0.9, -0.125, 1.0];
        let expected = buf.map(|x| (x as f64 * dsp.norm_gain as f64) as f32);
        dsp.process_stereo(&mut buf);
        assert_eq!(buf, expected);
    }

    #[test]
    fn limiter_matches_continuous_frames_across_quiet_batches_and_release() {
        let control = GainControl::new();
        let mut split = OutputGain::new(48_000);
        let mut continuous = OutputGain::new(48_000);
        for (volume, fade_ms) in [(1.0, 0), (0.5, 0), (0.9, 5)] {
            control.set(volume, false, fade_ms);
            let threshold = 0.841_f32 / volume;
            let peak = f32::from_bits(threshold.to_bits() + 1);
            let mut input = [0.0, -0.0, threshold, -threshold, 0.5, -0.25].repeat(160);
            // 右声道末帧刚超过阈值，随后触发明显压缩和跨批次的释放。
            input.extend_from_slice(&[0.0, -peak, 2.0, -1.0]);
            let release_start = input.len();
            input.extend([0.25, -0.5].repeat(48_000));
            input.extend_from_slice(&[2.0, 0.0]);
            let mut expected = input.clone();
            continuous.process(&mut expected, &control, true);
            for batch in input.chunks_mut(960) {
                split.process(batch, &control, true);
            }
            assert!(expected[release_start] < 0.25 * volume);
            for (i, (actual, reference)) in input.iter().zip(expected).enumerate() {
                assert_eq!(actual.to_bits(), reference.to_bits(), "样本 {i}");
            }
            assert_eq!(split.limiter_env, continuous.limiter_env);
        }
    }

    #[test]
    fn fractional_resampling_matches_absolute_positions_across_packets() {
        let input: Vec<f32> = (0..2050).map(|i| (i as f32 * 0.17).sin()).collect();
        for (src, dst) in [
            (44_100, 48_000),
            (48_000, 44_100),
            (8_000, 44_100),
            (96_000, 22_050),
        ] {
            let mut resampler = StereoResampler::new(src, dst);
            let mut out = vec![f32::NAN; 4096];
            for len in [1, 2, 3, 147, 1025] {
                // 从绝对输出帧反推输入位置，独立于流式相位累加和分包方式。
                let frames = (len * dst as usize).div_ceil(src as usize);
                let mut reference = Vec::new();
                for i in 0..frames {
                    let pos = i * src as usize;
                    let index = pos / dst as usize;
                    let t = (pos % dst as usize) as f32 / dst as f32;
                    for channel in 0..2 {
                        let get = |n: usize| input[n.min(len - 1) * 2 + channel];
                        reference.push(StereoResampler::hermite(
                            get(index.saturating_sub(1)),
                            get(index),
                            get(index + 1),
                            get(index + 2),
                            t,
                        ));
                    }
                }
                for packet in [1, 7, 127, 1024] {
                    resampler.reset();
                    let mut result = Vec::new();
                    for chunk in input[..len * 2].chunks(packet * 2) {
                        resampler.process(chunk, &mut out);
                        result.extend_from_slice(&out);
                    }
                    if resampler.finish(&mut out) {
                        result.extend_from_slice(&out);
                    }
                    assert_eq!(
                        result, reference,
                        "{src} → {dst}，长度 {len}，分包 {packet}"
                    );
                }
            }
        }
    }

    #[test]
    fn integer_ratio_preserves_exact_frames_across_odd_packets_and_reset() {
        let input: Vec<f32> = (0..206).map(|i| (i as f32 - 90.0) / 256.0).collect();
        for stride in [2, 3, 4] {
            let mut resampler = StereoResampler::new(48_000 * stride, 48_000);
            let expected: Vec<_> = input
                .chunks_exact(2)
                .step_by(stride as usize)
                .flatten()
                .copied()
                .collect();
            let mut out = Vec::new();
            for packet in [2, 14, 32, 206] {
                resampler.reset();
                let mut result = Vec::new();
                for chunk in input.chunks(packet) {
                    resampler.process(chunk, &mut out);
                    result.extend_from_slice(&out);
                }
                assert!(!resampler.finish(&mut out));
                assert_eq!(result, expected);
            }
        }
    }

    #[test]
    fn resampler_bypasses_same_rate_and_converts_44k1_to_48k() {
        let mut same = StereoResampler::new(48_000, 48_000);
        assert!(same.is_bypass());
        let src = vec![0.1, 0.2, 0.3, 0.4];
        let mut out = Vec::new();
        same.process(&src, &mut out);
        assert_eq!(out, src);

        let mut up = StereoResampler::new(44_100, 48_000);
        let mut input = vec![0.0f32; 4410 * 2];
        for i in 0..4410 {
            let v = (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 44_100.0).sin();
            input[i * 2] = v;
            input[i * 2 + 1] = v;
        }
        up.process(&input, &mut out);
        let out_frames = out.len() / 2;
        assert!(up.finish(&mut out));
        assert_eq!(out_frames + out.len() / 2, 4800);
        assert!(!up.finish(&mut out));
    }
}
