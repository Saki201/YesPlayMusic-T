//! 标准 LRC 正文与多通道附注共用一个文件和同一次原子发布。
use std::collections::{BTreeMap, VecDeque};
use std::io::Read;

use base64::{engine::general_purpose::STANDARD, Engine as _};
use flate2::{read::ZlibDecoder, write::ZlibEncoder, Compression};
use md5::{Digest, Md5};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

pub const MAX_LRC_BYTES: u64 = 2 * 1024 * 1024;
const FOOTER: &str = "[ypm:v1:";

#[derive(Default, Serialize, Deserialize)]
struct Channels {
    tlyric: String,
    romalrc: String,
    yrc: String,
    ytlrc: String,
    yromalrc: String,
    inserted: Vec<usize>,
}

fn timed_line(line: &str) -> Option<(u64, &str, &str)> {
    let line = line.trim();
    let (time, text) = line.strip_prefix('[')?.split_once(']')?;
    let (min, rest) = time.split_once(':')?;
    let (sec, fraction) = rest.split_once(['.', ':']).unwrap_or((rest, ""));
    let min: u32 = min.parse().ok()?;
    let sec: u32 = sec.parse().ok()?;
    let mut millis = 0;
    for (digit, scale) in fraction.chars().zip([100, 10, 1]) {
        millis += digit.to_digit(10)? * scale;
    }
    let time_ms = u64::from(min) * 60_000 + u64::from(sec) * 1000 + u64::from(millis);
    Some((time_ms, &line[..time.len() + 2], text.trim()))
}

fn merge_lrc_with_translation(
    original: &str,
    translation: &str,
    inserted: &mut Vec<usize>,
) -> String {
    let mut by_time: BTreeMap<u64, VecDeque<&str>> = BTreeMap::new();
    for line in translation.lines() {
        if let Some((ms, _, text)) = timed_line(line) {
            if !text.is_empty() {
                by_time.entry(ms).or_default().push_back(text);
            }
        }
    }
    let mut out = String::with_capacity(original.len() + translation.len());
    for (i, line) in original.lines().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.push_str(line);
        let Some((ms, tag, text)) = timed_line(line) else {
            continue;
        };
        if text.is_empty() {
            continue;
        }
        // 兼容导出只合并相邻 80 ms 内最近的一条。读回时使用独立时间轴。
        let nearest = by_time
            .range_mut(ms.saturating_sub(80)..=ms + 80)
            .filter(|(_, lines)| !lines.is_empty())
            .min_by_key(|(time, _)| time.abs_diff(ms));
        if let Some(trans) = nearest.and_then(|(_, lines)| lines.pop_front()) {
            inserted.push(i + 1 + inserted.len());
            out.push('\n');
            out.push_str(tag);
            out.push_str(trans);
        }
    }
    out
}

// 只有 YRC 时也为其他播放器保留常规 LRC 正文。
fn convert_yrc_to_lrc(yrc: &str) -> String {
    let mut lines = Vec::new();
    for raw in yrc.lines() {
        let Some((head, mut body)) = raw.trim().strip_prefix('[').and_then(|s| s.split_once(']'))
        else {
            continue;
        };
        let Some((start, _)) = head.split_once(',') else {
            continue;
        };
        let Ok(ms) = start.parse::<u64>() else {
            continue;
        };
        let mut line = format!(
            "[{:02}:{:02}.{:02}]",
            ms / 60000,
            ms / 1000 % 60,
            ms / 10 % 100
        );
        while let Some(pos) = body.find(['(', '<']) {
            line.push_str(&body[..pos]);
            let closing = if body.as_bytes()[pos] == b'(' {
                ')'
            } else {
                '>'
            };
            body = &body[pos..];
            if let Some((tag, tail)) = body[1..].split_once(closing) {
                if tag
                    .split_once(',')
                    .is_some_and(|(t, _)| t.parse::<u32>().is_ok())
                {
                    body = tail;
                    continue;
                }
            }
            line.push(char::from(body.as_bytes()[0]));
            body = &body[1..];
        }
        line.push_str(body);
        lines.push(line);
    }
    lines.join("\n")
}

fn encode(channels: &Channels) -> Option<String> {
    let mut writer = ZlibEncoder::new(Vec::new(), Compression::fast());
    serde_json::to_writer(&mut writer, channels).ok()?;
    if writer.total_in() > MAX_LRC_BYTES {
        return None;
    }
    Some(STANDARD.encode(writer.finish().ok()?))
}

pub fn export(data: &Value, merge_trans: bool) -> Option<String> {
    let channel = |key: &str| {
        let value = &data[key];
        value
            .as_str()
            .or_else(|| value["lyric"].as_str())
            .unwrap_or("")
            .trim()
            .to_owned()
    };
    let mut channels = Channels {
        yrc: channel("yrc"),
        romalrc: channel("romalrc"),
        yromalrc: channel("yromalrc"),
        ..Channels::default()
    };
    if merge_trans {
        channels.tlyric = channel("tlyric");
        channels.ytlrc = channel("ytlrc");
    }
    let mut body = channel("lrc");
    let fallback = body.is_empty();
    if fallback {
        body = convert_yrc_to_lrc(&channels.yrc);
    }
    if body.is_empty() {
        return None;
    }
    let trans = if channels.tlyric.is_empty() || (fallback && !channels.ytlrc.is_empty()) {
        &channels.ytlrc
    } else {
        &channels.tlyric
    };
    if !trans.is_empty() {
        body = merge_lrc_with_translation(&body, trans, &mut channels.inserted);
    } else if channels.yrc.is_empty() && channels.romalrc.is_empty() && channels.yromalrc.is_empty()
    {
        return Some(body);
    }
    if body.contains("\r\n") {
        body = body.replace("\r\n", "\n");
    }
    if let Some(payload) = encode(&channels) {
        let digest = hex::encode(Md5::digest(body.as_bytes()));
        let footer = format!("\n{FOOTER}{digest}:{payload}]");
        if (body.len() + footer.len()) as u64 <= MAX_LRC_BYTES {
            body.push_str(&footer);
        }
    }
    Some(body)
}

fn decode(body: &str, footer: &str) -> Option<Channels> {
    let (digest, payload) = footer
        .strip_prefix(FOOTER)?
        .strip_suffix(']')?
        .split_once(':')?;
    // 保留早期 v1 按原始行尾计算的摘要，编辑器只转换换行符时沿用通道。
    let matches = |text: &str| digest == hex::encode(Md5::digest(text.as_bytes()));
    if !matches(body) && !(body.contains('\r') && matches(&body.replace("\r\n", "\n"))) {
        return None;
    }
    let compressed = STANDARD.decode(payload).ok()?;
    let mut reader = ZlibDecoder::new(compressed.as_slice()).take(MAX_LRC_BYTES + 1);
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_LRC_BYTES {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

pub fn read(text: &str) -> Value {
    let (body, footer) = text
        .trim()
        .rsplit_once('\n')
        .filter(|(_, tail)| tail.starts_with("[ypm:"))
        .unwrap_or((text, ""));
    let body = body.trim_end_matches('\r');
    let channels = decode(body, footer).unwrap_or_default();
    let original = if channels.inserted.is_empty() {
        body.to_owned()
    } else {
        let mut inserted = channels.inserted.into_iter().peekable();
        let mut original = String::with_capacity(body.len());
        for (i, line) in body.lines().enumerate() {
            if inserted.next_if_eq(&i).is_some() {
                continue;
            }
            if !original.is_empty() {
                original.push('\n');
            }
            original.push_str(line);
        }
        original
    };
    let mut response = json!({"code": 200});
    for (name, lyric) in [
        ("lrc", original),
        ("tlyric", channels.tlyric),
        ("yrc", channels.yrc),
        ("ytlrc", channels.ytlrc),
        ("romalrc", channels.romalrc),
        ("yromalrc", channels.yromalrc),
    ] {
        if !lyric.is_empty() || matches!(name, "lrc" | "tlyric") {
            response[name]["lyric"] = Value::String(lyric);
        }
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_lrc_and_translation_by_timestamp() {
        let input = json!({
            "lrc":{"lyric":"[00:10.00]Hello world\n[00:15.50]Second line\n[00:15.50]Harmony"},
            "tlyric":{"lyric":"[00:10.02]你好世界\n[00:15.50]第二行"},
            "romalrc":{"lyric":"[00:10.00]hello"},
            "yrc":{"lyric":"[10000,500](10000,500,0)Hello"},
            "ytlrc":{"lyric":"[00:10.00]你好"},
            "yromalrc":{"lyric":"[00:10.00]hello"},
        });
        let merged = export(&input, true).unwrap();
        assert!(merged.contains("[00:10.00]Hello world\n[00:10.00]你好世界"));
        assert!(merged.contains("[00:15.50]Second line\n[00:15.50]第二行"));
        assert_eq!(merged.matches("第二行").count(), 1);
        let result = read(&merged);
        for key in ["lrc", "tlyric", "romalrc", "yrc", "ytlrc", "yromalrc"] {
            assert_eq!(result[key], input[key]);
        }
        assert_eq!(result, read(&merged.replace('\n', "\r\n")));
        let edited = read(&merged.replace("Hello world", "修改后"));
        assert!(edited["lrc"]["lyric"].as_str().unwrap().contains("修改后"));
        assert!(edited.get("yrc").is_none());
        assert_eq!(edited["tlyric"]["lyric"], "");
    }

    #[test]
    fn plain_and_yrc_only_exports_honor_channel_preference() {
        let lyric = "[00:00.00]单语";
        let input = json!({"lrc":{"lyric":lyric}, "tlyric":{"lyric":"[00:00.00]T"}});
        assert_eq!(export(&input, false).as_deref(), Some(lyric));
        let input = json!({
            "yrc":{"lyric":"[2000,500]<0,200,0>我<200,300,0>们"},
            "ytlrc":{"lyric":"[00:02.00]we"}
        });
        let raw = json!({"yrc":input["yrc"]["lyric"]});
        assert_eq!(export(&input, false), export(&raw, false));
        let offline = read(&export(&input, false).unwrap());
        assert_eq!(offline["lrc"]["lyric"], "[00:02.00]我们");
        assert_eq!(offline["yrc"], input["yrc"]);
        assert!(offline.get("ytlrc").is_none());
        let legacy = "[00:01.00]原文\n[00:01.00]和声";
        assert_eq!(read(legacy)["lrc"]["lyric"], legacy);
        assert_eq!(
            read(&format!("{legacy}\n[ypm:v1:bad]"))["lrc"]["lyric"],
            legacy
        );
    }
}
