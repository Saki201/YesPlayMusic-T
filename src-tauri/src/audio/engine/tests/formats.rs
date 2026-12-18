//! 仅基准构建需要 FFmpeg 生成非静音素材。PCM 经过正式解码、重采样和混音，终点是内存。

use super::*;
use std::{fs, process::Command};

fn stage(engine: &NativeAudioEngine, decoder: AudioDecoder, sink: OutputSink) -> String {
    let id = engine.next_slot_id();
    let slot = engine
        .spawn_slot(
            id.clone(),
            "local".into(),
            None,
            None,
            decoder,
            0,
            DspParams::default(),
            sink,
            Arc::new(DecodeCancel::default()),
        )
        .unwrap();
    // 内存设备没有 10 ms 的硬件节拍，先让短样本填完，避免以无限速消费测试实时吞吐。
    wait_until(|| slot.sink.runtime.eof.load(Ordering::Acquire));
    engine.stage(slot).unwrap();
    id
}

fn render(bytes: Vec<u8>, ext: &str, codec: &str, rate: u32) -> Vec<f32> {
    let decoder = AudioDecoder::open(Box::new(MemorySource::new(bytes)), Some(ext)).unwrap();
    assert_eq!(decoder.info.codec, codec);
    assert_eq!(decoder.info.sample_rate_hz, rate);
    let engine = NativeAudioEngine::new();
    let sink = OutputSink::open_virtual(48_000, Arc::new(SpscRing::new(32_768)), true);
    let capture = sink.captured.clone().unwrap();
    let id = stage(&engine, decoder, sink);
    engine.start(&id).unwrap();
    wait_until(|| engine.read_clock(&id).unwrap().ended);
    assert_eq!(engine.read_clock(&id).unwrap().underruns, 0);
    engine.dispose(None).unwrap();
    Arc::try_unwrap(capture).unwrap().into_inner().unwrap()
}

fn decode_rest(decoder: &mut AudioDecoder) -> Vec<f32> {
    let mut result = Vec::new();
    let mut packet = Vec::new();
    while decoder.decode_next_stereo(&mut packet).unwrap() {
        result.extend_from_slice(&packet);
    }
    assert!(packet.is_empty());
    result
}

fn open_aac(bytes: &[u8]) -> AudioDecoder {
    AudioDecoder::open(Box::new(MemorySource::new(bytes.to_vec())), None).unwrap()
}

fn check_aac(bytes: &[u8], rate: u32) {
    let mut decoder = open_aac(bytes);
    assert_eq!(decoder.info.duration_ms, Some(200));
    assert_eq!(decoder.info.total_frames, Some(u64::from(rate / 5)));
    assert_eq!(decoder.info.trim_start_frames, 1024);
    assert_eq!(
        decoder.info.trim_end_frames,
        (1024 - rate / 5 % 1024) % 1024
    );
    let expected = decode_rest(&mut decoder);
    assert_eq!(expected.len(), rate as usize / 5 * 2);
    for ms in [73, 199, 200, 0, 101] {
        assert_eq!(decoder.seek_ms(ms).unwrap(), ms);
        let actual = decode_rest(&mut decoder);
        let reference = &expected[(ms * u64::from(rate) / 1000) as usize * 2..];
        assert_eq!(actual.len(), reference.len());
        let max_error = actual
            .iter()
            .zip(reference)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        // 48 kHz 素材关闭 PNS，应逐样本一致。44.1 kHz 保留编码器默认噪声合成。
        if rate == 48_000 {
            assert_eq!(max_error, 0.0, "定位 {ms} ms");
        } else {
            assert!(max_error < 0.002, "定位 {ms} ms 后最大误差 {max_error}");
        }
    }

    // 同一份码流只修改容器时间线，排除重新编码导致的波形差异。
    let mut copy = bytes.to_vec();
    let edit = copy.windows(4).rposition(|tag| tag == b"elst").unwrap();
    assert_eq!(copy[edit + 4], 0);
    // 从第二包中间开始，只播放 5 ms，结束位置也在该包内。
    copy[edit + 12..edit + 16].copy_from_slice(&5u32.to_be_bytes());
    let offset = 97;
    let start = decoder.info.trim_start_frames + offset;
    copy[edit + 16..edit + 20].copy_from_slice(&start.to_be_bytes());
    let mut short = open_aac(&copy);
    let frames = (rate as usize * 5 + 500) / 1000;
    assert_eq!(short.info.total_frames, Some(frames as u64));
    let first = offset as usize * 2;
    assert_eq!(decode_rest(&mut short), expected[first..first + frames * 2]);
    assert_eq!(short.seek_ms(5).unwrap(), 5);
    assert_eq!(
        decode_rest(&mut short).len(),
        (frames - rate as usize * 5 / 1000) * 2
    );

    let edts = copy[..edit]
        .windows(4)
        .rposition(|tag| tag == b"edts")
        .unwrap();
    copy[edts..edts + 4].copy_from_slice(b"free");
    let mut unedited = open_aac(&copy);
    assert_eq!(unedited.info.trim_start_frames, 0);
    let full = decode_rest(&mut unedited);
    assert_eq!(full.len(), expected.len() + 2048);
    assert_eq!(full[2048..], expected);
}

fn check_transition(a: &[u8], b: &[u8], expected: &[f32]) {
    // 将渲染器阻塞在首批写入，确保预约在跨包边界前已送达。
    let engine = NativeAudioEngine::new();
    let sink = OutputSink::open_virtual(48_000, Arc::new(SpscRing::new(32_768)), true);
    let capture = sink.captured.clone().unwrap();
    let peer = sink.prepare_peer().unwrap();
    let first = stage(&engine, open_aac(a), sink);
    let held = capture.lock().unwrap();
    engine.start(&first).unwrap();
    let second = stage(&engine, open_aac(b), peer);
    let scheduled = engine.schedule_transition(&first, &second, 0);
    drop(held);
    scheduled.unwrap();
    wait_until(|| engine.read_clock(&second).unwrap().ended);
    let clock = engine.read_clock(&second).unwrap();
    assert!(clock.transition_completed);
    assert_eq!(clock.underruns, 0);
    engine.dispose(None).unwrap();
    let pcm = capture.lock().unwrap();
    assert_eq!(pcm.len(), expected.len());
    for (i, (&a, &b)) in pcm.iter().zip(expected).enumerate() {
        assert_eq!(a, b, "无缝衔接样本 {i}");
    }
}

fn check_truncated_aac(bytes: &[u8]) {
    // 元数据前置，末尾媒体包截断，解复用器仍能读到完整的目标时长。
    let mut truncated = bytes[..bytes.len() - 64].to_vec();
    let mdat = truncated.windows(4).position(|tag| tag == b"mdat").unwrap();
    // 保持容器本身可打开，样本表仍指向缺失的末包。
    let size = (truncated.len() - mdat + 4) as u32;
    truncated[mdat - 4..mdat].copy_from_slice(&size.to_be_bytes());
    let mut decoder = open_aac(&truncated);
    let mut packet = Vec::new();
    assert!(decoder.decode_next_stereo(&mut packet).unwrap());
    loop {
        match decoder.decode_next_stereo(&mut packet) {
            Ok(true) => continue,
            Ok(false) => panic!("损坏的音频被误判为正常结束"),
            Err(error) => {
                assert!(error.starts_with("DECODE_FAILED:"), "{error}");
                break;
            }
        }
    }
}

#[test]
fn non_silent_codec_matrix() {
    let folder = std::env::temp_dir().join(format!("ypm-formats-{:016x}", rand::random::<u64>()));
    fs::create_dir(&folder).unwrap();
    let input = folder.join("input.wav");
    let mut aac_tracks = Vec::new();
    for (ext, encoder, codec, rate) in [
        ("wav", "pcm_s16le", "PCM", 48_000),
        ("flac", "flac", "FLAC", 96_000),
        ("mp3", "libmp3lame", "MP3", 44_100),
        ("m4a", "aac", "AAC", 44_100),
        ("m4a", "aac", "AAC", 48_000),
    ] {
        let hz = if codec == "AAC" && rate == 48_000 {
            880.0
        } else {
            440.0
        };
        let wav = build_test_wav(rate, rate as usize / 5, hz);
        let bytes = if ext == "wav" {
            wav.clone()
        } else {
            fs::write(&input, &wav).unwrap();
            let output = folder.join(format!("sample.{ext}"));
            let mut command = Command::new("ffmpeg");
            command
                .args(["-v", "error", "-nostdin", "-i"])
                .arg(&input)
                .args(["-c:a", encoder]);
            if codec == "AAC" && rate == 48_000 {
                command.args(["-aac_pns", "0", "-movflags", "+faststart"]);
            }
            let status = command.arg(&output).status().unwrap();
            assert!(status.success());
            let encoded = fs::read(&output).unwrap();
            fs::remove_file(output).unwrap();
            fs::remove_file(&input).unwrap();
            encoded
        };
        if codec == "AAC" {
            check_aac(&bytes, rate);
            aac_tracks.push(bytes.clone());
        }
        let pcm = render(bytes, ext, codec, rate);
        let frames = pcm.len() / 2;
        assert!(pcm.iter().all(|sample| sample.is_finite()));
        if matches!(ext, "wav" | "flac") {
            let expected: Vec<_> = wav[44..]
                .chunks_exact(4)
                .step_by((rate / 48_000) as usize)
                .flat_map(|pair| pair.chunks_exact(2))
                .map(|s| i16::from_le_bytes([s[0], s[1]]) as f32 / 32768.0)
                .collect();
            assert_eq!(pcm, expected);
        } else {
            // 除了内容，首尾裁剪后的有效时长也必须与原始样本一致。
            assert_eq!(frames, 9_600, "{codec}");
            for channel in 0..2 {
                let samples: Vec<_> = pcm[4800..14400]
                    .chunks_exact(2)
                    .map(|s| s[channel])
                    .collect();
                let crossings = samples
                    .windows(2)
                    .filter(|w| w[0] <= 0.0 && w[1] > 0.0)
                    .count();
                let power = samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32;
                assert!(
                    crossings.abs_diff(hz as usize / 10) <= 1,
                    "{codec} {crossings}"
                );
                assert!((0.08..0.16).contains(&power), "{codec} {power}");
            }
        }
        println!("{codec} 输入 {rate} Hz，混音输出 {frames} 帧");
    }
    fs::remove_dir(folder).unwrap();
    check_truncated_aac(&aac_tracks[1]);
    // 197 ms 的第一首在设备 10 ms 批次中间结束，第二首切换采样率和音高。
    let first = &mut aac_tracks[0];
    let edit = first.windows(4).rposition(|tag| tag == b"elst").unwrap();
    first[edit + 12..edit + 16].copy_from_slice(&197u32.to_be_bytes());
    let mut joined = render(first.clone(), "m4a", "AAC", 44_100);
    let edited_frames = (197usize * 44_100 + 500) / 1000;
    assert_eq!(joined.len() / 2, (edited_frames * 48_000).div_ceil(44_100));
    joined.extend(render(aac_tracks[1].clone(), "m4a", "AAC", 48_000));
    check_transition(&aac_tracks[0], &aac_tracks[1], &joined);
}
