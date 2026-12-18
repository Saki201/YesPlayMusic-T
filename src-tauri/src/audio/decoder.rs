//! 基于 Symphonia 的纯 Rust 多格式音频解码器（MP3 / FLAC / AAC / M4A / WAV / OGG / ALAC）。
//!
//! 精确提取真实解码参数（采样率、位深、声道、头尾裁剪帧数）并输出立体声交错 f32 PCM，
//! 为音频信号链诊断与精确流式定位提供可验证数据。

mod mp4;

use serde::Serialize;
use symphonia::core::audio::{AudioBuffer, AudioBufferRef, Signal};
use symphonia::core::codecs::{
    CodecParameters, Decoder, DecoderOptions, CODEC_TYPE_AAC, CODEC_TYPE_NULL,
};
use symphonia::core::conv::IntoSample;
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::sample::Sample;
use symphonia::core::units::Time;

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DecodedTrackInfo {
    pub container: String,
    pub codec: String,
    pub sample_rate_hz: u32,
    pub bit_depth: Option<u32>,
    pub channels: u32,
    pub duration_ms: Option<u64>,
    pub total_frames: Option<u64>,
    pub trim_start_frames: u32,
    pub trim_end_frames: u32,
}

pub struct AudioDecoder {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track_id: u32,
    pub info: DecodedTrackInfo,
    time_base: Option<symphonia::core::units::TimeBase>,
    skip_frames: usize,
    // AAC 编辑后的有效区间，始终使用媒体时基；定位时更新起点。
    window: Option<std::ops::Range<u64>>,
}

// 一次读取左右声道，直接写入解码泵复用的交错缓冲。单声道复制，保留原多声道前两路策略。
fn interleave<S: Sample + IntoSample<f32>>(
    src: &AudioBuffer<S>,
    range: std::ops::Range<usize>,
    out: &mut Vec<f32>,
) {
    let left = src.chan(0);
    let right = if src.spec().channels.count() == 1 {
        left
    } else {
        src.chan(1)
    };
    out.resize(range.len() * 2, 0.0);
    let channels = left[range.clone()].iter().zip(&right[range]);
    for (pair, (&l, &r)) in out.chunks_exact_mut(2).zip(channels) {
        pair[0] = l.into_sample();
        pair[1] = r.into_sample();
    }
}

fn codec_name(params: &CodecParameters) -> String {
    use symphonia::core::codecs::*;
    match params.codec {
        CODEC_TYPE_MP3 => "MP3",
        CODEC_TYPE_FLAC => "FLAC",
        CODEC_TYPE_AAC => "AAC",
        CODEC_TYPE_VORBIS => "Vorbis",
        CODEC_TYPE_ALAC => "ALAC",
        CODEC_TYPE_PCM_S16LE | CODEC_TYPE_PCM_S16BE | CODEC_TYPE_PCM_S24LE
        | CODEC_TYPE_PCM_S24BE | CODEC_TYPE_PCM_S32LE | CODEC_TYPE_PCM_S32BE
        | CODEC_TYPE_PCM_F32LE | CODEC_TYPE_PCM_F64LE | CODEC_TYPE_PCM_U8 => "PCM",
        _ => "Audio",
    }
    .to_owned()
}

impl AudioDecoder {
    pub fn open(source: Box<dyn MediaSource>, ext_hint: Option<&str>) -> Result<Self, String> {
        let (source, movie) = match ext_hint {
            Some(ext)
                if ["wav", "mp3", "flac", "ogg"]
                    .iter()
                    .any(|s| ext.eq_ignore_ascii_case(s)) =>
            {
                (source, None)
            }
            _ => {
                let (source, movie) = mp4::Probe::wrap(source);
                (source, Some(movie))
            }
        };
        let mss = MediaSourceStream::new(source, Default::default());
        let mut hint = Hint::new();
        if let Some(ext) = ext_hint.filter(|s| !s.is_empty()) {
            hint.with_extension(ext);
        }
        let probed = symphonia::default::get_probe()
            .format(
                &hint,
                mss,
                &FormatOptions {
                    enable_gapless: true,
                    ..Default::default()
                },
                &MetadataOptions::default(),
            )
            .map_err(|e| format!("UNSUPPORTED: 无法识别音频容器 ({e})"))?;

        let format = probed.format;
        let track = format
            .tracks()
            .iter()
            .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
            .ok_or("UNSUPPORTED: 未找到有效音频轨")?;

        let track_id = track.id;
        let params = track.codec_params.clone();
        let sample_rate_hz = params
            .sample_rate
            .filter(|&rate| rate > 0)
            .ok_or("DECODE_FAILED: 缺少音频采样率")?;
        let channels = params
            .channels
            .map(|c| c.count() as u32)
            .unwrap_or(2)
            .max(1);
        let bit_depth = params.bits_per_sample.or(params.bits_per_coded_sample);
        let window = movie.as_ref().and_then(|probe| {
            let tb = params.time_base?;
            if params.codec != CODEC_TYPE_AAC || tb.numer != 1 || tb.denom != sample_rate_hz {
                return None;
            }
            probe
                .get()?
                .window(track_id, sample_rate_hz, params.n_frames?)
        });
        let (total_frames, trim_start_frames, trim_end_frames) = match &window {
            Some(range) => {
                let media = params.n_frames.unwrap();
                let tail = (mp4::AAC_UNIT - media % mp4::AAC_UNIT) % mp4::AAC_UNIT;
                (
                    Some(range.end - range.start),
                    range.start as u32,
                    u32::try_from(media - range.end + tail).unwrap_or(u32::MAX),
                )
            }
            None => (
                params.n_frames.filter(|&n| n != u64::MAX),
                params.delay.unwrap_or(0),
                params.padding.unwrap_or(0),
            ),
        };
        let duration_ms = total_frames.map(|n| (n as u128 * 1000 / sample_rate_hz as u128) as u64);
        let codec = codec_name(&params);
        let container = ext_hint
            .filter(|s| !s.is_empty())
            .map(|s| s.to_ascii_uppercase())
            .unwrap_or_else(|| codec.clone());

        let decoder = symphonia::default::get_codecs()
            .make(&params, &DecoderOptions::default())
            .map_err(|e| format!("UNSUPPORTED: 不支持的音频编码 ({e})"))?;

        Ok(Self {
            format,
            decoder,
            track_id,
            time_base: params.time_base,
            info: DecodedTrackInfo {
                container,
                codec,
                sample_rate_hz,
                bit_depth,
                channels,
                duration_ms,
                total_frames,
                trim_start_frames,
                trim_end_frames,
            },
            skip_frames: 0,
            window,
        })
    }

    pub fn seek_ms(&mut self, position_ms: u64) -> Result<u64, String> {
        let rate = u64::from(self.info.sample_rate_hz);
        let frame = position_ms.saturating_mul(rate) / 1000;
        if let Some(window) = &mut self.window {
            let origin = u64::from(self.info.trim_start_frames);
            let target = origin.saturating_add(frame).min(window.end);
            // AAC 重叠窗需要前一包的解码状态。预滚帧不计入可听时间线。
            let seeked = self
                .format
                .seek(
                    SeekMode::Accurate,
                    SeekTo::TimeStamp {
                        ts: target.saturating_sub(mp4::AAC_UNIT),
                        track_id: self.track_id,
                    },
                )
                .map_err(|e| format!("SEEK_FAILED: {e}"))?;
            self.decoder.reset();
            window.start = target.max(seeked.actual_ts);
            return Ok(
                ((u128::from(window.start - origin) * 1000 + u128::from(rate / 2))
                    / u128::from(rate)) as u64,
            );
        }
        // 一拍对应一帧时与循环时间线共用整数边界，避免浮点秒向下取整丢失一帧。
        let target = match self.time_base {
            Some(tb) if tb.numer == 1 && tb.denom == self.info.sample_rate_hz => {
                SeekTo::TimeStamp {
                    ts: frame,
                    track_id: self.track_id,
                }
            }
            _ => SeekTo::Time {
                time: Time::new(position_ms / 1000, (position_ms % 1000) as f64 / 1000.0),
                track_id: Some(self.track_id),
            },
        };
        let seeked = self
            .format
            .seek(SeekMode::Accurate, target)
            .map_err(|e| format!("SEEK_FAILED: {e}"))?;
        self.decoder.reset();
        self.skip_frames = seeked.required_ts.saturating_sub(seeked.actual_ts) as usize;
        let target_ts = seeked.required_ts.max(seeked.actual_ts);
        let landed_ms = if let Some(tb) = self.time_base {
            let t = tb.calc_time(target_ts);
            t.seconds * 1000 + (t.frac * 1000.0).round() as u64
        } else {
            (target_ts as u128 * 1000 / self.info.sample_rate_hz as u128) as u64
        };
        Ok(landed_ms)
    }

    /// 解码下一个数据包并转换为立体声交错 f32 样本；返回 `Ok(false)` 表示到达流尾（EOF）。
    pub fn decode_next_stereo(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
        loop {
            if self.window.as_ref().is_some_and(|w| w.is_empty()) {
                out.clear();
                return Ok(false);
            }
            let packet = match self.format.next_packet() {
                Ok(p) => p,
                Err(SymphoniaError::IoError(err))
                    if err.kind() == std::io::ErrorKind::UnexpectedEof =>
                {
                    if self.window.is_some() {
                        return Err("DECODE_FAILED: AAC 有效区间提前结束".into());
                    }
                    out.clear();
                    return Ok(false);
                }
                Err(SymphoniaError::ResetRequired) => {
                    self.decoder.reset();
                    continue;
                }
                Err(e) => return Err(format!("DECODE_FAILED: {e}")),
            };
            if packet.track_id() != self.track_id {
                continue;
            }
            // 容器读到末尾是正常结束，已取得的数据包解码失败则需要上报错误。
            let decoded = self
                .decoder
                .decode(&packet)
                .map_err(|e| format!("DECODE_FAILED: {e}"))?;

            let frames = decoded.frames();
            let range = if let Some(window) = &mut self.window {
                if packet.ts > window.start {
                    return Err("DECODE_FAILED: AAC 媒体时间线不连续".into());
                }
                let end = packet
                    .ts
                    .saturating_add(packet.dur.min(frames as u64))
                    .min(window.end);
                if end <= window.start {
                    continue;
                }
                let skip = (window.start - packet.ts) as usize;
                window.start = end;
                skip..(end - packet.ts) as usize
            } else {
                let skip = self.skip_frames.min(frames);
                self.skip_frames -= skip;
                if skip == frames {
                    continue;
                }
                skip..frames
            };
            match decoded {
                AudioBufferRef::U8(b) => interleave(&b, range, out),
                AudioBufferRef::U16(b) => interleave(&b, range, out),
                AudioBufferRef::U24(b) => interleave(&b, range, out),
                AudioBufferRef::U32(b) => interleave(&b, range, out),
                AudioBufferRef::S8(b) => interleave(&b, range, out),
                AudioBufferRef::S16(b) => interleave(&b, range, out),
                AudioBufferRef::S24(b) => interleave(&b, range, out),
                AudioBufferRef::S32(b) => interleave(&b, range, out),
                AudioBufferRef::F32(b) => interleave(&b, range, out),
                AudioBufferRef::F64(b) => interleave(&b, range, out),
            }
            return Ok(true);
        }
    }
}

#[cfg(test)]
pub(crate) fn build_test_wav(sample_rate: u32, frames: usize, freq_hz: f32) -> Vec<u8> {
    let channels: u16 = 2;
    let bits: u16 = 16;
    let byte_rate = sample_rate * channels as u32 * (bits as u32 / 8);
    let block_align = channels * (bits / 8);
    let data_bytes = (frames * block_align as usize) as u32;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&bits.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for i in 0..frames {
        let s = if freq_hz > 0.0 {
            (0.5 * (2.0 * std::f32::consts::PI * freq_hz * i as f32 / sample_rate as f32).sin()
                * 32767.0) as i16
        } else {
            0i16
        };
        out.extend_from_slice(&s.to_le_bytes());
        out.extend_from_slice(&s.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::source::MemorySource;

    #[test]
    fn interleaved_pcm_preserves_channels_and_mono_duplication() {
        for channels in [1u16, 2, 3] {
            let mut wav = build_test_wav(48_000, 3, 0.0);
            let align = channels * 2;
            wav[22..24].copy_from_slice(&channels.to_le_bytes());
            wav[28..32].copy_from_slice(&(48_000 * u32::from(align)).to_le_bytes());
            wav[32..34].copy_from_slice(&align.to_le_bytes());
            for (i, value) in [16384i16, -8192, 0, 4096, 8192, 0].iter().enumerate() {
                wav[44 + 2 * i..46 + 2 * i].copy_from_slice(&value.to_le_bytes());
            }
            let src = Box::new(MemorySource::new(wav));
            let mut decoder = AudioDecoder::open(src, Some("wav")).unwrap();
            let mut out = vec![f32::NAN; 64];
            assert!(decoder.decode_next_stereo(&mut out).unwrap());
            assert_eq!(out.len(), 12 / channels as usize);
            assert_eq!(out[0], 0.5);
            assert_eq!(out[1], if channels == 1 { 0.5 } else { -0.25 });
            assert!(out.iter().all(|s| s.is_finite()));
            assert!(!decoder.decode_next_stereo(&mut out).unwrap());
            assert!(out.is_empty());
        }
    }

    #[test]
    fn decodes_wav_exact_frames_and_accurate_seek() {
        let wav = build_test_wav(44_100, 44_100, 440.0);
        let mut dec = AudioDecoder::open(Box::new(MemorySource::new(wav)), Some("wav")).unwrap();
        assert_eq!(dec.info.codec, "PCM");
        assert_eq!(dec.info.sample_rate_hz, 44_100);
        assert_eq!(dec.info.bit_depth, Some(16));
        assert_eq!(dec.info.duration_ms, Some(1000));

        assert_eq!(dec.seek_ms(500).unwrap(), 500);

        let mut total_frames = 0usize;
        let mut chunk = Vec::new();
        while dec.decode_next_stereo(&mut chunk).unwrap() {
            total_frames += chunk.len() / 2;
        }
        assert_eq!(total_frames, 22_050);
    }

    #[test]
    fn seek_keeps_exact_frame_boundaries_across_second_and_packet_offsets() {
        for rate in [44_100, 48_000, 96_000] {
            let frames = 2 * rate as usize;
            let wav = build_test_wav(rate, frames, 440.0);
            let mut dec =
                AudioDecoder::open(Box::new(MemorySource::new(wav)), Some("wav")).unwrap();
            let mut chunk = Vec::new();
            // 144 ms 在 48 kHz 下正好是第 6912 帧，先转浮点秒再截断会提前一帧。
            for ms in [144, 1144, 137, 1279] {
                assert_eq!(dec.seek_ms(ms).unwrap(), ms);
                let mut remaining = 0;
                while dec.decode_next_stereo(&mut chunk).unwrap() {
                    remaining += chunk.len() / 2;
                }
                let expected = frames - ms as usize * rate as usize / 1000;
                assert_eq!(remaining, expected, "{rate} Hz @ {ms} ms");
            }
        }
    }
}
