//! `.ypmplugin` ZIP 容器安全解包器与 SHA-256 完整性校验（零新增第三方依赖）。
//!
//! 在解压任何字节前强制校验：包大小、条目数、总解压字节、单条目上限、路径穿越、
//! 符号链接、重名与大小写冲突（Windows/macOS 安全）、压缩方法与 CRC32。

use flate2::read::DeflateDecoder;
use flate2::Crc;
use std::collections::{BTreeMap, HashSet};
use std::io::Read;

pub const MAX_PACKAGE_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_ENTRIES: usize = 128;
pub const MAX_EXTRACTED_BYTES: usize = 12 * 1024 * 1024;
pub const MAX_ENTRY_BYTES: usize = 2 * 1024 * 1024;

/// 读取本地插件包字节前先执行硬性体积上限校验，防止超大文件在解包前耗尽内存。
pub fn read_archive_file_bounded(path: &std::path::Path) -> Result<Vec<u8>, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("读取插件包失败: {e}"))?;
    if let Ok(meta) = file.metadata() {
        if meta.len() > MAX_PACKAGE_BYTES as u64 {
            return Err("INVALID_ARCHIVE: 插件包体积超过 4 MiB 上限".into());
        }
    }
    let mut buf = Vec::new();
    file.take((MAX_PACKAGE_BYTES + 1) as u64)
        .read_to_end(&mut buf)
        .map_err(|e| format!("读取插件包失败: {e}"))?;
    if buf.len() > MAX_PACKAGE_BYTES {
        return Err("INVALID_ARCHIVE: 插件包体积超过 4 MiB 上限".into());
    }
    Ok(buf)
}

const SIG_EOCD: u32 = 0x0605_4b50;
const SIG_CD: u32 = 0x0201_4b50;
const SIG_LFH: u32 = 0x0403_4b50;

#[derive(Debug)]
pub struct ArchiveContents {
    pub sha256: String,
    pub files: BTreeMap<String, Vec<u8>>,
}

fn read_u16(buf: &[u8], off: usize) -> Option<u16> {
    Some(u16::from_le_bytes(buf.get(off..off + 2)?.try_into().ok()?))
}

fn read_u32(buf: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_le_bytes(buf.get(off..off + 4)?.try_into().ok()?))
}

pub fn validate_entry_path(raw: &str) -> Result<String, String> {
    if raw.is_empty() || raw.len() > 240 {
        return Err("INVALID_ARCHIVE: 路径长度非法".into());
    }
    if raw.starts_with('/')
        || raw.contains('\\')
        || raw.bytes().any(|b| b < 0x20 || b == 0x7f)
    {
        return Err(format!("INVALID_ARCHIVE: 禁止的路径字符 ({raw})"));
    }
    let trimmed = raw.trim_end_matches('/');
    if trimmed.is_empty() {
        return Err("INVALID_ARCHIVE: 空目录条目".into());
    }
    let mut parts = Vec::new();
    for seg in trimmed.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." || seg.contains(':') {
            return Err(format!("INVALID_ARCHIVE: 路径越界或非法段 ({raw})"));
        }
        parts.push(seg);
    }
    Ok(parts.join("/"))
}

fn find_eocd(data: &[u8]) -> Result<usize, String> {
    if data.len() < 22 {
        return Err("INVALID_ARCHIVE: 包体过短，不是有效的 ZIP 容器".into());
    }
    let min_off = data.len().saturating_sub(22 + 65_535);
    for off in (min_off..=data.len() - 22).rev() {
        if read_u32(data, off) == Some(SIG_EOCD) {
            let comment_len = read_u16(data, off + 20).unwrap_or(0) as usize;
            if off + 22 + comment_len == data.len() {
                return Ok(off);
            }
        }
    }
    Err("INVALID_ARCHIVE: 未找到 ZIP 目录尾记录".into())
}

pub fn unpack_zip(data: &[u8]) -> Result<ArchiveContents, String> {
    if data.len() > MAX_PACKAGE_BYTES {
        return Err("INVALID_ARCHIVE: 插件包体积超过 4 MiB 上限".into());
    }
    let sha256 = sha256_hex(data);
    let eocd = find_eocd(data)?;
    let disk_num = read_u16(data, eocd + 4).unwrap_or(0);
    let cd_disk = read_u16(data, eocd + 6).unwrap_or(0);
    let total_entries = read_u16(data, eocd + 10).unwrap_or(0) as usize;
    let cd_size = read_u32(data, eocd + 12).unwrap_or(0) as usize;
    let cd_offset = read_u32(data, eocd + 16).unwrap_or(0) as usize;

    if disk_num != 0 || cd_disk != 0 {
        return Err("INVALID_ARCHIVE: 不支持分卷 ZIP 插件包".into());
    }
    if total_entries == 0 || total_entries > MAX_ENTRIES {
        return Err("INVALID_ARCHIVE: 插件包条目数超出限制".into());
    }
    let cd_end = cd_offset
        .checked_add(cd_size)
        .filter(|&end| end <= eocd)
        .ok_or("INVALID_ARCHIVE: 中央目录区间越界")?;

    let mut files = BTreeMap::new();
    let mut seen_lower = HashSet::with_capacity(total_entries);
    let mut total_extracted: usize = 0;
    let mut pos = cd_offset;

    for _ in 0..total_entries {
        if pos + 46 > cd_end || read_u32(data, pos) != Some(SIG_CD) {
            return Err("INVALID_ARCHIVE: 中央目录条目损坏".into());
        }
        let version_made_by = read_u16(data, pos + 4).unwrap_or(0);
        let flags = read_u16(data, pos + 8).unwrap_or(0);
        let method = read_u16(data, pos + 10).unwrap_or(0);
        let expected_crc = read_u32(data, pos + 16).unwrap_or(0);
        let comp_size = read_u32(data, pos + 20).unwrap_or(0) as usize;
        let uncomp_size = read_u32(data, pos + 24).unwrap_or(0) as usize;
        let name_len = read_u16(data, pos + 28).unwrap_or(0) as usize;
        let extra_len = read_u16(data, pos + 30).unwrap_or(0) as usize;
        let comment_len = read_u16(data, pos + 32).unwrap_or(0) as usize;
        let ext_attr = read_u32(data, pos + 38).unwrap_or(0);
        let lfh_offset = read_u32(data, pos + 42).unwrap_or(0) as usize;

        if flags & 0x0001 != 0 {
            return Err("INVALID_ARCHIVE: 不支持加密 ZIP 条目".into());
        }
        let name_start = pos + 46;
        let name_end = name_start
            .checked_add(name_len)
            .filter(|&e| e <= cd_end)
            .ok_or("INVALID_ARCHIVE: 条目名称越界")?;
        let raw_name = std::str::from_utf8(&data[name_start..name_end])
            .map_err(|_| "INVALID_ARCHIVE: 条目名称非有效 UTF-8")?;
        pos = name_end
            .checked_add(extra_len)
            .and_then(|v| v.checked_add(comment_len))
            .filter(|&e| e <= cd_end)
            .ok_or("INVALID_ARCHIVE: 中央目录扩展区越界")?;

        // 拒绝 Unix 符号链接（S_IFLNK = 0o120000）
        let host_os = version_made_by >> 8;
        let unix_mode = (ext_attr >> 16) & 0o170000;
        if (host_os == 3 || unix_mode != 0) && unix_mode == 0o120000 {
            return Err(format!("INVALID_ARCHIVE: 禁止符号链接条目 ({raw_name})"));
        }

        if raw_name.ends_with('/') {
            let _ = validate_entry_path(raw_name)?;
            continue;
        }

        let norm = validate_entry_path(raw_name)?;
        let lower = norm.to_ascii_lowercase();
        if !seen_lower.insert(lower) {
            return Err(format!("INVALID_ARCHIVE: 存在重名或大小写冲突条目 ({norm})"));
        }
        if uncomp_size > MAX_ENTRY_BYTES {
            return Err(format!("INVALID_ARCHIVE: 单文件超出 2 MiB 上限 ({norm})"));
        }
        let next_total = total_extracted
            .checked_add(uncomp_size)
            .filter(|&v| v <= MAX_EXTRACTED_BYTES)
            .ok_or("INVALID_ARCHIVE: 解压总大小超出 12 MiB 上限")?;

        if lfh_offset + 30 > data.len() || read_u32(data, lfh_offset) != Some(SIG_LFH) {
            return Err(format!("INVALID_ARCHIVE: 本地文件头损坏 ({norm})"));
        }
        let lfh_name_len = read_u16(data, lfh_offset + 26).unwrap_or(0) as usize;
        let lfh_extra_len = read_u16(data, lfh_offset + 28).unwrap_or(0) as usize;
        let payload_start = lfh_offset
            .checked_add(30)
            .and_then(|v| v.checked_add(lfh_name_len))
            .and_then(|v| v.checked_add(lfh_extra_len))
            .ok_or("INVALID_ARCHIVE: 本地数据偏移溢出")?;
        let payload_end = payload_start
            .checked_add(comp_size)
            .filter(|&e| e <= cd_offset)
            .ok_or("INVALID_ARCHIVE: 条目压缩数据区间越界")?;
        let raw_payload = &data[payload_start..payload_end];

        let content = match method {
            0 => {
                if comp_size != uncomp_size {
                    return Err(format!("INVALID_ARCHIVE: 存储条目长度不一致 ({norm})"));
                }
                raw_payload.to_vec()
            }
            8 => {
                let budget = (MAX_EXTRACTED_BYTES - total_extracted).min(MAX_ENTRY_BYTES);
                let mut decoder = DeflateDecoder::new(raw_payload).take((budget + 1) as u64);
                let mut out = Vec::with_capacity(uncomp_size.min(64 * 1024));
                decoder
                    .read_to_end(&mut out)
                    .map_err(|_| format!("INVALID_ARCHIVE: Deflate 解压失败 ({norm})"))?;
                if out.len() > budget || out.len() != uncomp_size {
                    return Err(format!("INVALID_ARCHIVE: 解压大小与头声明不符 ({norm})"));
                }
                out
            }
            _ => {
                return Err(format!(
                    "INVALID_ARCHIVE: 不支持的压缩方法 {method} ({norm})"
                ))
            }
        };

        let mut crc = Crc::new();
        crc.update(&content);
        if crc.sum() != expected_crc {
            return Err(format!("INVALID_ARCHIVE: CRC32 校验失败 ({norm})"));
        }

        total_extracted = next_total;
        files.insert(norm, content);
    }

    Ok(ArchiveContents { sha256, files })
}

/// RFC 6234 SHA-256（十六进制小写），避免为了单一包摘要引入额外 Cargo 依赖。
pub fn sha256_hex(input: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (input.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity((input.len() + 9 + 63) & !63);
    padded.extend_from_slice(input);
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap());
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (slot, delta) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *slot = slot.wrapping_add(delta);
        }
    }
    let mut bytes = [0u8; 32];
    for (i, word) in h.iter().enumerate() {
        bytes[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    hex::encode(bytes)
}

#[cfg(test)]
pub(crate) fn build_test_zip(entries: &[(&str, &[u8], u16, u32)]) -> Vec<u8> {
    use flate2::write::DeflateEncoder;
    use flate2::Compression;
    use std::io::Write;

    let mut out = Vec::new();
    let mut cd = Vec::new();
    for &(name, content, method, ext_attr) in entries {
        let offset = out.len() as u32;
        let mut crc = Crc::new();
        crc.update(content);
        let crc_val = crc.sum();
        let compressed = if method == 8 {
            let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
            enc.write_all(content).unwrap();
            enc.finish().unwrap()
        } else {
            content.to_vec()
        };
        let name_bytes = name.as_bytes();
        // Local File Header
        out.extend_from_slice(&SIG_LFH.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&crc_val.to_le_bytes());
        out.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
        out.extend_from_slice(&(content.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(&compressed);

        // Central Directory Header
        cd.extend_from_slice(&SIG_CD.to_le_bytes());
        cd.extend_from_slice(&((3u16 << 8) | 20).to_le_bytes());
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&method.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&crc_val.to_le_bytes());
        cd.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
        cd.extend_from_slice(&(content.len() as u32).to_le_bytes());
        cd.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&ext_attr.to_le_bytes());
        cd.extend_from_slice(&offset.to_le_bytes());
        cd.extend_from_slice(name_bytes);
    }
    let cd_offset = out.len() as u32;
    let cd_size = cd.len() as u32;
    out.extend_from_slice(&cd);
    out.extend_from_slice(&SIG_EOCD.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}
