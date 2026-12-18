//! 解码与播放时钟共用输出采样率。首段从当前位置开始，后续重复 [A, B)。

use serde::Deserialize;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RangeLoop {
    pub start_ms: u64,
    pub end_ms: u64,
}

impl RangeLoop {
    pub fn validate(self, duration_ms: Option<u64>) -> Result<(), String> {
        let duration = duration_ms.ok_or("UNSUPPORTED: 音源时长未知")?;
        if self.end_ms > duration || self.end_ms.saturating_sub(self.start_ms) < 1000 {
            return Err("INVALID_ARGUMENT: 区间越界或不足一秒".into());
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub struct Timeline {
    pub base_ms: u64,
    pub rule: Option<RangeLoop>,
    rate: u32,
}

impl Timeline {
    pub fn new(base_ms: u64, rate: u32, rule: Option<RangeLoop>) -> Self {
        Self {
            base_ms,
            rate,
            rule,
        }
    }

    fn frames(&self, ms: u64) -> u64 {
        (u128::from(ms) * u128::from(self.rate) / 1000) as u64
    }

    fn millis(&self, frames: u64) -> u64 {
        (u128::from(frames) * 1000 / u128::from(self.rate)) as u64
    }

    pub fn first_boundary(&self) -> Option<u64> {
        self.rule
            .map(|rule| self.frames(rule.end_ms) - self.frames(self.base_ms))
    }

    pub fn period(&self, rule: RangeLoop) -> u64 {
        self.frames(rule.end_ms) - self.frames(rule.start_ms)
    }

    pub fn position_ms(&self, played: u64) -> u64 {
        if let Some(rule) = self.rule {
            let first = self.frames(rule.end_ms) - self.frames(self.base_ms);
            if played >= first {
                return rule.start_ms + self.millis((played - first) % self.period(rule));
            }
        }
        self.base_ms.saturating_add(self.millis(played))
    }
}
