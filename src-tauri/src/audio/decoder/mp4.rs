//! Symphonia 0.5 的 MP4 读取器没有将编辑列表应用到时间戳。
//! 旁读探测阶段经过的盒头与固定字段，不重新定位、不复制媒体或封面。

use std::io::{self, Read, Seek, SeekFrom};
use std::sync::{Arc, OnceLock};
use symphonia::core::io::MediaSource;

// 当前解码器仅支持每个访问单元 1024 帧的 AAC-LC。编码延迟由编辑列表给出。
pub(super) const AAC_UNIT: u64 = 1024;

#[derive(Default)]
pub(super) struct Movie {
    scale: u32,
    edits: Vec<Edit>,
}

enum Edit {
    Absent,
    Single { start: u64, ticks: u64 },
    Unsupported,
}

impl Movie {
    // 轨道编号与 IsoMp4Reader 一致，按 trak 出现顺序从 0 编号。
    pub fn window(&self, track: u32, rate: u32, duration: u64) -> Option<std::ops::Range<u64>> {
        if duration == 0 || duration == u64::MAX {
            return None;
        }
        let (start, ticks) = match *self.edits.get(track as usize)? {
            // 没有编辑列表时只遵从轨道时长，不能猜测编码延迟。
            Edit::Absent => return Some(0..duration),
            Edit::Single { start, ticks } => (start, ticks),
            Edit::Unsupported => return None,
        };
        let scale = u128::from(self.scale);
        if scale == 0 || ticks == 0 || start >= duration {
            return None;
        }
        let requested = u128::from(ticks) * u128::from(rate);
        let available = u128::from(duration - start) * scale;
        // mvhd 常使用毫秒，mdhd 的短末包能提供更精确的终点。
        let end = if requested >= available && requested - available < u128::from(rate) {
            duration
        } else if requested < available {
            start + ((requested + scale / 2) / scale) as u64
        } else {
            return None;
        };
        (end > start).then_some(start..end)
    }
}

#[derive(Default)]
struct Scanner {
    movie: Movie,
    // 只进入 moov / trak / edts，其他盒按声明长度跳过。
    ends: [u64; 4],
    depth: usize,
    offset: u64,
    prefix: [u8; 28],
    filled: usize,
    needed: usize,
    payload: Option<([u8; 4], u64)>,
}

impl Scanner {
    fn new(len: u64) -> Self {
        Self {
            ends: [len, 0, 0, 0],
            needed: 8,
            ..Self::default()
        }
    }

    fn field(&mut self, kind: [u8; 4], data: &[u8]) -> Option<()> {
        let word = |i| u32::from_be_bytes(data[i..i + 4].try_into().unwrap());
        let long = |i| u64::from_be_bytes(data[i..i + 8].try_into().unwrap());
        if kind == *b"mvhd" {
            self.movie.scale = match data[0] {
                0 => word(12),
                1 => word(20),
                _ => return None,
            };
            return Some(());
        }
        // 其他轨道可能有空编辑、变速或多段剪辑，不应使音频轨道丢失裁剪信息。
        let edit = self.movie.edits.last_mut()?;
        let single = matches!(edit, Edit::Absent) && word(4) == 1;
        *edit = Edit::Unsupported;
        if single {
            let (ticks, start, speed) = match data[0] {
                0 => (u64::from(word(8)), u64::from(word(12)), word(16)),
                1 if data.len() >= 28 => (long(8), long(16), word(24)),
                _ => return Some(()),
            };
            if speed == 0x10000 && start <= i32::MAX as u64 {
                *edit = Edit::Single { start, ticks };
            }
        }
        Some(())
    }

    fn advance(&mut self) -> Option<()> {
        let data = self.prefix;
        if let Some((kind, end)) = self.payload.take() {
            self.field(kind, &data[..self.needed])?;
            self.offset = end;
        } else {
            let kind: [u8; 4] = data[4..8].try_into().unwrap();
            let limit = self.ends[self.depth];
            let end = match u32::from_be_bytes(data[..4].try_into().unwrap()) {
                0 => limit,
                1 if self.needed == 8 => {
                    self.needed = 16;
                    return Some(());
                }
                1 => self
                    .offset
                    .checked_add(u64::from_be_bytes(data[8..16].try_into().unwrap()))?,
                size => self.offset.checked_add(u64::from(size))?,
            };
            let body = self.offset.checked_add(self.needed as u64)?;
            if end > limit || body > end {
                return None;
            }
            match (self.depth, &kind) {
                (0, b"moov") | (1, b"trak") | (2, b"edts") => {
                    if self.depth == 1 {
                        self.movie.edits.push(Edit::Absent);
                    }
                    self.depth += 1;
                    self.ends[self.depth] = end;
                    self.offset = body;
                }
                (1, b"mvex") => return None,
                (1, b"mvhd") | (3, b"elst") => {
                    let len = (end - body).min(28) as usize;
                    if len < if kind == *b"mvhd" { 24 } else { 20 } {
                        return None;
                    }
                    self.needed = len;
                    self.filled = 0;
                    self.offset = body;
                    self.payload = Some((kind, end));
                    return Some(());
                }
                _ => self.offset = end,
            }
        }
        self.filled = 0;
        self.needed = 8;
        Some(())
    }

    fn feed(&mut self, pos: u64, bytes: &[u8], result: &OnceLock<Movie>) -> Option<()> {
        loop {
            while self.offset == self.ends[self.depth] {
                if self.depth == 0 {
                    return None;
                }
                self.depth -= 1;
                if self.depth == 0 {
                    let _ = result.set(std::mem::take(&mut self.movie));
                    return None;
                }
            }
            let next = self.offset.checked_add(self.filled as u64)?;
            let index = next.checked_sub(pos)?;
            if index >= bytes.len() as u64 {
                return Some(());
            }
            let src = &bytes[index as usize..];
            let count = src.len().min(self.needed - self.filled);
            self.prefix[self.filled..self.filled + count].copy_from_slice(&src[..count]);
            self.filled += count;
            if self.filled < self.needed {
                return Some(());
            }
            self.advance()?;
        }
    }
}

pub(super) struct Probe {
    source: Box<dyn MediaSource>,
    pos: u64,
    scanner: Option<Scanner>,
    result: Arc<OnceLock<Movie>>,
}

impl Probe {
    pub fn wrap(source: Box<dyn MediaSource>) -> (Box<dyn MediaSource>, Arc<OnceLock<Movie>>) {
        let result = Arc::new(OnceLock::new());
        let reader = Self {
            scanner: Some(Scanner::new(source.byte_len().unwrap_or(u64::MAX))),
            source,
            pos: 0,
            result: result.clone(),
        };
        (Box::new(reader), result)
    }
}

impl Read for Probe {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let count = self.source.read(buf)?;
        if let Some(scanner) = &mut self.scanner {
            if scanner
                .feed(self.pos, &buf[..count], &self.result)
                .is_none()
            {
                self.scanner = None;
            }
            self.pos += count as u64;
        }
        Ok(count)
    }
}

impl Seek for Probe {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.pos = self.source.seek(pos)?;
        Ok(self.pos)
    }
}

impl MediaSource for Probe {
    fn is_seekable(&self) -> bool {
        self.source.is_seekable()
    }
    fn byte_len(&self) -> Option<u64> {
        self.source.byte_len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn atom(name: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let size = (8 + data.len()) as u32;
        [size.to_be_bytes().as_slice(), name, data].concat()
    }

    fn movie(edit: &[u8]) -> Vec<u8> {
        let mut mvhd = [0; 24];
        mvhd[12..16].copy_from_slice(&1000u32.to_be_bytes());
        atom(
            b"moov",
            &[
                atom(b"mvhd", &mvhd),
                atom(b"trak", &[]),
                atom(b"trak", &atom(b"edts", &atom(b"elst", edit))),
            ]
            .concat(),
        )
    }

    #[test]
    fn split_headers_and_media_seek_keep_track_order_and_exact_edit() {
        let edit = [0u32, 1, 21, 1024, 65536].map(u32::to_be_bytes).concat();
        let bytes = movie(&edit);
        let mut scanner = Scanner::new(100_000 + bytes.len() as u64);
        let result = OnceLock::new();
        let header = [100_000u32.to_be_bytes(), *b"mdat"].concat();
        scanner.feed(0, &header, &result);
        scanner.feed(0, &header, &result);
        for (i, chunk) in bytes.chunks(3).enumerate() {
            scanner.feed(100_000 + (i * 3) as u64, chunk, &result);
        }
        let parsed = result.get().unwrap();
        assert_eq!(parsed.window(0, 48_000, 2047), Some(0..2047));
        assert_eq!(parsed.window(1, 48_000, 2048), Some(1024..2032));
        assert_eq!(parsed.window(1, 48_000, 2031), Some(1024..2031));
        assert_eq!(parsed.window(1, 48_000, u64::MAX), None);
    }

    #[test]
    fn wide_edit_does_not_assume_one_packet_delay() {
        let edit = [1u32 << 24, 1, 0, 200, 0, 2112, 65536]
            .map(u32::to_be_bytes)
            .concat();
        let bytes = movie(&edit);
        let result = OnceLock::new();
        Scanner::new(bytes.len() as u64).feed(0, &bytes, &result);
        assert_eq!(
            result.get().unwrap().window(1, 44_100, 11_264),
            Some(2112..10_932)
        );
    }

    #[test]
    fn invalid_or_unsupported_edits_do_not_trim() {
        for words in [
            [0u32, 2, 20, 1, 65536],
            [0, 1, 20, u32::MAX, 65536],
            [0, 1, 20, 1, 0],
            [1 << 24, 1, 0, 20, 0],
        ] {
            let bytes = movie(&words.map(u32::to_be_bytes).concat());
            let result = OnceLock::new();
            Scanner::new(bytes.len() as u64).feed(0, &bytes, &result);
            let movie = result.get().unwrap();
            assert_eq!(movie.window(0, 48_000, 2048), Some(0..2048));
            assert_eq!(movie.window(1, 48_000, 2048), None);
        }
    }
}
