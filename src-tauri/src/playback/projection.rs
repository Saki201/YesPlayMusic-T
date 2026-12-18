//! 只接受当前 playback_open 所属主窗口的有序投影。时钟采样可共用一次状态修订。
use super::{command, Playback};
use serde::Deserialize;
use serde_json::Value;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProjectionStamp {
    protocol_version: u32,
    token: String,
    epoch: u64,
    sequence: u64,
}

#[derive(Default)]
pub(super) struct ProjectionCursor {
    session_id: String,
    epoch: u64,
    sequence: u64,
    revision: u64,
    generation: u64,
    play_sequence: Option<u64>,
}

impl ProjectionCursor {
    fn accept(&mut self, stamp: &ProjectionStamp, state: &Value) -> Result<(), &'static str> {
        if stamp.protocol_version != command::PROTOCOL_VERSION {
            return Err("INCOMPATIBLE_VERSION");
        }
        let session_id = state["sessionId"]
            .as_str()
            .filter(|id| command::valid_id(id))
            .ok_or("INVALID_ARGUMENT")?;
        let revision = command::parse_safe_u64(&state["revision"]).ok_or("INVALID_ARGUMENT")?;
        if stamp.sequence == 0
            || stamp.sequence > command::MAX_SAFE_INTEGER
            || stamp.epoch > command::MAX_SAFE_INTEGER
        {
            return Err("INVALID_ARGUMENT");
        }
        let first = self.session_id.is_empty() || stamp.epoch > self.epoch;
        if stamp.epoch < self.epoch || (!first && session_id != self.session_id) {
            return Err("STALE_SESSION");
        }
        if first
            && (!state["playing"].is_boolean()
                || !state["loading"].is_boolean()
                || state.get("currentTrack").is_none())
        {
            return Err("STALE_SNAPSHOT");
        }
        let generation = match state.get("loadGeneration") {
            Some(value) => command::parse_safe_u64(value).ok_or("INVALID_ARGUMENT")?,
            None if first => return Err("INVALID_ARGUMENT"),
            None => self.generation,
        };
        let play_sequence = match state.get("playId") {
            Some(Value::String(id)) => Some(
                id.strip_prefix("play-")
                    .and_then(|s| s.parse::<u64>().ok())
                    .ok_or("INVALID_ARGUMENT")?,
            ),
            Some(Value::Null) if first => None,
            Some(Value::Null) | None if !first => self.play_sequence,
            _ => return Err("INVALID_ARGUMENT"),
        };
        if !first
            && (stamp.sequence <= self.sequence
                || revision < self.revision
                || generation < self.generation
                || play_sequence < self.play_sequence)
        {
            return Err("STALE_SNAPSHOT");
        }
        if first {
            self.session_id = session_id.to_owned();
            self.epoch = stamp.epoch;
        }
        self.sequence = stamp.sequence;
        self.revision = revision;
        self.generation = generation;
        self.play_sequence = play_sequence;
        Ok(())
    }
}

impl Playback {
    pub(crate) fn accept_projection(
        &self,
        stamp: Option<&ProjectionStamp>,
        state: &Value,
    ) -> Result<(), &'static str> {
        let active = self.session.borrow();
        let mut cursor = active.projection.lock().unwrap_or_else(|e| e.into_inner());
        match stamp {
            Some(stamp) if !stamp.token.is_empty() && stamp.token == active.token => {
                cursor.accept(stamp, state)
            }
            // 旧客户端只有无版本投影。进入新版会话后旧消息不能再改写系统控件。
            None if cursor.session_id.is_empty() && state.get("sessionId").is_none() => Ok(()),
            _ => Err("STALE_SESSION"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn projection_requires_the_current_writer_and_monotonic_updates() {
        let playback = Playback::new(Default::default());
        playback.set_session_for_test("writer", "");
        let mut stamp = ProjectionStamp {
            protocol_version: 1,
            token: "writer".into(),
            epoch: 0,
            sequence: 1,
        };
        let mut full = json!({"sessionId":"a", "revision":4, "loadGeneration":2, "playId":"play-3", "playing":true, "loading":false, "currentTrack":null});
        let clock = json!({"sessionId":"a", "revision":4, "progress":2});
        assert!(playback
            .accept_projection(None, &json!({"progress":1}))
            .is_ok());
        assert!(playback.accept_projection(Some(&stamp), &full).is_ok());
        assert!(playback
            .accept_projection(None, &json!({"progress":1}))
            .is_err());
        assert!(playback.accept_projection(Some(&stamp), &clock).is_err());
        stamp.sequence += 1;
        for (field, value) in [
            ("revision", json!(3)),
            ("sessionId", json!("b")),
            ("loadGeneration", json!(1)),
            ("playId", json!("play-2")),
        ] {
            let mut invalid = clock.clone();
            invalid[field] = value;
            assert!(playback.accept_projection(Some(&stamp), &invalid).is_err());
        }
        assert!(playback.accept_projection(Some(&stamp), &clock).is_ok());
        stamp.epoch += 1;
        stamp.sequence = 1;
        full["sessionId"] = json!("b");
        full["revision"] = json!(0);
        assert!(playback.accept_projection(Some(&stamp), &full).is_ok());
        stamp.epoch = 0;
        stamp.sequence = 9;
        assert!(playback.accept_projection(Some(&stamp), &clock).is_err());
        playback.set_session_for_test("reloaded", "");
        assert!(playback.accept_projection(Some(&stamp), &full).is_err());
    }
}
