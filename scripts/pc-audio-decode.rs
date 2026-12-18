//! 离线测量正式解码器。只从内存读输入，不打开播放设备。
//! 直接链接各自 Release 构建的依赖，便于对照不同编译设置。

#[path = "../src-tauri/src/audio"]
pub mod audio {
    pub mod decoder;
}

use audio::decoder::AudioDecoder;
use std::hash::{DefaultHasher, Hasher};
use std::hint::black_box;
use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

fn measure(path: &Path) -> Result<(), String> {
    let bytes: Arc<[u8]> = std::fs::read(path).map_err(|e| e.to_string())?.into();
    let extension = path.extension().and_then(|s| s.to_str());
    let mut times = Vec::with_capacity(30);
    let mut reference = None;
    for run in 0..33 {
        let source = Box::new(Cursor::new(bytes.clone()));
        let mut decoder = AudioDecoder::open(source, extension)?;
        let mut packet = Vec::new();
        let mut frames = 0;
        let mut pcm = DefaultHasher::new();
        let start = Instant::now();
        while decoder.decode_next_stereo(&mut packet)? {
            frames += packet.len() / 2;
            if run == 0 {
                // 仅预热首轮计算逐样本指纹，正式测量不包含散列开销。
                for sample in &packet {
                    pcm.write_u32(sample.to_bits());
                }
            }
            black_box(&packet);
        }
        let elapsed = start.elapsed();
        if run == 0 {
            assert!(frames > 0);
            reference = Some(frames);
            print!("{}，{frames} 帧，PCM {:016x}", path.display(), pcm.finish());
        }
        assert_eq!(Some(frames), reference);
        if run >= 3 {
            times.push(elapsed.as_nanos() as f64 / frames as f64);
        }
    }
    times.sort_by(f64::total_cmp);
    println!(
        "，每帧耗时（ns）中位数 {:.3}，P95 {:.3}",
        (times[14] + times[15]) / 2.0,
        times[28]
    );
    Ok(())
}

fn main() -> Result<(), String> {
    let paths = std::env::args_os().skip(1);
    if paths.len() == 0 {
        return Err("请指定需要测量的音频文件".into());
    }
    for path in paths {
        measure(Path::new(&path))?;
    }
    Ok(())
}
